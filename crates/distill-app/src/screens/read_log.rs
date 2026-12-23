//! Read log (#87): who has read what. Every line of the read log, newest first: reads, lists and
//! index builds, refusals and failures, and each step of a reveal request (asked, approved,
//! denied, collected, expired). Search the recorded metadata and filter by caller, date and action.

use distill_core::readlog::{self, Action, LogFilter, ReadEntry, ReadResult};
use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Select, SelectAppearance, TextInput};

use crate::State;
use crate::jobs::{self, Job};
use crate::nav::{self, Screen};
use crate::ui::{Paint, count, parse_day, pill};

/// How many lines a page shows; More adds as many again.
pub const PAGE: usize = 200;

#[derive(Default)]
pub struct ReadLogState {
    pub query: TextEdit,
    pub action: Option<Action>,
    reveal_history: bool,
    show_filters: bool,
    action_menu: bool,
    request: u64,
    /// `owner`, `distill`, a provider, or `provider/model`; empty for everyone.
    pub caller: TextEdit,
    pub since: TextEdit,
    pub until: TextEdit,
    /// The lines that match, newest first; None until the first list lands.
    pub entries: Option<Vec<ReadEntry>>,
    /// How many lines were asked for, and whether there may be more.
    pub limit: usize,
    pub more: bool,
    pub loading: bool,
    pub error: Option<String>,
    /// Why the filters can't be used as written.
    pub filter_error: Option<String>,
    /// That the log has been edited, when its chain or a backup says so (#161).
    pub edited: Option<String>,
}

pub fn open(s: &mut State) {
    s.read_log.action_menu = false;
    let limit = s.read_log.limit.max(PAGE);
    ask(s, limit);
}

/// The log from its newest line with the current filters.
pub fn apply(s: &mut State) {
    ask(s, PAGE);
}

fn more(s: &mut State) {
    let limit = s.read_log.limit + PAGE;
    ask(s, limit);
}

fn ask(s: &mut State, limit: usize) {
    let st = &mut s.read_log;
    st.request += 1;
    let request = st.request;
    let filter = match (parse_day(&st.since, "from"), parse_day(&st.until, "to")) {
        (Ok(since), Ok(until)) => LogFilter {
            caller: Some(st.caller.text.trim().to_string()).filter(|r| !r.is_empty()),
            since,
            until,
        },
        (Err(e), _) | (_, Err(e)) => {
            st.loading = false;
            st.filter_error = Some(e);
            return;
        }
    };
    st.filter_error = None;
    st.loading = true;
    // The log records only short fingerprints. Make that scope visible
    // when pasting a full fingerprint copied from the inspector.
    let typed = st.query.text.trim();
    let fp = typed.strip_prefix('#').unwrap_or(typed);
    if fp.len() == 64 && fp.bytes().all(|c| c.is_ascii_hexdigit()) {
        st.query
            .replace_text(format!("#{}", &fp[..distill_core::findings::SHORT_LEN]));
    }
    let query = st.query.text.trim().to_string();
    let actions = match (st.action, st.reveal_history) {
        (Some(action), _) => vec![action],
        (None, true) => vec![
            Action::Requested,
            Action::Approved,
            Action::Denied,
            Action::Collected,
            Action::Expired,
        ],
        (None, false) => Vec::new(),
    };
    s.ask(Job::new("read log", move |core| {
        // One more than shown, to know whether there are more.
        let r =
            readlog::search(&core.home, &filter, &actions, &query, limit + 1).map_err(jobs::line);
        let edited = readlog::edited(&core.home)
            .unwrap_or_else(|e| Some(format!("The read log can't be checked: {e:#}")));
        Box::new(move |s: &mut State| {
            let st = &mut s.read_log;
            if st.request != request {
                return;
            }
            st.loading = false;
            st.edited = edited;
            match r {
                Ok(mut lines) => {
                    st.more = lines.len() > limit;
                    lines.truncate(limit);
                    st.entries = Some(lines);
                    st.limit = limit;
                    st.error = None;
                }
                Err(e) => {
                    st.entries = None;
                    st.more = false;
                    st.error = Some(format!("Could not read the log: {e}"));
                }
            }
        })
    }));
}

pub fn reveal_history(s: &mut State) {
    history_for(s, "");
}

pub fn history_for(s: &mut State, fingerprint: &str) {
    let st = &mut s.read_log;
    st.query = TextEdit::new(fingerprint);
    st.entries = None;
    st.caller = TextEdit::default();
    st.since = TextEdit::default();
    st.until = TextEdit::default();
    st.action = None;
    st.reveal_history = true;
    st.action_menu = false;
    st.show_filters = false;
    st.limit = PAGE;
    nav::go(s, Screen::ReadLog);
}

pub fn view(s: &State, p: &Paint, layer: &mut Vec<El>) -> El {
    col()
        .w_full()
        .h_full()
        .child(header(&s.read_log, p, layer))
        .child(p.separator())
        .child(lines(s, p))
}

fn field(
    p: &Paint,
    key: &str,
    label: &str,
    placeholder: &str,
    w: Option<f32>,
    edit: &TextEdit,
    get: fn(&mut State) -> &mut TextEdit,
) -> El {
    TextInput::new(edit)
        .label(label)
        .placeholder(placeholder)
        .width(w)
        .on_edit(get)
        .on_submit(|s: &mut State, _: &mut Tx| apply(s))
        .build(&p.k)
        .key(key)
}

fn header(st: &ReadLogState, p: &Paint, layer: &mut Vec<El>) -> El {
    const ALL: &str = "All actions";
    const REVEALS: &str = "Reveal history";
    let options: Vec<&str> = [ALL, REVEALS]
        .into_iter()
        .chain(Action::ALL.map(Action::label))
        .collect();
    let selected = st
        .action
        .map_or(if st.reveal_history { REVEALS } else { ALL }, Action::label);
    let action = Select::new("log-action", &options)
        .label("Action")
        .appearance(SelectAppearance::Field)
        .width(145.0)
        .current(Some(selected))
        .open(st.action_menu)
        .on_toggle(|s: &mut State| s.read_log.action_menu = !s.read_log.action_menu)
        .on_close(|s: &mut State| s.read_log.action_menu = false)
        .on_choose(|s: &mut State, action: &str, _: &mut Tx| {
            s.read_log.action_menu = false;
            s.read_log.reveal_history = action == REVEALS;
            s.read_log.action = Action::ALL.into_iter().find(|a| a.label() == action);
            apply(s);
        })
        .build(&p.k, layer);
    let caller = st.caller.text.trim();
    let has_days = !st.since.text.trim().is_empty() || !st.until.text.trim().is_empty();
    let filter_label = match (caller.is_empty(), has_days) {
        (true, false) => "Caller & dates",
        (false, true) => "Caller & dates · 2",
        _ => "Caller & dates · 1",
    };
    let filters = row()
        .key("filters")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(action)
        .child(
            Button::new(if st.show_filters {
                "Hide filters"
            } else {
                filter_label
            })
            .on_press(|s: &mut State| s.read_log.show_filters = !s.read_log.show_filters)
            .build(&p.k)
            .key("log-filters"),
        )
        .child(el().grow(1.0))
        .child(p.note("Times in UTC"));
    let mut c = col()
        .key("header")
        .w_full()
        .px(28.0)
        .pt(20.0)
        .pb(16.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .h(37.0)
                .center_y()
                .gap(8.0)
                .child(
                    text("Read log")
                        .key("heading")
                        .font(p.title())
                        .color(p.ink()),
                )
                .child(el().grow(1.0))
                .child(p.icon("lock", 14.0, p.muted()))
                .child(p.note("No session text or secret values")),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    TextInput::new(&st.query)
                        .label("Search the read log")
                        .placeholder("Search by caller, session, request ID, or fingerprint")
                        .height(43.0)
                        .leading_icon(crate::icons::glyph("search"))
                        .on_edit(|s: &mut State| &mut s.read_log.query)
                        .on_submit(|s: &mut State, _: &mut Tx| apply(s))
                        .build(&p.k)
                        .key("log-query")
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    Button::new(if st.loading { "Searching…" } else { "Search" })
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::ExtraLarge)
                        .on_press(apply)
                        .build(&p.k)
                        .key("apply"),
                ),
        )
        .child(filters);
    if st.show_filters {
        c = c.child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    field(
                        p,
                        "filter-caller",
                        "Caller",
                        "owner, distill, or provider/model",
                        None,
                        &st.caller,
                        |s| &mut s.read_log.caller,
                    )
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
                )
                .child(field(
                    p,
                    "filter-since",
                    "From",
                    "From YYYY-MM-DD",
                    Some(145.0),
                    &st.since,
                    |s| &mut s.read_log.since,
                ))
                .child(field(
                    p,
                    "filter-until",
                    "To",
                    "To YYYY-MM-DD",
                    Some(145.0),
                    &st.until,
                    |s| &mut s.read_log.until,
                ))
                .child(
                    Button::new("Clear filters")
                        .on_press(|s: &mut State| {
                            s.read_log.caller = TextEdit::default();
                            s.read_log.since = TextEdit::default();
                            s.read_log.until = TextEdit::default();
                            apply(s);
                        })
                        .build(&p.k),
                ),
        );
    }
    for (key, e) in [
        ("edited", &st.edited),
        ("filter-error", &st.filter_error),
        ("error", &st.error),
    ] {
        if let Some(e) = e {
            c = c.child(
                text(e.clone())
                    .key(key)
                    .font(p.caption())
                    .color(p.bad())
                    .wrap(),
            );
        }
    }
    c
}

fn stamp(rfc3339: &str) -> (String, String) {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .map(|t| {
            let t = t.with_timezone(&chrono::Utc);
            (
                t.format("%B %-d, %Y").to_string(),
                t.format("%H:%M:%S").to_string(),
            )
        })
        .unwrap_or_else(|_| ("Unknown date".into(), rfc3339.to_string()))
}

fn lines(s: &State, p: &Paint) -> El {
    let st = &s.read_log;
    let body = col()
        .key("results")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if st.loading {
        return body.child(p.empty("loading", "Reading the log…"));
    }
    let Some(entries) = &st.entries else {
        return body.child(p.empty("unavailable", "No entries to display."));
    };
    let summary = if st.more {
        format!("The newest {}", count(entries.len() as u64, "line"))
    } else {
        count(entries.len() as u64, "line")
    };
    let mut list = col()
        .key("entries")
        .w_full()
        .px(28.0)
        .pt(14.0)
        .gap(2.0)
        .child(
            text(summary)
                .key("summary")
                .font(p.caption())
                .color(p.muted()),
        );
    if entries.is_empty() {
        list = list.child(p.empty("none", "No reads match these filters."));
    }
    let mut day = String::new();
    for (i, e) in entries.iter().enumerate() {
        let (date, time) = stamp(&e.at);
        if date != day {
            day = date;
            list = list
                .child(text(day.clone()).font(p.heading()).color(p.ink()).py(10.0))
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .pb(6.0)
                        .child(p.note("Time").w(76.0))
                        .child(p.note("Action").w(90.0))
                        .child(p.note("Caller").w_frac(0.24).min_w(164.0))
                        .child(p.note("Activity").grow(1.0).min_w(0.0)),
                )
                .child(p.separator());
        }
        let action = e.result.action();
        let role = match action {
            Action::Refused | Action::Failed => p.k.c.danger,
            Action::Requested | Action::Expired => p.k.c.warning,
            Action::Approved | Action::Collected => p.k.c.success,
            Action::Denied => p.k.c.danger,
            Action::Read => p.k.c.info,
        };
        let target = e.session.as_deref().or(match e.result {
            ReadResult::Listed { .. } => Some("Sessions"),
            ReadResult::StreamStarted { .. } | ReadResult::StreamCompleted { .. } => {
                Some("Structured read")
            }
            ReadResult::Findings { .. } => Some("Findings"),
            ReadResult::Tags { .. } => Some("Tags"),
            ReadResult::Indexed { .. } => Some("Word index"),
            _ => None,
        });
        let mut activity = col().grow(1.0).min_w(0.0).gap(3.0).child(
            text(e.result.text())
                .key("what")
                .font(p.text())
                .color(p.ink())
                .wrap(),
        );
        if let Some(target) = target {
            activity = activity.child(
                text(target)
                    .key("target")
                    .font(p.mono())
                    .color(p.muted())
                    .wrap()
                    .selectable(true),
            );
        }
        list = list
            .child(
                row()
                    .key(format!("entry-{i}"))
                    .w_full()
                    .gap(12.0)
                    .min_h(52.0)
                    .py(8.0)
                    .center_y()
                    .child(
                        text(time)
                            .key("when")
                            .font(p.mono())
                            .color(p.muted())
                            .w(76.0)
                            .truncate(),
                    )
                    .child(row().w(90.0).child(pill(p, action.label(), role)))
                    .child(
                        text(e.caller.to_string())
                            .key("who")
                            .font(p.text())
                            .color(p.ink())
                            .w_frac(0.24)
                            .min_w(164.0)
                            .wrap()
                            .selectable(true),
                    )
                    .child(activity),
            )
            .child(p.separator());
    }
    let mut body = body.child(list);
    if st.more {
        body = body.child(
            row().w_full().py(12.0).center().child(
                Button::new(if st.loading { "Loading…" } else { "More" })
                    .on_press(more)
                    .build(&p.k)
                    .key("more"),
            ),
        );
    }
    body.child(col().h(20.0))
}
