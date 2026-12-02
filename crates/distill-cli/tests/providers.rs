//! `distill providers` through the real binary against a temp home. No local runtime is
//! reachable: `PATH` holds no `ollama`, `HOME` has no model store, and `OLLAMA_HOST` points at a
//! loopback port nothing listens on, so no test contacts a real runtime.

use std::fs;
use std::net::TcpListener;
use std::process::Command;

use serde_json::Value;

struct Machine {
    _tmp: tempfile::TempDir,
    user: std::path::PathBuf,
    home: std::path::PathBuf,
    no_runtime: String,
}

impl Machine {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("user");
        fs::create_dir_all(user.join("bin")).unwrap();
        let home = tmp.path().join("home");
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        Self {
            user,
            home,
            no_runtime: closed.to_string(),
            _tmp: tmp,
        }
    }

    fn run(&self, args: &[&str]) -> (bool, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_distill"))
            .env("HOME", &self.user)
            .env("PATH", self.user.join("bin"))
            .env("OLLAMA_HOST", &self.no_runtime)
            .env_remove("OLLAMA_MODELS")
            .env_remove("DISTILL_HOME")
            .args(["--home", self.home.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, out, err) = self.run(args);
        assert!(ok, "distill {args:?} failed: {err}");
        out
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut a = vec!["--json"];
        a.extend_from_slice(args);
        serde_json::from_str(&self.ok(&a)).unwrap()
    }

    fn config(&self) -> String {
        fs::read_to_string(self.home.join("config.toml")).unwrap()
    }
}

fn row<'a>(listing: &'a Value, name: &str) -> &'a Value {
    listing["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {listing}"))
}

#[test]
fn providers_are_listed_added_trusted_and_unmarked() {
    let m = Machine::new();
    m.ok(&["init"]);

    // With no Ollama installed or configured, built-in `local` is listed and Ollama stays hidden.
    let out = m.ok(&["providers"]);
    let local = out.lines().find(|l| l.starts_with("local ")).unwrap();
    assert!(
        local.contains("local") && local.contains("trusted"),
        "{out}"
    );
    assert!(!out.contains("ollama"), "{out}");
    let l = m.json(&["providers"]);
    assert_eq!(row(&l, "local")["kind"], "local");
    assert_eq!(row(&l, "local")["trusted"], true);
    assert!(
        l["providers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["name"] != "ollama" && p["name"] != "ollama-cloud"),
        "{l}"
    );

    // Trusting built-in ollama-cloud explicitly surfaces Ollama and its cloud in the listing.
    m.ok(&["providers", "trust", "ollama-cloud"]);
    let l = m.json(&["providers"]);
    assert_eq!(row(&l, "ollama")["kind"], "local");
    assert_eq!(row(&l, "ollama")["trusted"], true);
    assert_eq!(row(&l, "ollama")["runtime"]["state"], "not_installed");
    assert_eq!(row(&l, "ollama-cloud")["kind"], "remote");
    assert_eq!(row(&l, "ollama-cloud")["trusted"], true);
    m.ok(&["providers", "untrust", "ollama-cloud"]);
    assert_eq!(
        row(&m.json(&["providers"]), "ollama-cloud")["trusted"],
        false
    );

    // Add a remote provider: listed, untrusted.
    m.ok(&["providers", "add", "example-cloud"]);
    let l = m.json(&["providers"]);
    assert_eq!(row(&l, "example-cloud")["kind"], "remote");
    assert_eq!(row(&l, "example-cloud")["trusted"], false);
    let cfg = m.config();
    assert!(
        cfg.contains("[[providers]]") && cfg.contains("name = \"example-cloud\""),
        "{cfg}"
    );

    m.ok(&["providers", "trust", "example-cloud"]);
    assert_eq!(
        row(&m.json(&["providers"]), "example-cloud")["trusted"],
        true
    );
    assert!(m.config().contains("trusted = true"), "{}", m.config());

    m.ok(&["providers", "untrust", "example-cloud"]);
    assert_eq!(
        row(&m.json(&["providers"]), "example-cloud")["trusted"],
        false
    );
    assert!(!m.config().contains("trusted = true"), "{}", m.config());

    m.ok(&["providers", "add", "other-cloud", "--trusted"]);
    assert_eq!(row(&m.json(&["providers"]), "other-cloud")["trusted"], true);

    // What can't be done says why.
    let (ok, _, err) = m.run(&["providers", "trust", "unheard-of"]);
    assert!(
        !ok && err.contains("distill providers add unheard-of"),
        "{err}"
    );
    let (ok, _, err) = m.run(&["providers", "untrust", "ollama"]);
    assert!(!ok && err.contains("always trusted"), "{err}");

    // With no runtime, everything else still works.
    m.ok(&["tick"]);
    m.ok(&["status"]);
}

#[test]
fn an_owner_declared_local_provider_is_listed_and_trusted() {
    let m = Machine::new();
    m.ok(&["init"]);
    let cfg =
        m.config() + "\n[[providers]]\nname = \"llama-box\"\nkind = \"local\"\ntrusted = false\n";
    fs::write(m.home.join("config.toml"), cfg).unwrap();
    let (ok, out, err) = m.run(&["providers"]);
    assert!(ok, "{err}");
    assert!(out.contains("llama-box"), "{out}");
    assert!(err.is_empty(), "{err}");
    let l = m.json(&["providers"]);
    assert_eq!(row(&l, "llama-box")["kind"], "local");
    assert_eq!(row(&l, "llama-box")["trusted"], true);
    let (ok, _, err) = m.run(&["providers", "untrust", "llama-box"]);
    assert!(!ok && err.contains("always trusted"), "{err}");
}

#[test]
fn a_loopback_openai_compatible_local_runtime_works_through_cli_without_ollama() {
    use std::io::{Read, Write};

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
            let body = match path {
                "/v1/models" => r#"{"data":[{"id":"qwen-local"},{"id":"embed-local"}]}"#.to_string(),
                "/v1/chat/completions" => {
                    r#"{"choices":[{"message":{"content":"{\"title\":\"Loopback card\",\"summary\":\"Summarized locally without Ollama.\",\"tags\":[\"local\"],\"outcome\":\"done\"}"}}]}"#.to_string()
                }
                "/v1/embeddings" => {
                    let req: Value =
                        serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
                    let n = req["input"].as_array().map_or(1, Vec::len);
                    let data: Vec<Value> = (0..n)
                        .map(|i| serde_json::json!({"index": i, "embedding": [1.0, 0.0]}))
                        .collect();
                    serde_json::json!({"data": data}).to_string()
                }
                _ => "{}".to_string(),
            };
            write!(
                conn,
                "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}"
            )
            .unwrap();
        }
    });

    let m = Machine::new();
    m.ok(&["init"]);
    m.ok(&["providers", "add", "lmstudio", "--local"]);

    // Point [steward.local] at the loopback server and enable a synthetic Claude Code root.
    let claude = m.user.join("claude");
    fs::create_dir_all(&claude).unwrap();
    let sample = serde_json::json!({
        "type": "user",
        "uuid": "u1",
        "sessionId": "s-cli-local",
        "timestamp": "2026-11-20T10:00:00Z",
        "cwd": "/tmp/demo",
        "message": {"role": "user", "content": "configure loopback server"}
    });
    fs::write(claude.join("s-cli-local.jsonl"), format!("{sample}\n")).unwrap();
    let mut cfg = distill_core::Config::load(&m.home.join("config.toml")).unwrap();
    for h in &mut cfg.harnesses {
        h.enabled = h.kind == distill_core::Harness::ClaudeCode;
        if h.enabled {
            h.roots = vec![claude.clone()];
        }
    }
    cfg.steward.card_model = Some("qwen-local".into());
    cfg.steward.embedding_model = Some("embed-local".into());
    cfg.steward.local = Some(distill_core::config::LocalRuntimeConfig {
        provider: "lmstudio".into(),
        base_url: Some(format!("http://{addr}/v1")),
        api_key_file: None,
    });
    cfg.save(&m.home.join("config.toml")).unwrap();

    // `distill providers` lists lmstudio + its models, and hides Ollama when absent.
    let out = m.ok(&["providers"]);
    assert!(
        out.contains("lmstudio") && out.contains("qwen-local"),
        "{out}"
    );
    assert!(out.contains("available on this machine"), "{out}");
    assert!(!out.contains("ollama"), "{out}");

    // Tick writes the card and vectors via lmstudio, then `--provider local` reads and searches.
    m.ok(&["tick"]);
    let jsonl = m.ok(&[
        "read",
        "claude-code/s-cli-local",
        "--format",
        "jsonl",
        "--provider",
        "local",
    ]);
    assert!(jsonl.contains("Loopback card"), "{jsonl}");
    let search = m.ok(&["search", "loopback", "--provider", "local"]);
    assert!(search.contains("Loopback card"), "{search}");
    assert!(!search.contains("search by meaning skipped"), "{search}");
}

#[test]
fn distill_providers_surfaces_invalid_local_runtime_config_error() {
    let m = Machine::new();
    m.ok(&["init"]);
    let cfg = m.config() + "\n[steward.local]\nprovider = \"local\"\n";
    fs::write(m.home.join("config.toml"), cfg).unwrap();

    let out = m.ok(&["providers"]);
    assert!(out.contains("error:"), "{out}");
    assert!(out.contains("base_url"), "{out}");
    assert!(
        !out.contains("configured local server is not running"),
        "{out}"
    );
    let l = m.json(&["providers"]);
    assert!(
        row(&l, "local")["runtime_error"]
            .as_str()
            .is_some_and(|e| e.contains("base_url")),
        "{l}"
    );
}
