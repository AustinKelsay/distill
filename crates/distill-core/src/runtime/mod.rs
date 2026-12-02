//! A local model runtime on this machine (Ollama by default, or a configured loopback
//! OpenAI-compatible server; ADR 0012), or an explicitly configured remote generation provider
//! (ADR 0008). Model steps use the runtime's provider identity when reading sessions through the
//! trust-checked read path.

mod fake;
mod http;
mod ollama;
mod openai;

pub use fake::{Call, FakeRuntime};

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use anyhow::bail;
use serde::Serialize;

use crate::config::{Config, LocalRuntimeConfig, ProviderKind};
use crate::home::Home;
use crate::trust::{OLLAMA, Trust};

/// The one client for the local runtime.
#[derive(Clone)]
pub struct LocalRuntime {
    backend: Arc<dyn Backend>,
}

/// What the runtime on this machine is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "models", rename_all = "snake_case")]
pub enum RuntimeState {
    NotInstalled,
    /// Installed, but nothing answers on this machine.
    NotRunning,
    /// Answering, with the models it has installed.
    Running(Vec<Model>),
}

/// A model the runtime has installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub name: String,
    pub stored: Stored,
}

/// Where a model runs: on this machine, or on a cloud the runtime forwards to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stored {
    Here,
    Cloud,
}

/// How the client reaches a runtime: the real one or the fake.
pub(crate) trait Backend: Send + Sync {
    /// The provider its models run at, which readers name (`ollama/<model>`).
    fn provider(&self) -> Cow<'_, str> {
        Cow::Borrowed(crate::trust::OLLAMA)
    }
    fn installed(&self) -> bool;
    /// The installed models' names, or `None` when nothing answers.
    fn models(&self) -> Option<Vec<String>>;
    /// Full runtime state; overridden by [`LiveBackend`] to refresh on each status probe.
    fn state(&self) -> RuntimeState {
        match self.models() {
            Some(names) => RuntimeState::Running(
                names
                    .into_iter()
                    .map(|name| Model {
                        stored: if self.stored_here(&name) {
                            Stored::Here
                        } else {
                            Stored::Cloud
                        },
                        name,
                    })
                    .collect(),
            ),
            None if self.installed() => RuntimeState::NotRunning,
            None => RuntimeState::NotInstalled,
        }
    }
    /// Ollama's own runtime state on this machine (used by Setup so Ollama visibility and model
    /// menus stay tied to Ollama even when another local server is configured for embeddings).
    fn ollama_state(&self) -> RuntimeState {
        self.state()
    }
    fn model_list_error(&self) -> Option<RuntimeError> {
        None
    }
    /// Whether `model`'s weights are on this machine. Needs no running runtime.
    fn stored_here(&self, model: &str) -> bool;
    /// Whether Ollama on this machine has `model`'s weights on disk. Defaults to
    /// [`stored_here`](Self::stored_here) for Ollama itself; non-Ollama runtimes still check
    /// Ollama's on-disk store when a reader explicitly names `ollama` (ADR 0012).
    fn ollama_stored_here(&self, model: &str) -> bool {
        self.stored_here(model)
    }
    fn generate(&self, model: &str, prompt: &str) -> Result<String, RuntimeError>;
    fn embed(&self, model: &str, texts: &[&str]) -> Result<Vec<Vec<f32>>, RuntimeError>;
}

/// Why a call to the local runtime gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    /// The model is served from a cloud, or isn't installed: either way not on this machine.
    NotStoredHere(String),
    /// Nothing answers on this machine.
    NotRunning,
    /// The configured remote provider could not be reached.
    ProviderUnavailable(String),
    /// The runtime answered with an error, or with something DISTILL can't read.
    Failed(String),
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotStoredHere(m) => write!(
                f,
                "\"{m}\" is not stored on this machine (a cloud-served or missing model); \
                 DISTILL only calls models whose weights are here"
            ),
            Self::NotRunning => write!(f, "the local runtime is not running"),
            Self::ProviderUnavailable(e) => write!(f, "could not reach generation provider {e}"),
            Self::Failed(e) => write!(f, "the model runtime failed: {e}"),
        }
    }
}

impl std::error::Error for RuntimeError {}

impl LocalRuntime {
    pub(crate) fn new(backend: impl Backend + 'static) -> Self {
        Self {
            backend: Arc::new(backend),
        }
    }

    /// The Ollama server on this machine. Nothing is contacted until a call needs it.
    pub fn ollama() -> Self {
        Self::new(ollama::Ollama::on_this_machine())
    }

    /// Build a local runtime from a `[steward.local]` or `[steward.embeddings]` table (ADR 0012).
    /// Requires `local.provider` to be a local provider in `config` (`local`, `ollama`, or a
    /// `kind = "local"` entry in `[[providers]]`).
    pub fn from_local_config(config: &Config, local: &LocalRuntimeConfig) -> anyhow::Result<Self> {
        let name = local.provider.trim().to_ascii_lowercase();
        let trust = Trust::new(config);
        match trust.provider(&name) {
            Some(p) if p.kind == ProviderKind::Local => {}
            Some(_) => bail!(
                "local runtime provider {:?} is configured as a remote provider; use [steward.generation] for remote providers",
                local.provider
            ),
            None => bail!(
                "local runtime provider {:?} is not listed as a local provider (run `distill providers add {} --local`)",
                local.provider,
                if name.is_empty() { "<name>" } else { &name }
            ),
        }
        if name == OLLAMA {
            if local.base_url.is_some() || local.api_key_file.is_some() {
                bail!(
                    "provider \"ollama\" uses Ollama on this machine (configure OLLAMA_HOST / OLLAMA_MODELS rather than base_url)"
                );
            }
            return Ok(Self::ollama());
        }
        Ok(Self::new(openai::OpenAiCompatible::local(local)?))
    }

    /// The default local runtime configured by `[steward.local]`, or Ollama when omitted.
    pub fn local_for(config: &Config) -> anyhow::Result<Self> {
        match &config.steward.local {
            Some(local) => Self::from_local_config(config, local),
            None => Ok(Self::ollama()),
        }
    }

    /// The local runtime for the Semantic index: `[steward.embeddings]`, else `[steward.local]`,
    /// else Ollama on this machine (ADR 0012).
    pub fn embeddings_for(config: &Config) -> anyhow::Result<Self> {
        match config
            .steward
            .embeddings
            .as_ref()
            .or(config.steward.local.as_ref())
        {
            Some(local) => Self::from_local_config(config, local),
            None => Ok(Self::ollama()),
        }
    }

    /// Like [`local_for`](Self::local_for), returning a failed runtime instead of an error so
    /// callers such as `distill providers` or read-path commands can still run and report why.
    pub fn local_for_or_error(config: &Config) -> Self {
        match Self::local_for(config) {
            Ok(rt) => rt,
            Err(e) => Self::failed(
                config
                    .steward
                    .local
                    .as_ref()
                    .map(|l| l.provider.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| OLLAMA.into()),
                format!("{e:#}"),
            ),
        }
    }

    /// The runtime a read-path or search caller on `home` uses: `[steward.embeddings]`, else
    /// `[steward.local]`, else Ollama. A misconfigured local runtime degrades gracefully so word
    /// search and non-embedding reads keep working while still enforcing Ollama's disk check.
    pub fn for_home(home: &Home) -> Self {
        let Ok(config) = home.load_config() else {
            return Self::ollama();
        };
        Self::embeddings_for_or_error(&config)
    }

    /// Like [`embeddings_for`](Self::embeddings_for), wrapping configuration errors as a
    /// non-running backend so word search still runs while semantic search reports the error.
    pub fn embeddings_for_or_error(config: &Config) -> Self {
        match Self::embeddings_for(config) {
            Ok(rt) => rt,
            Err(e) => {
                let provider = config
                    .steward
                    .embeddings
                    .as_ref()
                    .or(config.steward.local.as_ref())
                    .map(|l| l.provider.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| OLLAMA.into());
                Self::failed(provider, format!("{e:#}"))
            }
        }
    }

    fn failed(provider: String, message: String) -> Self {
        Self::new(FailedBackend {
            provider,
            error: RuntimeError::Failed(message),
        })
    }

    /// The OpenAI-compatible server of the remote provider `provider` at `addr`, which must be on
    /// this machine (a provider's local proxy). Its models count as stored here, so the model
    /// steps run with them, and they read as `<provider>/<model>`: the home must trust
    /// `provider`, or the read path refuses them. For evaluating the model steps only.
    #[cfg(feature = "eval")]
    pub fn openai_compatible(provider: &str, addr: std::net::SocketAddr) -> anyhow::Result<Self> {
        Ok(Self::new(openai::OpenAiCompatible::new(provider, addr)?))
    }

    /// An HTTPS provider for the scheduled generation steps.
    pub(crate) fn remote_generation(
        config: &crate::config::GenerationConfig,
    ) -> anyhow::Result<Self> {
        Ok(Self::new(openai::OpenAiCompatible::remote(config)?))
    }

    /// A live runtime bound to `home` that reloads from `config.toml` whenever it changes (and
    /// refreshes its server probe on every [`state`](Self::state) call). Used by long-lived
    /// processes (`distill-gui` and `distill-mcp`) so changes saved in Setup or `config.toml`
    /// take effect immediately without restarting.
    pub fn live(home: Home) -> Self {
        Self::new(LiveBackend {
            home,
            cached: Mutex::new(None),
        })
    }

    /// The provider the runtime's models run at.
    pub fn provider(&self) -> Cow<'_, str> {
        self.backend.provider()
    }

    pub fn state(&self) -> RuntimeState {
        self.backend.state()
    }

    /// Ollama's own runtime state on this machine, even when this runtime points at another local
    /// provider (ADR 0012).
    pub fn ollama_state(&self) -> RuntimeState {
        self.backend.ollama_state()
    }

    pub(crate) fn model_list_error(&self) -> Option<RuntimeError> {
        self.backend.model_list_error()
    }

    /// Whether `model` is stored on this machine. A model that can't be verified, including one
    /// that isn't installed, counts as served from a cloud.
    pub fn stored_here(&self, model: &str) -> bool {
        self.backend.stored_here(model)
    }

    /// Whether Ollama on this machine has `model`'s weights on disk. Used by trust checks whenever
    /// a reader explicitly names `ollama`, even when the configured runtime is another server.
    pub fn ollama_stored_here(&self, model: &str) -> bool {
        self.backend.ollama_stored_here(model)
    }

    /// Generate text from `prompt` with `model`, which must be stored on this machine.
    pub fn generate(&self, model: &str, prompt: &str) -> Result<String, RuntimeError> {
        self.refuse_unless_here(model)?;
        self.backend.generate(model, prompt)
    }

    /// One vector per text, embedded by `model`, which must be stored on this machine.
    pub fn embed(&self, model: &str, texts: &[&str]) -> Result<Vec<Vec<f32>>, RuntimeError> {
        self.refuse_unless_here(model)?;
        self.backend.embed(model, texts)
    }

    fn refuse_unless_here(&self, model: &str) -> Result<(), RuntimeError> {
        if self.stored_here(model) {
            Ok(())
        } else {
            Err(RuntimeError::NotStoredHere(model.to_string()))
        }
    }
}

/// A runtime whose configuration could not be constructed: reports its error on model listing and
/// calls while still enforcing Ollama's disk check if a reader names `ollama`.
struct FailedBackend {
    provider: String,
    error: RuntimeError,
}

impl Backend for FailedBackend {
    fn provider(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.provider)
    }

    fn installed(&self) -> bool {
        true
    }

    fn models(&self) -> Option<Vec<String>> {
        None
    }

    fn model_list_error(&self) -> Option<RuntimeError> {
        Some(self.error.clone())
    }

    fn stored_here(&self, _model: &str) -> bool {
        false
    }

    fn ollama_stored_here(&self, model: &str) -> bool {
        ollama::Ollama::on_this_machine().stored_here(model)
    }

    fn ollama_state(&self) -> RuntimeState {
        ollama::Ollama::on_this_machine().state()
    }

    fn generate(&self, _model: &str, _prompt: &str) -> Result<String, RuntimeError> {
        Err(self.error.clone())
    }

    fn embed(&self, _model: &str, _texts: &[&str]) -> Result<Vec<Vec<f32>>, RuntimeError> {
        Err(self.error.clone())
    }
}

/// Reloads the home's configured local/embedding runtime whenever `config.toml` changes on disk,
/// and refreshes the underlying runtime instance on each [`Backend::state`] probe so follow-up
/// `model_list_error` / `stored_here` / `embed` calls share that probe's cached model list.
struct LiveBackend {
    home: Home,
    cached: Mutex<Option<(Option<Vec<u8>>, LocalRuntime)>>,
}

impl LiveBackend {
    fn config_bytes(&self) -> Option<Vec<u8>> {
        std::fs::read(self.home.config_path()).ok()
    }

    fn current(&self) -> LocalRuntime {
        let bytes = self.config_bytes();
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((prev, rt)) = guard.as_ref()
            && *prev == bytes
        {
            return rt.clone();
        }
        let rt = LocalRuntime::for_home(&self.home);
        *guard = Some((bytes, rt.clone()));
        rt
    }

    fn refresh(&self) -> LocalRuntime {
        let bytes = self.config_bytes();
        let rt = LocalRuntime::for_home(&self.home);
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((bytes, rt.clone()));
        rt
    }
}

impl Backend for LiveBackend {
    fn provider(&self) -> Cow<'_, str> {
        Cow::Owned(self.current().provider().into_owned())
    }

    fn installed(&self) -> bool {
        self.current().backend.installed()
    }

    fn models(&self) -> Option<Vec<String>> {
        self.current().backend.models()
    }

    fn state(&self) -> RuntimeState {
        self.refresh().state()
    }

    fn ollama_state(&self) -> RuntimeState {
        self.current().ollama_state()
    }

    fn model_list_error(&self) -> Option<RuntimeError> {
        self.current().model_list_error()
    }

    fn stored_here(&self, model: &str) -> bool {
        self.current().stored_here(model)
    }

    fn ollama_stored_here(&self, model: &str) -> bool {
        self.current().ollama_stored_here(model)
    }

    fn generate(&self, model: &str, prompt: &str) -> Result<String, RuntimeError> {
        self.current().backend.generate(model, prompt)
    }

    fn embed(&self, model: &str, texts: &[&str]) -> Result<Vec<Vec<f32>>, RuntimeError> {
        self.current().backend.embed(model, texts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_runtime_lists_each_model_as_stored_here_or_served_from_a_cloud() {
        let fake = FakeRuntime::running()
            .with_model("small:8b", Stored::Here)
            .with_model("big:cloud", Stored::Cloud);
        assert_eq!(
            fake.runtime().state(),
            RuntimeState::Running(vec![
                Model {
                    name: "small:8b".into(),
                    stored: Stored::Here
                },
                Model {
                    name: "big:cloud".into(),
                    stored: Stored::Cloud
                },
            ])
        );
        assert_eq!(
            FakeRuntime::stopped().runtime().state(),
            RuntimeState::NotRunning
        );
        assert_eq!(
            FakeRuntime::not_installed().runtime().state(),
            RuntimeState::NotInstalled
        );
    }

    #[test]
    fn the_client_generates_and_embeds_with_a_model_stored_here() {
        let fake = FakeRuntime::running()
            .with_model("small:8b", Stored::Here)
            .replying(|model, prompt| format!("{model} read {} bytes", prompt.len()));
        let rt = fake.runtime();
        assert_eq!(
            rt.generate("small:8b", "hello").unwrap(),
            "small:8b read 5 bytes"
        );
        let v = rt.embed("small:8b", &["one", "two", "one"]).unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], v[2], "the same text embeds the same");
        assert_ne!(v[0], v[1]);
        assert_eq!(
            fake.calls(),
            [
                Call::Generate {
                    model: "small:8b".into(),
                    prompt: "hello".into()
                },
                Call::Embed {
                    model: "small:8b".into(),
                    texts: vec!["one".into(), "two".into(), "one".into()]
                },
            ]
        );
    }

    #[test]
    fn the_client_refuses_a_model_served_from_a_cloud_before_calling_it() {
        let fake = FakeRuntime::running().with_model("big:cloud", Stored::Cloud);
        let rt = fake.runtime();
        for err in [
            rt.generate("big:cloud", "hello").unwrap_err(),
            rt.embed("big:cloud", &["hello"]).unwrap_err(),
            rt.generate("never-installed", "hello").unwrap_err(),
        ] {
            assert!(matches!(err, RuntimeError::NotStoredHere(_)), "{err}");
            assert!(
                err.to_string().contains("not stored on this machine"),
                "{err}"
            );
        }
        assert_eq!(fake.calls(), [], "a refused model is never called");
    }

    #[test]
    fn a_stopped_runtime_is_reported_as_not_running() {
        let fake = FakeRuntime::stopped().with_model("small:8b", Stored::Here);
        let rt = fake.runtime();
        assert!(rt.stored_here("small:8b"), "its models are still on disk");
        assert!(matches!(
            rt.generate("small:8b", "hello"),
            Err(RuntimeError::NotRunning)
        ));
        assert!(matches!(
            FakeRuntime::not_installed()
                .runtime()
                .embed("small:8b", &["x"]),
            Err(RuntimeError::NotStoredHere(_))
        ));
    }
}
