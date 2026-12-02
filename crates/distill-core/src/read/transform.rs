//! Read-time placeholder substitution and path normalization (ADR 0002, ADR 0011).
//!
//! All transformations happen on read only; stored captures, events, facts and cards never change.
//! For any string, candidate replacement spans are resolved against the original byte offsets in a
//! single pass with strict precedence:
//!
//! 1. Secret placeholders (`[secret: <kind> #<fingerprint>]`)
//! 2. Path normalization (`<project>`, then `<home>`)
//! 3. Personal-detail placeholders (`[detail: <kind> #<fingerprint>]`)
//!
//! When a higher-priority span covers only part of a lower-priority personal-detail finding, any
//! uncovered bytes of that finding still receive its placeholder so no raw fragment is left behind.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::Value;

use crate::detect::{self, Class, Detector, Kind};
use crate::findings::{self, Field, Finding, Findings, FingerprintKey};
use crate::model::{Event, SessionFacts};

/// Which detected findings are replaced by placeholders on the read path (ADR 0011).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlaceholderMode {
    /// Replace secrets only (default, ADR 0002).
    #[default]
    SecretsOnly,
    /// Replace both secrets and personal details (`--placeholders all`).
    All,
}

impl PlaceholderMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SecretsOnly => "secrets",
            Self::All => "all",
        }
    }

    pub fn includes(self, kind: Kind) -> bool {
        match self {
            Self::SecretsOnly => kind.class() == Class::Secret,
            Self::All => true,
        }
    }
}

/// One candidate replacement against original byte offsets of a string.
#[derive(Debug, Clone)]
struct Span {
    range: Range<usize>,
    replacement: String,
}

/// A normalized path prefix to match in text on read.
#[derive(Debug)]
struct PrefixRule {
    matcher: PrefixMatcher,
    replacement: &'static str,
}

#[derive(Debug)]
enum PrefixMatcher {
    /// Exact POSIX prefix (e.g. `/Users/alice/app`).
    Literal(String),
    /// Case-insensitive Windows prefix matching `/`, `\`, or JSON-escaped `\\` separators.
    WindowsRegex(Regex),
}

impl PrefixMatcher {
    fn from_prefix(prefix: &str) -> Self {
        if is_windows_path(prefix) {
            let parts: Vec<String> = prefix
                .split(['/', '\\'])
                .filter(|s| !s.is_empty())
                .map(regex::escape)
                .collect();
            let sep = r"(?:/|\\{1,2})";
            let pat = if prefix.starts_with(r"\\") {
                format!(r"(?i)\\{{2,4}}{}", parts.join(sep))
            } else {
                format!(r"(?i){}", parts.join(sep))
            };
            Self::WindowsRegex(Regex::new(&pat).expect("valid path prefix regex"))
        } else {
            Self::Literal(prefix.to_string())
        }
    }

    fn find_ranges(&self, text: &str, out: &mut Vec<Range<usize>>) {
        match self {
            Self::Literal(lit) => {
                for (start, _) in text.match_indices(lit.as_str()) {
                    let end = start + lit.len();
                    if path_boundaries_ok(text, start, end) {
                        out.push(start..end);
                    }
                }
            }
            Self::WindowsRegex(re) => {
                for m in re.find_iter(text) {
                    if path_boundaries_ok(text, m.start(), m.end()) {
                        out.push(m.range());
                    }
                }
            }
        }
    }
}

/// Deterministic read-time normalizer for a session's project root (`<project>`) and owner home
/// prefixes (`<home>`), ordered `<project>` first then `<home>` longest-first (ADR 0011).
#[derive(Debug, Default)]
pub(super) struct PathNormalizer {
    rules: Vec<PrefixRule>,
}

impl PathNormalizer {
    /// Build path normalization rules from the session's `cwd`, home-path (`Username`) findings in
    /// `events`, the owner's actual local home directory (for local sessions), and conventional
    /// `/Users/<name>` / `/home/<name>` prefixes for the owner's username. Bare filesystem roots
    /// (`/` or `C:\`) are never registered as rewrite prefixes.
    pub(super) fn of(
        facts: &SessionFacts,
        events: &[Event],
        scan: &Findings,
        owner_username: Option<&str>,
        owner_home: Option<&str>,
    ) -> Self {
        let mut rules = Vec::new();
        let mut homes: Vec<String> = Vec::new();

        if let Some(cwd) = facts.project.as_deref() {
            if let Some(proj) = clean_project_prefix(cwd) {
                if let Some(home) = extract_home_prefix(&proj) {
                    push_unique_path(&mut homes, home);
                }
                rules.push(PrefixRule {
                    matcher: PrefixMatcher::from_prefix(&proj),
                    replacement: "<project>",
                });
            } else if let Some(home) = extract_home_prefix(cwd) {
                push_unique_path(&mut homes, home);
            }
        }

        // Derive home prefixes from detected `Username` findings across the session's events.
        let by_seq: HashMap<u64, &Event> = events.iter().map(|e| (e.seq, e)).collect();
        for f in scan.findings.iter().filter(|f| f.kind == Kind::Username) {
            let Some(ev) = by_seq.get(&f.event) else {
                continue;
            };
            let slice = match &f.field {
                Field::Text => ev.text.as_deref(),
                Field::Input { path, key } => ev.input.as_ref().and_then(|input| {
                    let (k, v) = findings::at(input, path)?;
                    if *key { k } else { v.as_str() }
                }),
            };
            if let Some(text) = slice
                && let Some(home) = home_prefix_around(text, f.start, f.end)
            {
                push_unique_path(&mut homes, home);
            }
        }

        // Actual local `$HOME` (covers `/root` and relocated home directories on local sessions).
        if let Some(home_dir) = owner_home.and_then(clean_project_prefix) {
            push_unique_path(&mut homes, home_dir);
        }

        if let Some(user) = owner_username.map(str::trim).filter(|s| !s.is_empty()) {
            push_unique_path(&mut homes, format!("/Users/{user}"));
            push_unique_path(&mut homes, format!("/home/{user}"));
        }

        homes.sort_by_key(|h| std::cmp::Reverse(h.len()));
        for h in homes {
            rules.push(PrefixRule {
                matcher: PrefixMatcher::from_prefix(&h),
                replacement: "<home>",
            });
        }
        Self { rules }
    }

    pub(super) fn matches(&self, text: &str) -> bool {
        let mut buf = Vec::new();
        for rule in &self.rules {
            rule.matcher.find_ranges(text, &mut buf);
            if !buf.is_empty() {
                return true;
            }
        }
        false
    }

    fn find_spans(&self, text: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut ranges = Vec::new();
        for rule in &self.rules {
            ranges.clear();
            rule.matcher.find_ranges(text, &mut ranges);
            for range in ranges.drain(..) {
                spans.push(Span {
                    range,
                    replacement: rule.replacement.to_string(),
                });
            }
        }
        spans
    }
}

/// Session-scoped matcher for model-detected personal details, used in `PlaceholderMode::All` to
/// apply consistent fingerprinted placeholders across cards, free-text session facts, and other
/// session fields without mutating stored files (ADR 0011).
#[derive(Debug, Default)]
pub(super) struct ModelDetailMatcher {
    /// `(exact_text, placeholder)`, sorted longest-first for deterministic overlap resolution.
    entries: Vec<(String, String)>,
    /// Case-insensitive, separator-flexible (`\s`, `-`, `_`) patterns for matching standardized
    /// card tags (e.g. `ada-roe` for `Ada Roe`) while keeping the original finding's fingerprint.
    tag_rules: Vec<(Regex, String)>,
}

impl ModelDetailMatcher {
    /// Validate every model personal-detail finding against its event text and collect the
    /// distinct `(text, placeholder)` pairs for this session.
    pub(super) fn from_session(events: &[Event], scan: &Findings) -> Result<Self> {
        let by_seq: HashMap<u64, &Event> = events.iter().map(|e| (e.seq, e)).collect();
        let mut by_text: BTreeMap<String, String> = BTreeMap::new();
        for f in scan.model_findings() {
            if f.is_secret() {
                bail!("model findings cannot contain secret entries");
            }
            if f.field != Field::Text {
                bail!("model finding points outside event text");
            }
            let ev = by_seq
                .get(&f.event)
                .context("a model finding points to an event the session lacks")?;
            let text = ev
                .text
                .as_deref()
                .context("a model finding in text an event lacks")?;
            validate_range(text, f.start, f.end)?;
            let slice = &text[f.start..f.end];
            by_text
                .entry(slice.to_string())
                .or_insert_with(|| f.placeholder());
        }
        let mut entries: Vec<(String, String)> = by_text.into_iter().collect();
        entries.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        let tag_rules = entries
            .iter()
            .filter_map(|(needle, ph)| Some((tag_detail_regex(needle)?, ph.clone())))
            .collect();
        Ok(Self { entries, tag_rules })
    }

    pub(super) fn matches(&self, text: &str) -> bool {
        self.entries
            .iter()
            .any(|(needle, _)| next_whole_word_match(text, needle.as_str(), &mut 0).is_some())
            || self.matches_tag(text)
    }

    fn matches_tag(&self, text: &str) -> bool {
        self.tag_rules.iter().any(|(re, _)| {
            re.find_iter(text)
                .any(|m| findings::whole_word(text, m.start(), m.end()))
        })
    }

    fn find_spans(&self, text: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        for (needle, replacement) in &self.entries {
            let mut from = 0;
            while let Some(range) = next_whole_word_match(text, needle.as_str(), &mut from) {
                spans.push(Span {
                    range,
                    replacement: replacement.clone(),
                });
            }
        }
        spans
    }

    fn find_tag_spans(&self, text: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        for (re, replacement) in &self.tag_rules {
            for m in re.find_iter(text) {
                if findings::whole_word(text, m.start(), m.end()) {
                    spans.push(Span {
                        range: m.range(),
                        replacement: replacement.clone(),
                    });
                }
            }
        }
        spans
    }
}

/// Find the next whole-word occurrence of `needle` in `text` at or after `*from`, advancing by one
/// UTF-8 character after a boundary-rejected match so overlapping candidates (e.g. `Ada Ada`
/// inside `xAda Ada Ada`) are still inspected.
fn next_whole_word_match(
    text: &str,
    needle: &str,
    from: &mut usize,
) -> Option<std::ops::Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    while *from < text.len() {
        let rel = text[*from..].find(needle)?;
        let start = *from + rel;
        let end = start + needle.len();
        if findings::whole_word(text, start, end) {
            *from = end;
            return Some(start..end);
        }
        let step = text[start..].chars().next().map_or(1, char::len_utf8);
        *from = start + step;
    }
    None
}

/// Precompiled tag-form matchers for owner-configured `personal_terms`, built once per stream so
/// large `personal_terms` lists are not recompiled for every card tag.
#[derive(Debug, Default)]
pub(super) struct TagTermMatcher {
    rules: Vec<(Regex, String)>,
}

impl TagTermMatcher {
    pub(super) fn of(personal_terms: &[String]) -> Self {
        let mut terms: Vec<&str> = personal_terms
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect();
        terms.sort_by_key(|t| std::cmp::Reverse(t.len()));
        terms.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let rules = terms
            .into_iter()
            .filter_map(|t| Some((tag_detail_regex(t)?, t.to_string())))
            .collect();
        Self { rules }
    }

    fn find_spans(&self, text: &str, key: Option<&FingerprintKey>) -> Vec<Span> {
        let mut spans = Vec::new();
        for (re, term) in &self.rules {
            for m in re.find_iter(text) {
                if findings::whole_word(text, m.start(), m.end()) {
                    let replacement = match key {
                        Some(k) => {
                            detect::placeholder(Kind::PersonalTerm, k.fingerprint(term).short())
                        }
                        None => format!("[detail: {}]", Kind::PersonalTerm.name()),
                    };
                    spans.push(Span {
                        range: m.range(),
                        replacement,
                    });
                }
            }
        }
        spans
    }
}

/// Build a case-insensitive regex matching `needle` across whitespace, `-`, and `_` separators in
/// both its original spelling and its `tags::standard` lowercased form (so Unicode case expansions
/// such as `İpek` -> `i\u{307}pek` match standardized card tags).
fn tag_detail_regex(needle: &str) -> Option<Regex> {
    let join_parts = |s: &str| -> Option<String> {
        let parts: Vec<String> = s
            .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
            .filter(|p| !p.is_empty())
            .map(regex::escape)
            .collect();
        (!parts.is_empty()).then(|| parts.join(r"[\s_-]+"))
    };
    let orig = join_parts(needle)?;
    let std_form = crate::tags::standard(needle);
    let pat = match join_parts(&std_form) {
        Some(std_pat) if std_pat != orig => format!("(?i)(?:{orig}|{std_pat})"),
        _ => format!("(?i){orig}"),
    };
    Regex::new(&pat).ok()
}

/// Transform `events` according to `mode`, optional `paths`, optional `detector_key` (used in
/// `PlaceholderMode::All` when secrets are present to recover partially overlapping personal
/// details per ADR 0011), and optional `model_details`. Stored findings whose ranges or JSON input
/// paths do not fit `events` return an error so the read path refuses the session rather than
/// emitting unmasked data.
pub(super) fn transform_events(
    mut events: Vec<Event>,
    scan: &Findings,
    mode: PlaceholderMode,
    paths: Option<&PathNormalizer>,
    detector_key: Option<(&Detector, Option<&FingerprintKey>)>,
    model_details: Option<&ModelDetailMatcher>,
) -> Result<Vec<Event>> {
    let mut by_event: HashMap<u64, Vec<&Finding>> = HashMap::new();
    for f in scan.all().filter(|f| mode.includes(f.kind)) {
        by_event.entry(f.event).or_default().push(f);
    }

    let walk_all_strings = paths.is_some() || model_details.is_some();
    let overlap_detector = (mode == PlaceholderMode::All)
        .then_some(detector_key)
        .flatten();

    for e in &mut events {
        let mut text_findings: Vec<&Finding> = Vec::new();
        let mut input_values: Vec<&Finding> = Vec::new();
        let mut input_keys: Vec<&Finding> = Vec::new();
        for &f in by_event.get(&e.seq).into_iter().flatten() {
            match &f.field {
                Field::Text => text_findings.push(f),
                Field::Input { key: false, .. } => input_values.push(f),
                Field::Input { key: true, .. } => input_keys.push(f),
            }
        }

        if !text_findings.is_empty() || (walk_all_strings && e.text.is_some()) {
            let t = e
                .text
                .as_mut()
                .context("a finding in text an event lacks")?;
            *t = transform_event_string(t, &text_findings, paths, overlap_detector, model_details)?;
        }

        if input_values.is_empty()
            && input_keys.is_empty()
            && !(walk_all_strings && e.input.is_some())
        {
            continue;
        }
        let input = e
            .input
            .as_mut()
            .context("a finding in input an event lacks")?;
        let mut places = Places::default();
        for f in input_values {
            places.values.entry(input_path(f)).or_default().push(f);
        }
        for f in input_keys {
            places.keys.entry(input_path(f)).or_default().push(f);
        }
        let wanted = places.values.len() + places.keys.len();
        let mut at = Vec::new();
        transform_input(
            input,
            &mut at,
            &mut places,
            paths,
            overlap_detector,
            model_details,
        )?;
        // Messages name no place: a refusal is logged and goes to the reader.
        if places.placed != wanted {
            bail!("a finding in input is at no place the input has");
        }
    }
    Ok(events)
}

/// Transform free text outside stored event findings (cards, `facts.project`, `facts.git_branch`)
/// in a single pass against the original byte offsets (ADR 0011). When `key` is `None` (for
/// example listing before a home has generated a fingerprint key), detected hits use
/// `[secret: <kind>]` / `[detail: <kind>]` without a fingerprint suffix.
pub(super) fn transform_free_text(
    text: &str,
    detector: &Detector,
    key: Option<&FingerprintKey>,
    mode: PlaceholderMode,
    model_details: Option<&ModelDetailMatcher>,
    paths: Option<&PathNormalizer>,
) -> String {
    transform_free_text_with(text, detector, key, mode, model_details, paths, None, false)
}

/// Like [`transform_free_text`], tailored for card tags: in `PlaceholderMode::All`, also matches
/// lowercase/kebab/snake tag spellings (`ada-roe`, `acme-labs`) of session model details and
/// owner-configured `personal_terms`.
pub(super) fn transform_card_tag(
    tag: &str,
    detector: &Detector,
    key: Option<&FingerprintKey>,
    mode: PlaceholderMode,
    model_details: Option<&ModelDetailMatcher>,
    paths: Option<&PathNormalizer>,
    tag_terms: Option<&TagTermMatcher>,
) -> String {
    transform_free_text_with(
        tag,
        detector,
        key,
        mode,
        model_details,
        paths,
        tag_terms,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn transform_free_text_with(
    text: &str,
    detector: &Detector,
    key: Option<&FingerprintKey>,
    mode: PlaceholderMode,
    model_details: Option<&ModelDetailMatcher>,
    paths: Option<&PathNormalizer>,
    tag_terms: Option<&TagTermMatcher>,
    tag_mode: bool,
) -> String {
    let mut secrets = Vec::new();
    let mut details = Vec::new();
    for h in detector.detect(text) {
        if !mode.includes(h.kind) {
            continue;
        }
        let span = hit_span(h, key);
        if span_is_secret(&span.replacement) {
            secrets.push(span);
        } else {
            details.push(span);
        }
    }
    if mode == PlaceholderMode::All && !secrets.is_empty() {
        for h in detector.detect_personal(text) {
            details.push(hit_span(h, key));
        }
    }
    if mode == PlaceholderMode::All {
        if let Some(m) = model_details {
            details.extend(m.find_spans(text));
            if tag_mode {
                details.extend(m.find_tag_spans(text));
            }
        }
        if tag_mode && let Some(terms) = tag_terms {
            details.extend(terms.find_spans(text, key));
        }
    }
    let path_spans = paths.map(|p| p.find_spans(text)).unwrap_or_default();
    if secrets.is_empty() && path_spans.is_empty() && details.is_empty() {
        return text.to_string();
    }
    apply_spans(text, secrets, path_spans, details).expect("detected ranges fit the input text")
}

fn hit_span(h: detect::Hit, key: Option<&FingerprintKey>) -> Span {
    let replacement = match key {
        Some(k) => detect::placeholder(h.kind, k.fingerprint(&h.value).short()),
        None => {
            let tag = match h.kind.class() {
                Class::Secret => "secret",
                Class::PersonalDetail => "detail",
            };
            format!("[{tag}: {}]", h.kind.name())
        }
    };
    Span {
        range: h.range,
        replacement,
    }
}

fn span_is_secret(replacement: &str) -> bool {
    replacement.starts_with("[secret: ")
}

fn transform_event_string(
    text: &str,
    findings: &[&Finding],
    paths: Option<&PathNormalizer>,
    overlap_detector: Option<(&Detector, Option<&FingerprintKey>)>,
    model_details: Option<&ModelDetailMatcher>,
) -> Result<String> {
    let mut secrets = Vec::new();
    let mut details = Vec::new();
    for f in findings {
        validate_range(text, f.start, f.end)?;
        let span = Span {
            range: f.start..f.end,
            replacement: f.placeholder(),
        };
        if f.is_secret() {
            secrets.push(span);
        } else {
            details.push(span);
        }
    }
    if !secrets.is_empty()
        && let Some((detector, key)) = overlap_detector
    {
        for h in detector.detect_personal(text) {
            details.push(hit_span(h, key));
        }
    }
    if let Some(m) = model_details {
        details.extend(m.find_spans(text));
    }
    let path_spans = paths.map(|p| p.find_spans(text)).unwrap_or_default();
    if secrets.is_empty() && path_spans.is_empty() && details.is_empty() {
        return Ok(text.to_string());
    }
    apply_spans(text, secrets, path_spans, details)
}

/// Resolve all candidate spans against `text` in a single pass with strict precedence:
/// secrets > paths (`<project>` before `<home>`) > personal details. Any uncovered bytes of a
/// partially overlapped personal detail still receive its placeholder.
fn apply_spans(
    text: &str,
    mut secrets: Vec<Span>,
    paths: Vec<Span>,
    mut details: Vec<Span>,
) -> Result<String> {
    let mut accepted: Vec<(Range<usize>, String)> = Vec::new();
    let mut covered: Vec<Range<usize>> = Vec::new();

    // 1. Secrets (highest precedence; stored secrets must be disjoint).
    secrets.sort_by_key(|s| (s.range.start, std::cmp::Reverse(s.range.end)));
    for s in secrets {
        validate_range(text, s.range.start, s.range.end)?;
        if overlaps_any(&covered, &s.range) {
            bail!("overlapping secret findings");
        }
        insert_covered(&mut covered, s.range.clone());
        accepted.push((s.range, s.replacement));
    }

    // 2. Path normalization (`<project>` before `<home>`, preserving rule order).
    for p in paths {
        if overlaps_any(&covered, &p.range) {
            continue;
        }
        insert_covered(&mut covered, p.range.clone());
        accepted.push((p.range, p.replacement));
    }

    // 3. Personal details (any uncovered bytes still get the placeholder so no raw fragment leaks).
    details.sort_by_key(|d| (d.range.start, std::cmp::Reverse(d.range.end)));
    for d in details {
        validate_range(text, d.range.start, d.range.end)?;
        for sub in subtract_covered(d.range, &covered) {
            insert_covered(&mut covered, sub.clone());
            accepted.push((sub, d.replacement.clone()));
        }
    }

    accepted.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for (range, replacement) in accepted {
        out.push_str(&text[pos..range.start]);
        out.push_str(&replacement);
        pos = range.end;
    }
    out.push_str(&text[pos..]);
    Ok(out)
}

fn validate_range(text: &str, start: usize, end: usize) -> Result<()> {
    if start >= end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        bail!("finding range does not fit its text");
    }
    Ok(())
}

fn overlaps_any(covered: &[Range<usize>], range: &Range<usize>) -> bool {
    let idx = covered.partition_point(|r| r.end <= range.start);
    covered.get(idx).is_some_and(|r| r.start < range.end)
}

fn insert_covered(covered: &mut Vec<Range<usize>>, range: Range<usize>) {
    let idx = covered.partition_point(|r| r.start < range.start);
    covered.insert(idx, range);
}

fn subtract_covered(range: Range<usize>, covered: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut cur = range.start;
    let idx = covered.partition_point(|r| r.end <= range.start);
    for c in &covered[idx..] {
        if c.start >= range.end {
            break;
        }
        if cur < c.start {
            out.push(cur..c.start);
        }
        cur = cur.max(c.end);
        if cur >= range.end {
            break;
        }
    }
    if cur < range.end {
        out.push(cur..range.end);
    }
    out
}

/// Findings in one tool call's input, by JSON path, and how many paths were processed.
#[derive(Default)]
struct Places<'a> {
    values: BTreeMap<&'a [usize], Vec<&'a Finding>>,
    keys: BTreeMap<&'a [usize], Vec<&'a Finding>>,
    placed: usize,
}

fn transform_input(
    v: &mut Value,
    at: &mut Vec<usize>,
    places: &mut Places,
    paths: Option<&PathNormalizer>,
    overlap_detector: Option<(&Detector, Option<&FingerprintKey>)>,
    model_details: Option<&ModelDetailMatcher>,
) -> Result<()> {
    if let Some(fs) = places.values.get(at.as_slice()) {
        *v = match v {
            Value::String(s) => Value::String(transform_event_string(
                s,
                fs,
                paths,
                overlap_detector,
                model_details,
            )?),
            Value::Number(n)
                if fs.len() == 1 && fs[0].start == 0 && fs[0].end == n.to_string().len() =>
            {
                Value::String(fs[0].placeholder())
            }
            _ => bail!("a finding in input is not on what was scanned"),
        };
        places.placed += 1;
        return Ok(());
    }
    match v {
        Value::String(s) if paths.is_some() || model_details.is_some() => {
            *s = transform_event_string(s, &[], paths, overlap_detector, model_details)?;
        }
        Value::Array(a) => {
            for (i, x) in a.iter_mut().enumerate() {
                at.push(i);
                transform_input(x, at, places, paths, overlap_detector, model_details)?;
                at.pop();
            }
        }
        Value::Object(o) => {
            let mut members = Vec::with_capacity(o.len());
            for (i, (k, mut x)) in std::mem::take(o).into_iter().enumerate() {
                at.push(i);
                transform_input(&mut x, at, places, paths, overlap_detector, model_details)?;
                let renamed = match places.keys.get(at.as_slice()) {
                    Some(fs) => {
                        places.placed += 1;
                        Some(transform_event_string(
                            &k,
                            fs,
                            paths,
                            overlap_detector,
                            model_details,
                        )?)
                    }
                    None if paths.is_some() || model_details.is_some() => {
                        let next = transform_event_string(
                            &k,
                            &[],
                            paths,
                            overlap_detector,
                            model_details,
                        )?;
                        (next != k).then_some(next)
                    }
                    None => None,
                };
                at.pop();
                members.push((k, renamed, x));
            }
            // A transformed key never overwrites another member: `<key> #2`, and so on.
            let mut taken: BTreeSet<String> = members
                .iter()
                .filter(|(_, renamed, _)| renamed.is_none())
                .map(|(k, _, _)| k.clone())
                .collect();
            for (k, renamed, x) in members {
                let name = match renamed {
                    None => k,
                    Some(base) => {
                        let (mut name, mut n) = (base.clone(), 2);
                        while taken.contains(&name) {
                            name = format!("{base} #{n}");
                            n += 1;
                        }
                        taken.insert(name.clone());
                        name
                    }
                };
                o.insert(name, x);
            }
        }
        _ => {}
    }
    Ok(())
}

fn input_path(f: &Finding) -> &[usize] {
    match &f.field {
        Field::Input { path, .. } => path,
        Field::Text => &[],
    }
}

fn is_windows_path(path: &str) -> bool {
    let b = path.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || path.starts_with(r"\\")
}

/// Normalize a project root for prefix matching, returning `None` for empty strings or bare
/// filesystem roots (`/`, `\`, `C:\`, `C:/`, `C:`). Trailing backslashes are only trimmed for
/// Windows paths (or bare `\`), so a literal trailing backslash in a POSIX directory name stays
/// intact.
fn clean_project_prefix(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let trimmed = if is_windows_path(trimmed) || trimmed.starts_with('\\') {
        trimmed.trim_end_matches(['/', '\\'])
    } else {
        trimmed.trim_end_matches('/')
    };
    if trimmed.is_empty() {
        return None;
    }
    let b = trimmed.as_bytes();
    if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return None;
    }
    Some(trimmed.to_string())
}

/// Extract an owner home prefix (`/Users/<name>`, `/home/<name>`, or `<Drive>:\Users\<name>`)
/// from a path, when present.
fn extract_home_prefix(path: &str) -> Option<String> {
    let p = path.trim();
    for root in ["/Users/", "/home/"] {
        if let Some(rest) = p.strip_prefix(root) {
            let name = rest.split('/').next().unwrap_or("");
            if !name.is_empty() {
                return Some(format!("{root}{name}"));
            }
        }
    }
    let b = p.as_bytes();
    if b.len() >= 9 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/') {
        let rest_bytes = &b[3..];
        if rest_bytes.len() >= 6
            && rest_bytes[..5].eq_ignore_ascii_case(b"Users")
            && matches!(rest_bytes[5], b'\\' | b'/')
        {
            // Indices 0..9 are verified ASCII bytes (`<drive>:\Users\`), so `&p[9..]` is a valid
            // UTF-8 boundary.
            let name = p[9..].split(['\\', '/']).next().unwrap_or("");
            if !name.is_empty() {
                let drive = (b[0] as char).to_ascii_uppercase();
                return Some(format!(r"{drive}:\Users\{name}"));
            }
        }
    }
    None
}

/// Reconstruct the home prefix immediately enclosing a `Kind::Username` finding at `start..end`.
fn home_prefix_around(text: &str, start: usize, end: usize) -> Option<String> {
    if start >= end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return None;
    }
    let name = &text[start..end];
    if name.is_empty() || name.contains(['/', '\\']) {
        return None;
    }
    let before = &text[..start];
    if before.ends_with("/Users/") && left_boundary_ok(text, start - "/Users/".len()) {
        return Some(format!("/Users/{name}"));
    }
    if before.ends_with("/home/") && left_boundary_ok(text, start - "/home/".len()) {
        return Some(format!("/home/{name}"));
    }
    // Windows home prefix: `<Drive>:\Users\`, `<Drive>:/Users/`, or JSON-escaped `<Drive>:\\Users\\`.
    let stripped = before.trim_end_matches(['\\', '/']);
    let seps_after_users = before.len() - stripped.len();
    if seps_after_users == 0 || stripped.len() < 5 {
        return None;
    }
    let users_start = stripped.len() - 5;
    if !stripped.as_bytes()[users_start..].eq_ignore_ascii_case(b"Users") {
        return None;
    }
    let before_users = stripped[..users_start].trim_end_matches(['\\', '/']);
    if before_users.len() == users_start || before_users.len() < 2 {
        return None;
    }
    let b = before_users.as_bytes();
    let drive_idx = before_users.len() - 2;
    if b[drive_idx].is_ascii_alphabetic()
        && b[drive_idx + 1] == b':'
        && left_boundary_ok(text, drive_idx)
    {
        let drive = (b[drive_idx] as char).to_ascii_uppercase();
        return Some(format!(r"{drive}:\Users\{name}"));
    }
    None
}

fn push_unique_path(list: &mut Vec<String>, candidate: String) {
    let dup = if is_windows_path(&candidate) {
        list.iter().any(|x| x.eq_ignore_ascii_case(&candidate))
    } else {
        list.iter().any(|x| x == &candidate)
    };
    if !dup {
        list.push(candidate);
    }
}

fn strip_trailing_marks(s: &str) -> &str {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\p{M}+$").expect("valid mark regex"));
    match re.find(s) {
        Some(m) => &s[..m.start()],
        None => s,
    }
}

fn starts_with_mark(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\p{M}").expect("valid mark regex"))
        .is_match(s)
}

fn left_boundary_ok(text: &str, start: usize) -> bool {
    let before_str = &text[..start];
    let Some(before) = before_str.chars().next_back() else {
        return true;
    };
    if before_str.ends_with("file://") {
        return true;
    }
    // JSON-escaped whitespace (`\n`, `\r`, `\t`) immediately before a path acts as a boundary
    // while leaving the escape intact; require an odd number of backslashes so `\\n` does not.
    if matches!(before, 'n' | 'r' | 't') {
        let prefix = &before_str[..before_str.len() - 1];
        let backslashes = prefix.bytes().rev().take_while(|&b| b == b'\\').count();
        if backslashes % 2 == 1 {
            return true;
        }
    }
    // Step back over trailing combining marks / variation selectors so `cafe\u{301}/path` stays
    // rejected while `⚠️/path` (`\u{26A0}\u{FE0F}/path`) is accepted as a boundary.
    let base_str = strip_trailing_marks(before_str);
    let Some(base) = base_str.chars().next_back() else {
        return true;
    };
    !base.is_alphanumeric() && !matches!(base, '_' | '-' | '.' | '/' | '\\')
}

fn right_boundary_ok(text: &str, end: usize) -> bool {
    let rest = &text[end..];
    let mut chars = rest.chars();
    let Some(after) = chars.next() else {
        return true;
    };
    if matches!(after, '/' | '\\') {
        return true;
    }
    if after == '.' {
        return matches!(
            chars.next(),
            None | Some(' ' | '\t' | '\n' | '\r' | '"' | '\'' | '`' | ')' | ']' | '}' | ',' | ';')
        );
    }
    !after.is_alphanumeric()
        && !starts_with_mark(rest)
        && !matches!(after, '_' | '-' | '~' | '+' | '%')
}

fn path_boundaries_ok(text: &str, start: usize, end: usize) -> bool {
    left_boundary_ok(text, start) && right_boundary_ok(text, end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::{Detector, Owner};
    use crate::findings::{Findings, FingerprintKey, MadeFrom, ModelFindings, ModelMadeFrom};
    use crate::harness::Harness;
    use crate::home::Home;
    use crate::model::{Counts, EventKind, Producer, RawRef};

    fn test_key() -> (tempfile::TempDir, FingerprintKey) {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path());
        let key = FingerprintKey::open(&home).unwrap();
        (dir, key)
    }

    fn meta(cwd: Option<&str>) -> SessionFacts {
        SessionFacts {
            session_id: "s1".into(),
            harness: Harness::ClaudeCode,
            machine: None,
            harness_version: None,
            models: vec![],
            project: cwd.map(str::to_string),
            git_branch: None,
            started_at: None,
            ended_at: None,
            duration_secs: None,
            parent_session: None,
            counts: Counts::default(),
            tools: vec![],
            mirror: false,
            mirror_of: vec![],
            mirror_refs: vec![],
            mirror_unresolved: vec![],
            steward: false,
            raw: RawRef {
                origin: "/tmp/s1".into(),
                sha256: "h".into(),
                size: 0,
                attached: vec![],
            },
            parser: Producer {
                name: "test".into(),
                version: 1,
            },
        }
    }

    fn empty_scan() -> Findings {
        Findings {
            session: "claude-code/s1".into(),
            made_from: MadeFrom {
                detector: crate::detect::DETECTOR_VERSION,
                capture_hash: "h".into(),
                parser: 1,
                key: "k".into(),
                personal_terms: "t".into(),
            },
            events_sha256: Some("d".into()),
            findings: vec![],
            card: None,
            model: None,
        }
    }

    #[test]
    fn path_normalizer_prefers_project_over_home_and_respects_boundaries() {
        let facts = meta(Some("/Users/alice/work/app"));
        let norm = PathNormalizer::of(&facts, &[], &empty_scan(), Some("alice"), None);
        let det = Detector::new(&Owner {
            username: Some("alice".into()),
            terms: vec![],
        });
        let (_dir, key) = test_key();

        let text = "In /Users/alice/work/app/src/main.rs, sibling /Users/alice/work/app-2/x, \
                    unicode /Users/alice/work/appé/x, combining /Users/alice/work/app\u{0301}/x, \
                    emoji \u{26A0}\u{FE0F}/Users/alice/work/app/x, \
                    leftmark cafe\u{0301}/Users/alice/work/app/x, \
                    home /Users/alice/notes.txt, dot /Users/alice/work/app. \
                    Escaped \"ok\\n/Users/alice/work/app/lib.rs\" \
                    Skip https://example.com/Users/alice/work/app and /other/Users/alice/work/app.";
        let got = transform_free_text(
            text,
            &det,
            Some(&key),
            PlaceholderMode::All,
            None,
            Some(&norm),
        );
        assert!(got.contains("In <project>/src/main.rs,"), "{got}");
        assert!(got.contains("sibling <home>/work/app-2/x,"), "{got}");
        assert!(got.contains("unicode <home>/work/appé/x,"), "{got}");
        assert!(
            got.contains("combining <home>/work/app\u{0301}/x,"),
            "{got}"
        );
        assert!(got.contains("emoji \u{26A0}\u{FE0F}<project>/x,"), "{got}");
        assert!(
            got.contains("leftmark cafe\u{0301}/Users/[detail: username #"),
            "{got}"
        );
        assert!(got.contains("home <home>/notes.txt,"), "{got}");
        assert!(got.contains("dot <project>."), "{got}");
        assert!(got.contains(r#"Escaped "ok\n<project>/lib.rs""#), "{got}");
        assert!(
            got.contains("Skip https://example.com/Users/[detail: username #"),
            "{got}"
        );
        assert!(!got.contains("alice"), "{got}");
    }

    #[test]
    fn bare_filesystem_roots_are_not_normalized_as_project() {
        for root in ["/", "\\", "C:\\", "C:/", "C:"] {
            let facts = meta(Some(root));
            let norm = PathNormalizer::of(&facts, &[], &empty_scan(), None, None);
            assert!(!norm.matches("a/b/c and C:\\Windows"), "root={root}");
        }
    }

    #[test]
    fn single_pass_precedence_secret_over_path_over_partial_detail() {
        let (_dir, key) = test_key();
        let secret = format!("{}{}", "sk-ant-", "api03-1111222233334444555566667777");
        let cwd = format!("/Users/alice/{secret}/app");
        let facts = meta(Some(&cwd));
        let norm = PathNormalizer::of(&facts, &[], &empty_scan(), Some("alice"), None);
        let det = Detector::new(&Owner {
            username: Some("alice".into()),
            terms: vec!["Users/alice/secret-client".into()],
        });

        // Secret inside project path stays a secret placeholder; <home> still normalizes cleanly.
        let got_secret = transform_free_text(
            &cwd,
            &det,
            Some(&key),
            PlaceholderMode::All,
            None,
            Some(&norm),
        );
        assert!(
            got_secret.starts_with("<home>/[secret: anthropic_key #"),
            "{got_secret}"
        );
        assert!(got_secret.ends_with("]/app"), "{got_secret}");
        assert!(!got_secret.contains(&secret), "{got_secret}");

        // Personal detail partially overlapped by `<home>` has its uncovered tail replaced too.
        let got_partial = transform_free_text(
            "open /Users/alice/secret-client/plan.md",
            &det,
            Some(&key),
            PlaceholderMode::All,
            None,
            Some(&norm),
        );
        assert!(
            got_partial.starts_with("open <home>[detail: personal_term #"),
            "{got_partial}"
        );
        assert!(got_partial.ends_with("]/plan.md"), "{got_partial}");
        assert!(!got_partial.contains("secret-client"), "{got_partial}");
        assert!(!got_partial.contains("alice"), "{got_partial}");

        // Secret overlapping an email still masks uncovered email bytes in `PlaceholderMode::All`.
        let openai = format!("{}{}", "sk-proj-", "999988887777666655554444");
        let email_with_secret = format!("riley.person+{openai}@example.org");
        let got_email = transform_free_text(
            &email_with_secret,
            &det,
            Some(&key),
            PlaceholderMode::All,
            None,
            None,
        );
        assert!(got_email.contains("[secret: openai_key #"), "{got_email}");
        assert!(got_email.contains("[detail: email #"), "{got_email}");
        assert!(!got_email.contains("riley.person"), "{got_email}");
        assert!(!got_email.contains("example.org"), "{got_email}");
        assert!(!got_email.contains(&openai), "{got_email}");
    }

    #[test]
    fn windows_paths_normalize_across_slash_and_json_escape_forms_and_utf8() {
        let facts = meta(Some(r"C:\Users\alice\repo"));
        let norm = PathNormalizer::of(&facts, &[], &empty_scan(), None, None);
        let det = Detector::default();
        let text = r#"a=C:\Users\alice\repo\src b=c:/users/alice/repo/lib c="C:\\Users\\alice\\notes.txt""#;
        let got = transform_free_text(
            text,
            &det,
            None,
            PlaceholderMode::SecretsOnly,
            None,
            Some(&norm),
        );
        assert_eq!(
            got,
            r#"a=<project>\src b=<project>/lib c="<home>\\notes.txt""#
        );

        // Multi-byte UTF-8 directory after Windows drive letter must never panic.
        for utf8_cwd in [r"C:\工作目录\repo", r"C:\ééé\private-project"] {
            let f = meta(Some(utf8_cwd));
            let n = PathNormalizer::of(&f, &[], &empty_scan(), None, None);
            assert!(n.matches(utf8_cwd), "{utf8_cwd}");
        }
        // Multi-byte UTF-8 before a `Username` span in `home_prefix_around` must never panic.
        let s = "工作\\alice";
        assert_eq!(home_prefix_around(s, s.len() - 5, s.len()), None);
    }

    #[test]
    fn custom_local_owner_home_normalizes_sibling_paths() {
        let facts = meta(Some("/root/projects/demo"));
        let norm = PathNormalizer::of(&facts, &[], &empty_scan(), Some("root"), Some("/root"));
        let det = Detector::default();
        let got = transform_free_text(
            "project=/root/projects/demo/src sibling=/root/.config/app",
            &det,
            None,
            PlaceholderMode::SecretsOnly,
            None,
            Some(&norm),
        );
        assert_eq!(got, "project=<project>/src sibling=<home>/.config/app");
    }

    #[test]
    fn model_detail_matcher_validates_bounds_and_matches_whole_word_and_kebab_tags() {
        let (_dir, key) = test_key();
        let ev = Event {
            seq: 1,
            ..Event::text(EventKind::User, "Met Ada Roe and İpek Kaya at Acme Corp.")
        };
        let ipek = "İpek Kaya";
        let ipek_start = ev.text.as_deref().unwrap().find(ipek).unwrap();
        let mut scan = empty_scan();
        scan.model = Some(ModelFindings {
            made_from: ModelMadeFrom {
                detector: crate::details::MODEL_DETECTOR_VERSION,
                model: "m".into(),
                capture_hash: "h".into(),
                parser: 1,
                key: "k".into(),
                events_sha256: Some("d".into()),
            },
            findings: vec![
                Finding {
                    event: 1,
                    field: Field::Text,
                    start: 4,
                    end: 11,
                    kind: Kind::PersonName,
                    fingerprint: key.fingerprint("Ada Roe"),
                },
                Finding {
                    event: 1,
                    field: Field::Text,
                    start: ipek_start,
                    end: ipek_start + ipek.len(),
                    kind: Kind::PersonName,
                    fingerprint: key.fingerprint(ipek),
                },
            ],
        });

        let matcher = ModelDetailMatcher::from_session(&[ev], &scan).unwrap();
        let det = Detector::default();
        let got = transform_free_text(
            "Ada Roe reviewed Ada Roebuck's PR",
            &det,
            Some(&key),
            PlaceholderMode::All,
            Some(&matcher),
            None,
        );
        assert!(got.starts_with("[detail: person_name #"), "{got}");
        assert!(got.ends_with("] reviewed Ada Roebuck's PR"), "{got}");

        let expected_ada_ph = format!(
            "[detail: person_name #{}]",
            key.fingerprint("Ada Roe").short()
        );
        let expected_ipek_ph = format!("[detail: person_name #{}]", key.fingerprint(ipek).short());
        assert_eq!(
            transform_card_tag(
                "ada-roe",
                &det,
                Some(&key),
                PlaceholderMode::All,
                Some(&matcher),
                None,
                None,
            ),
            expected_ada_ph
        );
        assert_eq!(
            transform_card_tag(
                &crate::tags::standard(ipek),
                &det,
                Some(&key),
                PlaceholderMode::All,
                Some(&matcher),
                None,
                None,
            ),
            expected_ipek_ph
        );
        assert_eq!(
            transform_card_tag(
                "ada-roebuck",
                &det,
                Some(&key),
                PlaceholderMode::All,
                Some(&matcher),
                None,
                None,
            ),
            "ada-roebuck"
        );
        let tag_terms = TagTermMatcher::of(&["Acme Labs".into()]);
        let term_tag = transform_card_tag(
            "acme-labs",
            &det,
            Some(&key),
            PlaceholderMode::All,
            Some(&matcher),
            None,
            Some(&tag_terms),
        );
        assert!(
            term_tag.starts_with("[detail: personal_term #"),
            "{term_tag}"
        );
    }

    #[test]
    fn model_detail_matcher_checks_overlapping_candidates_after_rejected_boundary() {
        let (_dir, key) = test_key();
        let events = vec![Event {
            seq: 1,
            ..Event::text(EventKind::User, "Ada Ada")
        }];
        let fp = key.fingerprint("Ada Ada");
        let mut scan = empty_scan();
        scan.model = Some(ModelFindings {
            made_from: ModelMadeFrom {
                detector: crate::details::MODEL_DETECTOR_VERSION,
                model: "m".into(),
                capture_hash: "h".into(),
                parser: 1,
                key: "k".into(),
                events_sha256: Some("d".into()),
            },
            findings: vec![Finding {
                event: 1,
                field: Field::Text,
                start: 0,
                end: "Ada Ada".len(),
                kind: Kind::PersonName,
                fingerprint: fp.clone(),
            }],
        });
        let matcher = ModelDetailMatcher::from_session(&events, &scan).unwrap();
        let det = Detector::default();
        let expected_ph = format!("[detail: person_name #{}]", fp.short());

        assert!(matcher.matches("xAda Ada Ada"));
        assert_eq!(
            transform_free_text(
                "xAda Ada Ada",
                &det,
                Some(&key),
                PlaceholderMode::All,
                Some(&matcher),
                None,
            ),
            format!("xAda {expected_ph}")
        );
        assert!(!matcher.matches("xAda Ada"));
        assert_eq!(
            transform_free_text(
                "xAda Ada",
                &det,
                Some(&key),
                PlaceholderMode::All,
                Some(&matcher),
                None,
            ),
            "xAda Ada"
        );
    }

    #[test]
    fn posix_project_root_preserves_literal_trailing_backslash() {
        assert_eq!(
            clean_project_prefix(r"/srv/repo\").as_deref(),
            Some(r"/srv/repo\")
        );
        assert_eq!(
            clean_project_prefix(r"C:\work\repo\").as_deref(),
            Some(r"C:\work\repo")
        );
        assert_eq!(clean_project_prefix(r"\"), None);
        assert_eq!(clean_project_prefix("/"), None);

        let facts = meta(Some(r"/srv/repo\"));
        let norm = PathNormalizer::of(&facts, &[], &empty_scan(), None, None);
        let det = Detector::default();
        assert_eq!(
            transform_free_text(
                "/srv/repo/file",
                &det,
                None,
                PlaceholderMode::SecretsOnly,
                None,
                Some(&norm),
            ),
            "/srv/repo/file"
        );
        assert_eq!(
            transform_free_text(
                r"/srv/repo\/file",
                &det,
                None,
                PlaceholderMode::SecretsOnly,
                None,
                Some(&norm),
            ),
            "<project>/file"
        );
    }
}
