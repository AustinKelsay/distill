//! Trust: the list of providers, which are local, which are trusted, and what a given caller may
//! read (issue #72, "Trust"; ADR 0003).

use anyhow::{Result, bail};
use serde::{Deserialize, Deserializer, Serialize};

use crate::config::{Config, ProviderConfig, ProviderKind};
use crate::home::Home;
use crate::runtime::{LocalRuntime, RuntimeState};

/// Built-in local provider for local programs on this machine, always trusted (ADR 0012).
pub const LOCAL: &str = "local";
/// Built-in local provider for Ollama on this machine, always trusted for models whose weights
/// are stored here.
pub const OLLAMA: &str = "ollama";
/// Where a caller naming `ollama` with a model Ollama serves from a cloud is placed: a remote
/// provider, untrusted until the owner marks it.
pub const OLLAMA_CLOUD: &str = "ollama-cloud";

/// Provider names match whatever their case: `Ollama` is `ollama`.
fn normalize(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

/// A runtime configuration or listing error worth showing to the owner (omitting ordinary
/// `NotRunning`, which `RuntimeState::NotRunning` already expresses).
fn runtime_error_message(runtime: &LocalRuntime) -> Option<String> {
    match runtime.model_list_error()? {
        crate::runtime::RuntimeError::NotRunning => None,
        crate::runtime::RuntimeError::Failed(msg) => Some(msg),
        other => Some(other.to_string()),
    }
}

/// Whoever asks DISTILL for session text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "caller", rename_all = "snake_case")]
pub enum Caller {
    /// The owner, reading in the app.
    Owner,
    /// A model at a named provider, with its model when it knows it. DISTILL cannot verify
    /// either; a caller that names no provider is refused.
    Model {
        provider: Option<String>,
        model: Option<String>,
    },
    /// DISTILL itself, for steps that use no model.
    Distill,
}

impl<'de> Deserialize<'de> for Caller {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct RawCaller {
            caller: Option<String>,
            reader: Option<String>,
            provider: Option<String>,
            model: Option<String>,
        }
        let raw = RawCaller::deserialize(deserializer)?;
        let kind = raw
            .caller
            .or(raw.reader)
            .ok_or_else(|| serde::de::Error::missing_field("caller"))?;
        match kind.as_str() {
            "owner" => Ok(Self::Owner),
            "distill" => Ok(Self::Distill),
            "model" => Ok(Self::Model {
                provider: raw.provider,
                model: raw.model,
            }),
            other => Err(serde::de::Error::unknown_variant(
                other,
                &["owner", "model", "distill"],
            )),
        }
    }
}

impl Caller {
    /// A model caller. A blank provider or model counts as not named.
    pub fn model(provider: Option<&str>, model: Option<&str>) -> Self {
        let named = |s: Option<&str>| {
            s.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        Self::Model {
            provider: named(provider),
            model: named(model),
        }
    }

    /// A model caller as an interface names it: `provider` and `model` as given (`--provider`,
    /// `--model`), each falling back to `DISTILL_PROVIDER` and `DISTILL_MODEL`.
    pub fn from_flags_or_env(provider: Option<&str>, model: Option<&str>) -> Self {
        let env = |name| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let provider = provider
            .map(str::to_string)
            .or_else(|| env("DISTILL_PROVIDER"));
        let model = model.map(str::to_string).or_else(|| env("DISTILL_MODEL"));
        Self::model(provider.as_deref(), model.as_deref())
    }
}

impl std::fmt::Display for Caller {
    /// `owner`, `distill`, `provider/model`, `provider`, or `no provider`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Owner => f.write_str("owner"),
            Self::Distill => f.write_str("distill"),
            Self::Model { provider, model } => match (provider, model) {
                (Some(p), Some(m)) => write!(f, "{p}/{m}"),
                (Some(p), None) => f.write_str(p),
                (None, Some(m)) => write!(f, "no provider/{m}"),
                (None, None) => f.write_str("no provider"),
            },
        }
    }
}

/// What a caller may do: read, or nothing, with a reason the owner can act on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "access", content = "reason", rename_all = "snake_case")]
pub enum Access {
    Allowed,
    Refused(String),
}

/// A provider as DISTILL sees it: built in, or listed in the config's `[[providers]]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Provider {
    pub name: String,
    pub kind: ProviderKind,
    pub trusted: bool,
}

/// What `distill providers` shows: every provider, the local runtime's state and models under
/// `ollama`, and the config entries that were ignored.
#[derive(Debug, Clone, Serialize)]
pub struct Listing {
    pub providers: Vec<ListedProvider>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ListedProvider {
    #[serde(flatten)]
    pub provider: Provider,
    /// For the active local runtime(s): whether the runtime is installed and running, and its
    /// models.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeState>,
    /// Why a configured local runtime failed to build or list models (other than simply not
    /// running).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_error: Option<String>,
}

/// The providers DISTILL knows, built from the config.
#[derive(Debug, Clone)]
pub struct Trust {
    providers: Vec<Provider>,
    warnings: Vec<String>,
    /// Why no caller is served at all: on a linked machine, since nothing reads there (ADR 0010),
    /// or when the config is there but can't be read, since it may name a linked machine.
    refused: Option<String>,
    /// Whether `ollama` or `ollama-cloud` was explicitly named in the config, so `listing` shows
    /// them even when Ollama is not installed on this machine (ADR 0012).
    ollama_explicit: bool,
}

impl Trust {
    pub fn new(config: &Config) -> Self {
        let mut providers = vec![
            Provider {
                name: LOCAL.into(),
                kind: ProviderKind::Local,
                trusted: true,
            },
            Provider {
                name: OLLAMA.into(),
                kind: ProviderKind::Local,
                trusted: true,
            },
            Provider {
                name: OLLAMA_CLOUD.into(),
                kind: ProviderKind::Remote,
                trusted: false,
            },
        ];
        let mut warnings = Vec::new();
        let mut seen = Vec::new();
        let mut ollama_explicit = [&config.steward.local, &config.steward.embeddings]
            .into_iter()
            .flatten()
            .any(|rt| normalize(&rt.provider) == OLLAMA);
        for p in &config.providers {
            let name = normalize(&p.name);
            if name == LOCAL {
                if p.kind != ProviderKind::Local {
                    warnings.push(format!(
                        "the [[providers]] entry \"{LOCAL}\" is ignored: it is built in as local"
                    ));
                }
                continue;
            }
            if name == OLLAMA {
                ollama_explicit = true;
                if p.kind != ProviderKind::Local {
                    warnings.push(format!(
                        "the [[providers]] entry \"{OLLAMA}\" is ignored: it is built in as local"
                    ));
                }
                continue;
            }
            if name == OLLAMA_CLOUD {
                ollama_explicit = true;
                if p.kind != ProviderKind::Remote {
                    warnings.push(format!(
                        "the [[providers]] entry \"{OLLAMA_CLOUD}\" is ignored: it is built in as remote"
                    ));
                    continue;
                }
            }
            // Listed twice: the first entry counts.
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            match providers.iter_mut().find(|q| q.name == name) {
                Some(builtin) => builtin.trusted = p.trusted,
                None => providers.push(Provider {
                    name,
                    kind: p.kind,
                    trusted: p.kind == ProviderKind::Local || p.trusted,
                }),
            }
        }
        Self {
            providers,
            warnings,
            refused: config.linked.as_ref().map(|s| {
                format!(
                    "this home is the linked machine \"{}\": it only captures, and its sessions \
                     are read on the primary machine that pulls from it.",
                    s.machine
                )
            }),
            ollama_explicit,
        }
    }

    /// The home's config, and the trust it sets: what every read starts from. With no config,
    /// only the built-in providers count. A config that is there but can't be read serves no
    /// caller, since what it says can't be told.
    pub fn of(home: &Home) -> (Config, Self) {
        if !home.has_config() {
            let config = Config::default();
            let trust = Self::new(&config);
            return (config, trust);
        }
        match home.load_config() {
            Ok(config) => {
                let trust = Self::new(&config);
                (config, trust)
            }
            // Not why: the parser's message can quote the config's lines, which a caller and
            // the read log must not get. `distill tick` shows the owner why.
            Err(_) => {
                let config = Config::default();
                let mut trust = Self::new(&config);
                trust.refused = Some(
                    "the config can't be read, so no caller is served until the owner fixes it \
                     (`distill tick` says why)."
                        .into(),
                );
                (config, trust)
            }
        }
    }

    /// Why no caller is served at all, if none is.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// Config entries that were ignored, and why.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn providers(&self) -> &[Provider] {
        &self.providers
    }

    pub fn provider(&self, name: &str) -> Option<&Provider> {
        let name = normalize(name);
        self.providers.iter().find(|p| p.name == name)
    }

    /// Whether `name` is a local provider (built-in `local`, built-in `ollama`, or an
    /// owner-declared `kind = "local"` provider).
    pub fn is_local(&self, name: &str) -> bool {
        self.provider(name)
            .is_some_and(|p| p.kind == ProviderKind::Local)
    }

    /// Whether `ollama` or `ollama-cloud` was explicitly configured, so UI and CLI listings show
    /// them even when Ollama is not installed on this machine (ADR 0012).
    pub fn ollama_explicit(&self) -> bool {
        self.ollama_explicit
    }

    /// Every provider, asking `runtime` what it is doing for its local provider. `ollama` and
    /// `ollama-cloud` are included only when Ollama is installed, active, or explicitly configured
    /// (ADR 0012).
    pub fn listing(&self, runtime: &LocalRuntime) -> Listing {
        let state = runtime.state();
        let rt_error = runtime_error_message(runtime);
        let rt_provider = normalize(&runtime.provider());
        let show_ollama = self.ollama_explicit
            || (rt_provider == OLLAMA && !matches!(state, RuntimeState::NotInstalled));
        Listing {
            providers: self
                .providers
                .iter()
                .filter(|p| show_ollama || (p.name != OLLAMA && p.name != OLLAMA_CLOUD))
                .map(|p| ListedProvider {
                    provider: p.clone(),
                    runtime: (p.name == rt_provider).then(|| state.clone()),
                    runtime_error: (p.name == rt_provider).then(|| rt_error.clone()).flatten(),
                })
                .collect(),
            warnings: self.warnings.clone(),
        }
    }

    /// Like [`listing`](Self::listing), also checking `ollama` when `runtime` runs another local
    /// provider so Ollama still appears if installed on this machine (ADR 0012).
    pub fn listing_with_ollama(&self, runtime: &LocalRuntime, ollama: &LocalRuntime) -> Listing {
        let rt_provider = normalize(&runtime.provider());
        if rt_provider == OLLAMA {
            return self.listing(runtime);
        }
        let state = runtime.state();
        let rt_error = runtime_error_message(runtime);
        let ollama_state = ollama.state();
        let show_ollama =
            self.ollama_explicit || !matches!(ollama_state, RuntimeState::NotInstalled);
        Listing {
            providers: self
                .providers
                .iter()
                .filter(|p| show_ollama || (p.name != OLLAMA && p.name != OLLAMA_CLOUD))
                .map(|p| ListedProvider {
                    provider: p.clone(),
                    runtime: if p.name == rt_provider {
                        Some(state.clone())
                    } else if p.name == OLLAMA {
                        Some(ollama_state.clone())
                    } else {
                        None
                    },
                    runtime_error: (p.name == rt_provider).then(|| rt_error.clone()).flatten(),
                })
                .collect(),
            warnings: self.warnings.clone(),
        }
    }

    /// Whether `caller` may read session text. `runtime` tells a model stored on this machine
    /// from one Ollama serves from a cloud; it need not be running.
    pub fn check(&self, caller: &Caller, runtime: &LocalRuntime) -> Access {
        if let Some(why) = &self.refused {
            return Access::Refused(why.clone());
        }
        let Some((provider, via)) = Self::resolve(caller, runtime) else {
            return match caller {
                Caller::Owner | Caller::Distill => Access::Allowed,
                Caller::Model { .. } => Access::Refused(
                    "this caller names no provider. Name the provider the model runs at with \
                     --provider or DISTILL_PROVIDER; `distill providers` lists the trusted ones, \
                     and the owner can trust one with `distill providers trust <name>`."
                        .into(),
                ),
            };
        };
        match self.provider(&provider) {
            Some(p) if p.trusted => Access::Allowed,
            Some(_) => Access::Refused(format!(
                "{via}Provider \"{provider}\" is not trusted. The owner can trust it with \
                 `distill providers trust {provider}`."
            )),
            None => Access::Refused(format!(
                "{via}Provider \"{provider}\" is not listed. The owner can add it as a trusted \
                 remote provider with `distill providers add {provider} --trusted`."
            )),
        }
    }

    /// The listed provider whose rules apply to `caller`: `ollama-cloud` for a model Ollama
    /// serves from a cloud. `None` for the owner, DISTILL itself, and a model at a provider that
    /// is unnamed or not listed.
    pub fn provider_for(&self, caller: &Caller, runtime: &LocalRuntime) -> Option<&Provider> {
        let (name, _) = Self::resolve(caller, runtime)?;
        self.provider(&name)
    }

    /// Where Ollama serves `caller` from when it reads as Ollama: [`OLLAMA`] for a model stored on
    /// this machine, [`OLLAMA_CLOUD`] for one served from a cloud. `None` for any other caller.
    pub fn ollama_via(caller: &Caller, runtime: &LocalRuntime) -> Option<&'static str> {
        let (name, _) = Self::resolve(caller, runtime)?;
        [OLLAMA, OLLAMA_CLOUD].into_iter().find(|n| *n == name)
    }

    /// The provider a model caller reads as, with why when that is not the one it named.
    fn resolve(caller: &Caller, runtime: &LocalRuntime) -> Option<(String, String)> {
        let Caller::Model { provider, model } = caller else {
            return None;
        };
        let provider = provider
            .as_deref()
            .map(normalize)
            .filter(|p| !p.is_empty())?;
        match model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) if provider == OLLAMA && !runtime.ollama_stored_here(m) => Some((
                OLLAMA_CLOUD.into(),
                format!(
                    "\"{m}\" is not stored on this machine, so Ollama serves it from a cloud: \
                     it reads as provider \"{OLLAMA_CLOUD}\". "
                ),
            )),
            _ => Some((provider, String::new())),
        }
    }
}

fn validate_new_provider(config: &Config, name: &str) -> Result<String> {
    let name = normalize(name);
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    {
        bail!("{name:?} is not a provider name: use letters, digits, '-', '_' and '.'");
    }
    if name == LOCAL || name == OLLAMA {
        bail!("\"{name}\" is built in as a local provider and is always trusted");
    }
    if Trust::new(config).provider(&name).is_some() {
        bail!(
            "\"{name}\" is already listed; mark it with `distill providers trust {name}` or \
             `distill providers untrust {name}`"
        );
    }
    Ok(name)
}

/// Add a remote provider to the config's `[[providers]]`, trusted or not.
pub fn add(config: &mut Config, name: &str, trusted: bool) -> Result<()> {
    let name = validate_new_provider(config, name)?;
    config.providers.push(ProviderConfig {
        name,
        kind: ProviderKind::Remote,
        trusted,
    });
    Ok(())
}

/// Add a local provider to the config's `[[providers]]`. Local providers are always trusted
/// (ADR 0003, ADR 0012).
pub fn add_local(config: &mut Config, name: &str) -> Result<()> {
    let name = validate_new_provider(config, name)?;
    config.providers.push(ProviderConfig {
        name,
        kind: ProviderKind::Local,
        trusted: true,
    });
    Ok(())
}

/// Mark a listed remote provider trusted, or unmark it. Its models may read, or may not, from
/// the next check on.
pub fn set_trusted(config: &mut Config, name: &str, trusted: bool) -> Result<()> {
    let name = &normalize(name);
    let trust = Trust::new(config);
    let Some(existing) = trust.provider(name) else {
        bail!(
            "\"{name}\" is not listed; add it with `distill providers add {name}`{}",
            if trusted { " --trusted" } else { "" }
        );
    };
    if existing.kind == ProviderKind::Local {
        if trusted {
            return Ok(());
        }
        bail!("\"{name}\" runs on this machine and is always trusted");
    }
    match config
        .providers
        .iter_mut()
        .find(|p| normalize(&p.name) == *name && p.kind == ProviderKind::Remote)
    {
        Some(p) => p.trusted = trusted,
        // Built in and not yet in the file (`ollama-cloud`).
        None => config.providers.push(ProviderConfig {
            name: name.to_string(),
            kind: ProviderKind::Remote,
            trusted,
        }),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{FakeRuntime, Model, RuntimeState, Stored};

    fn provider(name: &str, kind: ProviderKind, trusted: bool) -> Provider {
        Provider {
            name: name.into(),
            kind,
            trusted,
        }
    }

    #[test]
    fn local_and_ollama_are_built_in_and_trusted_and_ollama_cloud_is_not() {
        let t = Trust::new(&Config::default());
        assert_eq!(
            t.providers(),
            [
                provider("local", ProviderKind::Local, true),
                provider("ollama", ProviderKind::Local, true),
                provider("ollama-cloud", ProviderKind::Remote, false),
            ]
        );
        let rt = FakeRuntime::not_installed().runtime();
        assert_eq!(t.check(&model(Some("local"), None), &rt), Access::Allowed);
        assert_eq!(
            t.check(&model(Some("local"), Some("script")), &rt),
            Access::Allowed
        );
    }

    fn with_providers(providers: Vec<ProviderConfig>) -> Config {
        Config {
            providers,
            ..Config::default()
        }
    }

    fn listed(name: &str, kind: ProviderKind, trusted: bool) -> ProviderConfig {
        ProviderConfig {
            name: name.into(),
            kind,
            trusted,
        }
    }

    #[test]
    fn remote_and_owner_declared_local_providers_come_from_the_config() {
        let c = with_providers(vec![
            listed("example-cloud", ProviderKind::Remote, true),
            listed("other-cloud", ProviderKind::Remote, false),
            listed("llama-box", ProviderKind::Local, false),
            listed("ollama-cloud", ProviderKind::Remote, true),
            listed("local", ProviderKind::Remote, false),
        ]);
        let t = Trust::new(&c);
        assert_eq!(
            t.providers(),
            [
                provider("local", ProviderKind::Local, true),
                provider("ollama", ProviderKind::Local, true),
                provider("ollama-cloud", ProviderKind::Remote, true),
                provider("example-cloud", ProviderKind::Remote, true),
                provider("other-cloud", ProviderKind::Remote, false),
                provider("llama-box", ProviderKind::Local, true),
            ]
        );
        assert!(t.is_local("local"));
        assert!(t.is_local("ollama"));
        assert!(t.is_local("llama-box"));
        assert!(!t.is_local("example-cloud"));
        assert!(!t.is_local("ollama-cloud"));
        assert_eq!(t.warnings().len(), 1, "{:?}", t.warnings());
        assert!(t.warnings()[0].contains("local"), "{:?}", t.warnings());
    }

    fn model(provider: Option<&str>, model: Option<&str>) -> Caller {
        Caller::model(provider, model)
    }

    fn refused(access: Access) -> String {
        match access {
            Access::Refused(why) => why,
            Access::Allowed => panic!("allowed"),
        }
    }

    #[test]
    fn on_a_linked_machine_no_caller_may_read() {
        let c = Config {
            linked: Some(crate::config::LinkedMachine {
                machine: "nas".into(),
            }),
            ..Config::default()
        };
        let t = Trust::new(&c);
        let rt = FakeRuntime::not_installed().runtime();
        for caller in [
            Caller::Owner,
            Caller::Distill,
            model(Some("ollama"), Some("m")),
        ] {
            let why = refused(t.check(&caller, &rt));
            assert!(why.contains("linked machine \"nas\""), "{why}");
        }
    }

    #[test]
    fn the_owner_and_distill_itself_may_read() {
        let t = Trust::new(&Config::default());
        let rt = FakeRuntime::not_installed().runtime();
        assert_eq!(t.check(&Caller::Owner, &rt), Access::Allowed);
        assert_eq!(t.check(&Caller::Distill, &rt), Access::Allowed);
    }

    #[test]
    fn a_model_at_a_trusted_remote_provider_may_read_and_others_are_refused() {
        let c = with_providers(vec![
            listed("example-cloud", ProviderKind::Remote, true),
            listed("other-cloud", ProviderKind::Remote, false),
        ]);
        let t = Trust::new(&c);
        let rt = FakeRuntime::not_installed().runtime();
        assert_eq!(
            t.check(&model(Some("example-cloud"), Some("any")), &rt),
            Access::Allowed
        );
        assert_eq!(
            t.check(&model(Some("example-cloud"), None), &rt),
            Access::Allowed
        );

        let why = refused(t.check(&model(Some("other-cloud"), None), &rt));
        assert!(why.contains("distill providers trust other-cloud"), "{why}");

        let why = refused(t.check(&model(Some("unheard-of"), None), &rt));
        assert!(why.contains("not listed"), "{why}");
        assert!(
            why.contains("distill providers add unheard-of --trusted"),
            "{why}"
        );

        for nobody in [model(None, Some("any")), model(Some("  "), None)] {
            let why = refused(t.check(&nobody, &rt));
            assert!(
                why.contains("--provider") && why.contains("DISTILL_PROVIDER"),
                "{why}"
            );
        }
    }

    #[test]
    fn a_model_ollama_serves_from_a_cloud_reads_as_ollama_cloud() {
        let rt = FakeRuntime::stopped()
            .with_model("small:8b", Stored::Here)
            .with_model("big:cloud", Stored::Cloud)
            .runtime();
        let mut c = Config::default();
        let t = Trust::new(&c);
        // Trusted whether or not the runtime is running.
        assert_eq!(t.check(&model(Some("ollama"), None), &rt), Access::Allowed);
        assert_eq!(
            t.check(&model(Some("ollama"), Some("small:8b")), &rt),
            Access::Allowed
        );
        for cloud in ["big:cloud", "never-installed"] {
            let why = refused(t.check(&model(Some("ollama"), Some(cloud)), &rt));
            assert!(why.contains("ollama-cloud"), "{why}");
            assert!(
                why.contains("distill providers trust ollama-cloud"),
                "{why}"
            );
        }
        assert!(matches!(
            t.check(&model(Some("ollama-cloud"), None), &rt),
            Access::Refused(_)
        ));

        c.providers
            .push(listed("ollama-cloud", ProviderKind::Remote, true));
        let t = Trust::new(&c);
        assert_eq!(
            t.check(&model(Some("ollama"), Some("big:cloud")), &rt),
            Access::Allowed
        );
    }

    #[test]
    fn the_owner_adds_a_remote_provider_then_trusts_and_unmarks_it() {
        let mut c = Config::default();
        add(&mut c, "example-cloud", false).unwrap();
        let rt = FakeRuntime::not_installed().runtime();
        let reader = model(Some("example-cloud"), None);
        assert!(matches!(
            Trust::new(&c).check(&reader, &rt),
            Access::Refused(_)
        ));

        set_trusted(&mut c, "example-cloud", true).unwrap();
        assert_eq!(Trust::new(&c).check(&reader, &rt), Access::Allowed);
        assert_eq!(
            c.providers,
            [listed("example-cloud", ProviderKind::Remote, true)]
        );

        set_trusted(&mut c, "example-cloud", false).unwrap();
        assert!(matches!(
            Trust::new(&c).check(&reader, &rt),
            Access::Refused(_)
        ));

        // ollama-cloud is built in: it is marked without being added.
        set_trusted(&mut c, "ollama-cloud", true).unwrap();
        assert!(Trust::new(&c).provider("ollama-cloud").unwrap().trusted);
        add(&mut c, "trusted-now", true).unwrap();
        assert!(Trust::new(&c).provider("trusted-now").unwrap().trusted);
    }

    #[test]
    fn what_cannot_be_added_or_marked_says_why() {
        let mut c = Config::default();
        add(&mut c, "example-cloud", false).unwrap();
        add_local(&mut c, "lmstudio").unwrap();
        for (result, says) in [
            (add(&mut c, "example-cloud", true), "already listed"),
            (add(&mut c, "local", true), "built in"),
            (add_local(&mut c, "local"), "built in"),
            (add(&mut c, "ollama", true), "built in"),
            (add_local(&mut c, "ollama"), "built in"),
            (add(&mut c, "ollama-cloud", true), "already listed"),
            (add(&mut c, "lmstudio", true), "already listed"),
            (add(&mut c, "", true), "name"),
            (add(&mut c, "two words", true), "name"),
            (
                set_trusted(&mut c, "unheard-of", true),
                "distill providers add unheard-of",
            ),
            (set_trusted(&mut c, "local", false), "always trusted"),
            (set_trusted(&mut c, "ollama", false), "always trusted"),
            (set_trusted(&mut c, "lmstudio", false), "always trusted"),
        ] {
            let err = result.unwrap_err().to_string();
            assert!(err.contains(says), "{err:?} should say {says:?}");
        }
        assert_eq!(c.providers.len(), 2);
        // Trusting a local provider is a no-op.
        set_trusted(&mut c, "lmstudio", true).unwrap();
        set_trusted(&mut c, "local", true).unwrap();
    }

    #[test]
    fn the_listing_hides_ollama_when_not_installed_and_shows_it_when_installed_or_configured() {
        let c = with_providers(vec![
            listed("example-cloud", ProviderKind::Remote, true),
            listed("llama-box", ProviderKind::Local, true),
        ]);
        let fake = FakeRuntime::running()
            .with_model("small:8b", Stored::Here)
            .with_model("big:cloud", Stored::Cloud);
        let l = Trust::new(&c).listing(&fake.runtime());
        let names: Vec<_> = l
            .providers
            .iter()
            .map(|p| p.provider.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "local",
                "ollama",
                "ollama-cloud",
                "example-cloud",
                "llama-box"
            ]
        );
        assert_eq!(
            l.providers[1].runtime,
            Some(RuntimeState::Running(vec![
                Model {
                    name: "small:8b".into(),
                    stored: Stored::Here
                },
                Model {
                    name: "big:cloud".into(),
                    stored: Stored::Cloud
                },
            ]))
        );
        assert!(l.providers[0].runtime.is_none());
        assert!(l.providers[2..].iter().all(|p| p.runtime.is_none()));
        assert!(l.warnings.is_empty());

        // When Ollama is not installed and not explicitly configured, it stays hidden.
        let l = Trust::new(&c).listing(&FakeRuntime::not_installed().runtime());
        let names: Vec<_> = l
            .providers
            .iter()
            .map(|p| p.provider.name.as_str())
            .collect();
        assert_eq!(names, ["local", "example-cloud", "llama-box"]);
        assert!(l.providers.iter().all(|p| p.runtime.is_none()));

        // When Ollama is explicitly configured (e.g. ollama-cloud trusted), it stays visible.
        let mut explicit = c.clone();
        set_trusted(&mut explicit, "ollama-cloud", true).unwrap();
        let l = Trust::new(&explicit).listing(&FakeRuntime::not_installed().runtime());
        let names: Vec<_> = l
            .providers
            .iter()
            .map(|p| p.provider.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "local",
                "ollama",
                "ollama-cloud",
                "example-cloud",
                "llama-box"
            ]
        );
        assert_eq!(l.providers[1].runtime, Some(RuntimeState::NotInstalled));
    }

    #[test]
    fn provider_names_match_whatever_their_case() {
        let mut c = with_providers(vec![listed("Example-Cloud", ProviderKind::Remote, true)]);
        let rt = FakeRuntime::stopped()
            .with_model("big:cloud", Stored::Cloud)
            .runtime();
        let t = Trust::new(&c);
        assert_eq!(
            t.check(&model(Some("example-cloud"), None), &rt),
            Access::Allowed
        );
        assert_eq!(t.check(&model(Some("OLLAMA"), None), &rt), Access::Allowed);
        assert!(matches!(
            t.check(&model(Some("Ollama"), Some("big:cloud")), &rt),
            Access::Refused(_)
        ));
        let blank_model = Caller::Model {
            provider: Some("ollama".into()),
            model: Some(" ".into()),
        };
        assert_eq!(t.check(&blank_model, &rt), Access::Allowed);
        let err = add(&mut c, "Ollama", true).unwrap_err().to_string();
        assert!(err.contains("built in"), "{err}");
        set_trusted(&mut c, "EXAMPLE-CLOUD", false).unwrap();
        assert!(!Trust::new(&c).provider("example-cloud").unwrap().trusted);
    }

    #[test]
    fn caller_serializes_as_caller_and_deserializes_legacy_reader() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Wrap {
            #[serde(flatten)]
            caller: Caller,
            n: u32,
        }
        let w = Wrap {
            caller: Caller::model(Some("anthropic"), Some("claude")),
            n: 1,
        };
        let json = serde_json::to_string(&w).unwrap();
        assert!(json.contains("\"caller\":\"model\""), "{json}");
        assert_eq!(serde_json::from_str::<Wrap>(&json).unwrap(), w);
        let legacy = r#"{"reader":"model","provider":"anthropic","model":"claude","n":1}"#;
        assert_eq!(serde_json::from_str::<Wrap>(legacy).unwrap(), w);
        let legacy_owner = r#"{"reader":"owner","n":2}"#;
        assert_eq!(
            serde_json::from_str::<Wrap>(legacy_owner).unwrap(),
            Wrap {
                caller: Caller::Owner,
                n: 2
            }
        );
    }
}
