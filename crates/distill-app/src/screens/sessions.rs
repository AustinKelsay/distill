//! Sessions (#86): the owner searches and reads their own sessions. Every finding, secret or
//! personal detail, is blurred as a chip naming its kind (`cover.rs`) until clicked; a click
//! shows that one finding, and closing the session, or leaving the screen, blurs it again.
//!
//! Everything comes from core's read path as the owner: `read::list` with no words to search
//! for, `read::search` with some, and `read::read` to open a session, so each list, search and
//! open is a line in the read log. The calls run as jobs off the frame loop.

mod doc;
mod list;
mod session;

use std::collections::BTreeSet;

use distill_core::Harness;
use distill_core::cards::{Outcome, Shown};
use distill_core::findings::Finding;
use distill_core::model::SessionFacts;
use distill_core::read::{
    self, Filter, Listed, Opening, Page, Passage, Range, Read, Searched, TagCount, Tagged,
};
use distill_core::tags;
use distill_core::trust::Caller;
use rune::{El, Key, KeyEvent, TextEdit, Tx};

use crate::State;
use crate::jobs::{self, Job};
use crate::nav::{self, Screen};
use crate::ui::{Paint, parse_day};

#[cfg(test)]
pub use doc::BLOCK_LINES;
pub use doc::SessionDoc;

#[derive(Default)]
pub struct SessionsState {
    /// Words to search for; empty lists the archive newest first.
    pub query: TextEdit,
    pub filters: Filters,
    pub filters_expanded: bool,
    /// The filter menu that is open, by key.
    pub menu: Option<&'static str>,
    /// The last list or search; None until the first lands.
    pub results: Option<Results>,
    /// The filters that produced the current page, independent of draft edits.
    applied: Option<Filter>,
    pub loading: bool,
    pub error: Option<String>,
    /// Why the filters can't be used as written.
    pub filter_error: Option<String>,
    /// Bumped whenever the results change, so the virtual list asks for its rows again.
    pub version: u64,
    /// The session being read, if one is open.
    pub open: Option<Open>,
    /// Only the most recent request from another screen may open the reader.
    cross_open: u64,
    /// The tags in use on the sessions the other filters match, most used first (#157).
    pub tags: Vec<TagCount>,
    /// The filter `tags` was last asked for, without its tag.
    pub tags_for: Option<Filter>,
    /// Bumped with each ask for `tags`; only the answer to the latest lands.
    pub tags_asked: u64,
    /// Whether that answer is still to come.
    pub tags_loading: bool,
    /// Whether the list must be read again from the first page once the page being read lands:
    /// a tag edit wrote while it was loading.
    pub refresh: bool,
}

/// The filters as the owner writes them; turned into a [`Filter`] when a search runs.
#[derive(Default)]
pub struct Filters {
    pub harness: Option<Harness>,
    /// A linked machine's name, or [`distill_core::home::PRIMARY`] for the primary machine's own
    /// sessions.
    pub machine: Option<String>,
    pub model: TextEdit,
    pub project: TextEdit,
    pub since: TextEdit,
    pub until: TextEdit,
    pub tag: TextEdit,
    pub outcome: Option<Outcome>,
}

impl Filters {
    fn filter(&self) -> Result<Filter, String> {
        let words = |t: &TextEdit| Some(t.text.trim().to_string()).filter(|s| !s.is_empty());
        Ok(Filter {
            harness: self.harness,
            machine: self.machine.clone(),
            project: words(&self.project),
            model: words(&self.model),
            since: parse_day(&self.since, "from")?,
            until: parse_day(&self.until, "to")?,
            tags: self.tags(),
            outcome: self.outcome,
            ..Filter::default()
        })
    }

    /// The tags in the tag field, which holds several with spaces between them (#159): a tag
    /// as shown, in its standard form, has none.
    pub fn tags(&self) -> Vec<String> {
        self.tag
            .text
            .split_whitespace()
            .map(str::to_string)
            .collect()
    }

    fn any(&self) -> bool {
        self.harness.is_some()
            || self.machine.is_some()
            || self.outcome.is_some()
            || [
                &self.model,
                &self.project,
                &self.since,
                &self.until,
                &self.tag,
            ]
            .iter()
            .any(|t| !t.text.trim().is_empty())
    }
}

/// A page of sessions as the list shows them.
#[derive(Debug, Clone)]
pub struct Results {
    pub rows: Vec<ResultRow>,
    pub total: u64,
    pub next: Option<usize>,
    /// The words searched for, or None for the whole archive.
    pub query: Option<String>,
    /// What the owner should know about the search: meaning off, sessions not indexed yet.
    pub notes: Vec<String>,
}

/// One session in the list: a [`read::Row`] or [`read::Hit`].
#[derive(Debug, Clone)]
pub struct ResultRow {
    pub facts: SessionFacts,
    pub card: Option<Shown>,
    pub opening: Opening,
    pub opening_findings: Vec<Finding>,
    pub passage: Option<Passage>,
    /// For a search hit on a child session: the session the owner started it from.
    pub started_from: Option<SessionFacts>,
}

/// The open session.
pub struct Open {
    pub key: String,
    /// Its row in the list: the card and opening its heading shows.
    pub row: ResultRow,
    pub loaded: Loaded,
    /// The findings shown, by mark id; all others are covered.
    pub revealed: BTreeSet<String>,
    /// The screen it was opened from, when not the list: Back returns there.
    pub from: Option<Screen>,
    /// A tag the owner is adding to it (#158).
    pub new_tag: TextEdit,
    /// Why the last tag edit didn't take.
    pub tag_error: Option<String>,
    /// Whether a tag edit is being written.
    pub tagging: bool,
    find: Find,
    jump: Option<Jump>,
    event_block: Option<usize>,
    pending_scroll: bool,
}

#[derive(Default)]
struct Find {
    edit: TextEdit,
    query: String,
    hits: Vec<doc::Match>,
    current: usize,
}

struct Jump {
    event: u64,
    query: String,
}

impl Open {
    pub fn doc(&self) -> Option<&SessionDoc> {
        match &self.loaded {
            Loaded::Shown { doc, .. } => Some(doc),
            _ => None,
        }
    }

    fn start_at_event(&mut self) {
        let Some(jump) = self.jump.take() else { return };
        let Some(doc) = self.doc() else { return };
        let block = doc.event_block(jump.event);
        let hits = doc.find(&jump.query);
        self.event_block = block;
        let chosen = block.and_then(|b| {
            let doc = self.doc()?;
            hits.iter()
                .position(|hit| doc.blocks[hit.block].event == doc.blocks[b].event)
        });
        // A search passage can use individual words from a multi-word query. When the
        // whole query isn't on the target event, still land on that event.
        if let Some(current) = chosen {
            let query = jump
                .query
                .strip_prefix('#')
                .filter(|f| f.len() == 64 && f.bytes().all(|b| b.is_ascii_hexdigit()))
                .map_or_else(|| jump.query.clone(), |f| format!("#{}", &f[..8]));
            self.find = Find {
                edit: TextEdit::new(&query),
                query,
                hits,
                current,
            };
        }
        self.pending_scroll = block.is_some();
    }

    fn scroll_to_match(&self, tx: &mut Tx) {
        let key = if let Some(hit) = self.find.hits.get(self.find.current) {
            format!("block-{0}/text-{0}/reader-match", hit.block)
        } else if let Some(block) = self.event_block {
            format!("block-{block}")
        } else {
            return;
        };
        tx.scroll_center_in_instant("events", key);
    }
}

pub fn poll_jump(s: &mut State, tx: &mut Tx) -> bool {
    if s.screen == Screen::Sessions
        && let Some(o) = &mut s.sessions.open
        && std::mem::take(&mut o.pending_scroll)
    {
        o.scroll_to_match(tx);
        return true;
    }
    false
}

pub fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.screen != Screen::Sessions
        || !s.sessions.open.as_ref().is_some_and(|o| o.doc().is_some())
        || event.mods.alt
        || (cfg!(target_os = "macos") && event.mods.ctrl)
    {
        return false;
    }
    if event.is_command('f') && !event.mods.shift {
        tx.focus("session-find", true);
        true
    } else if event.is_command('g') {
        step_match(s, tx, event.mods.shift);
        true
    } else if event.key == Key::Escape
        && s.sessions
            .open
            .as_ref()
            .is_some_and(|o| o.find.edit.focused)
    {
        clear_find(s);
        true
    } else {
        false
    }
}

pub fn fixture_jump(s: &mut State, event: u64, fingerprint: &str) {
    debug_assert!(s.fixture);
    if let Some(o) = &mut s.sessions.open {
        o.from = Some(Screen::Findings);
        o.jump = Some(Jump {
            event,
            query: format!("#{fingerprint}"),
        });
        o.start_at_event();
    }
}

fn clear_find(s: &mut State) {
    if let Some(o) = &mut s.sessions.open {
        o.find = Find::default();
        o.event_block = None;
    }
}

fn step_match(s: &mut State, tx: &mut Tx, previous: bool) {
    let Some(o) = &mut s.sessions.open else {
        return;
    };
    let query = o.find.edit.text.trim();
    if query != o.find.query {
        let hits = o.doc().map(|d| d.find(query)).unwrap_or_default();
        o.find.current = if previous {
            hits.len().saturating_sub(1)
        } else {
            0
        };
        o.find.hits = hits;
        o.find.query = query.to_owned();
        o.event_block = None;
    } else {
        let len = o.find.hits.len();
        if len > 0 {
            o.find.current = if previous {
                (o.find.current + len - 1) % len
            } else {
                (o.find.current + 1) % len
            };
        }
    }
    o.scroll_to_match(tx);
}

pub enum Loaded {
    Loading,
    Refused(String),
    Failed(String),
    Shown {
        facts: Box<SessionFacts>,
        /// Events in the session.
        total: u64,
        doc: Box<SessionDoc>,
    },
}

/// Moving to the screen blurs every finding again, and loads the list when no session is open.
pub fn open(s: &mut State) {
    s.sessions.menu = None;
    // The machine filter lists the linked machines the status report names.
    if s.overview.status.is_none() {
        crate::screens::overview::load(s);
    }
    match &mut s.sessions.open {
        Some(o) => o.revealed.clear(),
        None => search(s),
    }
}

pub fn view(s: &State, p: &Paint, layer: &mut Vec<El>) -> El {
    match &s.sessions.open {
        Some(o) => session::view(s, o, p),
        None => list::view(s, p, layer),
    }
}

/// Run the search (or the list, with no words) with the current filters, from the first page.
pub fn search(s: &mut State) {
    ask_page(s, 0);
}

/// The next page of the current results, added below them.
pub fn more(s: &mut State) {
    if let Some(next) = s.sessions.results.as_ref().and_then(|r| r.next) {
        ask_page(s, next);
    }
}

fn ask_page(s: &mut State, offset: usize) {
    let st = &mut s.sessions;
    st.menu = None;
    let filter = match st.filters.filter() {
        Ok(f) => f,
        Err(e) => {
            st.filter_error = Some(e);
            return;
        }
    };
    st.filter_error = None;
    if st.loading {
        // A new search (a filter just changed) runs once the page in flight lands.
        st.refresh |= offset == 0;
        return;
    }
    // A draft edit can be visible over an older result page. If the
    // criteria changed, start at the first page instead of mixing searches.
    let query = Some(st.query.text.trim().to_string()).filter(|q| !q.is_empty());
    let same_search = st.applied.as_ref() == Some(&filter)
        && st.results.as_ref().is_some_and(|r| r.query == query);
    let offset = if same_search { offset } else { 0 };
    st.loading = true;
    if offset == 0 {
        ask_tags(s, &filter);
    }
    let page = Page {
        offset,
        limit: read::PAGE_MAX,
    };
    s.ask(Job::new("sessions", move |core| {
        let r = fetch(core, query, &filter, page).map_err(jobs::line);
        Box::new(move |s: &mut State| {
            let st = &mut s.sessions;
            st.loading = false;
            match r {
                Ok(Ok(mut got)) => {
                    if offset > 0
                        && let Some(old) = st.results.take()
                    {
                        let mut rows = old.rows;
                        rows.append(&mut got.rows);
                        got.rows = rows;
                    }
                    st.applied = Some(filter);
                    st.results = Some(got);
                    st.error = None;
                    st.version += 1;
                }
                Ok(Err(refused)) => st.error = Some(refused),
                Err(e) => st.error = Some(e),
            }
            if std::mem::take(&mut st.refresh) {
                search(s);
            }
        })
    }));
}

/// The tags in use on the sessions `filter` matches whatever its tag, asked again with every
/// first page so a chip never outlives a finding. A refusal or failure leaves no chips; the list
/// says what went wrong.
fn ask_tags(s: &mut State, filter: &Filter) {
    let all = Filter {
        tags: Vec::new(),
        ..filter.clone()
    };
    s.sessions.tags_for = Some(all.clone());
    s.sessions.tags_loading = true;
    s.sessions.tags_asked += 1;
    let asked = s.sessions.tags_asked;
    s.ask(Job::new("tags", move |core| {
        let r = read::tags(&core.home, &core.runtime, &Caller::Owner, &all);
        Box::new(move |s: &mut State| {
            if s.sessions.tags_asked == asked {
                s.sessions.tags_loading = false;
                s.sessions.tags = match r {
                    Ok(Tagged::Counts(c)) => c,
                    _ => Vec::new(),
                };
            }
        })
    }));
}

/// Filter by `tag` too, or stop filtering by it when it is among the tags filtered by: back on
/// the list, from the first page.
pub fn pick_tag(s: &mut State, tag: &str) {
    let mut tags = s.sessions.filters.tags();
    let len = tags.len();
    tags.retain(|t| tags::standard(t) != tags::standard(tag));
    if tags.len() == len {
        tags.push(tags::standard(tag));
    }
    let f = &mut s.sessions.filters.tag;
    if tags.is_empty() {
        *f = TextEdit::default();
    } else {
        f.replace_text(tags.join(" "));
    }
    s.sessions.open = None;
    search(s);
}

/// Filter by `tag` alone, as a tag pressed on a session asks: back on the list, from the first
/// page.
pub fn only_tag(s: &mut State, tag: &str) {
    s.sessions.filters.tag.replace_text(tags::standard(tag));
    s.sessions.open = None;
    search(s);
}

/// Add the tag `add` to the open session or hide `hide` on it, as its owner (#158). Core writes
/// it, then the session's row is read again through the read path, so its card shows the tags as
/// core does; the list and the chips follow at the search it starts.
pub fn retag(s: &mut State, add: Option<String>, hide: Option<String>) {
    let Some(o) = s.sessions.open.as_mut().filter(|o| !o.tagging) else {
        return;
    };
    o.tagging = true;
    let key = o.key.clone();
    let draft = add.clone();
    s.ask(Job::new("tag session", move |core| {
        let wrote = core.home.load_config().and_then(|config| {
            let (add, hide): (Vec<String>, Vec<String>) =
                (add.into_iter().collect(), hide.into_iter().collect());
            tags::tag_session(&core.home, &config, &key, &add, &hide)
        });
        let wrote_ok = wrote.is_ok();
        let r = wrote.and_then(|_| row_of(core, &key)).map_err(jobs::line);
        Box::new(move |s: &mut State| {
            if let Some(o) = s.sessions.open.as_mut().filter(|o| o.key == key) {
                o.tagging = false;
                match &r {
                    Ok(card) => {
                        o.tag_error = None;
                        // Only the tag sent goes; anything typed since stays.
                        if draft.as_deref() == Some(o.new_tag.text.trim()) {
                            o.new_tag = TextEdit::default();
                        }
                        // A card's marks are named by place, so none shown on the old card
                        // stays shown on the new one.
                        o.revealed.retain(|id| !id.starts_with('c'));
                        o.row.card = card.clone();
                    }
                    Err(e) => o.tag_error = Some(e.clone()),
                }
            }
            // A saved edit refreshes the list and chips even when the card couldn't be read again.
            if wrote_ok {
                if s.sessions.loading {
                    s.sessions.refresh = true;
                } else {
                    search(s);
                }
            }
        })
    }));
}

/// The current card of the session `key`, as the read path shows it to the owner.
fn row_of(core: &jobs::Core, key: &str) -> anyhow::Result<Option<Shown>> {
    let filter = Filter {
        session: Some(key.to_string()),
        mirrors: true,
        steward: true,
        ..Filter::default()
    };
    Ok(
        match read::list(
            &core.home,
            &core.runtime,
            &Caller::Owner,
            &filter,
            Page::default(),
        )? {
            Listed::Rows(r) => r.rows.into_iter().next().and_then(|r| r.card),
            _ => None,
        },
    )
}

/// A list or search as the owner. The inner error is a refusal.
fn fetch(
    core: &jobs::Core,
    query: Option<String>,
    filter: &Filter,
    page: Page,
) -> anyhow::Result<Result<Results, String>> {
    let (home, rt) = (&core.home, &core.runtime);
    let Some(q) = query else {
        return Ok(match read::list(home, rt, &Caller::Owner, filter, page)? {
            Listed::Rows(r) => Ok(Results {
                total: r.total,
                next: r.next,
                query: None,
                notes: Vec::new(),
                rows: r
                    .rows
                    .into_iter()
                    .map(|r| ResultRow {
                        facts: r.facts,
                        card: r.card,
                        opening: r.opening,
                        opening_findings: r.opening_findings,
                        passage: None,
                        started_from: None,
                    })
                    .collect(),
            }),
            Listed::Refused(why) => Err(why),
            Listed::Text(_) => Err("the read path answered as for a model".into()),
        });
    };
    Ok(
        match read::search(home, rt, &Caller::Owner, &q, filter, page)? {
            Searched::Hits(h) => {
                let mut notes = Vec::new();
                notes.extend(meaning_note(&h.meaning));
                if h.unindexed > 0 {
                    notes.push(format!(
                        "{} not indexed yet, so a search can't find {}.",
                        crate::ui::count(h.unindexed, "session"),
                        if h.unindexed == 1 { "it" } else { "them" }
                    ));
                }
                Ok(Results {
                    total: h.total,
                    next: h.next,
                    query: Some(q),
                    notes,
                    rows: h
                        .hits
                        .into_iter()
                        .map(|h| ResultRow {
                            facts: h.facts,
                            card: h.card,
                            opening: h.opening,
                            opening_findings: h.opening_findings,
                            passage: h.passage,
                            started_from: h.started_from,
                        })
                        .collect(),
                })
            }
            Searched::Refused(why) => Err(why),
            Searched::Text(_) => Err("the read path answered as for a model".into()),
        },
    )
}

/// Clear the words and filters and list the archive again.
pub fn clear(s: &mut State) {
    s.sessions.query = TextEdit::default();
    s.sessions.filters = Filters::default();
    search(s);
}

/// Open the `i`th result: read it through the read path as the owner.
pub fn open_row(s: &mut State, i: usize) {
    open_list_row(s, i, None);
}

/// Open a result at the event called out by its search passage.
pub fn open_row_at(s: &mut State, i: usize, event: u64) {
    open_list_row(s, i, Some(event));
}

fn open_list_row(s: &mut State, i: usize, event: Option<u64>) {
    let Some(row) = s
        .sessions
        .results
        .as_ref()
        .and_then(|r| r.rows.get(i))
        .cloned()
    else {
        return;
    };
    let key = row.facts.key();
    s.sessions.menu = None;
    s.sessions.open = Some(Open {
        key: key.clone(),
        row,
        loaded: Loaded::Loading,
        revealed: BTreeSet::new(),
        from: None,
        new_tag: TextEdit::default(),
        tag_error: None,
        tagging: false,
        find: Find::default(),
        jump: event.map(|event| Jump {
            event,
            query: s
                .sessions
                .results
                .as_ref()
                .and_then(|r| r.query.clone())
                .unwrap_or_default(),
        }),
        event_block: None,
        pending_scroll: false,
    });
    // Its tags are pressable only as the tags in use list them now, so one that became a
    // finding since the list was read can't be put in the Tag field.
    if let Some(f) = s.sessions.tags_for.clone() {
        ask_tags(s, &f);
    }
    s.ask(Job::new("read session", move |core| {
        let r = read::read(
            &core.home,
            &core.runtime,
            &Caller::Owner,
            &key,
            Range::default(),
        )
        .map_err(jobs::line);
        // Laid out here, on the worker: a long session takes a while to cut into rows.
        let loaded = loaded(r);
        Box::new(move |s: &mut State| land(s, &key, loaded))
    }));
}

/// What a read gave, ready to draw.
pub fn loaded(r: Result<Read, String>) -> Loaded {
    match r {
        Ok(Read::Events(x)) => Loaded::Shown {
            doc: Box::new(SessionDoc::of(&x)),
            total: x.total,
            facts: Box::new(x.facts),
        },
        Ok(Read::Refused(why)) => Loaded::Refused(why),
        Ok(Read::Text(_)) => Loaded::Failed("the read path answered as for a model".into()),
        Err(e) => Loaded::Failed(e),
    }
}

/// A read of `key`, onto the open session if it is still that one.
pub fn land(s: &mut State, key: &str, loaded: Loaded) {
    if let Some(o) = s.sessions.open.as_mut().filter(|o| o.key == key) {
        o.loaded = loaded;
        o.start_at_event();
    }
}

/// Open the session `key` from another screen (Findings, Approvals): read it as the owner, then
/// show it here, where Back returns to `from`. A refusal or failure is handed to `failed`, for
/// the screen that asked, and nothing moves.
pub fn open_key(s: &mut State, key: &str, from: Screen, failed: fn(&mut State, String)) {
    open_from(s, key, None, from, failed);
}

/// Open a finding's appearance with the value still covered. A full fingerprint
/// disambiguates findings whose short forms happen to match.
pub fn open_event(
    s: &mut State,
    key: &str,
    event: u64,
    fingerprint: Option<String>,
    from: Screen,
    failed: fn(&mut State, String),
) {
    let jump = Jump {
        event,
        query: fingerprint.map(|f| format!("#{f}")).unwrap_or_default(),
    };
    open_from(s, key, Some(jump), from, failed);
}

fn open_from(
    s: &mut State,
    key: &str,
    jump: Option<Jump>,
    from: Screen,
    failed: fn(&mut State, String),
) {
    s.sessions.cross_open = s.sessions.cross_open.wrapping_add(1);
    let request = s.sessions.cross_open;
    let key = key.to_string();
    s.ask(Job::new("read session", move |core| {
        let r = read::read(
            &core.home,
            &core.runtime,
            &Caller::Owner,
            &key,
            Range::default(),
        );
        let got = match r {
            Ok(Read::Events(x)) => {
                let row = ResultRow {
                    facts: x.facts.clone(),
                    card: row_of(core, &x.facts.key()).ok().flatten(),
                    opening: Opening::None,
                    opening_findings: Vec::new(),
                    passage: None,
                    started_from: None,
                };
                Ok((row, loaded(Ok(Read::Events(x)))))
            }
            Ok(Read::Refused(why)) => Err(format!("Could not open {key}: {why}")),
            Ok(Read::Text(_)) => Err("the read path answered as for a model".into()),
            Err(e) => Err(format!("Could not open {key}: {}", jobs::line(e))),
        };
        Box::new(move |s: &mut State| {
            if s.screen != from || s.sessions.cross_open != request {
                return;
            }
            match got {
                Ok((row, loaded)) => {
                    s.sessions.menu = None;
                    let mut opened = Open {
                        key: row.facts.key(),
                        row,
                        loaded,
                        revealed: BTreeSet::new(),
                        from: Some(from),
                        new_tag: TextEdit::default(),
                        tag_error: None,
                        tagging: false,
                        find: Find::default(),
                        jump,
                        event_block: None,
                        pending_scroll: false,
                    };
                    opened.start_at_event();
                    s.sessions.open = Some(opened);
                    nav::go(s, Screen::Sessions);
                }
                Err(e) => failed(s, e),
            }
        })
    }));
}

/// Close the open session: every finding in it is covered again next time. A session opened
/// from another screen goes back to it.
pub fn close(s: &mut State) {
    let from = s.sessions.open.take().and_then(|o| o.from);
    match from {
        Some(screen) => nav::go(s, screen),
        None if s.sessions.results.is_none() => search(s),
        None => {}
    }
}

/// Show the finding `id` of the open session, or cover it again.
pub fn toggle(s: &mut State, id: &str) {
    if let Some(o) = &mut s.sessions.open
        && !o.revealed.remove(id)
    {
        o.revealed.insert(id.to_string());
    }
}

/// The marks of a card's field (`title`, `summary`, `tags/<n>`); ids are `c<n>`.
fn card_marks(card: &Shown, field: &str) -> Vec<crate::cover::Mark> {
    card.findings
        .iter()
        .enumerate()
        .filter(|(_, f)| f.field == field)
        .map(|(n, f)| crate::cover::Mark {
            start: f.start,
            end: f.end,
            kind: f.kind,
            id: format!("c{n}"),
        })
        .collect()
}

/// The marks of findings placed on a short string (an opening, a passage), with ids `<prefix><n>`.
fn marks(found: &[Finding], prefix: &str) -> Vec<crate::cover::Mark> {
    found
        .iter()
        .enumerate()
        .map(|(n, f)| crate::cover::Mark {
            start: f.start,
            end: f.end,
            kind: f.kind,
            id: format!("{prefix}{n}"),
        })
        .collect()
}

/// For tests: every value the screen draws covered now, and every one it shows.
#[cfg(test)]
pub fn values(st: &SessionsState) -> (Vec<String>, Vec<String>) {
    type Out = (Vec<String>, Vec<String>);
    fn put(
        out: &mut Out,
        src: &str,
        ms: &[crate::cover::Mark],
        revealed: Option<&BTreeSet<String>>,
    ) {
        for m in crate::cover::fit(src, ms) {
            let v = src[m.start..m.end].to_string();
            if revealed.is_some_and(|r| r.contains(&m.id)) {
                out.1.push(v);
            } else if !v.trim().is_empty() {
                out.0.push(v);
            }
        }
    }
    fn card(out: &mut Out, c: &Shown, revealed: Option<&BTreeSet<String>>) {
        for (field, text) in c.card.fields() {
            put(out, text, &card_marks(c, &field), revealed);
        }
    }
    fn head(out: &mut Out, r: &ResultRow, revealed: Option<&BTreeSet<String>>) {
        match (&r.card, &r.opening) {
            (Some(c), _) => card(out, c, revealed),
            (None, Opening::Text(t)) => put(out, t, &marks(&r.opening_findings, "o"), revealed),
            _ => {}
        }
    }
    let mut out: Out = Default::default();
    // Only what the screen draws: the open session, or else the list.
    match &st.open {
        Some(o) => {
            head(&mut out, &o.row, Some(&o.revealed));
            for e in o.doc().iter().flat_map(|d| &d.events) {
                put(&mut out, &e.text, &e.marks, Some(&o.revealed));
            }
        }
        None => {
            for r in st.results.iter().flat_map(|r| &r.rows) {
                head(&mut out, r, None);
                if let Some(p) = &r.passage {
                    put(&mut out, &p.text, &marks(&p.findings, "p"), None);
                }
            }
        }
    }
    out
}

/// What a search's results say about search by meaning: off, and why; or on but covering only
/// part of the archive while the semantic index catches up (issue #153); or nothing when it
/// covered all.
pub(crate) fn meaning_note(m: &read::Meaning) -> Option<String> {
    match m {
        read::Meaning::Skipped(why) => Some(format!(
            "Search by meaning is off ({why}): word matches only."
        )),
        read::Meaning::Used { unembedded: 0 } => None,
        read::Meaning::Used { unembedded: n } => Some(format!(
            "{} {} not in the semantic index yet, so only {} words find {}.",
            crate::ui::count(*n, "session"),
            if *n == 1 { "is" } else { "are" },
            if *n == 1 { "its" } else { "their" },
            if *n == 1 { "it" } else { "them" }
        )),
    }
}
