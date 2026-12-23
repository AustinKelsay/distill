//! Setup: eight steps over a draft `Config`, written on Finish together with the schedule.
//!
//! Harnesses (detected, untick to skip), the home folder, trusted providers (via `trust::add`
//! and `trust::set_trusted`, shown as `distill providers` lists them, with the local runtime's
//! models and common providers ready to trust), the steward's models (run on this machine's
//! Ollama, or at a trusted provider through `[steward.generation]`, and chosen from the models
//! it lists; embeddings always run in Ollama), privacy (what is found automatically, personal
//! terms and excluded paths), backups (backup targets, typed or picked from the drives and cloud
//! folders `backup::places` finds, each tested with `backup::test`, and the backup key), the
//! linked machines this primary machine pulls captures from (each added with `machines::add` and
//! checked with `machines::check`; ADR 0010), and the schedule. Finish calls `setup::finish`,
//! which writes `config.toml` and installs the schedule, then starts the first backup to each
//! target. Nothing reaches disk before Finish but the backup key, which the owner makes with its
//! own button so it can be shown and a copy kept before any backup needs it.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use distill_core::backup::{self, BackupKey, Place};
use distill_core::config::{GenerationConfig, LocalRuntimeConfig, MachineConfig, ProviderKind};
use distill_core::harness::{self, Detection};
use distill_core::runtime::{RuntimeState, Stored};
use distill_core::trust::{self, LOCAL, OLLAMA, OLLAMA_CLOUD, Provider, Trust};
use distill_core::{Config, Harness, machines, schedule};
use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, SegmentedControl, Select, SelectAppearance, Switch,
    TextInput,
};

use crate::State;
use crate::jobs::{self, Job};
use crate::nav::{self, Screen};
use crate::screens::{guide, overview};
use crate::ui::{Paint, count, dot, human_bytes, pill, tilde};

/// (name, what the step decides).
pub const STEPS: [(&str, &str); 8] = [
    ("Harnesses", "Which harnesses' sessions to archive"),
    ("Home folder", "Where the archive lives"),
    ("Trusted providers", "Who may read your sessions"),
    ("Models", "The models that organize the archive"),
    ("Privacy", "What DISTILL finds by itself, and what you add"),
    ("Backups", "Where encrypted copies of the archive go"),
    (
        "Machines",
        "Linked machines whose captures this primary machine pulls",
    ),
    ("Schedule", "How often DISTILL runs"),
];

pub const MODELS_STEP: usize = 3;

/// The Backups step's place in [`STEPS`], for the overview's "Set up backups".
pub const BACKUPS: usize = 5;

/// The Machines step's place in [`STEPS`].
pub const MACHINES: usize = 6;

/// Common providers, as (the provider name a caller passes with `--provider`, how it is shown).
/// Each is offered ready to trust; trusting one adds it to the config's `[[providers]]`.
pub const SERVICES: [(&str, &str); 6] = [
    ("anthropic", "Anthropic"),
    ("openai", "OpenAI"),
    ("google", "Google"),
    ("xai", "xAI"),
    ("openrouter", "OpenRouter"),
    (OLLAMA_CLOUD, "Ollama cloud"),
];

/// How many sessions the card and detail scan steps may take per tick.
pub const PER_TICK: [usize; 4] = [25, 50, 100, 200];

pub const SWEEPS: [(u32, &str); 4] = [
    (15, "15 min"),
    (30, "30 min"),
    (60, "1 hour"),
    (180, "3 hours"),
];

/// The "run on" choice for running models on Ollama on this machine.
const HERE: &str = "This machine (Ollama)";
/// The "Semantic index on" choice when embeddings follow the default local runtime.
const SAME_LOCAL: &str = "Same local runtime";

fn is_ollama(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case(OLLAMA)
}

/// The three model settings, as (select key, name, what it does, what "not set" means).
const MODELS: [(&str, &str, &str, &str); 3] = [
    (
        "card-model",
        "Session cards",
        "Writes titles, summaries, tags, and outcomes.",
        "Not set",
    ),
    (
        "embedding-model",
        "Semantic index",
        "Indexes your words and card summaries for search by meaning.",
        "Not set",
    ),
    (
        "detail-model",
        "Detail scan",
        "Finds names, addresses, phone numbers, and companies.",
        "Same as the card model",
    ),
];

/// Setup's working copy. Nothing reaches disk until Finish.
pub struct SetupState {
    pub step: usize,
    pub draft: Config,
    /// Per harness, what detection found; None until it answers.
    pub detections: Option<Vec<Detection>>,
    /// What Ollama on this machine is doing, with its models; None until it answers.
    pub runtime: Option<RuntimeState>,
    /// The active configured non-Ollama local model runtime probe, if any (`(provider, state)`).
    pub active_runtime: Option<(String, RuntimeState)>,
    pub schedule_installed: Option<bool>,
    pub provider: TextEdit,
    pub term: TextEdit,
    pub exclude: TextEdit,
    pub provider_error: Option<String>,
    /// The provider's address and key file, while models run at a trusted provider.
    pub base_url: TextEdit,
    pub key_file: TextEdit,
    /// What that provider listed when last asked: its models, or why it couldn't.
    pub remote_models: Option<Result<Vec<String>, String>>,
    pub checking: bool,
    service_check_id: u64,
    /// Address and optional key file for a local OpenAI-compatible server (`[steward.local]`).
    pub local_base_url: TextEdit,
    pub local_key_file: TextEdit,
    pub local_models_result: Option<Result<Vec<String>, String>>,
    pub checking_local: bool,
    local_check_id: u64,
    /// Address and optional key file for a separate local embedding server (`[steward.embeddings]`).
    pub emb_base_url: TextEdit,
    pub emb_key_file: TextEdit,
    pub emb_models_result: Option<Result<Vec<String>, String>>,
    pub checking_emb: bool,
    emb_check_id: u64,
    /// The model menu that is open, by key.
    pub open: Option<&'static str>,
    pub finishing: bool,
    pub error: Option<String>,
    pub backup_name: TextEdit,
    pub backup_path: TextEdit,
    pub backup_error: Option<String>,
    pub machine_name: TextEdit,
    pub machine_host: TextEdit,
    pub machine_command: TextEdit,
    pub machine_error: Option<String>,
    /// Each linked machine's last check, by name: what it answered, or why it couldn't be reached.
    pub checks: BTreeMap<String, Result<String, String>>,
    /// The checks running: each one's number, and its linked machine as it was when Check was
    /// pressed.
    pub checking_machines: Vec<(u64, MachineConfig)>,
    /// The number the next check takes.
    pub next_check: u64,
    /// Each target's last test, by name: what it holds, or why a backup there would fail.
    pub tests: BTreeMap<String, Result<String, String>>,
    pub testing: BTreeSet<String>,
    /// Whether the home has a backup key; None until asked.
    pub has_key: Option<bool>,
    /// The drives and cloud folders found on this machine, offered as backup targets; None until
    /// asked.
    pub places: Option<Vec<Place>>,
    /// The backup key's text, while the owner has it shown. Dropped when they hide it or leave
    /// the step.
    pub key_text: Option<String>,
    pub key_busy: bool,
    pub key_error: Option<String>,
    /// The backup key was copied, and is cleared from the clipboard after [`COPY_FOR`].
    pub copied: bool,
    /// The owner pressed "Make a new key…" and is asked to confirm.
    pub confirm_new_key: bool,
    /// The key shown is the new one just made.
    pub new_key: bool,
    /// A new key was made while the owner was away from the Backups step, and not shown yet.
    pub new_key_unseen: bool,
    /// Counts the owner's visits to the Backups step (each opening of Setup, each step change, each
    /// Hide). A key read lands only in the visit that asked for it.
    pub visit: u64,
    /// No config yet: detection decides which harnesses start ticked.
    fresh: bool,
}

impl SetupState {
    pub fn new(config: Option<&Config>) -> SetupState {
        let mut draft = config.cloned().unwrap_or_default();
        let generation = draft.steward.generation.clone();
        let local = draft.steward.local.clone();
        let embeddings = draft.steward.embeddings.clone();
        // Every harness gets a row, even one an older config doesn't list.
        for kind in Harness::ALL {
            if draft.harness(kind).is_none() {
                draft.harness_mut(kind).enabled = false;
            }
        }
        SetupState {
            step: 0,
            draft,
            detections: None,
            runtime: None,
            active_runtime: None,
            schedule_installed: None,
            provider: TextEdit::new(""),
            term: TextEdit::new(""),
            exclude: TextEdit::new(""),
            provider_error: None,
            base_url: TextEdit::new(generation.as_ref().map_or("", |g| g.base_url.as_str())),
            key_file: TextEdit::new(
                generation
                    .as_ref()
                    .map_or(String::new(), |g| g.api_key_file.display().to_string()),
            ),
            remote_models: None,
            checking: false,
            service_check_id: 0,
            local_base_url: TextEdit::new(
                local
                    .as_ref()
                    .and_then(|l| l.base_url.as_deref())
                    .unwrap_or(""),
            ),
            local_key_file: TextEdit::new(
                local
                    .as_ref()
                    .and_then(|l| l.api_key_file.as_ref())
                    .map_or(String::new(), |p| p.display().to_string()),
            ),
            local_models_result: None,
            checking_local: false,
            local_check_id: 0,
            emb_base_url: TextEdit::new(
                embeddings
                    .as_ref()
                    .and_then(|e| e.base_url.as_deref())
                    .unwrap_or(""),
            ),
            emb_key_file: TextEdit::new(
                embeddings
                    .as_ref()
                    .and_then(|e| e.api_key_file.as_ref())
                    .map_or(String::new(), |p| p.display().to_string()),
            ),
            emb_models_result: None,
            checking_emb: false,
            emb_check_id: 0,
            open: None,
            finishing: false,
            error: None,
            backup_name: TextEdit::new(""),
            backup_path: TextEdit::new(""),
            backup_error: None,
            machine_name: TextEdit::new(""),
            machine_host: TextEdit::new(""),
            machine_command: TextEdit::new(""),
            machine_error: None,
            checks: BTreeMap::new(),
            checking_machines: Vec::new(),
            next_check: 0,
            tests: BTreeMap::new(),
            testing: BTreeSet::new(),
            has_key: None,
            places: None,
            key_text: None,
            key_busy: false,
            key_error: None,
            copied: false,
            confirm_new_key: false,
            new_key: false,
            new_key_unseen: false,
            visit: 0,
            fresh: config.is_none(),
        }
    }

    /// Detection answered. Before the first setup, a harness is ticked when it was found.
    pub fn detected(&mut self, found: Vec<Detection>) {
        if self.fresh {
            for d in &found {
                self.draft.harness_mut(d.kind).enabled = d.found;
            }
        }
        self.detections = Some(found);
    }

    fn last(&self) -> bool {
        self.step + 1 == STEPS.len()
    }

    /// Move to step `i`, closing any menu and hiding the backup key.
    pub fn go(&mut self, i: usize) {
        self.step = i.min(STEPS.len() - 1);
        self.open = None;
        self.hide_key();
    }

    /// Hide the backup key, and drop any key read still under way.
    pub fn hide_key(&mut self) {
        self.key_text = None;
        self.copied = false;
        self.confirm_new_key = false;
        self.new_key = false;
        self.visit += 1;
    }

    /// Add the found place `i` as a backup folder, under the place's name (numbered when a
    /// folder already has it).
    fn add_place(&mut self, i: usize) {
        let Some(place) = self.places.as_ref().and_then(|p| p.get(i)).cloned() else {
            return;
        };
        let mut name = place.name.clone();
        for n in 2.. {
            if !self.draft.backups.iter().any(|t| t.name == name) {
                break;
            }
            name = format!("{} {n}", place.name);
        }
        match backup::add_folder(&mut self.draft, &name, &place.path.to_string_lossy()) {
            Ok(()) => self.backup_error = None,
            Err(e) => self.backup_error = Some(jobs::line(e)),
        }
    }

    fn add_backup(&mut self) {
        match backup::add_folder(
            &mut self.draft,
            &self.backup_name.text,
            &self.backup_path.text,
        ) {
            Ok(()) => {
                self.backup_name.clear();
                self.backup_path.clear();
                self.backup_error = None;
            }
            Err(e) => self.backup_error = Some(jobs::line(e)),
        }
    }

    fn remove_backup(&mut self, i: usize) {
        if i < self.draft.backups.len() {
            let t = self.draft.backups.remove(i);
            self.tests.remove(&t.name);
        }
    }

    fn add_machine(&mut self) {
        match machines::add(
            &mut self.draft,
            &self.machine_name.text,
            &self.machine_host.text,
            &self.machine_command.text,
        ) {
            Ok(()) => {
                self.machine_name.clear();
                self.machine_host.clear();
                self.machine_command.clear();
                self.machine_error = None;
            }
            Err(e) => self.machine_error = Some(jobs::line(e)),
        }
    }

    fn remove_machine(&mut self, i: usize) {
        if i < self.draft.machines.len() {
            let m = self.draft.machines.remove(i);
            self.checks.remove(&m.name);
            // Its check still runs, but the row is gone: what it finds lands nowhere, and one
            // added again can be checked at once.
            self.checking_machines.retain(|(_, c)| c != &m);
        }
    }

    fn toggle(&mut self, kind: Harness) {
        let h = self.draft.harness_mut(kind);
        h.enabled = !h.enabled;
    }

    /// Whether `ollama` and `ollama-cloud` should be shown in Setup (ADR 0012): when Ollama is
    /// installed on this machine or explicitly configured.
    fn ollama_visible(&self, trust: &Trust) -> bool {
        trust.ollama_explicit() || !matches!(&self.runtime, Some(RuntimeState::NotInstalled))
    }

    /// The models reported by Ollama on this machine (`self.runtime`).
    fn probed_local_models(&self) -> Vec<String> {
        match &self.runtime {
            Some(RuntimeState::Running(models)) => models
                .iter()
                .filter(|m| m.stored == Stored::Here)
                .map(|m| m.name.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Models available for the default local runtime (`[steward.local]` or Ollama).
    fn local_models(&self) -> Vec<String> {
        match &self.draft.steward.local {
            Some(l) if !is_ollama(&l.provider) => self
                .local_models_result
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .cloned()
                .unwrap_or_default(),
            _ => self.probed_local_models(),
        }
    }

    /// Models available for the Semantic index (`[steward.embeddings]`, else `[steward.local]`,
    /// else Ollama).
    fn embedding_models(&self) -> Vec<String> {
        match &self.draft.steward.embeddings {
            Some(e) if is_ollama(&e.provider) => self.probed_local_models(),
            Some(_) => self
                .emb_models_result
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .cloned()
                .unwrap_or_default(),
            None => self.local_models(),
        }
    }

    /// Where the card and detail models run: a remote service's name, a configured local
    /// OpenAI-compatible provider's name, or None for Ollama on this machine.
    pub fn runs_at(&self) -> Option<&str> {
        if let Some(g) = &self.draft.steward.generation {
            return Some(g.provider.as_str());
        }
        self.draft
            .steward
            .local
            .as_ref()
            .filter(|l| !is_ollama(&l.provider))
            .map(|l| l.provider.as_str())
    }

    /// Whether cards/details are configured to run at a remote service (`[steward.generation]`).
    fn runs_remotely(&self) -> bool {
        self.draft.steward.generation.is_some()
    }

    /// Where the Semantic index runs when overridden (`[steward.embeddings]`), or None to follow
    /// the default local runtime.
    pub fn embeddings_at(&self) -> Option<&str> {
        self.draft
            .steward
            .embeddings
            .as_ref()
            .map(|e| e.provider.as_str())
    }

    /// Run the card and detail models at `provider` (remote or local OpenAI-compatible), or on
    /// Ollama on this machine (`None`). Models are cleared, since another runtime serves other
    /// models.
    fn run_at(&mut self, provider: Option<&str>) {
        if provider == self.runs_at() {
            return;
        }
        let is_local = provider.is_some_and(|p| Trust::new(&self.draft).is_local(p));
        let st = &mut self.draft.steward;
        st.card_model = None;
        st.detail_model = None;
        match provider {
            None => {
                st.generation = None;
                st.local = None;
                if st.embeddings.is_none() {
                    st.embedding_model = None;
                }
                self.remote_models = None;
                self.checking = false;
                self.service_check_id += 1;
                self.local_models_result = None;
                self.checking_local = false;
                self.local_check_id += 1;
            }
            Some(p) if is_local => {
                st.generation = None;
                st.local = Some(LocalRuntimeConfig {
                    provider: p.to_string(),
                    base_url: None,
                    api_key_file: None,
                });
                if st.embeddings.is_none() {
                    st.embedding_model = None;
                }
                self.remote_models = None;
                self.checking = false;
                self.service_check_id += 1;
                self.local_models_result = None;
                self.checking_local = false;
                self.local_check_id += 1;
            }
            Some(p) => {
                st.generation = Some(GenerationConfig {
                    provider: p.to_string(),
                    base_url: String::new(),
                    api_key_file: Default::default(),
                });
                self.remote_models = None;
                self.checking = false;
                self.service_check_id += 1;
            }
        }
        self.sync_runtimes();
    }

    /// Set the optional `[steward.embeddings]` override, or clear it to share the default local
    /// runtime.
    fn set_embeddings_at(&mut self, provider: Option<&str>) {
        if provider == self.embeddings_at() {
            return;
        }
        let st = &mut self.draft.steward;
        st.embedding_model = None;
        st.embeddings = provider.map(|p| LocalRuntimeConfig {
            provider: p.to_string(),
            base_url: None,
            api_key_file: None,
        });
        self.emb_models_result = None;
        self.checking_emb = false;
        self.emb_check_id += 1;
        self.sync_runtimes();
    }

    /// Copy the address and key file fields into `[steward.generation]`, `[steward.local]`, and
    /// `[steward.embeddings]`.
    fn sync_runtimes(&mut self) {
        if let Some(g) = &mut self.draft.steward.generation {
            g.base_url = self.base_url.text.trim().to_string();
            g.api_key_file = self.key_file.text.trim().into();
        }
        if let Some(l) = &mut self.draft.steward.local
            && !is_ollama(&l.provider)
        {
            let url = self.local_base_url.text.trim();
            l.base_url = (!url.is_empty()).then(|| url.to_string());
            let key = self.local_key_file.text.trim();
            l.api_key_file = (!key.is_empty()).then(|| key.into());
        }
        if let Some(e) = &mut self.draft.steward.embeddings
            && !is_ollama(&e.provider)
        {
            let url = self.emb_base_url.text.trim();
            e.base_url = (!url.is_empty()).then(|| url.to_string());
            let key = self.emb_key_file.text.trim();
            e.api_key_file = (!key.is_empty()).then(|| key.into());
        }
    }

    /// Whether `[steward.local]` is actually used by either generation or embeddings.
    fn local_in_use(&self) -> bool {
        self.draft.steward.generation.is_none() || self.draft.steward.embeddings.is_none()
    }

    /// Why the draft can't be finished as it is, if it can't.
    fn unfinished(&self) -> Option<String> {
        if let Some(g) = &self.draft.steward.generation
            && (g.base_url.is_empty() || g.api_key_file.as_os_str().is_empty())
        {
            return Some(format!(
                "Models: give {}'s address and key file, or run models on this machine",
                g.provider
            ));
        }
        if self.local_in_use()
            && let Some(l) = &self.draft.steward.local
            && !is_ollama(&l.provider)
            && l.base_url.as_deref().unwrap_or("").is_empty()
        {
            return Some(format!(
                "Models: give {}'s loopback address, or choose Ollama",
                l.provider
            ));
        }
        if let Some(e) = &self.draft.steward.embeddings
            && !is_ollama(&e.provider)
            && e.base_url.as_deref().unwrap_or("").is_empty()
        {
            return Some(format!(
                "Models: give {}'s loopback address for the semantic index, or use the same local runtime",
                e.provider
            ));
        }
        // Finish backs up to each target, and a backup needs the key.
        if !self.draft.backups.is_empty() && self.has_key != Some(true) {
            return Some("Backups: make the backup key, or remove the backup targets".into());
        }
        None
    }

    fn model(&mut self, key: &str) -> &mut Option<String> {
        let st = &mut self.draft.steward;
        match key {
            "card-model" => &mut st.card_model,
            "embedding-model" => &mut st.embedding_model,
            _ => &mut st.detail_model,
        }
    }

    fn add_provider(&mut self) {
        let name = self.provider.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        match trust::add(&mut self.draft, &name, false) {
            Ok(()) => {
                self.provider.clear();
                self.provider_error = None;
            }
            Err(e) => self.provider_error = Some(jobs::line(e)),
        }
    }

    fn add_local_provider(&mut self) {
        let name = self.provider.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        match trust::add_local(&mut self.draft, &name) {
            Ok(()) => {
                self.provider.clear();
                self.provider_error = None;
            }
            Err(e) => self.provider_error = Some(jobs::line(e)),
        }
    }

    /// Trust a common service the config doesn't list yet.
    fn trust_service(&mut self, name: &str) {
        self.provider_error = trust::add(&mut self.draft, name, true)
            .err()
            .map(jobs::line);
    }

    fn set_trusted(&mut self, name: &str, trusted: bool) {
        self.provider_error = trust::set_trusted(&mut self.draft, name, trusted)
            .err()
            .map(jobs::line);
    }

    fn add_term(&mut self) {
        let term = self.term.text.trim().to_string();
        let terms = &mut self.draft.privacy.personal_terms;
        if !term.is_empty() && !terms.contains(&term) {
            terms.push(term);
        }
        self.term.clear();
    }

    fn add_exclude(&mut self) {
        let path = self.exclude.text.trim().to_string();
        let paths = &mut self.draft.privacy.exclude_paths;
        if !path.is_empty() && !paths.contains(&path) {
            paths.push(path);
        }
        self.exclude.clear();
    }
}

/// Moving to Setup asks for what it shows: what each harness has on this machine, the local
/// runtime's models, whether the schedule is installed, the backup key and the places a backup
/// could go.
pub fn open(s: &mut State) {
    check_service(s);
    check_local(s);
    check_embeddings(s);
    // Shown only after a press on the Backups step, never on coming back to Setup.
    s.setup.hide_key();
    let roots: Vec<_> = Harness::ALL
        .into_iter()
        .map(|k| (k, s.setup.draft.roots_for(k)))
        .collect();
    s.ask(Job::new("detect harnesses", move |_| {
        let found: Vec<Detection> = roots
            .into_iter()
            .map(|(kind, roots)| harness::detect(kind, &roots))
            .collect();
        Box::new(move |s: &mut State| s.setup.detected(found))
    }));
    s.ask(Job::new("local runtime", |core| {
        let state = core.runtime.state();
        let provider = core.runtime.provider().into_owned();
        let ollama_state = if is_ollama(&provider) {
            state.clone()
        } else {
            core.runtime.ollama_state()
        };
        let active = (!is_ollama(&provider)).then_some((provider, state));
        Box::new(move |s: &mut State| {
            s.setup.runtime = Some(ollama_state);
            s.setup.active_runtime = active;
        })
    }));
    s.ask(Job::new("schedule", |core| {
        let on = (core.schedule.installed)();
        Box::new(move |s: &mut State| s.setup.schedule_installed = Some(on))
    }));
    s.ask(Job::new("backup key", |core| {
        let has = BackupKey::existing(&core.home).map_err(jobs::line);
        Box::new(move |s: &mut State| match has {
            Ok(k) => s.setup.has_key = Some(k.is_some()),
            Err(e) => s.setup.key_error = Some(e),
        })
    }));
    // On its own thread: a share that went away can hang a look at its mount.
    s.ask(Job::apart("backup places", |core| {
        let found = (core.places)();
        Box::new(move |s: &mut State| s.setup.places = Some(found))
    }));
}

impl State {
    /// Show the backup key a job read in `visit`, if the owner is still in that visit to the
    /// Backups step; a key read after they left, even if they have come back since, is dropped.
    fn show_key_text(&mut self, text: String, visit: u64) {
        if self.screen == Screen::Setup && self.setup.step == BACKUPS && self.setup.visit == visit {
            self.setup.key_text = Some(text);
        }
    }
}

/// How long a copied backup key stays on the clipboard.
pub const COPY_FOR: Duration = Duration::from_secs(120);

/// Test the draft's target `name`: that it is there, takes a write, and what it holds. On its own
/// thread, since a share that went away can hang.
fn test_backup(s: &mut State, name: String) {
    let Some(t) = s
        .setup
        .draft
        .backups
        .iter()
        .find(|t| t.name == name)
        .cloned()
    else {
        return;
    };
    if !s.setup.testing.insert(name.clone()) {
        return;
    }
    s.ask(Job::apart("test backup target", move |core| {
        let r = jobs::caught(|| backup::test(&core.home, &t));
        Box::new(move |s: &mut State| {
            s.setup.testing.remove(&name);
            // Removed, or added again at another folder, while the test ran: not its result.
            if s.setup.draft.backups.contains(&t) {
                s.setup.tests.insert(name, r);
            }
        })
    }));
}

/// Check spoke `m` the way a pull starts, off the frame loop: it can take up to 30s.
fn check_machine(s: &mut State, m: MachineConfig) {
    let d = &mut s.setup;
    if !d.draft.machines.contains(&m) || d.checking_machines.iter().any(|(_, c)| c == &m) {
        return;
    }
    let n = d.next_check;
    d.next_check += 1;
    d.checking_machines.push((n, m.clone()));
    s.ask(Job::apart("check machine", move |core| {
        let r = jobs::caught(|| machines::check(&core.home, &m));
        Box::new(move |s: &mut State| land_check(s, n, r))
    }));
}

/// The result of check `n`. A check whose spoke was removed while it ran checked a row that is
/// gone, even when one like it was added since, so its result is dropped.
pub(crate) fn land_check(s: &mut State, n: u64, r: Result<String, String>) {
    let d = &mut s.setup;
    let Some(i) = d.checking_machines.iter().position(|(c, _)| *c == n) else {
        return;
    };
    let (_, m) = d.checking_machines.remove(i);
    d.checks.insert(m.name, r);
}

/// Make the home's backup key now, and show it.
fn make_key(s: &mut State) {
    if s.setup.key_busy || s.setup.has_key != Some(false) {
        return;
    }
    s.setup.key_busy = true;
    let visit = s.setup.visit;
    s.ask(Job::new("make backup key", move |core| {
        let r = BackupKey::create(&core.home)
            .map(|k| backup::expose(&k.key_text()).to_string())
            .map_err(jobs::line);
        Box::new(move |s: &mut State| {
            s.setup.key_busy = false;
            match r {
                Ok(text) => {
                    s.setup.has_key = Some(true);
                    s.show_key_text(text, visit);
                    s.setup.key_error = None;
                }
                Err(e) => s.setup.key_error = Some(e),
            }
        })
    }));
}

/// Replace the home's backup key with a new one, show it, and start a backup to each saved
/// target, which now starts over.
fn new_key(s: &mut State) {
    if s.setup.key_busy || s.setup.has_key != Some(true) {
        return;
    }
    s.setup.key_busy = true;
    let visit = s.setup.visit;
    s.ask(Job::new("new backup key", move |core| {
        let r = BackupKey::replace(&core.home)
            .map(|k| backup::expose(&k.key_text()).to_string())
            .map_err(jobs::line);
        Box::new(move |s: &mut State| {
            s.setup.key_busy = false;
            match r {
                Ok(text) => {
                    s.setup.confirm_new_key = false;
                    s.show_key_text(text, visit);
                    s.setup.new_key = s.setup.key_text.is_some();
                    s.setup.new_key_unseen = !s.setup.new_key;
                    s.setup.key_error = None;
                    let saved = s.config.as_ref().map_or(Vec::new(), |c| c.backups.clone());
                    for t in saved {
                        overview::back_up(s, t.name);
                    }
                }
                Err(e) => s.setup.key_error = Some(e),
            }
        })
    }));
}

/// Read the home's backup key and show it.
fn show_key(s: &mut State) {
    if s.setup.key_busy {
        return;
    }
    s.setup.key_busy = true;
    let visit = s.setup.visit;
    s.ask(Job::new("show backup key", move |core| {
        let r = BackupKey::existing(&core.home)
            .and_then(|k| {
                k.map(|k| backup::expose(&k.key_text()).to_string())
                    .ok_or_else(|| anyhow::anyhow!("this home has no backup key"))
            })
            .map_err(jobs::line);
        Box::new(move |s: &mut State| {
            s.setup.key_busy = false;
            match r {
                Ok(text) => {
                    s.show_key_text(text, visit);
                    if s.setup.key_text.is_some() && s.setup.new_key_unseen {
                        s.setup.new_key = true;
                        s.setup.new_key_unseen = false;
                    }
                    s.setup.key_error = None;
                }
                Err(e) => s.setup.key_error = Some(e),
            }
        })
    }));
}

/// Ask the service the models run at for its models, when they run at one.
fn check_service(s: &mut State) {
    s.setup.sync_runtimes();
    let Some(g) = s.setup.draft.steward.generation.clone() else {
        return;
    };
    if g.base_url.is_empty() || g.api_key_file.as_os_str().is_empty() {
        return;
    }
    s.setup.service_check_id += 1;
    let check_id = s.setup.service_check_id;
    s.setup.checking = true;
    let config = s.setup.draft.clone();
    let expected = g.clone();
    s.ask(Job::new("service models", move |_| {
        let listed = distill_core::tick::generation_models(&config, &g).map_err(jobs::line);
        Box::new(move |s: &mut State| {
            if s.setup.service_check_id == check_id {
                s.setup.checking = false;
                s.setup.sync_runtimes();
                if s.setup.draft.steward.generation.as_ref() == Some(&expected) {
                    s.setup.remote_models = Some(listed);
                }
            }
        })
    }));
}

/// Ask the configured local OpenAI-compatible server (`[steward.local]`) for its models.
fn check_local(s: &mut State) {
    s.setup.sync_runtimes();
    let Some(local) = s.setup.draft.steward.local.clone() else {
        return;
    };
    if is_ollama(&local.provider) || local.base_url.as_deref().unwrap_or("").is_empty() {
        return;
    }
    s.setup.local_check_id += 1;
    let check_id = s.setup.local_check_id;
    s.setup.checking_local = true;
    let config = s.setup.draft.clone();
    let expected = local.clone();
    s.ask(Job::new("local server models", move |_| {
        let listed = distill_core::tick::local_models(&config, &local).map_err(jobs::line);
        Box::new(move |s: &mut State| {
            if s.setup.local_check_id == check_id {
                s.setup.checking_local = false;
                s.setup.sync_runtimes();
                if s.setup.draft.steward.local.as_ref() == Some(&expected) {
                    s.setup.local_models_result = Some(listed);
                }
            }
        })
    }));
}

/// Ask the configured Semantic index server (`[steward.embeddings]`) for its models.
fn check_embeddings(s: &mut State) {
    s.setup.sync_runtimes();
    let Some(emb) = s.setup.draft.steward.embeddings.clone() else {
        return;
    };
    if is_ollama(&emb.provider) || emb.base_url.as_deref().unwrap_or("").is_empty() {
        return;
    }
    s.setup.emb_check_id += 1;
    let check_id = s.setup.emb_check_id;
    s.setup.checking_emb = true;
    let config = s.setup.draft.clone();
    let expected = emb.clone();
    s.ask(Job::new("embedding server models", move |_| {
        let listed = distill_core::tick::local_models(&config, &emb).map_err(jobs::line);
        Box::new(move |s: &mut State| {
            if s.setup.emb_check_id == check_id {
                s.setup.checking_emb = false;
                s.setup.sync_runtimes();
                if s.setup.draft.steward.embeddings.as_ref() == Some(&expected) {
                    s.setup.emb_models_result = Some(listed);
                }
            }
        })
    }));
}

/// Finish: write the draft and install the schedule, then show the overview and start the first
/// backup to each target that has none, so it needs no press of Back up now.
fn finish(s: &mut State) {
    if s.setup.finishing {
        return;
    }
    s.setup.sync_runtimes();
    if let Some(e) = s.setup.unfinished() {
        s.setup.error = Some(e);
        return;
    }
    s.setup.finishing = true;
    s.setup.error = None;
    let mut config = s.setup.draft.clone();
    // Drop an unused, address-less non-Ollama `[steward.local]` left behind after switching
    // generation to a remote provider while embeddings use their own override.
    if !s.setup.local_in_use()
        && config.steward.local.as_ref().is_some_and(|l| {
            !is_ollama(&l.provider) && l.base_url.as_deref().unwrap_or("").is_empty()
        })
    {
        config.steward.local = None;
    }
    // On its own thread: the name check may look in a folder on a share that went away.
    s.ask(Job::apart("finish setup", move |core| {
        // Checked before anything is saved. The targets with no backup yet get their first one
        // (the schedule keeps the others current); a target may not take another's runs by name.
        let r = jobs::caught(|| {
            let first: Vec<String> = backup::status::status(&core.home, &config, 0)?
                .into_iter()
                .filter(|t| t.last_ok.is_none())
                .map(|t| t.name)
                .collect();
            if let Some(name) = backup::reused_name(&core.home, &config)? {
                anyhow::bail!(
                    "Backups: {name:?} was the name of another backup target; give this one a new name"
                );
            }
            distill_core::setup::finish(&core.home, &config, |h, c| (core.schedule.install)(h, c))?;
            Ok(first)
        });
        Box::new(move |s: &mut State| {
            s.setup.finishing = false;
            match r {
                Ok(first) => {
                    s.config = Some(config);
                    s.config_error = None;
                    s.setup.fresh = false;
                    s.setup.key_text = None;
                    s.setup.schedule_installed = Some(true);
                    s.overview.notice = Some(if first.is_empty() {
                        "Setup saved and the schedule installed".into()
                    } else {
                        "Setup saved and the schedule installed. The first backup to each new \
                         target has started."
                            .into()
                    });
                    nav::go(s, Screen::Overview);
                    for name in first {
                        overview::back_up(s, name);
                    }
                }
                Err(e) => s.setup.error = Some(e),
            }
        })
    }));
}

// ---------------------------------------------------------------------------------------------
// View

pub fn view(s: &State, p: &Paint, layer: &mut Vec<El>) -> El {
    let d = &s.setup;
    let (name, about) = STEPS[d.step];
    let body = match d.step {
        0 => harnesses(d, p),
        1 => home(s, p),
        2 => providers(d, p),
        3 => models(d, p, layer),
        4 => privacy(d, p),
        BACKUPS => backups(s, p),
        MACHINES => machines_step(d, p),
        _ => schedule_step(s, p),
    };
    let guide = Button::new("Setup guide")
        .icon(crate::icons::glyph("book"))
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut State| guide::open_topic(s, guide::Topic::Setup))
        .build(&p.k)
        .key("setup-guide");
    let heading = row()
        .key("heading")
        .w_full()
        .h(80.0)
        .center_y()
        .gap(12.0)
        .child(
            text("Setup")
                .key("title")
                .font(p.title())
                .color(p.ink())
                .grow(1.0),
        )
        .child(p.note(format!("Step {} of {}", d.step + 1, STEPS.len())))
        .child(guide);
    let mut scroll = col()
        .key(format!("step-scroll-{}", d.step))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(16.0)
        .pt(24.0)
        .pb(22.0)
        .child(
            col()
                .gap(4.0)
                .child(
                    text(name)
                        .key("step-title")
                        .font(rune::TextStyle::new(21.0, 650.0).lh(25.0))
                        .color(p.ink()),
                )
                .child(p.note(about)),
        );
    if let Some(e) = &s.config_error {
        scroll = scroll.child(
            p.note(format!(
                "The config could not be read, so setup starts over: {e}"
            ))
            .key("config-error"),
        );
    }
    let body = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(if p.width < 980.0 { 14.0 } else { 26.0 })
        .child(stepper(d, p))
        .child(el().w(p.hair).h_full().fill(p.t.separator).a11y_hidden())
        .child(scroll.child(body.key(format!("body-{}", d.step)).w_full()));
    col()
        .w_full()
        .h_full()
        .px(if p.width < 980.0 { 22.0 } else { 30.0 })
        .child(heading)
        .child(p.separator())
        .child(body)
        .child(footer(d, p))
}

/// Keep the steps in view while the current form scrolls.
fn stepper(d: &SetupState, p: &Paint) -> El {
    let mut steps = col()
        .key("steps")
        .role("list")
        .label("Setup steps")
        .w(if p.width < 980.0 { 130.0 } else { 162.0 })
        .h_full()
        .pt(24.0)
        .gap(4.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            text("CONFIGURATION")
                .font(p.caption().tracking(1.0))
                .color(p.muted())
                .px(8.0)
                .pb(7.0),
        );
    for (i, (name, _)) in STEPS.iter().enumerate() {
        let current = i == d.step;
        let label = match *name {
            "Trusted providers" if p.width < 980.0 => "Providers",
            name => name,
        };
        steps = steps.child(
            p.k.interactive(
                row()
                    .key(format!("step-{i}"))
                    .role("button")
                    .label(*name)
                    .checked(current)
                    .h(40.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if current {
                        p.brand_soft()
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .focusable(true)
                    .on_press(move |s: &mut State| s.setup.go(i))
                    .child(
                        row()
                            .size(21.0, 21.0)
                            .center()
                            .radius(11.0)
                            .fill(if current {
                                p.brand_soft()
                            } else {
                                rune::Color::TRANSPARENT
                            })
                            .border(
                                p.hair,
                                if current {
                                    p.brand.alpha(0.45)
                                } else {
                                    p.t.separator
                                },
                            )
                            .child(
                                text((i + 1).to_string())
                                    .font(p.caption())
                                    .color(if current { p.brand } else { p.muted() }),
                            )
                            .a11y_hidden(),
                    )
                    .child(
                        text(label)
                            .font(if current { p.k.ty.ui_medium } else { p.text() })
                            .color(if current { p.brand } else { p.muted() })
                            .truncate()
                            .a11y_hidden(),
                    ),
            ),
        );
    }
    steps
}

fn footer(d: &SetupState, p: &Paint) -> El {
    let mut left = row().gap(10.0).center_y().grow(1.0).shrink();
    if let Some(e) = &d.error {
        left = left.child(
            text(format!("Could not finish: {e}"))
                .key("error")
                .font(p.caption())
                .color(p.bad())
                .wrap()
                .shrink(),
        );
    } else if let Some((name, _)) = STEPS.get(d.step + 1) {
        left = left.child(p.note(format!("Next up · {name}")));
    }
    let back = Button::new("Back")
        .disabled(d.step == 0)
        .on_press(|s: &mut State| s.setup.go(s.setup.step.saturating_sub(1)))
        .build(&p.k)
        .key("back");
    let next = if d.last() {
        Button::new(if d.finishing {
            "Finishing…"
        } else {
            "Finish"
        })
        .variant(ButtonVariant::Submit)
        .disabled(d.finishing)
        .on_press(finish)
        .build(&p.k)
        .key("finish")
    } else {
        Button::new("Next")
            .variant(ButtonVariant::Submit)
            .on_press(|s: &mut State| s.setup.go(s.setup.step + 1))
            .build(&p.k)
            .key("next")
    };
    let bar = row()
        .key("footer")
        .w_full()
        .h(70.0)
        .gap(16.0)
        .center_y()
        .justify_between()
        .child(left)
        .child(row().gap(8.0).child(back).child(next));
    col().w_full().child(p.separator()).child(bar)
}

/// A labelled setting: name and explanation on the left, its control on the right.
fn setting(p: &Paint, key: &str, name: &str, help: &str, control: El) -> El {
    row()
        .key(key)
        .w_full()
        .py(12.0)
        .gap(24.0)
        .center_y()
        .justify_between()
        .child(
            col()
                .gap(2.0)
                .grow(1.0)
                .shrink()
                .child(text(name).font(p.k.ty.ui_medium).color(p.ink()))
                .child(p.note(help)),
        )
        .child(control)
}

fn harnesses(d: &SetupState, p: &Paint) -> El {
    let mut card = p.card().key("harnesses").gap(0.0).py(4.0);
    for (i, kind) in Harness::ALL.into_iter().enumerate() {
        if i > 0 {
            card = card.child(p.separator());
        }
        let found = d
            .detections
            .as_ref()
            .and_then(|v| v.iter().find(|x| x.kind == kind));
        card = card.child(harness_row(
            p,
            kind,
            d.draft.enabled(kind),
            found,
            d.detections.is_some(),
            &d.draft.roots_for(kind),
        ));
    }
    col().gap(12.0).child(card).child(p.note(
        "Each harness's files are copied into the raw archive exactly as they are and never \
         edited. Untick a harness to skip it.",
    ))
}

fn harness_row(
    p: &Paint,
    kind: Harness,
    on: bool,
    found: Option<&Detection>,
    scanned: bool,
    roots: &[std::path::PathBuf],
) -> El {
    let where_ = roots
        .iter()
        .map(|r| tilde(r))
        .collect::<Vec<_>>()
        .join(", ");
    let status = match found {
        Some(f) if f.found => text(format!(
            "{} · {}",
            human_bytes(f.bytes),
            count(f.files, "file")
        ))
        .font(p.num())
        .color(p.ink()),
        Some(_) => text("not found").font(p.text()).color(p.faint()),
        None if scanned => text("not found").font(p.text()).color(p.faint()),
        None => text("looking…").font(p.text()).color(p.faint()),
    };
    let mut right = row().gap(10.0).center_y().child(status.key("found"));
    if !kind.has_parser() {
        right = right.child(pill(p, "archived, no parser", p.k.c.warning).key("no-parser"));
    }
    let present = found.is_some_and(|f| f.found);
    row()
        .key(format!("harness-{}", kind.id()))
        .w_full()
        .h(52.0)
        .px(4.0)
        .gap(14.0)
        .center_y()
        .child(
            Switch::new(on)
                .label(kind.label())
                .hide_label()
                .control_size(ControlSize::Small)
                .on_toggle(move |s: &mut State| s.setup.toggle(kind))
                .build(&p.k)
                .key("switch"),
        )
        .child(dot(if present { p.good() } else { p.off() }, 8.0))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .child(text(kind.label()).font(p.k.ty.ui_medium).color(if on {
                    p.ink()
                } else {
                    p.muted()
                }))
                .child(
                    text(where_)
                        .font(p.k.ty.small.mono().lh(15.0))
                        .color(p.faint())
                        .truncate(),
                ),
        )
        .child(right)
}

fn home(s: &State, p: &Paint) -> El {
    let layout = [
        ("config.toml", "what this setup writes"),
        (
            "raw/",
            "every harness file exactly as captured, never edited",
        ),
        (
            "sessions/",
            "each session's facts, events, findings and card",
        ),
        ("index/", "the search index"),
        ("log/", "the read log: every read of session text"),
        ("reveals/", "reveal requests waiting for you"),
        (
            "keys/",
            "the key that fingerprints findings, and the backup key",
        ),
    ];
    let mut tree = col().key("layout").gap(6.0);
    for (dir, what) in layout {
        tree = tree.child(
            row()
                .gap(12.0)
                .child(text(dir).font(p.mono()).color(p.ink()).w(110.0))
                .child(text(what).font(p.text()).color(p.muted())),
        );
    }
    p.card()
        .key("home")
        .gap(16.0)
        .child(
            col()
                .gap(6.0)
                .child(text("Home folder").font(p.k.ty.ui_medium).color(p.ink()))
                .child(
                    row()
                        .key("path")
                        .w_full()
                        .h(36.0)
                        .px(12.0)
                        .center_y()
                        .radius(8.0)
                        .fill(p.t.control_track)
                        .child(
                            text(tilde(&s.home.root))
                                .key("home-path")
                                .font(p.mono())
                                .color(p.ink())
                                .truncate(),
                        ),
                )
                .child(p.note(
                    "Everything in it is readable by you alone. To keep the archive somewhere \
                     else, start DISTILL with DISTILL_HOME set to that folder; the schedule uses \
                     the same folder.",
                )),
        )
        .child(p.separator())
        .child(tree)
}

/// What the providers step shows for each provider, as `distill providers` lists it.
fn provider_label(pr: &Provider) -> String {
    format!(
        "{} {} {}",
        pr.name,
        match pr.kind {
            ProviderKind::Local => "local",
            ProviderKind::Remote => "remote",
        },
        if pr.trusted { "trusted" } else { "not trusted" }
    )
}

/// The local runtime's state, worded as `distill providers` words it.
fn runtime_lines(state: Option<&RuntimeState>, is_ollama: bool) -> Vec<(String, String)> {
    match state {
        None => vec![(
            if is_ollama {
                "Asking Ollama…".into()
            } else {
                "Asking local server…".into()
            },
            String::new(),
        )],
        Some(RuntimeState::NotInstalled) => vec![(
            if is_ollama {
                "Ollama is not installed on this machine".into()
            } else {
                "not installed on this machine".into()
            },
            String::new(),
        )],
        Some(RuntimeState::NotRunning) => vec![(
            if is_ollama {
                "Ollama is installed but not running (start the Ollama app or `ollama serve`)"
                    .into()
            } else {
                "configured local server is not running".into()
            },
            String::new(),
        )],
        Some(RuntimeState::Running(models)) if models.is_empty() => vec![(
            if is_ollama {
                "running, with no models installed".into()
            } else {
                "running, with no models available".into()
            },
            String::new(),
        )],
        Some(RuntimeState::Running(models)) => models
            .iter()
            .map(|m| {
                (
                    m.name.clone(),
                    match m.stored {
                        Stored::Here => {
                            if is_ollama {
                                "stored on this machine".to_string()
                            } else {
                                "available on this machine".to_string()
                            }
                        }
                        Stored::Cloud => format!("served from a cloud (reads as {OLLAMA_CLOUD})"),
                    },
                )
            })
            .collect(),
    }
}

/// How a service is shown: its common name when it has one.
fn service_name(name: &str) -> &str {
    SERVICES
        .iter()
        .find(|(id, _)| *id == name)
        .map_or(name, |(_, shown)| shown)
}

/// A service's trust switch, with its state in words.
fn trust_switch(p: &Paint, name: &str, trusted: bool, toggle: impl Fn(&mut State) + 'static) -> El {
    row()
        .gap(8.0)
        .center_y()
        .child(
            text(if trusted { "Trusted" } else { "Not trusted" })
                .font(p.text())
                .color(if trusted { p.ink() } else { p.muted() }),
        )
        .child(
            Switch::new(trusted)
                .label(format!("Trust {name}"))
                .hide_label()
                .control_size(ControlSize::Small)
                .on_toggle(toggle)
                .build(&p.k)
                .key("switch"),
        )
}

/// A service's row: its shown name, the provider name agents pass, and `control`.
fn service_row(p: &Paint, key: String, label: String, name: &str, control: El) -> El {
    let shown = service_name(name);
    let mut title = row().gap(8.0).center_y().child(
        text(shown.to_string())
            .font(p.k.ty.ui_medium)
            .color(p.ink()),
    );
    if shown != name {
        title = title.child(text(name.to_string()).font(p.mono()).color(p.faint()));
    }
    row()
        .key(key)
        .label(label)
        .w_full()
        .py(10.0)
        .px(4.0)
        .gap(16.0)
        .center_y()
        .child(col().grow(1.0).shrink().child(title))
        .child(control)
}

fn providers(d: &SetupState, p: &Paint) -> El {
    let trust = Trust::new(&d.draft);
    let show_ollama = d.ollama_visible(&trust);
    let mut here = p.section("this-machine", "This machine", None).gap(0.0);
    let mut services = p.section("services", "Providers", None).gap(0.0);
    let mut local_listed = 0;
    let mut listed = 0;
    for pr in trust.providers() {
        if !show_ollama && (pr.name == OLLAMA || pr.name == OLLAMA_CLOUD) {
            continue;
        }
        match pr.kind {
            ProviderKind::Local => {
                if local_listed > 0 {
                    here = here.child(p.separator());
                }
                local_listed += 1;
                let mut title = row().gap(8.0).center_y().child(
                    text(match pr.name.as_str() {
                        OLLAMA => "Ollama",
                        LOCAL => "Local programs",
                        other => other,
                    })
                    .font(p.k.ty.ui_medium)
                    .color(p.ink()),
                );
                if pr.name == LOCAL {
                    title = title.child(text(LOCAL).font(p.mono()).color(p.faint()));
                }
                let mut about = col().gap(2.0).grow(1.0).shrink().child(title);
                if pr.name == OLLAMA {
                    for (name, where_) in runtime_lines(d.runtime.as_ref(), true) {
                        about = about.child(
                            row()
                                .gap(10.0)
                                .child(text(name).font(p.mono()).color(p.muted()))
                                .child(text(where_).font(p.caption()).color(p.faint())),
                        );
                    }
                } else if let Some((active_name, active_state)) = &d.active_runtime
                    && active_name.eq_ignore_ascii_case(&pr.name)
                {
                    for (name, where_) in runtime_lines(Some(active_state), false) {
                        about = about.child(
                            row()
                                .gap(10.0)
                                .child(text(name).font(p.mono()).color(p.muted()))
                                .child(text(where_).font(p.caption()).color(p.faint())),
                        );
                    }
                } else if pr.name == LOCAL {
                    about = about.child(
                        text("Local scripts and tools on this machine")
                            .font(p.caption())
                            .color(p.faint()),
                    );
                }
                here = here.child(
                    row()
                        .key(format!("provider-{}", pr.name))
                        .label(provider_label(pr))
                        .w_full()
                        .py(8.0)
                        .px(4.0)
                        .gap(16.0)
                        .center_y()
                        .child(about)
                        .child(pill(p, "Always trusted", p.k.c.success).key("trust")),
                );
            }
            ProviderKind::Remote => {
                let name = pr.name.clone();
                let trusted = pr.trusted;
                let control = trust_switch(p, service_name(&pr.name), trusted, move |s| {
                    s.setup.set_trusted(&name, !trusted)
                });
                services = services.child(if listed == 0 {
                    el_spacer()
                } else {
                    p.separator()
                });
                listed += 1;
                services = services.child(service_row(
                    p,
                    format!("provider-{}", pr.name),
                    provider_label(pr),
                    &pr.name,
                    control,
                ));
            }
        }
    }
    // Common services the config doesn't list yet, ready to trust.
    for (id, shown) in SERVICES {
        if (!show_ollama && id == OLLAMA_CLOUD) || trust.provider(id).is_some() {
            continue;
        }
        let control = trust_switch(p, shown, false, move |s| s.setup.trust_service(id));
        services = services.child(if listed == 0 {
            el_spacer()
        } else {
            p.separator()
        });
        listed += 1;
        services = services.child(service_row(
            p,
            format!("service-{id}"),
            format!("{id} remote not trusted"),
            id,
            control,
        ));
    }
    let field = TextInput::new(&d.provider)
        .label("Another provider")
        .placeholder("provider name passed with --provider (e.g. lmstudio or openrouter)")
        .width(None)
        .on_edit(|s: &mut State| &mut s.setup.provider)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_provider())
        .build(&p.k)
        .key("new-provider")
        .grow(1.0)
        .shrink();
    let add = Button::new("Add")
        .disabled(d.provider.text.trim().is_empty())
        .on_press(|s: &mut State| s.setup.add_provider())
        .build(&p.k)
        .key("add-provider");
    let add_local = Button::new("Add local")
        .variant(ButtonVariant::Ghost)
        .disabled(d.provider.text.trim().is_empty())
        .on_press(|s: &mut State| s.setup.add_local_provider())
        .build(&p.k)
        .key("add-local-provider");
    services = services.child(
        row()
            .w_full()
            .pt(12.0)
            .gap(8.0)
            .center_y()
            .child(field)
            .child(add)
            .child(add_local),
    );
    let mut c = col()
        .gap(16.0)
        .child(p.note(
            "Trusting a provider lets two things read your sessions: callers that run at it, \
             when they search or read through DISTILL, and DISTILL's own models when they run \
             there (the next step). Each gets every secret replaced by a placeholder, and \
             personal details as written. Anything not trusted is refused.",
        ))
        .child(here)
        .child(services);
    if let Some(e) = &d.provider_error {
        c = c.child(
            text(e.clone())
                .key("trust-error")
                .font(p.caption())
                .color(p.bad())
                .wrap(),
        );
    }
    for w in trust.warnings() {
        c = c.child(p.note(format!("Ignored: {w}")));
    }
    c.child(p.note(
        "A caller names its provider itself (`--provider`), and DISTILL cannot check it. Name a \
         provider for a caller only if every provider that caller can use is trusted.",
    ))
}

/// Space before the first row of a list, where later rows have a separator.
fn el_spacer() -> El {
    rune::el().h(4.0)
}

/// Where the card, detection, and Semantic index models run: Ollama on this machine, a local
/// OpenAI-compatible server (`[steward.local]` / `[steward.embeddings]`), or a trusted remote
/// service (`[steward.generation]`).
fn runner(d: &SetupState, p: &Paint, layer: &mut Vec<El>) -> El {
    let trust = Trust::new(&d.draft);
    let show_ollama = d.ollama_visible(&trust);
    let mut options = vec![HERE.to_string()];
    options.extend(
        trust
            .providers()
            .iter()
            .filter(|pr| pr.kind == ProviderKind::Local && pr.name != OLLAMA)
            .map(|pr| pr.name.clone()),
    );
    options.extend(
        trust
            .providers()
            .iter()
            .filter(|pr| pr.kind == ProviderKind::Remote && pr.trusted)
            .map(|pr| pr.name.clone()),
    );
    // A provider set before but no longer trusted: shown, and refused at the next tick.
    if let Some(at) = d.runs_at()
        && !options.iter().any(|o| o == at)
    {
        options.push(at.to_string());
    }
    let shown = d.runs_at().unwrap_or(HERE).to_string();
    let select = Select::new("runs-at", &options)
        .label("Run models on")
        .appearance(SelectAppearance::Field)
        .width(if p.width < 980.0 { 164.0 } else { 196.0 })
        .current(Some(&shown))
        .open(d.open == Some("runs-at"))
        .on_toggle(|s: &mut State| {
            s.setup.open = if s.setup.open == Some("runs-at") {
                None
            } else {
                Some("runs-at")
            }
        })
        .on_close(|s: &mut State| s.setup.open = None)
        .on_choose(|s: &mut State, v: &str, _: &mut Tx| {
            s.setup.run_at((v != HERE).then_some(v));
            s.setup.open = None;
        })
        .build(&p.k, layer);
    let mut card = col()
        .key("runner")
        .gap(0.0)
        .child(model_section(p, "Where models run"))
        .child(setting(
            p,
            "runs-at",
            "Cards and detail scans",
            "Choose Ollama, a local server, or a trusted remote provider.",
            select,
        ));
    let field =
        |edit: &TextEdit, label: &str, hint: &str, pick: fn(&mut State) -> &mut TextEdit| {
            TextInput::new(edit)
                .label(label)
                .placeholder(hint)
                .width(Some(if p.width < 980.0 { 207.0 } else { 280.0 }))
                .on_edit(pick)
                .build(&p.k)
        };
    if let Some(g) = &d.draft.steward.generation {
        let at = g.provider.as_str();
        card = card
            .child(p.separator())
            .child(setting(
                p,
                "base-url",
                "Address",
                "The provider's HTTPS API address, with its version path.",
                field(&d.base_url, "Address", "https://…/v1", |s| {
                    &mut s.setup.base_url
                }),
            ))
            .child(p.separator())
            .child(setting(
                p,
                "key-file",
                "API key file",
                "A file holding the key on its first line, readable by you alone.",
                field(&d.key_file, "API key file", "/path/to/key", |s| {
                    &mut s.setup.key_file
                }),
            ));
        let status = match (&d.remote_models, d.checking) {
            (_, true) => text(format!("Asking {at}…")).color(p.muted()),
            (Some(Ok(m)), _) if m.is_empty() => {
                text(format!("{at} lists no models")).color(p.warn())
            }
            (Some(Ok(m)), _) => {
                text(format!("{at} serves {}", count(m.len() as u64, "model"))).color(p.good())
            }
            (Some(Err(e)), _) => text(e.clone()).color(p.bad()),
            (None, _) => text("Check lists the models it serves.").color(p.muted()),
        };
        let check = Button::new("Check")
            .disabled(
                d.checking
                    || d.base_url.text.trim().is_empty()
                    || d.key_file.text.trim().is_empty(),
            )
            .on_press(check_service)
            .build(&p.k)
            .key("check");
        card = card.child(
            row()
                .key("service-status")
                .w_full()
                .py(12.0)
                .gap(12.0)
                .center_y()
                .child(check)
                .child(status.font(p.caption()).wrap().shrink()),
        );
    } else if let Some(l) = &d.draft.steward.local
        && !is_ollama(&l.provider)
    {
        let at = l.provider.as_str();
        card = card
            .child(p.separator())
            .child(setting(
                p,
                "local-base-url",
                "Local server address",
                "Loopback HTTP OpenAI-compatible address, with its version path.",
                field(
                    &d.local_base_url,
                    "Local server address",
                    "http://127.0.0.1:1234/v1",
                    |s| &mut s.setup.local_base_url,
                ),
            ))
            .child(p.separator())
            .child(setting(
                p,
                "local-key-file",
                "API key file (optional)",
                "Optional file holding a bearer token on its first line.",
                field(
                    &d.local_key_file,
                    "API key file (optional)",
                    "/path/to/key (optional)",
                    |s| &mut s.setup.local_key_file,
                ),
            ));
        let status = match (&d.local_models_result, d.checking_local) {
            (_, true) => text(format!("Asking {at}…")).color(p.muted()),
            (Some(Ok(m)), _) if m.is_empty() => {
                text(format!("{at} lists no models")).color(p.warn())
            }
            (Some(Ok(m)), _) => {
                text(format!("{at} serves {}", count(m.len() as u64, "model"))).color(p.good())
            }
            (Some(Err(e)), _) => text(e.clone()).color(p.bad()),
            (None, _) => text("Check lists the models this local server serves.").color(p.muted()),
        };
        let check = Button::new("Check")
            .disabled(d.checking_local || d.local_base_url.text.trim().is_empty())
            .on_press(check_local)
            .build(&p.k)
            .key("check-local");
        card = card.child(
            row()
                .key("local-service-status")
                .w_full()
                .py(12.0)
                .gap(12.0)
                .center_y()
                .child(check)
                .child(status.font(p.caption()).wrap().shrink()),
        );
    }

    // Optional separate local runtime for the semantic index (`[steward.embeddings]`).
    let mut emb_options = vec![SAME_LOCAL.to_string()];
    if show_ollama || d.draft.steward.local.is_some() {
        emb_options.push(OLLAMA.to_string());
    }
    emb_options.extend(
        trust
            .providers()
            .iter()
            .filter(|pr| pr.kind == ProviderKind::Local && pr.name != OLLAMA)
            .map(|pr| pr.name.clone()),
    );
    if let Some(at) = d.embeddings_at()
        && !emb_options.iter().any(|o| o == at)
    {
        emb_options.push(at.to_string());
    }
    let emb_shown = d.embeddings_at().unwrap_or(SAME_LOCAL).to_string();
    let emb_select = Select::new("embeddings-at", &emb_options)
        .label("Semantic index on")
        .appearance(SelectAppearance::Field)
        .width(if p.width < 980.0 { 164.0 } else { 196.0 })
        .current(Some(&emb_shown))
        .open(d.open == Some("embeddings-at"))
        .on_toggle(|s: &mut State| {
            s.setup.open = if s.setup.open == Some("embeddings-at") {
                None
            } else {
                Some("embeddings-at")
            }
        })
        .on_close(|s: &mut State| s.setup.open = None)
        .on_choose(|s: &mut State, v: &str, _: &mut Tx| {
            s.setup.set_embeddings_at((v != SAME_LOCAL).then_some(v));
            s.setup.open = None;
        })
        .build(&p.k, layer);
    card = card.child(p.separator()).child(setting(
        p,
        "embeddings-at",
        "Embeddings",
        "Search by meaning always runs on this machine.",
        emb_select,
    ));
    if let Some(e) = &d.draft.steward.embeddings
        && !is_ollama(&e.provider)
    {
        let at = e.provider.as_str();
        card = card
            .child(p.separator())
            .child(setting(
                p,
                "emb-base-url",
                "Embedding server address",
                "Loopback HTTP OpenAI-compatible address for embeddings.",
                field(
                    &d.emb_base_url,
                    "Embedding server address",
                    "http://127.0.0.1:8081/v1",
                    |s| &mut s.setup.emb_base_url,
                ),
            ))
            .child(p.separator())
            .child(setting(
                p,
                "emb-key-file",
                "Embedding API key file (optional)",
                "Optional file holding a bearer token on its first line.",
                field(
                    &d.emb_key_file,
                    "Embedding API key file (optional)",
                    "/path/to/key (optional)",
                    |s| &mut s.setup.emb_key_file,
                ),
            ));
        let status = match (&d.emb_models_result, d.checking_emb) {
            (_, true) => text(format!("Asking {at}…")).color(p.muted()),
            (Some(Ok(m)), _) if m.is_empty() => {
                text(format!("{at} lists no models")).color(p.warn())
            }
            (Some(Ok(m)), _) => {
                text(format!("{at} serves {}", count(m.len() as u64, "model"))).color(p.good())
            }
            (Some(Err(e)), _) => text(e.clone()).color(p.bad()),
            (None, _) => {
                text("Check lists the models this embedding server serves.").color(p.muted())
            }
        };
        let check = Button::new("Check")
            .disabled(d.checking_emb || d.emb_base_url.text.trim().is_empty())
            .on_press(check_embeddings)
            .build(&p.k)
            .key("check-embeddings");
        card = card.child(
            row()
                .key("emb-service-status")
                .w_full()
                .py(12.0)
                .gap(12.0)
                .center_y()
                .child(check)
                .child(status.font(p.caption()).wrap().shrink()),
        );
    }
    card
}

fn model_section(p: &Paint, label: &str) -> El {
    text(label.to_uppercase())
        .font(p.caption().tracking(1.0))
        .color(p.muted())
}

fn models(d: &SetupState, p: &Paint, layer: &mut Vec<El>) -> El {
    let local_list = d.local_models();
    let emb_list = d.embedding_models();
    let served = if d.runs_remotely() {
        d.remote_models
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .cloned()
            .unwrap_or_default()
    } else {
        local_list.clone()
    };
    let mut card = col()
        .key("models")
        .gap(0.0)
        .child(model_section(p, "Model selection"));
    for (i, (key, name, help, unset)) in MODELS.into_iter().enumerate() {
        if i > 0 {
            card = card.child(p.separator());
        }
        let current = match key {
            "card-model" => d.draft.steward.card_model.clone(),
            "embedding-model" => d.draft.steward.embedding_model.clone(),
            _ => d.draft.steward.detail_model.clone(),
        };
        let mut options = vec![unset.to_string()];
        // Embeddings always run on this machine (configured local runtime or Ollama).
        options.extend(
            (if key == "embedding-model" {
                &emb_list
            } else {
                &served
            })
            .iter()
            .cloned(),
        );
        // A model set before but not offered now (the runtime stopped, or the model removed).
        if let Some(m) = &current
            && !options.contains(m)
        {
            options.push(m.clone());
        }
        let shown = current.clone().unwrap_or_else(|| unset.to_string());
        let select = Select::new(key, &options)
            .label(name)
            .appearance(SelectAppearance::Field)
            .width(if p.width < 980.0 { 164.0 } else { 196.0 })
            .current(Some(&shown))
            .open(d.open == Some(key))
            .on_toggle(move |s: &mut State| {
                s.setup.open = if s.setup.open == Some(key) {
                    None
                } else {
                    Some(key)
                }
            })
            .on_close(|s: &mut State| s.setup.open = None)
            .on_choose(move |s: &mut State, v: &str, _: &mut Tx| {
                *s.setup.model(key) = (v != unset).then(|| v.to_string());
                s.setup.open = None;
            })
            .build(&p.k, layer);
        card = card.child(setting(p, key, name, help, select));
    }
    let note = if let Some(l) = &d.draft.steward.local
        && !is_ollama(&l.provider)
    {
        match &d.local_models_result {
            Some(Ok(m)) if m.is_empty() => format!("{} listed no models.", l.provider),
            Some(Ok(m)) => format!("Available from {}: {}.", l.provider, m.join(", ")),
            Some(Err(e)) => e.clone(),
            None => format!(
                "Enter {}'s loopback address and press Check to list its models.",
                l.provider
            ),
        }
    } else {
        let probed = d.probed_local_models();
        match &d.runtime {
            Some(RuntimeState::Running(_)) if probed.is_empty() => {
                "Ollama has no models stored on this machine: pull one (`ollama pull <model>`), \
                 then open Setup again."
                    .to_string()
            }
            Some(RuntimeState::Running(_)) => format!(
                "Stored on this machine: {}. Models Ollama serves from a cloud are not offered.",
                probed.join(", ")
            ),
            Some(RuntimeState::NotRunning) => {
                "Ollama is installed but not running: start it, then open Setup again.".to_string()
            }
            Some(RuntimeState::NotInstalled) => {
                "Ollama is not installed. You can pick a local OpenAI-compatible server above, or \
                 skip models: capture, findings and word search work without one."
                    .to_string()
            }
            None => "Asking Ollama for its models…".to_string(),
        }
    };
    let per_tick = d.draft.steward.sessions_per_tick;
    let labels: Vec<String> = PER_TICK.iter().map(|n| n.to_string()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let pace = SegmentedControl::new(&labels, PER_TICK.iter().position(|n| *n == per_tick))
        .label("Sessions per tick")
        .width(Some(if p.width < 980.0 { 164.0 } else { 196.0 }))
        .on_pick(|s: &mut State, i, _: &mut Tx| {
            s.setup.draft.steward.sessions_per_tick = PER_TICK[i]
        })
        .build(&p.k);
    let budget = schedule::interval_minutes(&d.draft) / 2;
    let help = format!(
        "How many sessions the card and detail scan steps take per tick, newest first. More \
         catches up sooner and sends more to the models; either way the model steps stop after \
         {budget} minutes, half the schedule's interval. The semantic index runs on this machine \
         and takes every waiting session in that time."
    );
    let pace_note = if PER_TICK.contains(&per_tick) {
        "Applies to cards and detail scans, newest first.".to_owned()
    } else {
        format!("Applies to cards and detail scans, newest first. Now {per_tick}.")
    };
    let pace_card = card
        .child(p.separator())
        .child(setting(p, "per-run", "Sessions per tick", &pace_note, pace))
        .child(p.separator());
    // What leaves this machine, said where the choice is made (issue #163).
    let leaves = if let Some(g) = &d.draft.steward.generation {
        format!(
            "Each tick sends the text of up to {per_tick} sessions to {} for cards, and up \
             to {per_tick} for the detail scan. Secrets are replaced with placeholders; \
             personal details are not.",
            g.provider
        )
    } else if let Some(l) = &d.draft.steward.local
        && !is_ollama(&l.provider)
    {
        format!(
            "Cards, the detail scan and the semantic index run locally on {}: no session text \
             leaves this machine.",
            l.provider
        )
    } else {
        "Cards, the detail scan and the semantic index run in Ollama on this machine: no \
         session text leaves it."
            .to_string()
    };
    col()
        .gap(12.0)
        .child(runner(d, p, layer))
        .child(pace_card)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(p.icon(
                    "lock",
                    15.0,
                    if d.runs_remotely() { p.warn() } else { p.brand },
                ))
                .child(
                    text(leaves)
                        .key("leaves")
                        .font(p.caption())
                        .color(if d.runs_remotely() { p.warn() } else { p.brand })
                        .wrap()
                        .shrink(),
                ),
        )
        .child(p.note(help).key("model-pace-note"))
        .child(p.note(note).key("models-note"))
        .child(p.note(
            "A model that is not set means its step is skipped; the detail scan falls back to \
             the card model. The semantic index always runs on this machine (Ollama or a local \
             OpenAI-compatible server).",
        ))
}

fn list_of(
    p: &Paint,
    key: &str,
    items: &[String],
    empty: &str,
    remove: fn(&mut State, usize),
) -> El {
    let mut list = col().key(key).role("list").gap(0.0);
    if items.is_empty() {
        list = list.child(p.empty("none", empty));
    }
    let prefix = key.trim_end_matches('s');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            list = list.child(p.separator());
        }
        list = list.child(
            row()
                .key(format!("{prefix}-{i}"))
                .h(38.0)
                .gap(12.0)
                .center_y()
                .child(
                    text(item.clone())
                        .font(p.mono())
                        .color(p.ink())
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(
                    Button::new("Remove")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut State| remove(s, i))
                        .build(&p.k)
                        .key("remove"),
                ),
        );
    }
    list
}

fn privacy(d: &SetupState, p: &Paint) -> El {
    let term = TextInput::new(&d.term)
        .label("Personal terms")
        .placeholder("a name, a client, a place")
        .width(None)
        .on_edit(|s: &mut State| &mut s.setup.term)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_term())
        .build(&p.k)
        .grow(1.0)
        .shrink();
    let add_term = Button::new("Add")
        .disabled(d.term.text.trim().is_empty())
        .on_press(|s: &mut State| s.setup.add_term())
        .build(&p.k)
        .key("add-term");
    let exclude = TextInput::new(&d.exclude)
        .label("Folder to never archive")
        .placeholder("/path/to/a/project")
        .width(None)
        .on_edit(|s: &mut State| &mut s.setup.exclude)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_exclude())
        .build(&p.k)
        .grow(1.0)
        .shrink();
    let add_exclude = Button::new("Add")
        .disabled(d.exclude.text.trim().is_empty())
        .on_press(|s: &mut State| s.setup.add_exclude())
        .build(&p.k)
        .key("add-exclude");
    let st = &d.draft.steward;
    let detection = match st.detail_model.as_ref().or(st.card_model.as_ref()) {
        Some(m) => pill(p, &format!("Patterns and {m}"), p.k.c.success),
        None => pill(p, "Patterns only", p.k.c.warning),
    };
    let automatic = p
        .section("automatic", "Found automatically", None)
        .gap(0.0)
        .child(setting(
            p,
            "secrets",
            "Secrets",
            "API keys, tokens and passwords, by pattern. Always on.",
            pill(p, "Always on", p.k.c.success),
        ))
        .child(p.separator())
        .child(setting(
            p,
            "details",
            "Personal details",
            "Email addresses, hosts, your username and common name and address shapes, by \
             pattern. The detail scan's model (Models step) also finds names, addresses, phone \
             numbers and companies that no pattern can.",
            detection.key("detection"),
        ))
        .child(p.note(
            "In this app both are blurred until you click them. A trusted provider gets each \
             secret as a placeholder and personal details as written.",
        ));
    col()
        .gap(16.0)
        .child(automatic)
        .child(
            p.section("personal-terms", "Personal terms", None)
                .child(p.note(
                    "Names and words to treat as personal details even when nothing above \
                     catches them: clients, people, places. Matched as whole words, whatever \
                     their case.",
                ))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(term)
                        .child(add_term),
                )
                .child(list_of(
                    p,
                    "terms",
                    &d.draft.privacy.personal_terms,
                    "No personal terms yet.",
                    |s, i| {
                        let t = &mut s.setup.draft.privacy.personal_terms;
                        if i < t.len() {
                            t.remove(i);
                        }
                    },
                )),
        )
        .child(
            p.section("excluded", "Never archive", None)
                .child(p.note(
                    "Sessions that worked inside one of these folders are skipped before \
                     anything is copied.",
                ))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(exclude)
                        .child(add_exclude),
                )
                .child(list_of(
                    p,
                    "excludes",
                    &d.draft.privacy.exclude_paths,
                    "Nothing excluded.",
                    |s, i| {
                        let t = &mut s.setup.draft.privacy.exclude_paths;
                        if i < t.len() {
                            t.remove(i);
                        }
                    },
                )),
        )
}

fn backups(s: &State, p: &Paint) -> El {
    let d = &s.setup;
    let mut targets = p.section("backup-targets", "Backup targets", None).gap(0.0);
    if d.draft.backups.is_empty() {
        targets = targets.child(p.empty("none", "No backup target yet."));
    }
    for (i, t) in d.draft.backups.iter().enumerate() {
        if i > 0 {
            targets = targets.child(p.separator());
        }
        targets = targets.child(backup_row(d, p, i, t));
    }
    let name = TextInput::new(&d.backup_name)
        .label("Name")
        .placeholder("a name, like drive")
        .width(Some(160.0))
        .on_edit(|s: &mut State| &mut s.setup.backup_name)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_backup())
        .build(&p.k)
        .key("backup-name");
    let folder = TextInput::new(&d.backup_path)
        .label("Folder")
        .placeholder("/Volumes/Backup")
        .width(None)
        .on_edit(|s: &mut State| &mut s.setup.backup_path)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_backup())
        .build(&p.k)
        .key("backup-path")
        .grow(1.0)
        .shrink();
    let add = Button::new("Add")
        .disabled(d.backup_name.text.trim().is_empty() || d.backup_path.text.trim().is_empty())
        .on_press(|s: &mut State| s.setup.add_backup())
        .build(&p.k)
        .key("add-backup");
    if let Some(places) = d.places.as_ref().filter(|p| !p.is_empty()) {
        targets = targets.child(found(d, p, places));
    }
    targets = targets.child(
        row()
            .w_full()
            .pt(12.0)
            .gap(8.0)
            .center_y()
            .child(name)
            .child(folder)
            .child(add),
    );
    if let Some(e) = &d.backup_error {
        targets = targets.child(
            text(e.clone())
                .key("backup-error")
                .font(p.caption())
                .color(p.bad())
                .wrap(),
        );
    }
    col()
        .gap(16.0)
        .child(p.note(
            "The raw archive is the one part of DISTILL that can't be rebuilt. A backup copies it, \
             with your settings and logs, to folders you choose: an external drive, a mounted \
             share, or a cloud folder that syncs (Google Drive, iCloud, Dropbox). Everything is \
             encrypted on this machine first, so the folder, and the cloud behind it, only ever \
             sees scrambled files.",
        ))
        .child(targets)
        .child(backup_key_section(d, p))
        .child(
            p.note(match d.draft.backups.len() {
                0 => "Without a backup target, DISTILL keeps one copy of the archive: this one.",
                _ => {
                    "Finish makes the first backup to each target; after that every scheduled \
                     tick keeps it current."
                }
            })
            .key("backups-next"),
        )
}

/// The drives and cloud folders found on this machine, one press each to add as a backup folder.
fn found(d: &SetupState, p: &Paint, places: &[Place]) -> El {
    let mut chips = row().key("places").w_full().gap(8.0).flex_wrap();
    for (i, place) in places.iter().enumerate() {
        let added = d
            .draft
            .backups
            .iter()
            .any(|t| t.path.as_deref() == Some(place.path.as_path()));
        let label = match (added, place.cloud) {
            (true, _) => format!("{} · added", place.name),
            (false, true) => format!("{} · cloud folder", place.name),
            (false, false) => format!("{} · drive", place.name),
        };
        chips = chips.child(
            Button::new(label)
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(added)
                .on_press(move |s: &mut State| s.setup.add_place(i))
                .build(&p.k)
                .key(format!("place-{i}")),
        );
    }
    col()
        .key("found")
        .w_full()
        .pt(12.0)
        .gap(8.0)
        .child(p.note("Found on this machine: press one to add it, or type a folder below."))
        .child(chips)
}

fn backup_row(d: &SetupState, p: &Paint, i: usize, t: &distill_core::config::BackupTarget) -> El {
    let name = t.name.clone();
    let testing = d.testing.contains(&t.name);
    let test = Button::new(if testing { "Testing…" } else { "Test" })
        .control_size(ControlSize::Small)
        .disabled(testing)
        .on_press(move |s: &mut State| test_backup(s, name.clone()))
        .build(&p.k)
        .key("test");
    let remove = Button::new("Remove")
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .on_press(move |s: &mut State| s.setup.remove_backup(i))
        .build(&p.k)
        .key("remove");
    let place = t.path.as_deref().map_or(String::new(), tilde);
    let mut about = col()
        .gap(2.0)
        .grow(1.0)
        .shrink()
        .child(text(t.name.clone()).font(p.k.ty.ui_medium).color(p.ink()))
        .child(text(place).font(p.mono()).color(p.muted()).truncate());
    if let Some(r) = d.tests.get(&t.name) {
        let (line, color) = match r {
            Ok(m) => (m.clone(), p.good()),
            Err(e) => (e.clone(), p.bad()),
        };
        about = about.child(
            text(line)
                .key("tested")
                .font(p.caption())
                .color(color)
                .wrap(),
        );
    }
    // A folder a sync app uploads: Verify sees only the copy here.
    if t.path.as_deref().is_some_and(backup::synced) {
        about = about.child(
            p.note("Verify checks the copy on this machine; your sync app uploads it.")
                .key("synced"),
        );
    }
    row()
        .key(format!("backup-{i}"))
        .w_full()
        .py(10.0)
        .px(4.0)
        .gap(12.0)
        .center_y()
        .child(about)
        .child(row().gap(6.0).child(test).child(remove))
}

/// The linked machines this primary machine pulls from: add one by name, SSH host and, when
/// `distill` isn't on the PATH SSH gives it, the command there; check it, or remove it.
fn machines_step(d: &SetupState, p: &Paint) -> El {
    let mut list = p
        .section("linked-machines", "Linked machines", None)
        .gap(0.0);
    if d.draft.machines.is_empty() {
        list = list.child(p.empty("none", "No linked machine yet."));
    }
    for (i, m) in d.draft.machines.iter().enumerate() {
        if i > 0 {
            list = list.child(p.separator());
        }
        list = list.child(machine_row(d, p, i, m));
    }
    let name = TextInput::new(&d.machine_name)
        .label("Name")
        .placeholder("its name, like nas")
        .width(Some(160.0))
        .on_edit(|s: &mut State| &mut s.setup.machine_name)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_machine())
        .build(&p.k)
        .key("machine-name");
    let host = TextInput::new(&d.machine_host)
        .label("SSH host")
        .placeholder("me@nas, or a Host in ~/.ssh/config")
        .width(None)
        .on_edit(|s: &mut State| &mut s.setup.machine_host)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_machine())
        .build(&p.k)
        .key("machine-host")
        .grow(1.0)
        .shrink();
    let command = TextInput::new(&d.machine_command)
        .label("Command on the linked machine")
        .placeholder("distill, on its PATH")
        .width(Some(160.0))
        .on_edit(|s: &mut State| &mut s.setup.machine_command)
        .on_submit(|s: &mut State, _: &mut Tx| s.setup.add_machine())
        .build(&p.k)
        .key("machine-command");
    let add = Button::new("Add")
        .disabled(d.machine_name.text.trim().is_empty() || d.machine_host.text.trim().is_empty())
        .on_press(|s: &mut State| s.setup.add_machine())
        .build(&p.k)
        .key("add-machine");
    list = list.child(
        row()
            .w_full()
            .pt(12.0)
            .gap(8.0)
            .center_y()
            .child(name)
            .child(host)
            .child(command)
            .child(add),
    );
    if let Some(e) = &d.machine_error {
        list = list.child(
            text(e.clone())
                .key("machine-error")
                .font(p.caption())
                .color(p.bad())
                .wrap(),
        );
    }
    col()
        .gap(16.0)
        .child(p.note(
            "Sessions on another machine can be archived here too. That machine runs DISTILL as \
             a linked machine (`distill init --linked <name>`), which only captures; this primary \
             machine pulls its new captures over SSH on every tick, and keeps them as that \
             machine's. Neither side opens a port.",
        ))
        .child(list)
        .child(p.note(
            "SSH never asks for a password here: this primary machine's key must be in the \
             linked machine's authorized_keys (limited to the capture export, as docs/machines.md \
             shows), and the linked machine in known_hosts. Check connects as a pull does and \
             takes nothing; Finish saves the list.",
        ))
}

fn machine_row(d: &SetupState, p: &Paint, i: usize, m: &MachineConfig) -> El {
    let checking = d.checking_machines.iter().any(|(_, c)| c == m);
    let checked = m.clone();
    let check = Button::new(if checking { "Checking…" } else { "Check" })
        .control_size(ControlSize::Small)
        .disabled(checking)
        .on_press(move |s: &mut State| check_machine(s, checked.clone()))
        .build(&p.k)
        .key("check");
    let remove = Button::new("Remove")
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .on_press(move |s: &mut State| s.setup.remove_machine(i))
        .build(&p.k)
        .key("remove");
    let mut about = col()
        .gap(2.0)
        .grow(1.0)
        .shrink()
        .child(text(m.name.clone()).font(p.k.ty.ui_medium).color(p.ink()))
        .child(
            text(m.host.clone())
                .key("host")
                .font(p.mono())
                .color(p.muted())
                .truncate(),
        );
    if let Some(c) = &m.command {
        // A line of its own, so a long host doesn't hide it.
        about = about.child(
            text(c.clone())
                .key("command")
                .font(p.mono())
                .color(p.muted())
                .truncate(),
        );
    }
    if let Some(r) = d.checks.get(&m.name) {
        let (line, color) = match r {
            Ok(said) => (said.clone(), p.good()),
            Err(e) => (e.clone(), p.bad()),
        };
        about = about.child(
            text(line)
                .key("checked")
                .font(p.caption())
                .color(color)
                .wrap(),
        );
    }
    row()
        .key(format!("machine-{i}"))
        .w_full()
        .py(10.0)
        .px(4.0)
        .gap(12.0)
        .center_y()
        .child(about)
        .child(row().gap(6.0).child(check).child(remove))
}

/// The backup key: make it, or show it to copy and keep.
fn backup_key_section(d: &SetupState, p: &Paint) -> El {
    let mut c = p.section("backup-key", "Backup key", None);
    match (d.has_key, &d.key_text) {
        (None, _) => c = c.child(p.note("Looking for the backup key…")),
        (Some(false), _) => {
            c = c
                .child(p.note(
                    "Every backup is locked with this home's backup key. Making it saves the key \
                     on this machine, in keys/backup.key, and shows it here so you can keep a copy \
                     somewhere else.",
                ))
                .child(
                    row().child(
                        Button::new(if d.key_busy {
                            "Making…"
                        } else {
                            "Make the backup key"
                        })
                        .variant(ButtonVariant::Submit)
                        .disabled(d.key_busy)
                        .on_press(make_key)
                        .build(&p.k)
                        .key("make-key"),
                    ),
                );
        }
        (Some(true), None) if d.confirm_new_key => {
            c = c
                .child(p.note(
                    "A new key replaces this one, and every backup target starts over: its next \
                     backup copies everything again, locked with the new key. What the targets \
                     hold now stays, and only the old key opens it, so keep the old key's copy \
                     for as long as you may want those backups.",
                ))
                .child(
                    row()
                        .gap(6.0)
                        .child(
                            Button::new(if d.key_busy {
                                "Making…"
                            } else {
                                "Make the new key"
                            })
                            .variant(ButtonVariant::Warning)
                            .disabled(d.key_busy)
                            .on_press(new_key)
                            .build(&p.k)
                            .key("confirm-new-key"),
                        )
                        .child(
                            Button::new("Cancel")
                                .variant(ButtonVariant::Ghost)
                                .disabled(d.key_busy)
                                .on_press(|s: &mut State| s.setup.confirm_new_key = false)
                                .build(&p.k)
                                .key("cancel-new-key"),
                        ),
                );
        }
        (Some(true), None) => {
            c = c
                .child(p.note(if d.new_key_unseen {
                    "A new backup key was made, and the backups under way are locked with it. \
                     Show it and keep a copy beside the old one."
                } else {
                    "This home has a backup key, in keys/backup.key. Keep a copy of it somewhere \
                     other than this machine: without one, a lost disk means lost backups."
                }))
                .child(
                    row()
                        .gap(6.0)
                        .child(
                            Button::new(if d.key_busy {
                                "Reading…"
                            } else {
                                "Show backup key"
                            })
                            .disabled(d.key_busy)
                            .on_press(show_key)
                            .build(&p.k)
                            .key("show-key"),
                        )
                        .child(
                            Button::new("Make a new key…")
                                .variant(ButtonVariant::Ghost)
                                .disabled(d.key_busy)
                                .on_press(|s: &mut State| s.setup.confirm_new_key = true)
                                .build(&p.k)
                                .key("new-key"),
                        ),
                );
        }
        (Some(true), Some(key)) => {
            let copy = Button::new(if d.copied { "Copied" } else { "Copy" })
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut State, tx: &mut Tx| {
                    if let Some(k) = &s.setup.key_text {
                        let _ = tx.copy_secret(k.clone(), COPY_FOR);
                        s.setup.copied = true;
                    }
                })
                .build(&p.k)
                .key("copy-key");
            let hide = Button::new("Hide")
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.setup.hide_key())
                .build(&p.k)
                .key("hide-key");
            c = c
                .child(
                    row()
                        .key("backup-key-box")
                        .w_full()
                        .px(12.0)
                        .py(10.0)
                        .gap(12.0)
                        .center_y()
                        .radius(8.0)
                        .fill(p.t.control_track)
                        .child(
                            text(key.clone())
                                .key("backup-key-text")
                                .font(p.mono())
                                .color(p.ink())
                                .wrap()
                                .grow(1.0)
                                .shrink(),
                        )
                        .child(row().gap(6.0).child(copy).child(hide)),
                )
                .child(p.note(if d.new_key {
                    "This is the new backup key: keep it beside the old one, in a password \
                     manager or on paper. The backups starting now are locked with it. A copy \
                     leaves the clipboard after two minutes."
                } else {
                    "Keep it in a password manager or on paper. Without it or this machine's \
                     copy, no one can open the backups, you included. A copy leaves the \
                     clipboard after two minutes."
                }));
        }
    }
    if let Some(e) = &d.key_error {
        c = c.child(
            text(e.clone())
                .key("key-error")
                .font(p.caption())
                .color(p.bad())
                .wrap(),
        );
    }
    c
}

fn schedule_step(s: &State, p: &Paint) -> El {
    let c = &s.setup.draft.schedule;
    let labels: Vec<&str> = SWEEPS.iter().map(|(_, l)| *l).collect();
    let sweep = SegmentedControl::new(
        &labels,
        SWEEPS.iter().position(|(m, _)| *m == c.interval_minutes),
    )
    .label("Run every")
    .width(Some(340.0))
    .on_pick(|s: &mut State, i, _: &mut Tx| s.setup.draft.schedule.interval_minutes = SWEEPS[i].0)
    .build(&p.k);
    let installed = match s.setup.schedule_installed {
        Some(true) => "The schedule is installed. Finish installs it again with these settings.",
        Some(false) => "The schedule is not installed yet. Finish installs it.",
        None => "Checking the schedule…",
    };
    col()
        .gap(12.0)
        .child(p.card().key("schedule").gap(0.0).py(4.0).child(setting(
            p,
            "sweep",
            "Run every",
            "How often the schedule runs a tick: sweep the harnesses, then parse, scan, index \
             and organize what is new.",
            sweep,
        )))
        .child(p.note(installed).key("schedule-status"))
        .child(p.note(format!(
            "Finish writes {} and installs the schedule ({}), which runs `distill tick` every {}.",
            tilde(&s.home.config_path()),
            schedule::LABEL,
            SWEEPS
                .iter()
                .find(|(m, _)| *m == c.interval_minutes)
                .map_or(format!("{} minutes", c.interval_minutes), |(_, l)| {
                    l.replace("min", "minutes")
                })
        )))
}
