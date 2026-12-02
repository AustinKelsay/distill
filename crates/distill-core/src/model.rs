//! The shapes every harness's sessions are turned into: events and session facts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::harness::Harness;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// System or developer instructions.
    System,
    User,
    Assistant,
    Reasoning,
    ToolCall,
    ToolResult,
}

/// Per-response token usage recorded by a harness. Fields are omitted when not recorded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<u64>,
}

impl TokenUsage {
    /// `Some(self)` when at least one token count is present, else `None`.
    pub fn non_empty(self) -> Option<Self> {
        (self.input.is_some()
            || self.output.is_some()
            || self.cache_read.is_some()
            || self.cache_write.is_some())
        .then_some(self)
    }
}

/// One event: a step of a session. Tool calls and results are kept in full, not only chat text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub kind: EventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Tool name, for tool calls (and results when the harness records it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Links a tool call to its result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// `Some(true)` on events representing a context-compaction boundary or summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<bool>,
    /// Normalized short lowercase stop/finish reason when the harness records it (e.g.
    /// `end_turn`, `tool_use`, `max_tokens`, `aborted`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// Per-response token usage when the harness records it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

impl Event {
    pub fn new(kind: EventKind) -> Self {
        Self {
            seq: 0,
            kind,
            ts: None,
            text: None,
            tool: None,
            call_id: None,
            input: None,
            is_error: None,
            model: None,
            compaction: None,
            stop_reason: None,
            usage: None,
        }
    }
    pub fn text(kind: EventKind, text: impl Into<String>) -> Self {
        let mut e = Self::new(kind);
        e.text = Some(text.into());
        e
    }
    pub fn at(mut self, ts: Option<String>) -> Self {
        self.ts = ts;
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    pub events: u64,
    pub user: u64,
    pub assistant: u64,
    pub tool_calls: u64,
    pub tool_errors: u64,
    #[serde(default)]
    pub reasoning: u64,
    #[serde(default)]
    pub bytes_user: u64,
    #[serde(default)]
    pub bytes_assistant: u64,
    #[serde(default)]
    pub bytes_reasoning: u64,
    #[serde(default)]
    pub bytes_tool_result: u64,
}

impl Counts {
    pub fn of(events: &[Event]) -> Self {
        let mut c = Counts {
            events: events.len() as u64,
            ..Default::default()
        };
        for e in events {
            let bytes = e.text.as_deref().map_or(0, str::len) as u64;
            match e.kind {
                EventKind::User => {
                    c.user += 1;
                    c.bytes_user += bytes;
                }
                EventKind::Assistant => {
                    c.assistant += 1;
                    c.bytes_assistant += bytes;
                }
                EventKind::Reasoning => {
                    c.reasoning += 1;
                    c.bytes_reasoning += bytes;
                }
                EventKind::ToolCall => c.tool_calls += 1,
                EventKind::ToolResult => {
                    if e.is_error == Some(true) {
                        c.tool_errors += 1;
                    }
                    c.bytes_tool_result += bytes;
                }
                EventKind::System => {}
            }
        }
        c
    }

    /// Total text bytes across user, assistant, reasoning and tool-result events.
    pub fn content_bytes(&self) -> u64 {
        self.bytes_user
            .saturating_add(self.bytes_assistant)
            .saturating_add(self.bytes_reasoning)
            .saturating_add(self.bytes_tool_result)
    }
}

/// Elapsed seconds between `started_at` and `ended_at` when both parse as RFC 3339 timestamps
/// and `ended_at >= started_at`.
pub fn duration_secs(started_at: Option<&str>, ended_at: Option<&str>) -> Option<u64> {
    let start = ts(started_at?)?;
    let end = ts(ended_at?)?;
    if end < start {
        return None;
    }
    u64::try_from((end - start).num_seconds()).ok()
}

/// Distinct tool names called in `events`, sorted.
pub fn tools_of(events: &[Event]) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    for e in events {
        if e.kind == EventKind::ToolCall
            && let Some(tool) = e.tool.as_deref().map(str::trim).filter(|t| !t.is_empty())
        {
            names.insert(tool.to_string());
        }
    }
    names.into_iter().collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawRef {
    pub origin: String,
    pub sha256: String,
    pub size: u64,
    /// The capture hashes of other captures whose bytes the session's events hold (OpenCode's
    /// spilled tool outputs), sorted. They are part of what the session is made from, so
    /// anything built from its events goes out of date when one arrives ([`RawRef::source`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached: Vec<String>,
}

impl RawRef {
    /// What the session's events are made from, as one hash: the capture hash, or, with
    /// attached captures, a hash of it and theirs. Findings, cards and the indexes record it, so
    /// a session whose events change without its capture changing is scanned again before
    /// anything is built from the new events.
    pub fn source(&self) -> String {
        if self.attached.is_empty() {
            return self.sha256.clone();
        }
        let mut all = self.sha256.clone();
        for h in &self.attached {
            all.push('\n');
            all.push_str(h);
        }
        crate::util::sha256_hex(all.as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Producer {
    pub name: String,
    pub version: u32,
}

/// Session facts: structured properties extracted for a session outside its events. Written
/// to `facts.json` and the session list, both rebuilt from the raw archive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionFacts {
    /// The linked machine the session was captured on (ADR 0010); none for this primary
    /// machine's own sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(alias = "source")]
    pub harness: Harness,
    pub session_id: String,
    /// The project: the folder the session worked in.
    #[serde(default, alias = "cwd", skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    /// Elapsed seconds from `started_at` to `ended_at`, when both parse and `ended_at >= started_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<String>,
    pub counts: Counts,
    /// Distinct tool names called in this session, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    pub raw: RawRef,
    #[serde(alias = "normalizer")]
    pub parser: Producer,
    /// The mark on sessions the previous build's steward ran (they worked inside the home).
    /// Kept, get no card, and are left out of search unless asked for.
    #[serde(default)]
    pub steward: bool,
    /// A copy of a session DISTILL also captures from the harness's own files (a T3 Code
    /// thread run on Codex, say). Counted as a duplicate only while its original is in the
    /// archive ([`SessionFacts::is_duplicate`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror: bool,
    /// The harnesses holding the originals of a mirror. Empty on facts written before this was
    /// recorded, which count as mirrors of any harness with sessions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirror_of: Vec<Harness>,
    /// The exact sessions a mirror copies (`harness/session id`), when the harness named them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirror_refs: Vec<String>,
    /// Harnesses of a mirror's runs that name no original; those count as copied when the
    /// harness has sessions at all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirror_unresolved: Vec<Harness>,
}

impl SessionFacts {
    /// `<harness>/<id>`, or `<machine>:<harness>/<id>` for a spoke's session (ADR 0010).
    pub fn key(&self) -> String {
        match &self.machine {
            None => format!("{}/{}", self.harness.id(), self.session_id),
            Some(m) => format!("{m}:{}/{}", self.harness.id(), self.session_id),
        }
    }

    /// A mirror whose originals are in the archive and cover it.
    pub fn is_duplicate(&self, originals: &Originals) -> bool {
        self.mirror && self.copied_in(originals)
    }

    /// Whether `originals` hold what this mirror copies. With the originals named, each must be
    /// there; otherwise their harnesses must have sessions at all. A mirror of sessions that were
    /// never captured (deleted before DISTILL ran, say) is the only copy, so it counts as a
    /// session of its own.
    fn copied_in(&self, originals: &Originals) -> bool {
        // Runs whose original isn't named count as copied when their harness has sessions.
        // Facts from before originals were recorded name none, so they check every harness.
        let unresolved = if self.mirror_refs.is_empty() && self.mirror_unresolved.is_empty() {
            &self.mirror_of
        } else {
            &self.mirror_unresolved
        };
        // A named original must also reach (nearly) as far as the mirror: T3 can carry a
        // native session on after its harness stopped being captured. Cursor dates a turn by
        // when it began and T3 by when each item finished, so a T3 thread can end a whole turn
        // after its Cursor store's last time; that pair gets a turn's worth of slack.
        let slack = |k: &String| {
            if harness_of(k) == Some("cursor") && self.harness == Harness::T3Code {
                CURSOR_TURN_SLACK
            } else {
                COVER_SLACK
            }
        };
        let covers = |k: &String| {
            originals.keys.get(k).is_some_and(|ended| {
                match (
                    ended.as_deref().and_then(ts),
                    self.ended_at.as_deref().and_then(ts),
                ) {
                    (Some(orig), Some(mirror)) => orig + slack(k) >= mirror,
                    _ => true,
                }
            })
        };
        self.mirror_refs.iter().all(covers)
            && unresolved
                .iter()
                .all(|h| originals.harnesses.contains(&(self.machine.clone(), *h)))
    }
}

/// The harness a session key names: `<harness>/…`, or `<machine>:<harness>/…`.
fn harness_of(key: &str) -> Option<&str> {
    let (front, _) = key.split_once('/')?;
    Some(front.rsplit(':').next().unwrap_or(front))
}

/// How much later a mirror may end than its original and still count as a copy of it: T3
/// records a turn a little after the harness does.
const COVER_SLACK: chrono::Duration = chrono::Duration::minutes(15);

/// The same for a T3 thread against a Cursor store, whose times mark when each turn began. A
/// store is captured hourly while its agent runs, so a thread ending later than this ran on
/// after the store stopped being captured.
const CURSOR_TURN_SLACK: chrono::Duration = chrono::Duration::hours(2);

fn ts(s: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(s).ok()
}

/// The sessions in a session list that are not mirrors, for [`SessionFacts::is_duplicate`]. Only a
/// harness's own sessions count: a mirror is never taken as proof for another mirror, since it
/// may hold less (or more) than the session it copies. When the original is gone, two copies of
/// it both stay.
#[derive(Debug, Default)]
pub struct Originals {
    /// The harnesses with sessions, on each machine.
    pub harnesses: std::collections::HashSet<(Option<String>, Harness)>,
    /// Each original's key, with when it ended.
    pub keys: std::collections::HashMap<String, Option<String>>,
}

impl Originals {
    pub fn of(metas: &[SessionFacts]) -> Self {
        let mut o = Originals::default();
        for m in metas.iter().filter(|m| !m.mirror) {
            o.harnesses.insert((m.machine.clone(), m.harness));
            o.keys.insert(m.key(), m.ended_at.clone());
        }
        o
    }
}

/// Session tree relationships derived from a session list (`sessions/index.jsonl`):
///
/// - Each session's direct resolved parent in the archive (`parent_of`, `parent_of_visible`),
///   scoped to the same machine, carrying delegated mirror links to their native sessions,
///   re-homing children of duplicate mirrors onto their canonical native original, and breaking
///   any cycle deterministically at its smallest-key member.
/// - Each session's `started_from` root (`of_session`, `started_from_visible`): the top-most
///   archived ancestor the owner started, or `None` for top-level sessions, orphans whose parent
///   is missing, and broken cycles.
/// - Each session's ordered direct children and iterative DFS-chronological descendants
///   (`descendants_of`, `descendants_matching`, `child_count`).
#[derive(Debug, Default)]
pub struct Roots {
    parent: std::collections::HashMap<String, String>,
    roots: std::collections::HashMap<String, String>,
    unknown: std::collections::HashSet<String>,
    children: std::collections::HashMap<String, Vec<String>>,
    /// Duplicate mirror key -> archived native original keys (sorted chronologically), so
    /// explicitly reading or listing a duplicate mirror still expands all of its native subtrees.
    native_of: std::collections::HashMap<String, Vec<String>>,
    /// Global chronological rank (parsed RFC 3339 instant ascending, tie-broken by key; unparsable
    /// strings after valid instants) for deterministic sibling ordering even after visibility
    /// promotion through hidden intermediate nodes.
    order: std::collections::HashMap<String, usize>,
}

impl Roots {
    pub fn of(metas: &[SessionFacts]) -> Self {
        use std::collections::{HashMap, HashSet};
        let mut by_id: HashMap<&str, Vec<&SessionFacts>> = HashMap::new();
        let mut by_key: HashMap<String, &SessionFacts> = HashMap::with_capacity(metas.len());
        for m in metas {
            by_id.entry(m.session_id.as_str()).or_default().push(m);
            by_key.insert(m.key(), m);
        }
        let parsed_ts: HashMap<&str, Option<chrono::DateTime<chrono::FixedOffset>>> = by_key
            .iter()
            .map(|(k, m)| (k.as_str(), m.started_at.as_deref().and_then(ts)))
            .collect();
        let originals = Originals::of(metas);
        let cmp_chronological = |a: &str, b: &str| {
            let pa = parsed_ts.get(a).copied().flatten();
            let pb = parsed_ts.get(b).copied().flatten();
            match (pa, pb) {
                (Some(ia), Some(ib)) => ia.cmp(&ib).then_with(|| a.cmp(b)),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => {
                    let ta = by_key.get(a).and_then(|m| m.started_at.as_deref());
                    let tb = by_key.get(b).and_then(|m| m.started_at.as_deref());
                    ta.is_none()
                        .cmp(&tb.is_none())
                        .then_with(|| ta.cmp(&tb))
                        .then_with(|| a.cmp(b))
                }
            }
        };
        // A parent is named by its key, or by its id: one of the same harness wins. Hermes keeps
        // its database's sessions as `db-<id>`, while their parents name the bare id; the
        // database's record wins over a file's.
        // Only a session of the same machine: ids are each machine's own.
        let resolve = |named: &str, harness: Harness, machine: &Option<String>| -> Option<String> {
            if let Some((front, _)) = named.split_once('/') {
                let on = front.rsplit_once(':').map(|(m, _)| m);
                return (on == machine.as_deref() && by_key.contains_key(named))
                    .then(|| named.to_string());
            }
            let db = format!("db-{named}");
            let here = |id: &str| -> Option<Vec<&SessionFacts>> {
                let found: Vec<&SessionFacts> = by_id
                    .get(id)?
                    .iter()
                    .copied()
                    .filter(|m| m.machine == *machine)
                    .collect();
                (!found.is_empty()).then_some(found)
            };
            let found = (harness == Harness::Hermes)
                .then(|| here(db.as_str()))
                .flatten()
                .or_else(|| here(named))
                .or_else(|| here(db.as_str()))?;
            found
                .iter()
                .find(|m| m.harness == harness)
                .or(found.first())
                .map(|m| m.key())
        };
        let mut parent: HashMap<String, String> = HashMap::new();
        for m in metas {
            let key = m.key();
            if let Some(p) = m
                .parent_session
                .as_deref()
                .and_then(|p| resolve(p, m.harness, &m.machine))
                .filter(|p| *p != key)
            {
                parent.insert(key, p);
            }
        }
        for m in metas.iter().filter(|m| m.mirror) {
            let Some(p) = parent.get(&m.key()).cloned() else {
                continue;
            };
            for r in &m.mirror_refs {
                if r != &p && by_key.contains_key(r) {
                    parent.entry(r.clone()).or_insert_with(|| p.clone());
                }
            }
        }
        // And a copy that names no parent of its own takes the parent of the session it copies
        // (a Hermes file of a database session).
        for m in metas
            .iter()
            .filter(|m| m.mirror && m.parent_session.is_none())
        {
            let found = m.mirror_refs.iter().find_map(|r| parent.get(r)).cloned();
            if let Some(p) = found.filter(|p| *p != m.key()) {
                parent.entry(m.key()).or_insert(p);
            }
        }
        // When a duplicate mirror has archived native originals (for example, a T3 Code thread
        // mirroring Codex/Claude sessions whose delegated tasks name the T3 thread as parent),
        // re-home its children onto its earliest native original so hiding duplicate mirrors never
        // strands delegated subtrees, while retaining all archived originals for explicit mirror
        // expansion.
        let mut native_of: HashMap<String, Vec<String>> = HashMap::new();
        for m in metas.iter().filter(|m| m.is_duplicate(&originals)) {
            let m_key = m.key();
            let mut candidates: Vec<&str> = m
                .mirror_refs
                .iter()
                .map(String::as_str)
                .filter(|r| *r != m_key && by_key.get(*r).is_some_and(|orig| !orig.mirror))
                .collect();
            candidates.sort_by(|a, b| cmp_chronological(a, b));
            candidates.dedup();
            if !candidates.is_empty() {
                native_of.insert(m_key, candidates.into_iter().map(str::to_string).collect());
            }
        }
        let mut drop_self = Vec::new();
        for (child, p) in &mut parent {
            if let Some(origs) = native_of.get(p) {
                let orig = &origs[0];
                if orig == child {
                    drop_self.push(child.clone());
                } else {
                    *p = orig.clone();
                }
            }
        }
        for k in drop_self {
            parent.remove(&k);
        }
        // A session naming a parent that isn't archived: the top of its chain is unknown, and
        // so is that of the native sessions a mirror of it names.
        let mut unknown: HashSet<String> = HashSet::new();
        for m in metas
            .iter()
            .filter(|m| m.parent_session.is_some() && !parent.contains_key(&m.key()))
        {
            unknown.insert(m.key());
            if m.mirror {
                unknown.extend(
                    m.mirror_refs
                        .iter()
                        .filter(|r| !parent.contains_key(*r))
                        .cloned(),
                );
            }
        }
        // Break any parent cycle deterministically by cutting the parent edge of its smallest-key
        // member (marking it unknown so `started_from` stays `None` while the component gets one
        // deterministic top-level root instead of disappearing from `--top-level`).
        let mut sorted_keys: Vec<String> = parent.keys().cloned().collect();
        sorted_keys.sort();
        let mut checked: HashSet<String> = HashSet::new();
        for start in sorted_keys {
            if checked.contains(&start) || !parent.contains_key(&start) {
                continue;
            }
            let mut path: Vec<String> = Vec::new();
            let mut pos: HashMap<String, usize> = HashMap::new();
            let mut at = start;
            loop {
                if checked.contains(&at) {
                    break;
                }
                if let Some(&cycle_start) = pos.get(&at) {
                    if let Some(cut) = path[cycle_start..].iter().min().cloned() {
                        parent.remove(&cut);
                        unknown.insert(cut);
                    }
                    break;
                }
                pos.insert(at.clone(), path.len());
                path.push(at.clone());
                match parent.get(&at) {
                    Some(next) => at = next.clone(),
                    None => break,
                }
            }
            checked.extend(path);
        }
        let mut roots = HashMap::new();
        for k in parent.keys() {
            let (mut at, mut seen) = (k, HashSet::new());
            while let Some(p) = parent.get(at) {
                if !seen.insert(at) {
                    break;
                }
                at = p;
            }
            if at != k && !unknown.contains(at) && !parent.contains_key(at) {
                roots.insert(k.clone(), at.clone());
            }
        }
        let mut all_keys: Vec<String> = by_key.keys().cloned().collect();
        all_keys.sort_by(|a, b| cmp_chronological(a, b));
        let order: HashMap<String, usize> = all_keys
            .into_iter()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        for (child, p) in &parent {
            children.entry(p.clone()).or_default().push(child.clone());
        }
        for kids in children.values_mut() {
            kids.sort_by_key(|k| order.get(k).copied().unwrap_or(usize::MAX));
        }
        Roots {
            parent,
            roots,
            unknown,
            children,
            native_of,
            order,
        }
    }

    /// The key of the session `key` was started from, when an agent started it.
    pub fn of_session(&self, key: &str) -> Option<&str> {
        self.roots.get(key).map(String::as_str)
    }

    /// Like [`Roots::of_session`], returning the top-most proper ancestor that satisfies
    /// `visible`, or `None` when the chain reaches an unknown/broken root or has no visible
    /// ancestor (so a session whose hidden parent is excluded is treated as its branch's root).
    pub fn started_from_visible<'a>(
        &'a self,
        key: &str,
        visible: impl Fn(&str) -> bool,
    ) -> Option<&'a str> {
        let mut at = key;
        let mut seen = std::collections::HashSet::new();
        let mut top_visible: Option<&'a str> = None;
        while let Some(p) = self.parent.get(at) {
            if !seen.insert(at) {
                return None;
            }
            let p_str = p.as_str();
            if visible(p_str) {
                top_visible = Some(p_str);
            }
            at = p_str;
        }
        if at == key || self.unknown.contains(at) {
            None
        } else {
            top_visible
        }
    }

    /// The direct resolved parent key in the archive for `key`, when present.
    pub fn parent_of(&self, key: &str) -> Option<&str> {
        self.parent.get(key).map(String::as_str)
    }

    /// The nearest proper ancestor of `key` in the archive that satisfies `visible`, skipping
    /// hidden intermediate nodes (such as excluded duplicate mirrors or steward sessions).
    pub fn parent_of_visible<'a>(
        &'a self,
        key: &str,
        visible: impl Fn(&str) -> bool,
    ) -> Option<&'a str> {
        let mut at = key;
        let mut seen = std::collections::HashSet::new();
        while let Some(p) = self.parent.get(at) {
            if !seen.insert(at) {
                return None;
            }
            let p_str = p.as_str();
            if visible(p_str) {
                return Some(p_str);
            }
            at = p_str;
        }
        None
    }

    /// Whether `key` has no resolved parent in the archive. Orphaned children whose parent is
    /// missing from the archive and the smallest-key member of a broken cycle count as top-level
    /// so `--top-level` never drops them silently.
    pub fn is_top_level(&self, key: &str) -> bool {
        !self.parent.contains_key(key)
    }

    /// Whether `key` has no proper ancestor satisfying `visible`. Under any visibility predicate,
    /// every visible session is either top-level or a descendant of a visible top-level session.
    pub fn is_top_level_visible(&self, key: &str, visible: impl Fn(&str) -> bool) -> bool {
        self.parent_of_visible(key, visible).is_none()
    }

    /// Every descendant session key under `key` in deterministic DFS chronological order
    /// (ordered by parsed RFC 3339 `started_at` ascending, tie-broken by session key), guarded
    /// against cycles.
    pub fn descendants_of(&self, key: &str) -> Vec<&str> {
        self.descendants_matching(key, |_| true)
    }

    /// Like [`Roots::descendants_of`], traversing every archived edge iteratively (so non-included
    /// intermediate nodes such as duplicate mirrors or hidden steward sessions do not hide their
    /// descendants and deep chains cannot overflow the stack), sorting each visible sibling group
    /// chronologically after visibility promotion, and resolving a requested duplicate-mirror root
    /// through all of its archived native originals so explicit mirror reads still include
    /// delegated work across provider switches.
    pub fn descendants_matching<'a>(
        &'a self,
        key: &str,
        include: impl Fn(&str) -> bool,
    ) -> Vec<&'a str> {
        let mut out = Vec::new();
        let mut visited: std::collections::HashSet<&'a str> = std::collections::HashSet::new();
        let mut stack: Vec<&'a str> = Vec::new();
        if let Some((mirror_key, origs)) = self.native_of.get_key_value(key) {
            visited.insert(mirror_key.as_str());
            let mut roots: Vec<&'a str> = Vec::with_capacity(origs.len());
            for orig in origs {
                visited.insert(orig.as_str());
                roots.push(orig.as_str());
            }
            self.push_visible_children_of(&roots, &include, &mut visited, &mut stack);
        } else if let Some((root, _)) = self.children.get_key_value(key) {
            visited.insert(root.as_str());
            self.push_visible_children_of(&[root.as_str()], &include, &mut visited, &mut stack);
        } else {
            return Vec::new();
        }
        while let Some(k) = stack.pop() {
            out.push(k);
            self.push_visible_children_of(&[k], &include, &mut visited, &mut stack);
        }
        out
    }

    fn push_visible_children_of<'a>(
        &'a self,
        parents: &[&'a str],
        include: &impl Fn(&str) -> bool,
        visited: &mut std::collections::HashSet<&'a str>,
        stack: &mut Vec<&'a str>,
    ) {
        let mut direct_visible: Vec<&'a str> = Vec::new();
        let mut hidden_queue: Vec<&'a str> = Vec::new();
        for &at in parents {
            if let Some(kids) = self.children.get(at) {
                hidden_queue.extend(kids.iter().map(String::as_str));
            }
        }
        while let Some(k) = hidden_queue.pop() {
            if !visited.insert(k) {
                continue;
            }
            if include(k) {
                direct_visible.push(k);
            } else if let Some(sub) = self.children.get(k) {
                hidden_queue.extend(sub.iter().map(String::as_str));
            }
        }
        direct_visible.sort_by_key(|k| self.order.get(*k).copied().unwrap_or(usize::MAX));
        stack.extend(direct_visible.into_iter().rev());
    }

    /// Total descendant sessions in the archive under `key` (across all levels) for which
    /// `include` returns `true`, guarded against cycles.
    pub fn child_count(&self, key: &str, include: impl Fn(&str) -> bool) -> u64 {
        self.descendants_matching(key, include).len() as u64
    }
}

/// What a parser returns before DISTILL adds raw references and ids.
#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub session_id: Option<String>,
    pub project: Option<String>,
    pub git_branch: Option<String>,
    pub models: Vec<String>,
    pub harness_version: Option<String>,
    pub parent_session: Option<String>,
    pub events: Vec<Event>,
    /// For a copy of sessions captured natively elsewhere: the harnesses holding the originals.
    pub mirror_of: Vec<Harness>,
    /// And the originals themselves (`harness/session id`), when known.
    pub mirror_refs: Vec<String>,
    /// Harnesses of runs whose original isn't known.
    pub mirror_unresolved: Vec<Harness>,
    /// Records the parser skipped because it doesn't know their type, by type name only.
    pub skipped: BTreeMap<String, Skipped>,
}

/// What a capture holds of one record type its parser doesn't know: how many records and how
/// many bytes. Never their content.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub records: u64,
    pub bytes: u64,
}

/// The longest type name kept for a skipped record.
pub const TYPE_NAME_MAX: usize = 64;

/// A record's type name as it may be stored: only `[A-Za-z0-9_.:-]`, at most
/// [`TYPE_NAME_MAX`] characters, so nothing else in the record can reach the parse step's state.
pub fn type_name(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
        .take(TYPE_NAME_MAX)
        .collect()
}

impl Parsed {
    pub fn is_mirror(&self) -> bool {
        !self.mirror_of.is_empty()
    }

    pub fn add_model(&mut self, m: &str) {
        if !m.is_empty() && !self.models.iter().any(|x| x == m) {
            self.models.push(m.to_string());
        }
    }
    /// Count a record of a type the parser doesn't know, by its type name and size. A record
    /// with no type name isn't counted.
    pub fn skip(&mut self, ty: &str, bytes: usize) {
        let name = type_name(ty);
        if name.is_empty() {
            return;
        }
        let s = self.skipped.entry(name).or_default();
        s.records += 1;
        s.bytes += bytes as u64;
    }

    /// [`Parsed::skip`] for a record held inside another (a block in a message, an item in a
    /// response), named `<within>:<type>` and sized as its JSON serializes.
    pub fn skip_in(&mut self, within: &str, ty: &str, v: &Value) {
        if type_name(ty).is_empty() {
            return;
        }
        let bytes = serde_json::to_string(v).map_or(0, |t| t.len());
        if within.is_empty() {
            self.skip(ty, bytes);
        } else {
            self.skip(&format!("{within}:{ty}"), bytes);
        }
    }

    pub fn push(&mut self, mut e: Event) {
        let empty_text = e.text.as_deref().is_none_or(|t| t.trim().is_empty());
        if empty_text
            && e.input.is_none()
            && e.tool.is_none()
            && e.kind != EventKind::ToolResult
            && e.stop_reason.is_none()
            && e.usage.is_none()
            && e.compaction != Some(true)
        {
            return;
        }
        e.seq = self.events.len() as u64;
        self.events.push(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mirror(of: &str) -> SessionFacts {
        serde_json::from_str(&format!(
            r#"{{"harness":"t3code","session_id":"t1","models":[],"counts":{{"events":0,"user":0,"assistant":0,"tool_calls":0,"tool_errors":0}},
                "raw":{{"origin":"o","sha256":"s","size":0}},"normalizer":{{"name":"t3code","version":4}},
                "mirror":true{of}}}"#
        ))
        .unwrap()
    }

    fn session(harness: &str, id: &str, extra: &str) -> SessionFacts {
        serde_json::from_str(&format!(
            r#"{{"harness":"{harness}","session_id":"{id}","models":[],"counts":{{"events":0,"user":0,"assistant":0,"tool_calls":0,"tool_errors":0}},
                "raw":{{"origin":"o","sha256":"s","size":0}},"normalizer":{{"name":"x","version":1}}{extra}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn what_a_mirror_needs_to_count_as_copied() {
        let m = mirror(r#","mirror_of":["codex"]"#);
        let mut codex = Originals::default();
        codex.harnesses.insert((None, Harness::Codex));
        assert!(m.copied_in(&codex));
        // Codex never captured: the mirror is the only copy.
        assert!(!m.copied_in(&Originals::default()));
        // Facts from before `mirror_of` was recorded count as copied.
        assert!(mirror("").copied_in(&Originals::default()));

        // Named originals must each be present; another session of the harness isn't enough.
        let exact = mirror(r#","mirror_of":["codex"],"mirror_refs":["codex/c-1"]"#);
        assert!(!exact.copied_in(&codex));
        codex.keys.insert("codex/c-1".into(), None);
        assert!(exact.copied_in(&codex));

        // A named original that's missing keeps the mirror, whatever the other runs say.
        let partial = mirror(
            r#","mirror_of":["codex"],"mirror_refs":["codex/c-2"],"mirror_unresolved":["codex"]"#,
        );
        assert!(!partial.copied_in(&codex));
        codex.keys.insert("codex/c-2".into(), None);
        assert!(partial.copied_in(&codex));
        // The unresolved run's harness must have sessions too.
        let keys_only = Originals {
            keys: codex.keys.clone(),
            ..Default::default()
        };
        assert!(!partial.copied_in(&keys_only));

        // T3 carried the session on after the original was last captured: keep the mirror.
        let mut later = mirror(r#","mirror_of":["codex"],"mirror_refs":["codex/c-1"]"#);
        later.ended_at = Some("2026-11-01T12:00:00Z".into());
        codex
            .keys
            .insert("codex/c-1".into(), Some("2026-11-01T11:00:00Z".into()));
        assert!(!later.copied_in(&codex));
        codex
            .keys
            .insert("codex/c-1".into(), Some("2026-11-01T11:59:30Z".into()));
        assert!(later.copied_in(&codex));
    }

    #[test]
    fn an_agents_session_is_started_from_the_top_of_its_chain() {
        // The owner's T3 thread delegates a task (its mirror names the Codex session that ran
        // it); that session's sub-agent has a parent of its own; a Claude sub-agent names its
        // parent by id.
        let owner = session("t3code", "t1", "");
        let task = session(
            "t3code",
            "t1-delegated-task-1",
            r#","parent_session":"t1","mirror":true,"mirror_of":["codex"],"mirror_refs":["codex/c-1"]"#,
        );
        let native = session("codex", "c-1", "");
        let sub = session("codex", "c-2", r#","parent_session":"c-1""#);
        let claude = session("claude-code", "s-1", "");
        let agent = session("claude-code", "agent-a1", r#","parent_session":"s-1""#);
        let orphan = session("claude-code", "agent-a2", r#","parent_session":"gone""#);
        let hermes = session("hermes", "db-h1", "");
        let hermes_child = session("hermes", "db-h2", r#","parent_session":"h1""#);
        // Hermes's file of h1 (a copy) names no parent; the database's record wins.
        let hermes_file = session("hermes", "h1", "");
        // A Hermes file of h2 that went on past the database's copy.
        let hermes_file_2 = session(
            "hermes",
            "h2",
            r#","mirror":true,"mirror_of":["hermes"],"mirror_refs":["hermes/db-h2"]"#,
        );
        // A chain whose top names a parent that isn't archived, and a key that isn't archived.
        let lost = session("codex", "c-3", r#","parent_session":"gone""#);
        let under_lost = session("codex", "c-4", r#","parent_session":"c-3""#);
        let wrong_harness = session("droid", "missing", "");
        let qualified = session("droid", "d-1", r#","parent_session":"claude-code/missing""#);
        // A delegated task whose parent isn't archived: its worker's sub-agent has no known top.
        let lost_task = session(
            "t3code",
            "t9-delegated-task-1",
            r#","parent_session":"t9","mirror":true,"mirror_of":["codex"],"mirror_refs":["codex/w-1"]"#,
        );
        let worker = session("codex", "w-1", "");
        let worker_sub = session("codex", "w-2", r#","parent_session":"w-1""#);
        let roots = Roots::of(&[
            owner,
            task,
            native,
            sub,
            claude,
            agent,
            orphan,
            hermes,
            hermes_child,
            hermes_file,
            hermes_file_2,
            lost,
            under_lost,
            wrong_harness,
            qualified,
            lost_task,
            worker,
            worker_sub,
        ]);
        for k in ["codex/c-4", "droid/d-1", "codex/w-2"] {
            assert_eq!(roots.of_session(k), None, "{k}");
        }
        assert_eq!(roots.of_session("hermes/db-h2"), Some("hermes/db-h1"));
        assert_eq!(roots.of_session("hermes/h2"), Some("hermes/db-h1"));
        assert_eq!(
            roots.of_session("t3code/t1-delegated-task-1"),
            Some("t3code/t1")
        );
        assert_eq!(roots.of_session("codex/c-1"), Some("t3code/t1"));
        assert_eq!(roots.of_session("codex/c-2"), Some("t3code/t1"));
        assert_eq!(
            roots.of_session("claude-code/agent-a1"),
            Some("claude-code/s-1")
        );
        // Sessions the owner started, and a parent that isn't archived, have none.
        for k in ["t3code/t1", "claude-code/s-1", "claude-code/agent-a2"] {
            assert_eq!(roots.of_session(k), None, "{k}");
        }
    }

    #[test]
    fn a_spokes_sessions_name_only_sessions_of_their_machine() {
        let on = |m: &str| format!(r#","machine":"{m}""#);
        // One session id on the hub and on a spoke; the spoke's sub-agent names it by id.
        let hub = session("claude-code", "s-1", "");
        let spoke = session("claude-code", "s-1", &on("nas"));
        let agent = session(
            "claude-code",
            "agent-a1",
            &format!(r#"{},"parent_session":"s-1""#, on("nas")),
        );
        assert_eq!(spoke.key(), "nas:claude-code/s-1");
        // A hub session naming a spoke's by its key reaches no other machine.
        let across = session("droid", "d-1", r#","parent_session":"nas:claude-code/s-1""#);
        let roots = Roots::of(&[hub.clone(), spoke, agent, across]);
        assert_eq!(
            roots.of_session("nas:claude-code/agent-a1"),
            Some("nas:claude-code/s-1")
        );
        assert_eq!(roots.of_session("droid/d-1"), None);

        // A spoke's mirror of a harness only the hub has sessions of is the only copy.
        let thread = session(
            "t3code",
            "t1",
            &format!(r#"{},"mirror":true,"mirror_of":["claude-code"]"#, on("nas")),
        );
        assert!(!thread.is_duplicate(&Originals::of(&[hub])));
        // And a Cursor original on the spoke gets a Cursor turn's slack, as one here does.
        let mut cursor = session(
            "t3code",
            "t2",
            &format!(
                r#"{},"mirror":true,"mirror_of":["cursor"],"mirror_refs":["nas:cursor/agent-1"]"#,
                on("nas")
            ),
        );
        cursor.ended_at = Some("2026-11-01T12:00:00Z".into());
        let mut store = session("cursor", "agent-1", &on("nas"));
        store.ended_at = Some("2026-11-01T11:00:00Z".into());
        assert!(cursor.is_duplicate(&Originals::of(&[store])));
    }

    #[test]
    fn only_a_harnesss_own_sessions_prove_a_copy() {
        // A Cursor agent whose store is gone: its transcript and the T3 thread that ran it.
        let transcript = session(
            "cursor",
            "transcript-agent-1",
            r#","mirror":true,"mirror_of":["cursor"],"mirror_refs":["cursor/agent-1"]"#,
        );
        let thread = session(
            "t3code",
            "t1",
            r#","mirror":true,"mirror_of":["cursor"],"mirror_refs":["cursor/agent-1"]"#,
        );
        let o = Originals::of(&[thread.clone(), transcript.clone()]);
        assert!(!transcript.is_duplicate(&o) && !thread.is_duplicate(&o));
        // With the store archived, both are copies.
        let store = session("cursor", "agent-1", r#","ended_at":"2026-11-01T10:00:00Z""#);
        let o = Originals::of(&[thread.clone(), transcript.clone(), store.clone()]);
        assert!(transcript.is_duplicate(&o) && thread.is_duplicate(&o));
        assert!(!store.is_duplicate(&o));
        // A transcript with a turn the store doesn't have (same turn clock) is kept.
        let mut ahead = transcript.clone();
        ahead.ended_at = Some("2026-11-01T11:00:00Z".into());
        assert!(!ahead.is_duplicate(&o));
        // A T3 thread may end a long turn after the store's last turn began, but not days.
        let mut long_turn = thread.clone();
        long_turn.ended_at = Some("2026-11-01T11:30:00Z".into());
        assert!(long_turn.is_duplicate(&o));
        let mut continued = thread.clone();
        continued.ended_at = Some("2026-11-03T09:00:00Z".into());
        assert!(!continued.is_duplicate(&o));
    }

    #[test]
    fn shape_facts_count_reasoning_bytes_duration_and_sorted_tools() {
        let mut call_a = Event::new(EventKind::ToolCall);
        call_a.tool = Some("Bash".into());
        let mut call_b = Event::new(EventKind::ToolCall);
        call_b.tool = Some(" Edit ".into());
        let mut call_dup = Event::new(EventKind::ToolCall);
        call_dup.tool = Some("Bash".into());
        let mut call_blank = Event::new(EventKind::ToolCall);
        call_blank.tool = Some("   ".into());
        let mut tool_err = Event::text(EventKind::ToolResult, "err!");
        tool_err.is_error = Some(true);
        tool_err.tool = Some("IgnoredResultTool".into());

        let events = vec![
            Event::text(EventKind::System, "system prompt ignored in content_bytes"),
            Event::text(EventKind::User, "hello"),
            Event::text(EventKind::Reasoning, "think"),
            Event::text(EventKind::Assistant, "world!!"),
            call_a,
            call_b,
            call_dup,
            call_blank,
            tool_err,
            Event::text(EventKind::ToolResult, "ok"),
        ];
        let c = Counts::of(&events);
        assert_eq!(c.events, 10);
        assert_eq!(c.user, 1);
        assert_eq!(c.assistant, 1);
        assert_eq!(c.reasoning, 1);
        assert_eq!(c.tool_calls, 4);
        assert_eq!(c.tool_errors, 1);
        assert_eq!(c.bytes_user, 5);
        assert_eq!(c.bytes_reasoning, 5);
        assert_eq!(c.bytes_assistant, 7);
        assert_eq!(c.bytes_tool_result, 6);
        assert_eq!(c.content_bytes(), 23);

        assert_eq!(tools_of(&events), ["Bash", "Edit"]);

        assert_eq!(
            duration_secs(Some("2026-11-01T10:00:00Z"), Some("2026-11-01T10:02:30Z")),
            Some(150)
        );
        assert_eq!(
            duration_secs(Some("2026-11-01T10:00:00Z"), Some("2026-11-01T10:00:00Z")),
            Some(0)
        );
        // Reversed (including subsecond), missing, or invalid timestamps yield None.
        assert_eq!(
            duration_secs(Some("2026-11-01T10:05:00Z"), Some("2026-11-01T10:00:00Z")),
            None
        );
        assert_eq!(
            duration_secs(
                Some("2026-11-01T10:00:00.500Z"),
                Some("2026-11-01T10:00:00.100Z")
            ),
            None
        );
        assert_eq!(duration_secs(None, Some("2026-11-01T10:00:00Z")), None);
        assert_eq!(
            duration_secs(Some("not-a-ts"), Some("2026-11-01T10:00:00Z")),
            None
        );
    }

    #[test]
    fn event_optional_seam_fields_omit_when_none_and_round_trip() {
        let plain = Event::text(EventKind::Assistant, "done");
        let v = serde_json::to_value(&plain).unwrap();
        assert!(v.get("compaction").is_none());
        assert!(v.get("stop_reason").is_none());
        assert!(v.get("usage").is_none());
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), plain);

        let mut rich = Event::text(EventKind::Assistant, "answer");
        rich.compaction = Some(true);
        rich.stop_reason = Some("end_turn".into());
        rich.usage = TokenUsage {
            input: Some(120),
            output: Some(45),
            cache_read: Some(80),
            cache_write: None,
        }
        .non_empty();
        let v = serde_json::to_value(&rich).unwrap();
        assert_eq!(v["compaction"], true);
        assert_eq!(v["stop_reason"], "end_turn");
        assert_eq!(v["usage"]["input"], 120);
        assert_eq!(v["usage"]["output"], 45);
        assert_eq!(v["usage"]["cache_read"], 80);
        assert!(v["usage"].get("cache_write").is_none());
        assert_eq!(serde_json::from_value::<Event>(v).unwrap(), rich);
        assert_eq!(TokenUsage::default().non_empty(), None);
    }

    #[test]
    fn session_trees_order_descendants_scope_machines_and_guard_cycles_and_orphans() {
        let with_start = |mut m: SessionFacts, ts: Option<&str>| {
            m.started_at = ts.map(str::to_string);
            m
        };
        // 3-level hub tree: root -> sub_late -> nested, plus earlier sibling sub_early.
        let root = with_start(
            session("claude-code", "root", ""),
            Some("2026-11-10T10:00:00Z"),
        );
        let sub_late = with_start(
            session("claude-code", "sub-late", r#","parent_session":"root""#),
            Some("2026-11-10T10:05:00Z"),
        );
        let nested = with_start(
            session("claude-code", "nested", r#","parent_session":"sub-late""#),
            Some("2026-11-10T10:06:00Z"),
        );
        let sub_early = with_start(
            session("claude-code", "sub-early", r#","parent_session":"root""#),
            Some("2026-11-10T10:01:00Z"),
        );
        let sub_no_ts = with_start(
            session("claude-code", "sub-no-ts", r#","parent_session":"root""#),
            None,
        );

        // Matching IDs on a spoke stay isolated to that spoke.
        let spoke_root = with_start(
            session("claude-code", "root", r#","machine":"laptop""#),
            Some("2026-11-10T11:00:00Z"),
        );
        let spoke_sub = with_start(
            session(
                "claude-code",
                "sub-late",
                r#","machine":"laptop","parent_session":"root""#,
            ),
            Some("2026-11-10T11:01:00Z"),
        );
        let spoke_nested = with_start(
            session(
                "claude-code",
                "nested",
                r#","machine":"laptop","parent_session":"sub-late""#,
            ),
            Some("2026-11-10T11:02:00Z"),
        );

        // Orphaned child (missing parent) and its own child.
        let orphan = with_start(
            session("claude-code", "orphan", r#","parent_session":"missing""#),
            Some("2026-11-10T12:00:00Z"),
        );
        let under_orphan = with_start(
            session(
                "claude-code",
                "under-orphan",
                r#","parent_session":"orphan""#,
            ),
            Some("2026-11-10T12:01:00Z"),
        );

        // Cycle (A -> B -> A) and self-parent (self -> self).
        let cyc_a = session("claude-code", "cyc-a", r#","parent_session":"cyc-b""#);
        let cyc_b = session("claude-code", "cyc-b", r#","parent_session":"cyc-a""#);
        let self_ref = session("claude-code", "self", r#","parent_session":"self""#);

        // Mirror with missing mirror_ref must not invent nonexistent children.
        let mirror_missing_ref = session(
            "t3code",
            "t-task",
            r#","parent_session":"claude-code/root","mirror":true,"mirror_of":["codex"],"mirror_refs":["codex/not-archived"]"#,
        );

        let metas = vec![
            root,
            sub_late,
            nested,
            sub_early,
            sub_no_ts,
            spoke_root,
            spoke_sub,
            spoke_nested,
            orphan,
            under_orphan,
            cyc_a,
            cyc_b,
            self_ref,
            mirror_missing_ref,
        ];
        let roots = Roots::of(&metas);

        // Top-level classification.
        assert!(roots.is_top_level("claude-code/root"));
        assert!(!roots.is_top_level("claude-code/sub-late"));
        assert!(!roots.is_top_level("claude-code/nested"));
        assert!(roots.is_top_level("laptop:claude-code/root"));
        assert!(!roots.is_top_level("laptop:claude-code/sub-late"));
        assert!(roots.is_top_level("claude-code/orphan"));
        assert!(!roots.is_top_level("claude-code/under-orphan"));
        assert!(roots.is_top_level("claude-code/self"));
        // Cycle (cyc-a <-> cyc-b) breaks deterministically at smallest key (`cyc-a`).
        assert!(roots.is_top_level("claude-code/cyc-a"));
        assert!(!roots.is_top_level("claude-code/cyc-b"));

        // DFS chronological ordering (timestamped ascending, timestamp-less last, no missing ref).
        assert_eq!(
            roots.descendants_of("claude-code/root"),
            vec![
                "claude-code/sub-early",
                "claude-code/sub-late",
                "claude-code/nested",
                "claude-code/sub-no-ts",
                "t3code/t-task",
            ]
        );
        assert_eq!(
            roots.descendants_of("laptop:claude-code/root"),
            vec!["laptop:claude-code/sub-late", "laptop:claude-code/nested"]
        );
        assert_eq!(roots.child_count("laptop:claude-code/root", |_| true), 2);
        assert_eq!(
            roots.descendants_of("claude-code/orphan"),
            vec!["claude-code/under-orphan"]
        );

        // Broken cycle has one deterministic root, stays acyclic, and keeps `started_from: None`.
        assert_eq!(roots.of_session("claude-code/cyc-a"), None);
        assert_eq!(roots.of_session("claude-code/cyc-b"), None);
        assert_eq!(
            roots.descendants_of("claude-code/cyc-a"),
            vec!["claude-code/cyc-b"]
        );
        assert!(roots.descendants_of("claude-code/cyc-b").is_empty());
        assert!(roots.descendants_of("claude-code/self").is_empty());
    }

    #[test]
    fn duplicate_mirror_rehoming_instant_sort_visible_promotion_and_cycle_tails() {
        let with_start = |mut m: SessionFacts, ts: Option<&str>| {
            m.started_at = ts.map(str::to_string);
            m
        };
        // Ordinary T3 delegation shape: both the owner thread and delegated task are duplicate
        // mirrors of native Codex sessions.
        let c0 = with_start(session("codex", "c-0", ""), Some("2026-11-10T10:00:00Z"));
        let t1 = with_start(
            session(
                "t3code",
                "t1",
                r#","mirror":true,"mirror_of":["codex"],"mirror_refs":["codex/c-0"]"#,
            ),
            Some("2026-11-10T10:00:00Z"),
        );
        let t1_task = with_start(
            session(
                "t3code",
                "t1-task",
                r#","parent_session":"t1","mirror":true,"mirror_of":["codex"],"mirror_refs":["codex/c-1"]"#,
            ),
            Some("2026-11-10T10:01:00Z"),
        );
        let c1 = with_start(session("codex", "c-1", ""), Some("2026-11-10T10:01:00Z"));
        let c2 = with_start(
            session("codex", "c-2", r#","parent_session":"c-1""#),
            Some("2026-11-10T10:02:00Z"),
        );

        // RFC 3339 instant ordering: `12:00:01Z` < `12:00:01.900Z` < `09:30:00-05:00` (14:30Z).
        let ts_root = with_start(
            session("claude-code", "ts-root", ""),
            Some("2026-11-10T12:00:00Z"),
        );
        let ts_frac = with_start(
            session("claude-code", "ts-a-frac", r#","parent_session":"ts-root""#),
            Some("2026-11-10T12:00:01.900Z"),
        );
        let ts_whole = with_start(
            session(
                "claude-code",
                "ts-b-whole",
                r#","parent_session":"ts-root""#,
            ),
            Some("2026-11-10T12:00:01Z"),
        );
        let ts_offset = with_start(
            session(
                "claude-code",
                "ts-c-offset",
                r#","parent_session":"ts-root""#,
            ),
            Some("2026-11-10T09:30:00-05:00"),
        );

        // Hidden steward parent with visible child and grandchild.
        let mut stew = session("claude-code", "stew-root", "");
        stew.steward = true;
        let under_stew = session(
            "claude-code",
            "under-stew",
            r#","parent_session":"stew-root""#,
        );
        let under_stew_sub = session(
            "claude-code",
            "under-stew-sub",
            r#","parent_session":"under-stew""#,
        );

        // 3-cycle with a tail whose key sorts before the cycle nodes.
        let tail = session("claude-code", "a-tail", r#","parent_session":"z-b""#);
        let za = session("claude-code", "z-a", r#","parent_session":"z-b""#);
        let zb = session("claude-code", "z-b", r#","parent_session":"z-c""#);
        let zc = session("claude-code", "z-c", r#","parent_session":"z-a""#);

        let metas = vec![
            c0,
            t1,
            t1_task,
            c1,
            c2,
            ts_root,
            ts_frac,
            ts_whole,
            ts_offset,
            stew,
            under_stew,
            under_stew_sub,
            tail,
            za,
            zb,
            zc,
        ];
        let originals = Originals::of(&metas);
        let roots = Roots::of(&metas);
        let by_key: std::collections::HashMap<String, &SessionFacts> =
            metas.iter().map(|m| (m.key(), m)).collect();
        let default_visible = |k: &str| {
            by_key
                .get(k)
                .is_some_and(|m| !m.is_duplicate(&originals) && !m.steward)
        };

        // 1. T3 duplicate mirror children re-home onto `codex/c-0`, AND explicitly expanding the
        // duplicate mirror `t3code/t1` still reaches its delegated native subtree.
        assert!(roots.is_top_level_visible("codex/c-0", default_visible));
        assert!(!roots.is_top_level_visible("codex/c-1", default_visible));
        assert!(!roots.is_top_level_visible("codex/c-2", default_visible));
        assert_eq!(
            roots.descendants_matching("codex/c-0", default_visible),
            vec!["codex/c-1", "codex/c-2"]
        );
        assert_eq!(
            roots.descendants_matching("t3code/t1", default_visible),
            vec!["codex/c-1", "codex/c-2"]
        );
        assert_eq!(roots.child_count("t3code/t1", default_visible), 2);
        assert_eq!(
            roots.descendants_matching("t3code/t1-task", default_visible),
            vec!["codex/c-2"]
        );
        assert_eq!(
            roots.parent_of_visible("codex/c-1", default_visible),
            Some("codex/c-0")
        );
        assert_eq!(
            roots.parent_of_visible("codex/c-2", default_visible),
            Some("codex/c-1")
        );
        assert_eq!(
            roots.started_from_visible("codex/c-2", default_visible),
            Some("codex/c-0")
        );

        // 2. Sibling timestamps compare parsed RFC 3339 instants, tie-breaking equal instants by
        // session key rather than raw offset spelling, and sorting promoted siblings after hiding
        // an intermediate steward node.
        assert_eq!(
            roots.descendants_of("claude-code/ts-root"),
            vec![
                "claude-code/ts-b-whole",
                "claude-code/ts-a-frac",
                "claude-code/ts-c-offset",
            ]
        );
        let eq_root = with_start(
            session("claude-code", "eq-root", ""),
            Some("2026-11-10T12:00:00Z"),
        );
        let eq_a = with_start(
            session("claude-code", "a", r#","parent_session":"eq-root""#),
            Some("2026-11-10T12:00:01Z"),
        );
        let eq_z = with_start(
            session("claude-code", "z", r#","parent_session":"eq-root""#),
            Some("2026-11-10T07:00:01-05:00"),
        );
        let mut mid_stew = with_start(
            session("claude-code", "mid-stew", r#","parent_session":"eq-root""#),
            Some("2026-11-10T12:00:00.500Z"),
        );
        mid_stew.steward = true;
        let promoted_late = with_start(
            session("claude-code", "late", r#","parent_session":"mid-stew""#),
            Some("2026-11-10T12:00:03Z"),
        );
        let direct_early = with_start(
            session("claude-code", "early", r#","parent_session":"eq-root""#),
            Some("2026-11-10T12:00:02Z"),
        );
        let eq_metas = vec![eq_root, eq_a, eq_z, mid_stew, promoted_late, direct_early];
        let eq_roots = Roots::of(&eq_metas);
        let eq_by_key: std::collections::HashMap<String, &SessionFacts> =
            eq_metas.iter().map(|m| (m.key(), m)).collect();
        assert_eq!(
            eq_roots.descendants_matching("claude-code/eq-root", |k| eq_by_key
                .get(k)
                .is_some_and(|m| !m.steward)),
            vec![
                "claude-code/a",
                "claude-code/z",
                "claude-code/early",
                "claude-code/late",
            ]
        );

        // 2b. Provider-switched duplicate mirror spanning two archived natives expands both
        // native subtrees in chronological order when read explicitly.
        let p_codex = with_start(session("codex", "p-cx", ""), Some("2026-11-10T14:00:00Z"));
        let p_claude = with_start(
            session("claude-code", "p-cl", ""),
            Some("2026-11-10T14:05:00Z"),
        );
        let p_mirror = with_start(
            session(
                "t3code",
                "p-t3",
                r#","mirror":true,"mirror_of":["codex","claude-code"],"mirror_refs":["codex/p-cx","claude-code/p-cl"]"#,
            ),
            Some("2026-11-10T14:00:00Z"),
        );
        let p_cx_kid = with_start(
            session("codex", "p-cx-kid", r#","parent_session":"p-cx""#),
            Some("2026-11-10T14:01:00Z"),
        );
        let p_cl_kid = with_start(
            session("claude-code", "p-cl-kid", r#","parent_session":"p-cl""#),
            Some("2026-11-10T14:06:00Z"),
        );
        let p_metas = vec![p_codex, p_claude, p_mirror, p_cx_kid, p_cl_kid];
        let p_orig = Originals::of(&p_metas);
        let p_roots = Roots::of(&p_metas);
        let p_by_key: std::collections::HashMap<String, &SessionFacts> =
            p_metas.iter().map(|m| (m.key(), m)).collect();
        let p_vis = |k: &str| p_by_key.get(k).is_some_and(|m| !m.is_duplicate(&p_orig));
        assert_eq!(
            p_roots.descendants_matching("t3code/p-t3", p_vis),
            vec!["codex/p-cx-kid", "claude-code/p-cl-kid"]
        );
        assert_eq!(p_roots.child_count("t3code/p-t3", p_vis), 2);

        // 3. Hidden steward parent promotes its visible child to top-level.
        assert!(roots.is_top_level_visible("claude-code/under-stew", default_visible));
        assert!(!roots.is_top_level_visible("claude-code/under-stew-sub", default_visible));
        assert_eq!(
            roots.started_from_visible("claude-code/under-stew", default_visible),
            None
        );
        assert_eq!(
            roots.started_from_visible("claude-code/under-stew-sub", default_visible),
            Some("claude-code/under-stew")
        );

        // 4. 3-cycle + tail cuts at smallest cycle member (`z-a`), never dropping `a-tail`.
        assert!(roots.is_top_level_visible("claude-code/z-a", default_visible));
        assert_eq!(
            roots.descendants_matching("claude-code/z-a", default_visible),
            vec!["claude-code/z-c", "claude-code/z-b", "claude-code/a-tail"]
        );

        // 5. Partition invariant: every visible session is a top-level root or a descendant of one.
        let mut reachable: std::collections::HashSet<String> = std::collections::HashSet::new();
        for m in &metas {
            let k = m.key();
            if default_visible(&k) && roots.is_top_level_visible(&k, default_visible) {
                reachable.insert(k.clone());
                for d in roots.descendants_matching(&k, default_visible) {
                    assert!(reachable.insert(d.to_string()), "duplicate reach: {d}");
                }
            }
        }
        for m in &metas {
            let k = m.key();
            if default_visible(&k) {
                assert!(reachable.contains(&k), "stranded visible session: {k}");
            }
        }
    }
}
