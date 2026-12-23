//! The list: a search box, the filters and the results with their cards. Findings in titles,
//! summaries, tags, openings and passages are covered here and not clickable: a press on a row
//! opens the session, where each one can be shown.

use std::{borrow::Cow, ops::Range};

use distill_core::Harness;
use distill_core::cards::Outcome;
use distill_core::home::{PRIMARY, is_primary_filter};
use distill_core::model::EventKind;
use distill_core::read::Opening;
use distill_core::tags;
use rune::{El, GrowthSpec, ScrollSpec, Span, TextEdit, Tx, col, el, icon, rich, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Select, SelectAppearance, TextInput, glyphs};

use super::{ResultRow, SessionsState, card_marks, marks};
use crate::State;
use crate::cover;
use crate::ui::{Paint, ago, count, pill, thousands};

const ANY_HARNESS: &str = "All harnesses";
const ANY_MACHINE: &str = "All machines";
/// The primary machine's own sessions, in the machine filter.
const PRIMARY_MACHINE: &str = "Primary machine";
const ANY_OUTCOME: &str = "Any outcome";
/// How many of the tags in use the list shows as chips.
const TOP_TAGS: usize = 12;

pub fn view(s: &State, p: &Paint, layer: &mut Vec<El>) -> El {
    col()
        .w_full()
        .h_full()
        .child(header(s, p, layer))
        .child(p.separator())
        .child(results(s, p))
}

fn header(s: &State, p: &Paint, layer: &mut Vec<El>) -> El {
    let st = &s.sessions;
    let search = TextInput::new(&st.query)
        .label("Search sessions")
        .placeholder("Search for words or describe past work")
        .leading_icon(&glyphs::SEARCH)
        .height(43.0)
        .width(None)
        .on_edit(|s: &mut State| &mut s.sessions.query)
        .on_submit(|s: &mut State, _: &mut Tx| super::search(s))
        .build(&p.k)
        .key("search")
        .grow(1.0)
        .shrink();
    let go = Button::new(if st.loading { "Searching…" } else { "Search" })
        .variant(ButtonVariant::Submit)
        .control_size(ControlSize::ExtraLarge)
        .on_press(super::search)
        .build(&p.k)
        .key("search-button")
        .h(40.0);
    let bar = row().w_full().gap(8.0).center_y().child(search).child(go);

    let f = &st.filters;
    let harnesses: Vec<&str> = std::iter::once(ANY_HARNESS)
        .chain(Harness::ALL.iter().map(|h| h.label()))
        .collect();
    let harness = Select::new("filter-harness", &harnesses)
        .label("Harness")
        .appearance(SelectAppearance::Field)
        .width(170.0)
        .current(Some(f.harness.map_or(ANY_HARNESS, |h| h.label())))
        .open(st.menu == Some("filter-harness"))
        .on_toggle(|s: &mut State| toggle_menu(s, "filter-harness"))
        .on_close(|s: &mut State| s.sessions.menu = None)
        .on_choose(|s: &mut State, v: &str, _: &mut Tx| {
            s.sessions.filters.harness = Harness::ALL.into_iter().find(|h| h.label() == v);
            super::search(s);
        })
        .build(&p.k, layer);
    // On a primary machine, its linked machines and its own sessions; a standalone home has no
    // machine filter.
    let linked = s.linked_machines();
    let machine = (s.is_primary() || f.machine.is_some()).then(|| {
        let names: Vec<&str> = [ANY_MACHINE, PRIMARY_MACHINE]
            .into_iter()
            .chain(linked.iter().copied())
            .collect();
        let current = match f.machine.as_deref() {
            None => ANY_MACHINE,
            Some(m) if is_primary_filter(m) => PRIMARY_MACHINE,
            Some(m) => m,
        };
        Select::new("filter-machine", &names)
            .label("Machine")
            .appearance(SelectAppearance::Field)
            .width(150.0)
            .current(Some(current))
            .open(st.menu == Some("filter-machine"))
            .on_toggle(|s: &mut State| toggle_menu(s, "filter-machine"))
            .on_close(|s: &mut State| s.sessions.menu = None)
            .on_choose(|s: &mut State, v: &str, _: &mut Tx| {
                s.sessions.filters.machine = match v {
                    ANY_MACHINE => None,
                    PRIMARY_MACHINE => Some(PRIMARY.to_string()),
                    m => Some(m.to_string()),
                };
                super::search(s);
            })
            .build(&p.k, layer)
    });
    let outcomes: Vec<&str> = std::iter::once(ANY_OUTCOME)
        .chain(Outcome::ALL.iter().map(|o| outcome_label(*o)))
        .collect();
    let outcome = Select::new("filter-outcome", &outcomes)
        .label("Outcome")
        .appearance(SelectAppearance::Field)
        .width(150.0)
        .current(Some(f.outcome.map_or(ANY_OUTCOME, outcome_label)))
        .open(st.menu == Some("filter-outcome"))
        .on_toggle(|s: &mut State| toggle_menu(s, "filter-outcome"))
        .on_close(|s: &mut State| s.sessions.menu = None)
        .on_choose(|s: &mut State, v: &str, _: &mut Tx| {
            s.sessions.filters.outcome = Outcome::ALL.into_iter().find(|o| outcome_label(*o) == v);
            super::search(s);
        })
        .build(&p.k, layer);

    let date_set = !f.since.text.trim().is_empty() || !f.until.text.trim().is_empty();
    let advanced_count = usize::from(date_set)
        + usize::from(!f.model.text.trim().is_empty())
        + usize::from(!f.tag.text.trim().is_empty())
        + usize::from(f.outcome.is_some());
    let filters_label = match advanced_count {
        0 => "More filters".into(),
        n => format!("More filters ({n})"),
    };
    let mut filters = row()
        .key("filters")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(harness)
        .children(machine)
        .child(field(
            p,
            "filter-project",
            "Project",
            "All projects · enter a folder",
            &f.project,
            |s| &mut s.sessions.filters.project,
        ))
        .child(
            Button::new(filters_label)
                .variant(ButtonVariant::Outline)
                .icon(if st.filters_expanded {
                    &glyphs::CHEVRON_UP
                } else {
                    &glyphs::CHEVRON_DOWN
                })
                .on_press(|s: &mut State| {
                    s.sessions.menu = None;
                    s.sessions.filters_expanded = !s.sessions.filters_expanded;
                })
                .build(&p.k)
                .key("more-filters")
                .checked(st.filters_expanded),
        );
    if f.any() || !st.query.text.is_empty() {
        filters = filters.child(
            Button::new("Clear all")
                .variant(ButtonVariant::Ghost)
                .on_press(super::clear)
                .build(&p.k)
                .key("clear"),
        );
    }

    let mut c = col()
        .key("header")
        .w_full()
        .px(28.0)
        .pt(22.0)
        .pb(15.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    text("Sessions")
                        .key("heading")
                        .font(p.title())
                        .color(p.ink()),
                )
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(icon(&glyphs::LOCK, 14.0).color(p.muted()).a11y_hidden())
                        .child(p.note("Sensitive values hidden")),
                ),
        )
        .child(bar)
        .child(filters);
    if st.filters_expanded {
        let advanced = col()
            .key("advanced-filters")
            .w_full()
            .gap(8.0)
            .padding(10.0)
            .radius(8.0)
            .fill(p.t.card)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(field(
                        p,
                        "filter-model",
                        "Model",
                        "Any model",
                        &f.model,
                        |s| &mut s.sessions.filters.model,
                    ))
                    .child(field(
                        p,
                        "filter-tag",
                        "Tags",
                        "Tags separated by spaces",
                        &f.tag,
                        |s| &mut s.sessions.filters.tag,
                    ))
                    .child(outcome),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(field(
                        p,
                        "filter-since",
                        "From",
                        "From YYYY-MM-DD",
                        &f.since,
                        |s| &mut s.sessions.filters.since,
                    ))
                    .child(field(
                        p,
                        "filter-until",
                        "To",
                        "To YYYY-MM-DD",
                        &f.until,
                        |s| &mut s.sessions.filters.until,
                    ))
                    .child(
                        Button::new("Apply filters")
                            .variant(ButtonVariant::Outline)
                            .on_press(super::search)
                            .build(&p.k)
                            .key("apply-filters"),
                    ),
            );
        c = c.child(advanced);
    }
    if !st.tags.is_empty() {
        c = c.child(top_tags(st, p));
    }
    if let Some(e) = &st.filter_error {
        c = c.child(
            text(e.clone())
                .key("filter-error")
                .font(p.caption())
                .color(p.bad())
                .wrap(),
        );
    }
    c
}

/// The most used tags on the sessions the other filters match; a press filters by one too, and a
/// second press on it stops.
fn top_tags(st: &SessionsState, p: &Paint) -> El {
    let picked: Vec<String> = st
        .filters
        .tags()
        .iter()
        .map(|t| tags::standard(t))
        .collect();
    let mut chips = row().key("top-tags").w_full().gap(6.0).flex_wrap();
    for (i, t) in st.tags.iter().enumerate() {
        let active = picked.contains(&tags::standard(&t.tag));
        if i >= TOP_TAGS && !active {
            continue;
        }
        let tag = t.tag.clone();
        let mut chip = Button::new(format!("#{} · {}", t.tag, thousands(t.sessions)))
            .variant(if active {
                ButtonVariant::Submit
            } else {
                ButtonVariant::Outline
            })
            .control_size(ControlSize::Small)
            .disabled(st.loading || st.tags_loading)
            .on_press(move |s: &mut State| super::pick_tag(s, &tag));
        if active {
            chip = chip.icon(&glyphs::CLOSE);
        }
        chips = chips.child(chip.build(&p.k).key(format!("top-tag-{i}")).checked(active));
    }
    chips
}

fn field(
    p: &Paint,
    key: &str,
    label: &str,
    placeholder: &str,
    edit: &TextEdit,
    get: fn(&mut State) -> &mut TextEdit,
) -> El {
    TextInput::new(edit)
        .label(label)
        .placeholder(placeholder)
        .width(None)
        .on_edit(get)
        .on_submit(|s: &mut State, _: &mut Tx| super::search(s))
        .build(&p.k)
        .key(key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
}

fn toggle_menu(s: &mut State, key: &'static str) {
    s.sessions.menu = if s.sessions.menu == Some(key) {
        None
    } else {
        Some(key)
    };
}

pub fn outcome_label(o: Outcome) -> &'static str {
    match o {
        Outcome::Done => "Done",
        Outcome::PartlyDone => "Partly done",
        Outcome::Failed => "Failed",
        Outcome::Unknown => "Unknown",
    }
}

fn results(s: &State, p: &Paint) -> El {
    let st = &s.sessions;
    let body = col()
        .key("results")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    let Some(r) = &st.results else {
        let msg = match &st.error {
            Some(e) => e.clone(),
            None => "Reading the archive…".into(),
        };
        return body.child(p.empty("no-results", &msg));
    };
    let summary = match &r.query {
        None => count(r.total, "session"),
        Some(_) if r.total == 1 => "1 session matches".into(),
        Some(_) => format!("{} matching sessions", thousands(r.total)),
    };
    let summary_line = row()
        .w_full()
        .center_y()
        .justify_between()
        .child(
            text(summary)
                .key("summary")
                .font(p.heading())
                .color(p.ink()),
        )
        .child(p.note(if r.query.is_some() {
            "Best match first"
        } else {
            "Newest first"
        }));
    let mut top = col()
        .w_full()
        .px(28.0)
        .pt(14.0)
        .pb(6.0)
        .gap(4.0)
        .child(summary_line);
    for (i, n) in r.notes.iter().enumerate() {
        top = top.child(p.note(n.clone()).key(format!("note-{i}")));
    }
    if let Some(e) = &st.error {
        top = top.child(
            text(e.clone())
                .key("error")
                .font(p.caption())
                .color(p.bad())
                .wrap(),
        );
    }
    let body = body.child(top);
    if r.rows.is_empty() {
        return body.child(p.empty(
            "no-results",
            if r.query.is_some() {
                "No session matches. Try other words, or fewer filters."
            } else {
                "No session matches these filters."
            },
        ));
    }
    let row_count = r.rows.len();
    let p2 = p.clone();
    let words = r
        .query
        .as_deref()
        .map(distill_core::index::query_words)
        .unwrap_or_default();
    body.child(
        col()
            .key("result-rows")
            .w_full()
            .px(28.0)
            .pb(20.0)
            .growth(GrowthSpec::default())
            .virtual_rows(
                row_count + usize::from(r.next.is_some()),
                126.0,
                |_: &State, i| Cow::Owned(format!("session-row-{i}")),
                move |s: &State, i| match s.sessions.results.as_ref().and_then(|r| r.rows.get(i)) {
                    Some(row) => result_row(s, row, i, &p2, &words),
                    None => row().w_full().py(12.0).center().child(
                        Button::new("Load more")
                            .variant(ButtonVariant::Outline)
                            .on_press(super::more)
                            .build(&p2.k)
                            .key("more"),
                    ),
                },
            )
            .virtual_rows_version(st.version),
    )
}

/// One result: its card's title (or the opening), the facts, the summary and tags, the outcome,
/// and the matching passage of a search.
fn result_row(s: &State, r: &ResultRow, i: usize, p: &Paint, words: &[String]) -> El {
    let (title, title_color) = match (&r.card, &r.opening) {
        (Some(c), _) => (
            highlighted(p, &c.card.title, &card_marks(c, "title"), words),
            p.ink(),
        ),
        (None, Opening::Text(t)) => (
            highlighted(p, t, &marks(&r.opening_findings, "o"), words),
            p.ink(),
        ),
        (None, Opening::None) => (text("No message from you"), p.muted()),
        (None, Opening::Withheld(why)) => (text(format!("Withheld: {why}")), p.bad()),
    };
    let head = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            title
                .key("title")
                .font(rune::TextStyle::new(17.0, 620.0).lh(22.0))
                .color(title_color)
                .wrap()
                .max_lines(2)
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(p.icon("right", 14.0, p.muted()).a11y_hidden());
    let mut content = col().grow(1.0).min_w(0.0).gap(6.0).child(head).child(
        text(facts_line(s, &r.facts))
            .key("facts")
            .font(p.caption())
            .color(p.muted())
            .truncate(),
    );
    if let Some(from) = &r.started_from {
        content = content.child(
            p.note(format!(
                "Started from {} · {}",
                from.key(),
                facts_line(s, from)
            ))
            .key("started-from")
            .truncate(),
        );
    }
    if let Some(m) = &r.passage {
        let before = if m.cut_before { "…" } else { "" };
        let after = if m.cut_after { "…" } else { "" };
        let excerpt = format!("{before}{}{after}", m.text);
        let mut ms = cover::fit(&m.text, &marks(&m.findings, "p"));
        for x in &mut ms {
            x.start += before.len();
            x.end += before.len();
        }
        content = content.child(
            col()
                .key("passage")
                .w_full()
                .gap(2.0)
                .mt(4.0)
                .padding(9.0)
                .radius(6.0)
                .fill(p.t.card)
                .child(
                    text(format!("Matched in {}", kind_words(m.kind)))
                        .font(p.caption())
                        .color(p.muted()),
                )
                .child(
                    highlighted(p, &excerpt, &ms, words)
                        .key("passage-text")
                        .font(
                            if matches!(m.kind, EventKind::ToolCall | EventKind::ToolResult) {
                                p.mono()
                            } else {
                                p.text()
                            },
                        )
                        .color(p.ink())
                        .wrap()
                        .max_lines(4),
                ),
        );
    } else if let Some(c) = &r.card {
        content = content.child(
            highlighted(p, &c.card.summary, &card_marks(c, "summary"), words)
                .key("card-summary")
                .font(p.text())
                .color(p.ink())
                .wrap()
                .max_lines(3),
        );
    }

    let mut footer = row().w_full().gap(8.0).center_y().flex_wrap();
    if let Some(c) = &r.card {
        let role = match c.card.outcome {
            Outcome::Done => p.k.c.success,
            Outcome::PartlyDone => p.k.c.warning,
            Outcome::Failed => p.k.c.danger,
            Outcome::Unknown => p.k.c.info,
        };
        footer = footer.child(pill(p, outcome_label(c.card.outcome), role).key("outcome"));
        if !c.card.tags.is_empty() {
            let mut tags = row()
                .key("tags")
                .gap(6.0)
                .center_y()
                .flex_wrap()
                .grow(1.0)
                .min_w(0.0);
            for (n, t) in c.card.tags.iter().enumerate() {
                let shown =
                    cover::cover(p, t, &card_marks(c, &format!("tags/{n}")), |_| false, false);
                tags = tags.child(
                    row().radius(4.0).fill(p.t.hover).px(6.0).py(3.0).child(
                        text(format!("#{}", shown.text))
                            .font(p.caption())
                            .color(p.muted()),
                    ),
                );
            }
            footer = footer.child(tags);
        }
    }
    if let Some(m) = &r.passage {
        let event = m.event;
        let ink = p.brand;
        footer = footer.child(el().grow(1.0)).child(
            Button::new(format!("Jump to event {event}"))
                .label_with(move |font, _| {
                    let label = text(format!("Jump to event {event}")).font(font).color(ink);
                    row()
                        .gap(5.0)
                        .center_y()
                        .child(label)
                        .child(icon(&glyphs::ARROW_RIGHT, 14.0).color(ink).a11y_hidden())
                })
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| super::open_row_at(s, i, event))
                .build(&p.k)
                .key(format!("jump-{i}")),
        );
    }

    let (mark, fill, ink) = match r.facts.harness {
        Harness::ClaudeCode => ("spark", p.k.c.warning.bg, p.k.c.warning.fg),
        Harness::Codex => ("terminal", p.k.c.info.bg, p.k.c.info.fg),
        _ => ("sessions", p.t.hover, p.muted()),
    };
    let open = row()
        .key(format!("result-{i}"))
        .role("button")
        .w_full()
        .px(6.0)
        .py(4.0)
        .radius(7.0)
        .gap(12.0)
        .focusable(true)
        .on_press(move |s: &mut State| super::open_row(s, i))
        .child(
            el().size(35.0, 35.0)
                .radius(8.0)
                .fill(fill)
                .center()
                .child(p.icon(mark, 16.0, ink))
                .a11y_hidden(),
        )
        .child(content);
    col()
        .w_full()
        .pt(9.0)
        .gap(6.0)
        .child(p.k.interactive(open))
        .child(footer.pl(53.0))
        .child(el().h(2.0))
        .child(p.separator())
}

/// Apply search highlights only to words outside the covered chips.
fn highlighted(p: &Paint, source: &str, marks: &[cover::Mark], words: &[String]) -> El {
    let mut shown = cover::cover(p, source, marks, |_| false, false);
    if !words.is_empty() {
        let ranges = visible_matches(&shown.text, &shown.uncopied, words);
        let background = if p.k.dark {
            rune::oklch(0.37, 0.068, 78.0)
        } else {
            rune::oklch(0.91, 0.12, 87.0)
        };
        let ink = if p.k.dark {
            rune::oklch(0.89, 0.105, 82.0)
        } else {
            rune::oklch(0.29, 0.066, 61.0)
        };
        shown.spans.extend(
            ranges
                .into_iter()
                .map(|r| Span::new(r.start, r.end).bg(background, 1.5).color(ink)),
        );
        shown.spans.sort_by_key(|span| span.start);
    }
    let mut view = rich(shown.text, shown.spans);
    for range in shown.uncopied {
        view = view.uncopied(range);
    }
    view
}

fn visible_matches(text: &str, pads: &[Range<usize>], words: &[String]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut from = 0;
    // A pair of pads surrounds each chip. Skip the entire chip, including both pads.
    for pair in pads.as_chunks::<2>().0 {
        match_words(text, from..pair[0].start, words, &mut ranges);
        from = pair[1].end;
    }
    match_words(text, from..text.len(), words, &mut ranges);
    ranges
}

fn match_words(text: &str, section: Range<usize>, words: &[String], out: &mut Vec<Range<usize>>) {
    let mut start = section.start;
    for (i, c) in text[section.clone()]
        .char_indices()
        .chain([(section.len(), ' ')])
    {
        if c.is_alphanumeric() || c == '_' {
            continue;
        }
        let end = section.start + i;
        if start < end {
            let token = &text[start..end];
            if words.contains(&token.to_lowercase()) {
                out.push(start..end);
            } else if token.contains('_') {
                // The word index includes the parts of an underscore-delimited token.
                let mut at = start;
                for part in token.split('_') {
                    if words.contains(&part.to_lowercase()) {
                        out.push(at..at + part.len());
                    }
                    at += part.len() + 1;
                }
            }
        }
        start = end + c.len_utf8();
    }
}

/// `Claude Code · /work/app · claude-opus-5-5 · Nov 10 · 6 events`, after the machine on a primary
/// machine.
pub fn facts_line(s: &State, f: &distill_core::model::SessionFacts) -> String {
    let mut parts: Vec<String> = s.machine_label(f.machine.as_deref()).into_iter().collect();
    parts.push(f.harness.label().to_string());
    if let Some(project) = &f.project {
        parts.push(project.clone());
    }
    if !f.models.is_empty() {
        parts.push(f.models.join(", "));
    }
    if let Some(t) = f.started_at.as_deref().or(f.ended_at.as_deref()) {
        parts.push(ago(t, s.now()));
    }
    parts.push(count(f.counts.events, "event"));
    parts.join(" · ")
}

/// `tool result`, as a passage or heading says it.
pub fn kind_words(k: EventKind) -> &'static str {
    match k {
        EventKind::System => "system text",
        EventKind::User => "your message",
        EventKind::Assistant => "the assistant's reply",
        EventKind::Reasoning => "reasoning",
        EventKind::ToolCall => "a tool call",
        EventKind::ToolResult => "a tool result",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_highlights_skip_covered_text_and_respect_unicode_boundaries() {
        let text = format!("Déployer {pad}‹email›{pad} EMAIL emailed", pad = cover::PAD);
        let pads: Vec<_> = text
            .match_indices(cover::PAD)
            .map(|(i, pad)| i..i + pad.len())
            .collect();
        let expected = vec!["Déployer", "EMAIL"];
        let words = distill_core::index::query_words("déployer email");
        let matches = visible_matches(&text, &pads, &words);
        let visible: Vec<_> = matches.iter().map(|range| &text[range.clone()]).collect();
        assert_eq!(visible, expected);
    }
}
