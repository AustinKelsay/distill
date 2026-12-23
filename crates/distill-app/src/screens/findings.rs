//! Findings search and location lookup use the audited read path. The list and inspector
//! work with fingerprints and session facts. Opening an event uses the covered session reader.

use distill_core::Harness;
use distill_core::detect::{Class, Kind};
use distill_core::home::PRIMARY;
use distill_core::read::{
    self, Answer, Appearance, FindingFilter, Fingerprints, Kinds, Lookup, Order, Page, Spread,
};
use distill_core::trust::Caller;
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Select, SelectAppearance,
    TextInput,
};

use crate::State;
use crate::icons::glyph;
use crate::jobs::{self, Job};
use crate::nav::Screen;
use crate::screens::sessions;
use crate::ui::{Paint, count, parse_day};

#[derive(Default)]
pub struct FindingsState {
    pub filters: Filters,
    pub query: TextEdit,
    pub submitted: String,
    pub menu: Option<&'static str>,
    pub more_filters: bool,
    pub list: Option<Fingerprints>,
    pub totals: Option<(u64, u64)>,
    pub loading: bool,
    pub error: Option<String>,
    pub filter_error: Option<String>,
    pub selected: Option<String>,
    pub lookup: Option<Lookup>,
    applied: FindingFilter,
    order: Order,
    page_request: u64,
    lookup_request: u64,
    lookup_error: Option<String>,
}

#[derive(Default)]
pub struct Filters {
    pub kinds: Kinds,
    pub harness: Option<Harness>,
    pub machine: Option<String>,
    pub since: TextEdit,
    pub until: TextEdit,
    pub order: Order,
}

impl Filters {
    fn filter(&self) -> Result<FindingFilter, String> {
        let since = parse_day(&self.since, "from")?;
        let until = parse_day(&self.until, "to")?;
        if let (Some(from), Some(to)) = (since, until)
            && from > to
        {
            return Err("The start date must be on or before the end date.".into());
        }
        Ok(FindingFilter {
            kinds: self.kinds,
            harness: self.harness,
            machine: self.machine.clone(),
            since,
            until,
        })
    }
}

pub fn open(s: &mut State) {
    s.findings.menu = None;
    // A scan may have finished while the reader was open. Refresh the last
    // submitted search and selection without submitting edits in the form.
    if let Some(fp) = s.findings.selected.clone() {
        ask_page(s, 0);
        select(s, fp);
    } else {
        apply(s);
    }
}

pub fn apply(s: &mut State) {
    let st = &mut s.findings;
    st.menu = None;
    match st.filters.filter() {
        Ok(filter) => st.applied = filter,
        Err(e) => {
            st.filter_error = Some(e);
            return;
        }
    }
    st.filter_error = None;
    st.submitted = st.query.text.trim().to_string();
    st.order = st.filters.order;
    close_inspector(s);
    ask_page(s, 0);
}

fn close_inspector(s: &mut State) {
    let st = &mut s.findings;
    st.selected = None;
    st.lookup = None;
    st.lookup_error = None;
    st.lookup_request += 1;
}

fn clear(s: &mut State) {
    let st = &mut s.findings;
    st.filters = Filters {
        kinds: category(st.filters.kinds),
        ..Filters::default()
    };
    st.query.replace_text("");
    apply(s);
}

fn more(s: &mut State) {
    if !s.findings.loading
        && let Some(next) = s.findings.list.as_ref().and_then(|l| l.next)
    {
        ask_page(s, next);
    }
}

fn ask_page(s: &mut State, offset: usize) {
    let st = &mut s.findings;
    if offset == 0 {
        st.list = None;
        st.totals = None;
    }
    st.loading = true;
    st.error = None;
    st.page_request += 1;
    let request = st.page_request;
    let filter = st.applied.clone();
    let query = st.submitted.clone();
    let order = st.order;
    let page = Page {
        offset,
        limit: read::PAGE_MAX,
    };
    s.ask(Job::new("findings", move |core| {
        let r = read::search_fingerprints(
            &core.home,
            &core.runtime,
            &Caller::Owner,
            &filter,
            order,
            page,
            &query,
        )
        .map_err(jobs::line);
        Box::new(move |s: &mut State| {
            let st = &mut s.findings;
            if st.page_request != request {
                return;
            }
            st.loading = false;
            match r {
                Ok(Answer::Served(search)) => {
                    st.totals = Some((search.secrets, search.personal_details));
                    let mut got = search.page;
                    if offset > 0
                        && let Some(old) = st.list.take()
                    {
                        let mut rows = old.rows;
                        rows.append(&mut got.rows);
                        got.rows = rows;
                    }
                    // If the refreshed search is complete, an absent selection
                    // no longer matches. Invalidate its in-flight lookup too.
                    let missing = got.next.is_none()
                        && st.selected.as_ref().is_some_and(|fp| {
                            !got.rows.iter().any(|row| row.fingerprint.as_str() == fp)
                        });
                    st.list = Some(got);
                    if missing {
                        close_inspector(s);
                    }
                }
                Ok(Answer::Refused(why)) => st.error = Some(why),
                Err(e) => st.error = Some(format!("Could not list the findings: {e}")),
            }
        })
    }));
}

fn select(s: &mut State, fingerprint: String) {
    close_inspector(s);
    s.findings.menu = None;
    s.findings.selected = Some(fingerprint.clone());
    let request = s.findings.lookup_request;
    let filter = s.findings.applied.clone();
    s.ask(Job::new("where found", move |core| {
        let r = read::where_found_filtered(
            &core.home,
            &core.runtime,
            &Caller::Owner,
            &fingerprint,
            &filter,
        )
        .map_err(jobs::line);
        Box::new(move |s: &mut State| {
            let st = &mut s.findings;
            if st.lookup_request != request {
                return;
            }
            match r {
                Ok(Answer::Served(found)) if found.found.is_empty() => close_inspector(s),
                Ok(Answer::Served(found)) => st.lookup = Some(found),
                Ok(Answer::Refused(why)) => st.lookup_error = Some(why),
                Err(e) => st.lookup_error = Some(format!("Could not find its sessions: {e}")),
            }
        })
    }));
}

fn open_event(s: &mut State, key: &str, seq: u64) {
    sessions::open_event(
        s,
        key,
        seq,
        s.findings.selected.clone(),
        Screen::Findings,
        |s, e| s.findings.lookup_error = Some(e),
    );
}

const SCROLL: ScrollSpec = ScrollSpec {
    stick_bottom: false,
};
const TABS: [(Kinds, &str, &str); 3] = [
    (Kinds::Secrets, "secrets", "Exposed secrets"),
    (Kinds::PersonalDetails, "details", "Personal details"),
    (Kinds::All, "all", "All findings"),
];

fn category(kinds: Kinds) -> Kinds {
    match kinds {
        Kinds::Only(k) if k.class() == Class::Secret => Kinds::Secrets,
        Kinds::Only(_) => Kinds::PersonalDetails,
        other => other,
    }
}

fn kind_name(kind: Kind) -> String {
    match kind {
        Kind::GithubToken => "GitHub token".into(),
        Kind::OpenaiKey => "OpenAI key".into(),
        Kind::AwsAccessKey => "AWS access key".into(),
        Kind::GoogleApiKey => "Google API key".into(),
        Kind::Jwt => "JWT".into(),
        Kind::Bearer => "Bearer token".into(),
        kind => {
            let mut name = kind.name().replace('_', " ");
            name[0..1].make_ascii_uppercase();
            name
        }
    }
}

fn names(kinds: &[Kind]) -> String {
    kinds
        .iter()
        .copied()
        .map(kind_name)
        .collect::<Vec<_>>()
        .join(" · ")
}

fn toggle_menu(s: &mut State, key: &'static str) {
    s.findings.menu = if s.findings.menu == Some(key) {
        None
    } else {
        Some(key)
    };
}

fn dropdown(st: &FindingsState, key: &'static str, values: &[&str], value: &str) -> Select {
    Select::new(key, values)
        .appearance(SelectAppearance::Field)
        .current(Some(value))
        .open(st.menu == Some(key))
        .on_toggle(move |s: &mut State| toggle_menu(s, key))
        .on_close(|s: &mut State| s.findings.menu = None)
}

pub fn view(s: &State, p: &Paint, layer: &mut Vec<El>) -> El {
    let st = &s.findings;
    let mut body = col()
        .w_full()
        .h_full()
        .px(28.0)
        .pt(21.0)
        .pb(12.0)
        .gap(14.0)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    text("Findings")
                        .key("heading")
                        .font(p.title())
                        .color(p.ink()),
                )
                .child(
                    row()
                        .center_y()
                        .gap(6.0)
                        .child(p.icon("lock", 14.0, p.muted()))
                        .child(p.note("Values hidden")),
                ),
        )
        .child(tabs(st, p))
        .child(header(s, p, layer));
    for (key, err) in [("filter-error", &st.filter_error), ("error", &st.error)] {
        if let Some(error) = err {
            body = body.child(
                text(error.clone())
                    .key(key)
                    .font(p.caption())
                    .color(p.bad())
                    .wrap(),
            );
        }
    }

    body = body.child(match inspector(s, p) {
        Some(detail) if p.width < 980.0 => detail.w_full(),
        Some(detail) => row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(20.0)
            .child(list(st, p, layer).grow(1.0).min_w(0.0))
            .child(detail.grow(0.0).w(344.0).min_w(344.0).h_full()),
        None => list(st, p, layer).w_full(),
    });
    if let Some(list) = &st.list
        && list.pending > 0
    {
        body = body.child(
            row()
                .key("pending")
                .center_y()
                .gap(7.0)
                .child(p.icon("info", 14.0, p.warn()))
                .child(p.note(format!(
                    "{} waiting for the next scheduled scan and excluded from these results.",
                    count(list.pending, "session"),
                ))),
        );
    }
    body
}

fn tabs(st: &FindingsState, p: &Paint) -> El {
    let mut tabs = row().key("finding-tabs").w_full().gap(22.0);
    for (kinds, id, title) in TABS {
        let on = category(st.filters.kinds) == kinds;
        let color = if on { p.brand } else { p.muted() };
        let mut label = row()
            .gap(7.0)
            .center_y()
            .child(text(title).font(p.heading()).color(color));
        let mut accessible = title.to_string();
        if let Some((secrets, details)) = st.totals
            && kinds != Kinds::All
        {
            let total = crate::ui::thousands(if kinds == Kinds::Secrets {
                secrets
            } else {
                details
            });
            accessible = format!("{title}, {total}");
            label = label.child(
                row()
                    .px(6.0)
                    .py(2.0)
                    .radius(5.0)
                    .fill(if on { p.brand_soft() } else { p.t.card })
                    .child(text(total).font(p.k.ty.small_medium).color(color)),
            );
        }
        let tab = col()
            .key(format!("findings-tab-{id}"))
            .role("button")
            .label(accessible)
            .checked(on)
            .focusable(true)
            .on_press(move |s: &mut State| {
                s.findings.filters.kinds = kinds;
                apply(s);
            })
            .h(37.0)
            .justify_between()
            .radius(5.0)
            .child(label.a11y_hidden())
            .child(rune::el().w_full().h(2.0).fill(if on {
                p.brand
            } else {
                rune::Color::TRANSPARENT
            }));
        tabs = tabs.child(p.k.interactive(tab));
    }
    col().w_full().child(tabs).child(p.separator())
}

fn header(s: &State, p: &Paint, layer: &mut Vec<El>) -> El {
    let st = &s.findings;
    let f = &st.filters;
    let search = TextInput::new(&st.query)
        .label("Search findings by type or fingerprint")
        .placeholder("Search by type or fingerprint")
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .height(43.0)
        .width(None)
        .text_style(p.text())
        .clear_button()
        .on_edit(|s: &mut State| &mut s.findings.query)
        .on_submit(|s: &mut State, _| apply(s))
        .on_action(|s: &mut State, _: &mut Tx| {
            s.findings.query.replace_text("");
            apply(s);
        })
        .build(&p.k)
        .key("findings-search")
        .grow(1.0)
        .min_w(0.0);
    let button = Button::new("Search")
        .control_size(ControlSize::Large)
        .variant(ButtonVariant::Submit)
        .on_press(apply)
        .build(&p.k)
        .key("findings-submit")
        .h(40.0);
    let harnesses: Vec<_> = std::iter::once("All harnesses")
        .chain(Harness::ALL.iter().map(|h| h.label()))
        .collect();
    let harness = dropdown(
        st,
        "filter-harness",
        &harnesses,
        f.harness.map_or("All harnesses", |h| h.label()),
    )
    .label("Harness")
    .width(143.0)
    .on_choose(|s: &mut State, value, _| {
        s.findings.filters.harness = Harness::ALL.into_iter().find(|h| h.label() == value);
        apply(s);
    })
    .build(&p.k, layer);
    let mut filters = row()
        .key("filters")
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(harness);
    let linked = s.linked_machines();
    if !linked.is_empty() {
        let mut machines = vec!["All machines", "Primary machine"];
        machines.extend(linked);
        let machine = dropdown(
            st,
            "filter-machine",
            &machines,
            match f.machine.as_deref() {
                None => "All machines",
                Some(PRIMARY) => "Primary machine",
                Some(m) => m,
            },
        )
        .label("Machine")
        .width(144.0)
        .on_choose(|s: &mut State, value, _| {
            s.findings.filters.machine = match value {
                "All machines" => None,
                "Primary machine" => Some(PRIMARY.to_string()),
                m => Some(m.to_string()),
            };
            apply(s);
        })
        .build(&p.k, layer);
        filters = filters.child(machine);
    }
    let dated = !f.since.text.is_empty() || !f.until.text.is_empty();
    let advanced = if st.more_filters {
        "Hide filters"
    } else if dated || matches!(f.kinds, Kinds::Only(_)) {
        "More filters •"
    } else {
        "More filters"
    };
    filters = filters.child(
        Button::new(advanced)
            .icon(glyph("filter"))
            .expanded(st.more_filters)
            .help("Filter by type and date")
            .variant(ButtonVariant::Outline)
            .on_press(|s: &mut State| {
                s.findings.menu = None;
                s.findings.more_filters = !s.findings.more_filters;
            })
            .build(&p.k)
            .key("findings-more-filters"),
    );
    if f.harness.is_some()
        || f.machine.is_some()
        || dated
        || matches!(f.kinds, Kinds::Only(_))
        || !st.query.text.is_empty()
    {
        filters = filters.child(
            Button::new("Clear search and filters")
                .variant(ButtonVariant::GhostMuted)
                .on_press(clear)
                .build(&p.k)
                .key("findings-clear"),
        );
    }
    let mut header = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(search)
                .child(button),
        )
        .child(filters);
    if st.more_filters {
        header = header.child(advanced_filters(st, p, layer));
    }
    header
}

fn advanced_filters(st: &FindingsState, p: &Paint, layer: &mut Vec<El>) -> El {
    let kind_options: Vec<Kind> = Kind::ALL
        .into_iter()
        .filter(|kind| match category(st.filters.kinds) {
            Kinds::Secrets => kind.class() == Class::Secret,
            Kinds::PersonalDetails => kind.class() == Class::PersonalDetail,
            _ => true,
        })
        .collect();
    let labels: Vec<String> = kind_options.iter().copied().map(kind_name).collect();
    let choices: Vec<_> = std::iter::once("All types")
        .chain(labels.iter().map(String::as_str))
        .collect();
    let current = if let Kinds::Only(kind) = st.filters.kinds {
        kind_name(kind)
    } else {
        "All types".into()
    };
    let type_select = dropdown(st, "filter-kind", &choices, &current)
        .label("Finding type")
        .width(150.0)
        .on_choose(move |s: &mut State, value, _| {
            s.findings.filters.kinds = kind_options
                .iter()
                .copied()
                .find(|k| kind_name(*k) == value)
                .map_or_else(|| category(s.findings.filters.kinds), Kinds::Only);
            apply(s);
        })
        .build(&p.k, layer);
    let day_field =
        |edit: &TextEdit, key: &str, label: &str, get: fn(&mut State) -> &mut TextEdit| {
            TextInput::new(edit)
                .label(label)
                .placeholder(format!("{label} YYYY-MM-DD"))
                .width(Some(143.0))
                .on_edit(get)
                .on_submit(|s: &mut State, _| apply(s))
                .build(&p.k)
                .key(key)
        };
    row()
        .key("advanced-filters")
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(type_select)
        .child(day_field(&st.filters.since, "filter-since", "From", |s| {
            &mut s.findings.filters.since
        }))
        .child(day_field(&st.filters.until, "filter-until", "To", |s| {
            &mut s.findings.filters.until
        }))
        .child(
            Button::new("Apply")
                .on_press(apply)
                .build(&p.k)
                .key("apply"),
        )
}

fn list(st: &FindingsState, p: &Paint, layer: &mut Vec<El>) -> El {
    let Some(list) = &st.list else {
        return col().grow(1.0).child(p.empty(
            "list-status",
            if st.loading {
                "Searching findings…"
            } else {
                "No results loaded."
            },
        ));
    };
    let orders = ["Most sessions", "Last seen"];
    let sort = dropdown(
        st,
        "filter-order",
        &orders,
        if st.order == Order::Spread {
            orders[0]
        } else {
            orders[1]
        },
    )
    .label("Sort findings")
    .width(133.0)
    .on_choose(|s: &mut State, value, _| {
        s.findings.filters.order = if value == "Last seen" {
            Order::Recent
        } else {
            Order::Spread
        };
        apply(s);
    })
    .build(&p.k, layer);
    let summary = if st.submitted.is_empty() {
        count(list.total, "fingerprint")
    } else if list.total == 1 {
        "1 match".into()
    } else {
        format!("{} matches", crate::ui::thousands(list.total))
    };
    let mut rows = col()
        .key("finding-rows")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(SCROLL);
    for (i, spread) in list.rows.iter().enumerate() {
        rows = rows.child(finding_row(st, p, i, spread));
    }
    if list.rows.is_empty() {
        rows = rows.child(p.empty(
            "none",
            "No fingerprints match. Try another type, fingerprint, or filter.",
        ));
    }
    if list.next.is_some() {
        rows = rows.child(
            row().center().w_full().py(10.0).child(
                Button::new("Load more")
                    .on_press(more)
                    .disabled(st.loading)
                    .build(&p.k)
                    .key("more"),
            ),
        );
    }
    col()
        .key("results")
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(8.0)
                .child(
                    text(summary)
                        .key("summary")
                        .font(p.heading())
                        .color(p.ink()),
                )
                .child(sort),
        )
        .child(rows)
}

fn finding_row(st: &FindingsState, p: &Paint, index: usize, spread: &Spread) -> El {
    let fp = spread.fingerprint.as_str().to_string();
    let is_selected = st.selected.as_deref() == Some(fp.as_str());
    let title = names(&spread.kinds);
    let short = format!("#{}", spread.fingerprint.short());
    let ink = if is_selected { p.brand } else { p.ink() };
    let date = spread
        .last_seen
        .map_or("—".into(), |d| d.format("%b %-d").to_string());
    let body = row()
        .w_full()
        .h(57.0)
        .px(10.0)
        .gap(9.0)
        .center_y()
        .radius(7.0)
        .key(format!("finding-{index}"))
        .role("button")
        .label(format!(
            "{title}, {short}, {}",
            count(spread.sessions, "session")
        ))
        .checked(is_selected)
        .focusable(true)
        .on_press(move |s: &mut State| select(s, fp.clone()))
        .fill(if is_selected {
            p.brand_soft()
        } else {
            rune::Color::TRANSPARENT
        })
        .border(
            p.hair,
            if is_selected {
                p.brand.alpha(0.38)
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .child(mark(p, 32.0, spread.kinds.first().copied()))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(title).font(p.heading()).color(ink).truncate())
                .child(text(short).font(p.mono()).color(if is_selected {
                    p.brand
                } else {
                    p.muted()
                })),
        )
        .child(
            text(count(spread.sessions, "session"))
                .font(p.caption())
                .color(p.ink()),
        )
        .child(
            text(date)
                .w(48.0)
                .align(rune::Align::End)
                .font(p.caption())
                .color(p.muted()),
        );
    col()
        .w_full()
        .child(p.k.interactive(body))
        .child(p.separator())
}

fn mark(p: &Paint, size: f32, kind: Option<Kind>) -> El {
    let (symbol, ink, background) = match kind {
        Some(Kind::GithubToken) => ("github", p.ink(), p.t.hover),
        Some(Kind::SlackToken) => ("hash", p.k.c.info.icon, p.k.c.info.bg),
        Some(Kind::Bearer) => ("fingerprint", p.warn(), p.k.c.warning.bg),
        Some(k) if k.class() == Class::PersonalDetail => ("fingerprint", p.muted(), p.t.hover),
        _ => ("key", p.brand, p.brand_soft()),
    };
    row()
        .size(size, size)
        .center()
        .radius(8.0)
        .fill(background)
        .child(p.icon(symbol, size * 0.52, ink))
        .a11y_hidden()
}

fn inspector(s: &State, p: &Paint) -> Option<El> {
    let st = &s.findings;
    let selected = st.selected.as_deref()?;
    let row_data = st.list.as_ref().and_then(|list| {
        list.rows
            .iter()
            .find(|r| r.fingerprint.as_str() == selected)
    });
    let found = st.lookup.as_ref().and_then(|lookup| lookup.found.first());
    // A refresh can move the selection beyond the first page. Keep the
    // fingerprint and close control available even if the lookup fails.
    let (kinds, first_seen, last_seen) = if let Some(r) = row_data {
        (r.kinds.as_slice(), r.first_seen, r.last_seen)
    } else if let Some(f) = found {
        (
            f.kinds.as_slice(),
            f.sessions.iter().filter_map(|a| a.started_at).min(),
            f.sessions.iter().filter_map(|a| a.ended_at).max(),
        )
    } else {
        (&[][..], None, None)
    };
    let title = if kinds.is_empty() {
        "Finding".to_string()
    } else {
        names(kinds)
    };
    let short = format!("#{:.*}", distill_core::findings::SHORT_LEN, selected);
    let fp = format!("#{selected}");
    let close = Button::new(if p.width < 980.0 {
        "Back to results"
    } else {
        "Close"
    })
    .variant(ButtonVariant::GhostMuted)
    .control_size(ControlSize::Small)
    .on_press(close_inspector)
    .build(&p.k)
    .key("close-inspector");
    let history_query = short.clone();
    let history = Button::new("Reveal history")
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .icon(glyph("read-log"))
        .on_press(move |s: &mut State| super::read_log::history_for(s, &history_query))
        .build(&p.k)
        .key("finding-history");
    let copy = IconButton::new(glyph("copy"))
        .variant(IconButtonVariant::Ghost)
        .help("Copy full fingerprint")
        .control_size(ControlSize::Small)
        .on_press_tx(move |_: &mut State, tx| tx.copy(fp.clone()))
        .build(&p.k)
        .key("copy-fingerprint")
        .label("Copy full fingerprint");
    let mut detail = col()
        .key("inspector")
        .grow(1.0)
        .min_h(0.0)
        .padding(16.0)
        .gap(10.0)
        .radius(12.0)
        .fill(p.t.card)
        .border(p.hair, p.t.card_border)
        .scroll(SCROLL)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(9.0)
                .child(mark(p, 38.0, kinds.first().copied()))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(title).font(p.heading()).color(p.ink()).wrap())
                        .child(
                            row()
                                .center_y()
                                .gap(5.0)
                                .child(text(short).font(p.mono()).color(p.muted()))
                                .child(copy),
                        ),
                )
                .child(close),
        );
    let first = day(first_seen);
    let last = day(last_seen);
    let places = found.map(|l| l.sessions.as_slice());
    let events: usize = places
        .unwrap_or_default()
        .iter()
        .map(|a| a.events.len())
        .sum();
    let fact = |label: &str, value: String| {
        col()
            .gap(3.0)
            .child(p.note(label))
            .child(text(value).font(p.heading()).color(p.ink()))
    };
    let mut dates = row()
        .w_full()
        .gap(15.0)
        .flex_wrap()
        .child(fact("First seen", first))
        .child(fact("Last seen", last));
    if places.is_some() {
        dates = dates.child(fact("Events", events.to_string()));
    }
    if row_data.is_some() || found.is_some() {
        detail = detail.child(dates);
    }
    let mut actions = row().w_full().center_y().justify_between().flex_wrap();
    let show_history = kinds.iter().any(|k| k.class() == Class::Secret);
    if show_history {
        actions = actions.child(history);
    }
    let first_event = places
        .and_then(|appearances| appearances.first())
        .and_then(|a| a.events.first().map(|&event| (&a.session, event)));
    if let Some((session, event)) = first_event {
        let session = session.clone();
        let title = format!("Open event {event}");
        let accent = p.clone();
        actions = actions.child(
            Button::new(title.clone())
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .label_with(move |_, _| {
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(text(title).font(accent.heading()).color(accent.brand))
                        .child(accent.icon("arrow-right", 15.0, accent.brand))
                })
                .on_press(move |s: &mut State| open_event(s, &session, event))
                .build(&p.k)
                .key("open-first-event"),
        );
    }
    if show_history || first_event.is_some() {
        detail = detail.child(actions);
    }
    detail = detail.child(p.separator());
    if let Some(error) = &st.lookup_error {
        detail = detail.child(text(error.clone()).font(p.caption()).color(p.bad()).wrap());
    }
    let Some(places) = places else {
        let message = match (&st.lookup, &st.lookup_error) {
            (None, None) => "Looking for matching sessions…",
            (Some(_), _) => "No matching sessions remain.",
            (_, Some(_)) => "Could not load matching sessions.",
        };
        return Some(detail.child(p.note(message)));
    };
    detail = detail.child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .gap(7.0)
            .child(
                text(format!(
                    "Found in {}",
                    count(places.len() as u64, "session")
                ))
                .font(p.heading())
                .color(p.ink()),
            )
            .child(p.note("Newest first")),
    );
    for (i, appearance) in places.iter().enumerate() {
        detail = detail
            .child(p.separator())
            .child(appearance_row(s, p, i, appearance));
    }
    Some(detail)
}

fn day(date: Option<chrono::DateTime<chrono::Utc>>) -> String {
    date.map_or("—".into(), |d| d.format("%b %-d, %Y").to_string())
}

fn appearance_row(s: &State, p: &Paint, i: usize, a: &Appearance) -> El {
    let mut facts = vec![a.harness.label().to_string()];
    if let Some(machine) = a.machine.as_deref() {
        facts.push(machine.to_string());
    } else if s.is_primary() {
        facts.push("Primary".into());
    }
    let session = a.session.clone();
    let first = a.events.first().copied();
    let button = IconButton::new(glyph("arrow-right"))
        .help(match first {
            Some(seq) => format!("Open {} at event {seq}", a.session),
            None => a.session.clone(),
        })
        .control_size(ControlSize::Small)
        .variant(IconButtonVariant::Ghost)
        .disabled(first.is_none())
        .on_press(move |s: &mut State| {
            if let Some(seq) = first {
                open_event(s, &session, seq);
            }
        })
        .build(&p.k)
        .key(format!("open-where-{i}"));
    let mut events = row()
        .center_y()
        .gap(2.0)
        .flex_wrap()
        .grow(1.0)
        .min_w(0.0)
        .child(p.note(if a.events.len() == 1 {
            "Event"
        } else {
            "Events"
        }));
    for &seq in &a.events {
        let session = a.session.clone();
        events = events.child(
            Button::new(seq.to_string())
                .control_size(ControlSize::Mini)
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut State| open_event(s, &session, seq))
                .build(&p.k)
                .key(format!("where-{i}-event-{seq}"))
                .label(format!("Open event {seq} in {}", a.session)),
        );
    }
    let date = a
        .started_at
        .map_or("—".into(), |d| d.format("%b %-d").to_string());
    col()
        .key(format!("where-{i}"))
        .w_full()
        .gap(2.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(a.project.as_deref().unwrap_or(&a.session).to_string())
                        .font(p.heading())
                        .color(p.ink())
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(p.note(date))
                .child(button),
        )
        .child(
            text(a.session.clone())
                .font(p.mono())
                .color(p.muted())
                .truncate(),
        )
        .child(
            row().w_full().gap(5.0).center_y().child(events).child(
                text(facts.join(" · "))
                    .font(p.caption())
                    .color(p.muted())
                    .truncate()
                    .max_w(165.0),
            ),
        )
}
