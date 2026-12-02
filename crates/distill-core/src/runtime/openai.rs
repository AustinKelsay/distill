//! OpenAI-compatible generation over HTTPS, and loopback OpenAI-compatible generation and
//! embeddings for local servers (ADR 0008, ADR 0012) and evaluation.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::config::{GenerationConfig, LocalRuntimeConfig};

use super::{Backend, RuntimeError};

const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_secs(600);

pub(crate) struct OpenAiCompatible {
    provider: String,
    endpoint: Endpoint,
    models: OnceLock<Result<Vec<String>, RuntimeError>>,
}

enum Endpoint {
    Loopback {
        addr: SocketAddr,
        base_path: String,
        key_file: Option<PathBuf>,
    },
    Https {
        base_url: String,
        key_file: PathBuf,
        agent: ureq::Agent,
    },
}

impl OpenAiCompatible {
    pub(crate) fn remote(config: &GenerationConfig) -> Result<Self> {
        let provider = provider_name(&config.provider)?;
        let base_url = config.base_url.trim_end_matches('/');
        if !base_url.starts_with("https://") {
            bail!("the generation provider needs an HTTPS base URL");
        }
        load_api_key(&config.api_key_file)?;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(LIST_TIMEOUT)
            .https_only(true)
            .redirects(0)
            .build();
        Ok(Self {
            provider,
            endpoint: Endpoint::Https {
                base_url: base_url.into(),
                key_file: config.api_key_file.clone(),
                agent,
            },
            models: OnceLock::new(),
        })
    }

    /// A loopback HTTP OpenAI-compatible server on this machine (ADR 0012). Supports models,
    /// generation, and embeddings, with an optional bearer credential file.
    pub(crate) fn local(config: &LocalRuntimeConfig) -> Result<Self> {
        let provider = local_provider_name(&config.provider)?;
        let Some(raw_url) = config
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            bail!("local runtime provider \"{provider}\" needs a loopback http:// base_url");
        };
        let (addr, base_path) = parse_loopback_http_url(raw_url)?;
        if let Some(key_file) = &config.api_key_file {
            load_api_key(key_file)?;
        }
        Ok(Self {
            provider,
            endpoint: Endpoint::Loopback {
                addr,
                base_path,
                key_file: config.api_key_file.clone(),
            },
            models: OnceLock::new(),
        })
    }

    #[cfg(feature = "eval")]
    pub(crate) fn new(provider: &str, addr: SocketAddr) -> Result<Self> {
        let provider = provider_name(provider)?;
        if !addr.ip().is_loopback() {
            bail!("{addr} is not on this machine");
        }
        Ok(Self {
            provider,
            endpoint: Endpoint::Loopback {
                addr,
                base_path: "/v1".into(),
                key_file: None,
            },
            models: OnceLock::new(),
        })
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<(String, Value), RuntimeError> {
        match &self.endpoint {
            Endpoint::Loopback {
                addr,
                base_path,
                key_file,
            } => {
                let bearer = match key_file {
                    Some(path) => Some(load_api_key(path)?),
                    None => None,
                };
                super::http::request_with_auth(
                    addr,
                    method,
                    &format!("{base_path}{path}"),
                    body,
                    bearer.as_deref(),
                    timeout,
                )
            }
            Endpoint::Https {
                base_url,
                key_file,
                agent,
            } => {
                let key = load_api_key(key_file)?;
                let request = agent
                    .request(method, &format!("{base_url}{path}"))
                    .set("Authorization", &format!("Bearer {key}"))
                    .timeout(timeout);
                let result = match body {
                    Some(body) => request.send_json(body),
                    None => request.call(),
                };
                let response = match result {
                    Ok(response) => response,
                    Err(ureq::Error::Status(status, _)) => {
                        return Err(RuntimeError::Failed(format!("{path}: HTTP {status}")));
                    }
                    Err(ureq::Error::Transport(_)) => {
                        return Err(RuntimeError::ProviderUnavailable(self.provider.clone()));
                    }
                };
                let status = response.status().to_string();
                let value = response
                    .into_json()
                    .map_err(|_| RuntimeError::Failed(format!("{path}: invalid JSON response")))?;
                Ok((status, value))
            }
        }
    }

    fn call(&self, path: &str, body: &Value) -> Result<Value, RuntimeError> {
        let (status, value) = self.request("POST", path, Some(body), CALL_TIMEOUT)?;
        if status != "200" {
            return Err(http_error(path, &status, &value));
        }
        Ok(value)
    }

    fn loopback_embed(&self, model: &str, texts: &[&str]) -> Result<Vec<Vec<f32>>, RuntimeError> {
        let answer = self.call("/embeddings", &json!({"model": model, "input": texts}))?;
        let mut data: Vec<(u64, Vec<f32>)> = answer["data"]
            .as_array()
            .ok_or_else(|| RuntimeError::Failed("no data in its answer".into()))?
            .iter()
            .map(|d| {
                let v = serde_json::from_value(d["embedding"].clone())
                    .map_err(|e| RuntimeError::Failed(format!("unreadable embedding: {e}")))?;
                Ok((d["index"].as_u64().unwrap_or(0), v))
            })
            .collect::<Result<_, RuntimeError>>()?;
        data.sort_by_key(|(i, _)| *i);
        if data.len() != texts.len() {
            return Err(RuntimeError::Failed(format!(
                "{} embeddings for {} texts",
                data.len(),
                texts.len()
            )));
        }
        Ok(data.into_iter().map(|(_, v)| v).collect())
    }
}

/// Parse and strictly validate a loopback plaintext HTTP base URL (`http://127.0.0.1:PORT/v1`,
/// `http://localhost:PORT/v1`, or `http://[::1]:PORT/v1`). Non-loopback hosts, HTTPS, query
/// strings, fragments, and userinfo are rejected.
pub(crate) fn parse_loopback_http_url(raw: &str) -> Result<(SocketAddr, String)> {
    let raw = raw.trim();
    if raw.starts_with("https://") {
        bail!(
            "local runtime base_url must use loopback http:// (use [steward.generation] for remote HTTPS)"
        );
    }
    let Some(rest) = raw.strip_prefix("http://") else {
        bail!(
            "local runtime base_url must start with http:// on loopback (for example http://127.0.0.1:1234/v1)"
        );
    };
    if rest.contains(['?', '#', '@']) || rest.chars().any(char::is_whitespace) {
        bail!("local runtime base_url {raw:?} is not a plain loopback URL");
    }
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, p),
        None => (rest, ""),
    };
    let trimmed_path = path.trim_end_matches('/');
    let base_path = if trimmed_path.is_empty() {
        String::new()
    } else {
        format!("/{trimmed_path}")
    };
    let (ip, port): (IpAddr, u16) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((host, tail)) = after_open.split_once(']') else {
            bail!("local runtime base_url {raw:?} has an invalid IPv6 host");
        };
        let ip: IpAddr = host.parse().map_err(|_| {
            anyhow::anyhow!("local runtime base_url {raw:?} is not a loopback address")
        })?;
        let port = match tail {
            "" => 80,
            t => match t.strip_prefix(':').and_then(|p| p.parse::<u16>().ok()) {
                Some(p) if p > 0 => p,
                _ => bail!("local runtime base_url {raw:?} has an invalid port"),
            },
        };
        (ip, port)
    } else {
        let (host, port) = match authority.split_once(':') {
            Some((h, p)) => {
                let port: u16 = p.parse().ok().filter(|p| *p > 0).ok_or_else(|| {
                    anyhow::anyhow!("local runtime base_url {raw:?} has an invalid port")
                })?;
                (h, port)
            }
            None => (authority, 80),
        };
        let ip = if host.eq_ignore_ascii_case("localhost") {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            host.parse::<IpAddr>().map_err(|_| {
                anyhow::anyhow!(
                    "local runtime base_url {raw:?} must point to a loopback address (127.0.0.1, [::1], or localhost)"
                )
            })?
        };
        (ip, port)
    };
    if !ip.is_loopback() {
        bail!(
            "local runtime base_url {raw:?} must point to a loopback address (127.0.0.1, [::1], or localhost)"
        );
    }
    Ok((SocketAddr::new(ip, port), base_path))
}

fn load_api_key(path: &std::path::Path) -> Result<String, RuntimeError> {
    let file = std::fs::read_to_string(path)
        .map_err(|_| RuntimeError::Failed("cannot read the generation API key file".into()))?;
    let key = file.lines().next().unwrap_or("").trim();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(RuntimeError::Failed("invalid generation API key".into()));
    }
    Ok(key.to_owned())
}

fn provider_name(provider: &str) -> Result<String> {
    let provider = provider.trim().to_ascii_lowercase();
    if provider.is_empty() || provider == crate::trust::OLLAMA || provider == crate::trust::LOCAL {
        bail!("name the remote provider the server belongs to, other than \"ollama\" or \"local\"");
    }
    Ok(provider)
}

fn local_provider_name(provider: &str) -> Result<String> {
    let provider = provider.trim().to_ascii_lowercase();
    if provider.is_empty()
        || provider == crate::trust::OLLAMA
        || provider == crate::trust::OLLAMA_CLOUD
    {
        bail!("name a local provider other than \"ollama\" or \"ollama-cloud\"");
    }
    Ok(provider)
}

fn http_error(path: &str, status: &str, value: &Value) -> RuntimeError {
    let why = value["error"]["message"]
        .as_str()
        .or(value["error"].as_str())
        .unwrap_or(status);
    RuntimeError::Failed(format!("{path}: {why}"))
}

impl Backend for OpenAiCompatible {
    fn provider(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed(&self.provider)
    }

    fn installed(&self) -> bool {
        true
    }

    /// Listed once per tick or evaluation.
    fn models(&self) -> Option<Vec<String>> {
        self.models
            .get_or_init(|| {
                let (status, list) = self.request("GET", "/models", None, LIST_TIMEOUT)?;
                if status != "200" {
                    return Err(RuntimeError::Failed(format!("/models: HTTP {status}")));
                }
                let data = list["data"]
                    .as_array()
                    .ok_or_else(|| RuntimeError::Failed("/models: invalid model list".into()))?;
                Ok(data
                    .iter()
                    .filter_map(|m| m["id"].as_str().map(str::to_string))
                    .collect())
            })
            .as_ref()
            .ok()
            .cloned()
    }

    fn model_list_error(&self) -> Option<RuntimeError> {
        self.models.get()?.as_ref().err().cloned()
    }

    /// The provider serves it.
    fn stored_here(&self, model: &str) -> bool {
        self.models().is_some_and(|m| m.iter().any(|n| n == model))
    }

    fn ollama_stored_here(&self, model: &str) -> bool {
        super::ollama::Ollama::on_this_machine().stored_here(model)
    }

    fn ollama_state(&self) -> super::RuntimeState {
        super::ollama::Ollama::on_this_machine().state()
    }

    fn generate(&self, model: &str, prompt: &str) -> Result<String, RuntimeError> {
        // Every prompt asks for one JSON object, as Ollama's JSON mode does for the local runtime.
        let body = json!({
            "model": model,
            "messages": [{"role": "user", "content": prompt}],
            "response_format": {"type": "json_object"},
            "stream": false,
        });
        let answer = match self.request("POST", "/chat/completions", Some(&body), CALL_TIMEOUT)? {
            (status, value) if status == "200" => value,
            (status, _)
                if matches!(self.endpoint, Endpoint::Loopback { .. })
                    && matches!(status.as_str(), "400" | "422") =>
            {
                // Some local OpenAI-compatible servers (such as mlx_lm.server or older
                // llama-server builds) reject `response_format: {"type": "json_object"}`. Retry
                // once without it; callers still parse JSON strictly.
                let plain = json!({
                    "model": model,
                    "messages": [{"role": "user", "content": prompt}],
                    "stream": false,
                });
                self.call("/chat/completions", &plain)?
            }
            (status, value) => return Err(http_error("/chat/completions", &status, &value)),
        };
        answer["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| RuntimeError::Failed("no message in its answer".into()))
    }

    fn embed(&self, model: &str, texts: &[&str]) -> Result<Vec<Vec<f32>>, RuntimeError> {
        if matches!(self.endpoint, Endpoint::Loopback { .. }) {
            return self.loopback_embed(model, texts);
        }
        let _ = (model, texts);
        Err(RuntimeError::Failed(
            "the generation provider does not handle embeddings".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::LocalRuntime;

    #[test]
    fn model_availability_reports_a_credential_removed_after_startup() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("key");
        std::fs::write(&key, "fake-token").unwrap();
        let config = GenerationConfig {
            provider: "remote".into(),
            base_url: "https://example.com/v1".into(),
            api_key_file: key.clone(),
        };
        let runtime = LocalRuntime::remote_generation(&config).unwrap();
        std::fs::remove_file(key).unwrap();

        let error = crate::model_step::runnable(&runtime, "card_model", "chat").unwrap_err();
        assert!(error.starts_with("remote:"), "{error}");
        assert!(
            error.contains("cannot read the generation API key file"),
            "{error}"
        );
    }

    #[test]
    fn loopback_http_url_parser_accepts_only_loopback_http() {
        assert_eq!(
            parse_loopback_http_url("http://127.0.0.1:1234/v1").unwrap(),
            ("127.0.0.1:1234".parse().unwrap(), "/v1".into())
        );
        assert_eq!(
            parse_loopback_http_url("http://localhost:8080/v1/").unwrap(),
            ("127.0.0.1:8080".parse().unwrap(), "/v1".into())
        );
        assert_eq!(
            parse_loopback_http_url("http://[::1]:8080/v1").unwrap(),
            ("[::1]:8080".parse().unwrap(), "/v1".into())
        );
        assert_eq!(
            parse_loopback_http_url("http://127.0.0.1:9000").unwrap(),
            ("127.0.0.1:9000".parse().unwrap(), String::new())
        );
        for bad in [
            "https://127.0.0.1:1234/v1",
            "http://192.168.1.5:1234/v1",
            "http://0.0.0.0:1234/v1",
            "http://example.com/v1",
            "http://127.0.0.1:0/v1",
            "http://user@127.0.0.1:1234/v1",
            "http://127.0.0.1:1234/v1?x=1",
            "127.0.0.1:1234/v1",
        ] {
            assert!(parse_loopback_http_url(bad).is_err(), "should reject {bad}");
        }
    }

    fn canned_openai(
        answers: &'static [(&'static str, &'static str)],
    ) -> (SocketAddr, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let mut conn = conn.unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let request = loop {
                    let n = conn.read(&mut chunk).unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .map_or(0, |n| n.parse().unwrap());
                        if body.len() >= len || n == 0 {
                            break text;
                        }
                    }
                };
                let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push(request);
                let body = answers
                    .iter()
                    .find(|(p, _)| *p == path)
                    .map_or("{}", |(_, b)| b);
                write!(
                    conn,
                    "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        (addr, seen)
    }

    #[test]
    fn loopback_openai_compatible_lists_generates_and_embeds_with_optional_key() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("key");
        std::fs::write(&key, "local-secret\n").unwrap();
        let (addr, seen) = canned_openai(&[
            (
                "/v1/models",
                r#"{"data":[{"id":"qwen-local"},{"id":"embed-local"}]}"#,
            ),
            (
                "/v1/chat/completions",
                r#"{"choices":[{"message":{"content":"{\"ok\":true}"}}]}"#,
            ),
            (
                "/v1/embeddings",
                r#"{"data":[{"index":1,"embedding":[0.0,1.0]},{"index":0,"embedding":[1.0,0.0]}]}"#,
            ),
        ]);
        let mut cfg = crate::config::Config::default();
        crate::trust::add_local(&mut cfg, "lmstudio").unwrap();
        let local = LocalRuntimeConfig {
            provider: "lmstudio".into(),
            base_url: Some(format!("http://{addr}/v1")),
            api_key_file: Some(key),
        };
        let rt = LocalRuntime::from_local_config(&cfg, &local).unwrap();
        assert_eq!(rt.provider(), "lmstudio");
        assert_eq!(rt.generate("qwen-local", "hi").unwrap(), r#"{"ok":true}"#);
        assert_eq!(
            rt.embed("embed-local", &["a", "b"]).unwrap(),
            vec![vec![1.0, 0.0], vec![0.0, 1.0]]
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert!(
            seen.iter()
                .all(|req| req.contains("Authorization: Bearer local-secret"))
        );

        // Remote or unlisted providers are rejected by from_local_config.
        crate::trust::add(&mut cfg, "remote-svc", true).unwrap();
        let bad_remote = LocalRuntimeConfig {
            provider: "remote-svc".into(),
            base_url: Some(format!("http://{addr}/v1")),
            api_key_file: None,
        };
        assert!(LocalRuntime::from_local_config(&cfg, &bad_remote).is_err());
        let bad_unlisted = LocalRuntimeConfig {
            provider: "unknown".into(),
            base_url: Some(format!("http://{addr}/v1")),
            api_key_file: None,
        };
        assert!(LocalRuntime::from_local_config(&cfg, &bad_unlisted).is_err());
        // Built-in `local` works without any [[providers]] entry.
        let builtin_local = LocalRuntimeConfig {
            provider: "local".into(),
            base_url: Some(format!("http://{addr}/v1")),
            api_key_file: None,
        };
        assert_eq!(
            LocalRuntime::from_local_config(&cfg, &builtin_local)
                .unwrap()
                .provider(),
            "local"
        );
    }

    #[test]
    fn tick_and_search_work_with_split_local_generation_and_embeddings_servers() {
        let dir = tempfile::tempdir().unwrap();
        let home = crate::home::Home::new(dir.path().join("home"));
        home.ensure().unwrap();
        let (gen_addr, _) = canned_openai(&[
            ("/v1/models", r#"{"data":[{"id":"qwen-card"}]}"#),
            (
                "/v1/chat/completions",
                r#"{"choices":[{"message":{"content":"{\"title\":\"Build fix\",\"summary\":\"Fixed the build on loopback server.\",\"tags\":[\"rust\"],\"outcome\":\"done\"}"}}]}"#,
            ),
        ]);
        let (emb_addr, _) = {
            use std::io::{Read, Write};
            use std::net::TcpListener;
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                for conn in listener.incoming() {
                    let mut conn = conn.unwrap();
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let request = loop {
                        let n = conn.read(&mut chunk).unwrap();
                        buf.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&buf).into_owned();
                        if let Some((head, body)) = text.split_once("\r\n\r\n") {
                            let len = head
                                .lines()
                                .find_map(|l| l.strip_prefix("Content-Length: "))
                                .map_or(0, |n| n.parse().unwrap());
                            if body.len() >= len || n == 0 {
                                break text;
                            }
                        }
                    };
                    let path = request.split_whitespace().nth(1).unwrap_or("");
                    let body = if path == "/v1/models" {
                        r#"{"data":[{"id":"nomic-embed"}]}"#.to_string()
                    } else {
                        let req_json: Value =
                            serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1)
                                .unwrap();
                        let n = req_json["input"].as_array().map_or(1, Vec::len);
                        let data: Vec<Value> = (0..n)
                            .map(|i| json!({"index": i, "embedding": [0.6, 0.8]}))
                            .collect();
                        json!({"data": data}).to_string()
                    };
                    write!(
                        conn,
                        "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}"
                    )
                    .unwrap();
                }
            });
            (addr, ())
        };

        let mut cfg = crate::config::Config::default();
        for h in &mut cfg.harnesses {
            h.enabled = false;
        }
        crate::trust::add_local(&mut cfg, "lmstudio").unwrap();
        crate::trust::add_local(&mut cfg, "llama-embed").unwrap();
        cfg.steward.card_model = Some("qwen-card".into());
        cfg.steward.embedding_model = Some("nomic-embed".into());
        cfg.steward.local = Some(LocalRuntimeConfig {
            provider: "lmstudio".into(),
            base_url: Some(format!("http://{gen_addr}/v1")),
            api_key_file: None,
        });
        cfg.steward.embeddings = Some(LocalRuntimeConfig {
            provider: "llama-embed".into(),
            base_url: Some(format!("http://{emb_addr}/v1")),
            api_key_file: None,
        });
        cfg.save(&home.config_path()).unwrap();

        // Seed one synthetic Claude Code capture directly in the raw archive.
        let raw_line = serde_json::json!({
            "type": "user",
            "uuid": "u1",
            "sessionId": "s-loopback",
            "timestamp": "2026-11-20T10:00:00Z",
            "cwd": "/tmp/proj",
            "message": {"role": "user", "content": "fix the cargo workspace build"}
        });
        let payload = format!("{raw_line}\n");
        let mut archive = crate::archive::Archive::open(&home).unwrap();
        archive
            .put(
                crate::harness::Harness::ClaudeCode,
                "s-loopback.jsonl",
                "1",
                payload.as_bytes(),
            )
            .unwrap();

        let report = crate::tick::tick(&home, &cfg).unwrap();
        for name in ["cards", "semantic_index"] {
            let step = report.steps.iter().find(|s| s.name == name).unwrap();
            assert!(step.ok, "{name} failed: {step:?}");
        }
        assert_eq!(
            crate::tick::local_models(&cfg, cfg.steward.local.as_ref().unwrap()).unwrap(),
            vec!["qwen-card"]
        );

        // Search through LocalRuntime::for_home uses the configured embeddings server.
        let rt = LocalRuntime::for_home(&home);
        assert_eq!(rt.provider(), "llama-embed");
        let searched = crate::read::search(
            &home,
            &rt,
            &crate::trust::Caller::model(Some("local"), None),
            "workspace",
            &crate::read::Filter::default(),
            crate::read::Page::default(),
        )
        .unwrap();
        let crate::read::Searched::Text(text) = searched else {
            panic!("expected search results, got {searched:?}");
        };
        assert!(text.contains("Build fix"), "{text}");

        // None of the local-provider reads count as leaving this machine.
        let st = crate::status::status(&home).unwrap();
        assert!(
            st.left.places.is_empty(),
            "local providers should not count as leaving: {:?}",
            st.left.places
        );
    }

    #[test]
    fn loopback_generate_retries_without_response_format_on_400() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let mut conn = conn.unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let request = loop {
                    let n = conn.read(&mut chunk).unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .map_or(0, |n| n.parse().unwrap());
                        if body.len() >= len || n == 0 {
                            break text;
                        }
                    }
                };
                let path = request.split_whitespace().nth(1).unwrap_or("");
                let req_body = request.split_once("\r\n\r\n").map_or("", |(_, b)| b);
                log.lock().unwrap().push(req_body.to_string());
                let (status, resp) = if path == "/v1/models" {
                    ("200 OK", r#"{"data":[{"id":"mlx-qwen"}]}"#)
                } else if req_body.contains("response_format") {
                    (
                        "400 Bad Request",
                        r#"{"error":{"message":"response_format not supported"}}"#,
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"choices":[{"message":{"content":"{\"ok\":true}"}}]}"#,
                    )
                };
                write!(
                    conn,
                    "HTTP/1.0 {status}\r\nContent-Type: application/json\r\n\r\n{resp}"
                )
                .unwrap();
            }
        });

        let mut cfg = crate::config::Config::default();
        crate::trust::add_local(&mut cfg, "mlx-lm").unwrap();
        let local = LocalRuntimeConfig {
            provider: "mlx-lm".into(),
            base_url: Some(format!("http://{addr}/v1")),
            api_key_file: None,
        };
        let rt = LocalRuntime::from_local_config(&cfg, &local).unwrap();
        assert_eq!(rt.generate("mlx-qwen", "hi").unwrap(), r#"{"ok":true}"#);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3, "models + rejected json_object + plain retry");
        assert!(seen[1].contains("response_format"));
        assert!(!seen[2].contains("response_format"));
    }

    #[test]
    fn live_runtime_reloads_when_config_changes_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let home = crate::home::Home::new(dir.path().join("home"));
        home.ensure().unwrap();
        let mut cfg = crate::config::Config::default();
        cfg.save(&home.config_path()).unwrap();

        let rt = LocalRuntime::live(home.clone());
        assert_eq!(rt.provider(), "ollama");

        let (addr, _) = canned_openai(&[
            ("/v1/models", r#"{"data":[{"id":"embed-v2"}]}"#),
            (
                "/v1/embeddings",
                r#"{"data":[{"index":0,"embedding":[1.0,0.0]}]}"#,
            ),
        ]);
        crate::trust::add_local(&mut cfg, "lmstudio").unwrap();
        cfg.steward.local = Some(LocalRuntimeConfig {
            provider: "lmstudio".into(),
            base_url: Some(format!("http://{addr}/v1")),
            api_key_file: None,
        });
        cfg.save(&home.config_path()).unwrap();

        assert_eq!(rt.provider(), "lmstudio");
        assert!(matches!(
            rt.state(),
            crate::runtime::RuntimeState::Running(ref m) if m.len() == 1 && m[0].name == "embed-v2"
        ));
        assert_eq!(
            rt.embed("embed-v2", &["hello"]).unwrap(),
            vec![vec![1.0, 0.0]]
        );
    }
}
