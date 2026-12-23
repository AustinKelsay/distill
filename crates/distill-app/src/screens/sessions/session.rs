//! One open session: its heading (card or opening, facts) and its events in order, each told
//! apart by a heading and its own type, in virtual rows of at most 40 lines. Every finding is a
//! chip until clicked; a click shows that one, a second covers it again.

use std::borrow::Cow;

use distill_core::model::EventKind;
use distill_core::read::Opening;
use rune::{Color, El, GrowthSpec, ScrollSpec, TextHighlight, Tx, col, rich, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, TextInput};

use super::doc::SessionDoc;
use super::list::{facts_line, outcome_label};
use super::{Loaded, Open, card_marks, marks};
use crate::State;
use crate::cover;
use crate::ui::{Paint, count};

pub fn view(s: &State, o: &Open, p: &Paint) -> El {
    let body = match &o.loaded {
        Loaded::Loading => p.empty("loading", "Reading the session…"),
        Loaded::Refused(why) => p.empty("refused", why),
        Loaded::Failed(e) => p.empty("failed", &format!("Could not read the session: {e}")),
        Loaded::Shown { doc, .. } => events(o, doc, p),
    };
    let mut layout = col().w_full().h_full().child(header(s, o, p));
    if let Some(doc) = o.doc() {
        layout = layout.child(find_bar(o, doc, p));
    }
    layout.child(p.separator()).child(body.grow(1.0).min_h(0.0))
}

fn shown(o: &Open) -> impl Fn(&str) -> bool + '_ {
    |id| o.revealed.contains(id)
}

fn on_chip(s: &mut State, id: &str, _: &mut Tx) {
    super::toggle(s, id);
}

fn header(s: &State, o: &Open, p: &Paint) -> El {
    let r = &o.row;
    let title = match (&r.card, &r.opening) {
        (Some(c), _) => cover::text(p, &c.card.title, &card_marks(c, "title"), shown(o), true),
        (None, Opening::Text(t)) => {
            cover::text(p, t, &marks(&r.opening_findings, "o"), shown(o), true)
        }
        (None, _) => text(r.facts.key()),
    }
    .key("session-title")
    .font(p.title())
    .color(p.ink())
    .wrap()
    .selectable(true)
    .on_link(on_chip);
    let facts = match &o.loaded {
        Loaded::Shown { facts, .. } => facts_line(s, facts),
        _ => facts_line(s, &r.facts),
    };
    let mut about = col().grow(1.0).min_w(0.0).gap(4.0).child(title).child(
        text(facts)
            .key("session-facts")
            .font(p.caption())
            .color(p.muted())
            .wrap(),
    );
    if let Some(c) = &r.card {
        about = about.child(
            cover::text(
                p,
                &c.card.summary,
                &card_marks(c, "summary"),
                shown(o),
                true,
            )
            .key("session-summary")
            .font(p.text())
            .color(p.ink())
            .wrap()
            .selectable(true)
            .on_link(on_chip),
        );
        // A tag filters the list when pressed if the tags in use, asked again on opening, list it;
        // one with a finding stays covered. Any other the owner can hide, and add one (#158).
        let mut tags = row()
            .key("session-tags")
            .gap(6.0)
            .center_y()
            .flex_wrap()
            .child(
                text(format!("Outcome: {}", outcome_label(c.card.outcome)))
                    .font(p.caption())
                    .color(p.muted()),
            );
        for (n, t) in c.card.tags.iter().enumerate() {
            let ms = card_marks(c, &format!("tags/{n}"));
            let st = &s.sessions;
            tags = tags.child(if ms.is_empty() && st.tags.iter().any(|c| c.tag == *t) {
                let tag = t.clone();
                Button::new(format!("#{t}"))
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .disabled(st.loading || st.tags_loading)
                    .on_press(move |s: &mut State| super::only_tag(s, &tag))
                    .build(&p.k)
                    .key(format!("session-tag-{n}"))
            } else {
                text(format!(
                    "#{}",
                    cover::cover(p, t, &ms, |_| false, false).text
                ))
                .font(p.caption())
                .color(p.muted())
            });
            if ms.is_empty() {
                let tag = t.clone();
                tags = tags.child(
                    Button::new("×")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .disabled(o.tagging)
                        .on_press(move |s: &mut State| super::retag(s, None, Some(tag.clone())))
                        .build(&p.k)
                        .key(format!("hide-tag-{n}"))
                        .label(format!("Hide #{t}")),
                );
            }
        }
        let add = TextInput::new(&o.new_tag)
            .placeholder("Add a tag")
            .width(Some(160.0))
            .on_edit(|s: &mut State| {
                &mut s.sessions.open.as_mut().expect("an open session").new_tag
            })
            .on_submit(|s: &mut State, _: &mut Tx| add_tag(s))
            .build(&p.k)
            .key("new-tag");
        tags = tags.child(add).child(
            Button::new("Add")
                .control_size(ControlSize::Small)
                .disabled(o.tagging || o.new_tag.text.trim().is_empty())
                .on_press(add_tag)
                .build(&p.k)
                .key("add-tag"),
        );
        about = about.child(tags);
        if let Some(e) = &o.tag_error {
            about = about.child(
                text(e.clone())
                    .key("tag-error")
                    .font(p.caption())
                    .color(p.bad())
                    .wrap(),
            );
        }
    }
    let back = Button::new(match o.from {
        Some(from) => format!("Back to {}", crate::nav::entry(from).label),
        None => "Back to Sessions".into(),
    })
    .icon(crate::icons::glyph("left"))
    .control_size(ControlSize::Small)
    .variant(ButtonVariant::Ghost)
    .on_press(super::close)
    .build(&p.k)
    .key("back");
    let shown = o.revealed.len();
    let status = if shown == 0 {
        "Values hidden".into()
    } else {
        format!("{} shown", count(shown as u64, "value"))
    };
    col()
        .key("session-header")
        .w_full()
        .px(28.0)
        .pt(12.0)
        .pb(16.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(back)
                .child(
                    row()
                        .center_y()
                        .gap(6.0)
                        .child(p.icon("lock", 13.0, p.muted()))
                        .child(p.note(status)),
                ),
        )
        .child(about)
}

fn find_bar(o: &Open, doc: &SessionDoc, p: &Paint) -> El {
    let find = &o.find;
    let idle = find.query != find.edit.text.trim() || find.query.is_empty();
    let has_matches = !find.hits.is_empty();
    let summary = if idle {
        if cfg!(target_os = "macos") {
            "⌘F".into()
        } else {
            "Ctrl+F".into()
        }
    } else if has_matches {
        format!("{} of {}", find.current + 1, find.hits.len())
    } else {
        "No matches".into()
    };
    let step = |previous: bool| {
        IconButton::new(if previous {
            p.k.glyph.chevron_up
        } else {
            p.k.glyph.chevron_down
        })
        .label(if previous {
            "Previous match"
        } else {
            "Next match"
        })
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .disabled(find.edit.text.trim().is_empty() || (!idle && !has_matches))
        .on_press_tx(move |s, tx| super::step_match(s, tx, previous))
        .build(&p.k)
        .key(if previous { "prev-match" } else { "next-match" })
    };
    let clear = IconButton::new(p.k.glyph.clear)
        .label("Clear session search")
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .disabled(find.edit.text.is_empty())
        .on_press(super::clear_find)
        .build(&p.k)
        .key("clear-find");
    let field = TextInput::new(&find.edit)
        .height(38.0)
        .label("Find in session")
        .placeholder("Find in session by text, finding type, or fingerprint")
        .leading_icon(p.k.glyph.search)
        .on_edit(|s: &mut State| &mut s.sessions.open.as_mut().expect("an open session").find.edit)
        .on_submit(|s, tx| super::step_match(s, tx, false))
        .trailing(
            row()
                .center_y()
                .gap(4.0)
                .child(p.note(summary))
                .child(step(true))
                .child(step(false))
                .child(clear),
        )
        .build(&p.k)
        .key("session-find");
    let note = if doc.findings == 0 {
        "No secrets or personal details found.".to_owned()
    } else {
        format!(
            "{} · {}. Select a cover to show its value. Leaving the session hides it again.",
            count(doc.findings as u64, "finding"),
            count(doc.secrets as u64, "secret"),
        )
    };
    col()
        .w_full()
        .px(28.0)
        .pb(12.0)
        .gap(9.0)
        .child(row().w_full().child(field.grow(1.0).min_w(0.0)))
        .child(p.note(note).key("findings-note"))
}

fn events(o: &Open, doc: &SessionDoc, p: &Paint) -> El {
    let p2 = p.clone();
    let list = col()
        .key("events")
        .w_full()
        .pb(28.0)
        .growth(GrowthSpec::default())
        .selection_group(true)
        .virtual_rows(
            doc.blocks.len(),
            60.0,
            |_: &State, i| Cow::Owned(format!("block-{i}")),
            move |s: &State, i| match s.sessions.open.as_ref() {
                Some(o) => block(o, i, &p2),
                None => col(),
            },
        )
        .virtual_rows_version(&o.key);
    col()
        .key("session")
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
}

/// How an event kind looks: its heading, the colour of its mark, and its text's type.
struct Look {
    words: &'static str,
    shown: &'static str,
    mark: Color,
    mono: bool,
    quiet: bool,
}

fn look(p: &Paint, k: EventKind, error: bool) -> Look {
    match k {
        EventKind::System => Look {
            words: "system",
            shown: "System",
            mark: p.off(),
            mono: false,
            quiet: true,
        },
        EventKind::User => Look {
            words: "you",
            shown: "You",
            mark: p.k.c.info.icon,
            mono: false,
            quiet: false,
        },
        EventKind::Assistant => Look {
            words: "assistant",
            shown: "Assistant",
            mark: p.good(),
            mono: false,
            quiet: false,
        },
        EventKind::Reasoning => Look {
            words: "reasoning",
            shown: "Reasoning",
            mark: p.faint(),
            mono: false,
            quiet: true,
        },
        EventKind::ToolCall => Look {
            words: "tool call",
            shown: "Tool call",
            mark: p.warn(),
            mono: true,
            quiet: false,
        },
        EventKind::ToolResult => Look {
            words: "tool result",
            shown: "Tool result",
            mark: if error { p.bad() } else { p.faint() },
            mono: true,
            quiet: false,
        },
    }
}

fn block(o: &Open, i: usize, p: &Paint) -> El {
    let Some(doc) = o.doc() else { return col() };
    let Some(b) = doc.blocks.get(i) else {
        return col();
    };
    let e = &doc.events[b.event];
    let l = look(p, e.kind, e.is_error);
    let chosen = o.find.hits.get(o.find.current);
    let active = chosen.map_or(o.event_block == Some(i), |hit| hit.block == i);
    let mut c = col()
        .w_full()
        .px(28.0)
        .pt(if b.first { 8.0 } else { 0.0 })
        .pb(2.0);
    if b.first && i > 0 {
        c = c.child(p.separator());
    }
    let mut event = col()
        .w_full()
        .gap(6.0)
        .px(12.0)
        .py(if b.first { 10.0 } else { 0.0 });
    if active {
        event = event
            .fill(p.brand_soft())
            .radius(9.0)
            .border(p.hair, p.brand.alpha(0.50));
    }
    if b.first {
        let mut label = format!("Event {}, {}", e.seq, l.words);
        let mut shown = l.shown.to_string();
        if let Some(t) = &e.tool {
            label.push_str(&format!(", {t}"));
            shown.push_str(&format!(" · {t}"));
        }
        if e.is_error {
            label.push_str(", error");
            shown.push_str(" · error");
        }
        if let Some(m) = e
            .model
            .as_deref()
            .filter(|_| e.kind == EventKind::Assistant)
        {
            shown.push_str(&format!(" · {m}"));
        }
        let mut head = row()
            .key("event-head")
            .role("heading")
            .label(label)
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .size(27.0, 27.0)
                    .center()
                    .radius(6.0)
                    .fill(l.mark.alpha(0.16))
                    .child(p.icon(
                        match e.kind {
                            EventKind::User => "user",
                            EventKind::Assistant => "spark",
                            EventKind::ToolCall => "terminal",
                            EventKind::ToolResult => "layers",
                            _ => "info",
                        },
                        15.0,
                        l.mark,
                    ))
                    .a11y_hidden(),
            )
            .child(
                text(shown)
                    .font(p.k.ty.ui_medium)
                    .color(if l.quiet { p.muted() } else { p.ink() })
                    .a11y_hidden(),
            )
            .child(col().grow(1.0))
            .child(
                text(format!("#{}", e.seq))
                    .font(p.caption())
                    .color(p.faint())
                    .a11y_hidden(),
            );
        if let Some(ts) = &e.ts {
            head = head.child(
                text(time_of(ts))
                    .font(p.caption())
                    .color(p.faint())
                    .a11y_hidden(),
            );
        }
        event = event.child(head);
    }
    let src = &e.text[b.start..b.end];
    let ms: Vec<cover::Mark> = e
        .marks
        .iter()
        .filter(|m| m.start >= b.start && m.end <= b.end)
        .map(|m| cover::Mark {
            start: m.start - b.start,
            end: m.end - b.start,
            ..m.clone()
        })
        .collect();
    let body = if src.is_empty() && b.first {
        text("(no text)").font(p.caption()).color(p.faint())
    } else {
        let font = if l.mono { p.mono() } else { p.text().lh(20.0) };
        let covered = cover::cover(p, src, &ms, shown(o), true);
        let from = o.find.hits.partition_point(|m| m.last_block < i);
        let highlights = o.find.hits[from..]
            .iter()
            .take_while(|m| m.block <= i)
            .filter_map(|m| {
                let range = covered_range(
                    m.range.start.saturating_sub(b.start)..m.range.end.min(b.end) - b.start,
                    &ms,
                    &covered,
                )?;
                let current = chosen == Some(m);
                let mut mark = TextHighlight::new(
                    range,
                    if current {
                        p.brand_soft()
                    } else {
                        p.warn().alpha(0.20)
                    },
                );
                if current && m.block == i {
                    mark = mark.key("reader-match").ring(p.brand, 1.0);
                }
                Some(mark)
            })
            .collect::<Vec<_>>();
        let mut visible = rich(covered.text, covered.spans).text_highlights(highlights);
        for link in covered.links {
            visible = visible.link(link);
        }
        for range in covered.uncopied {
            visible = visible.uncopied(range);
        }
        visible
            .key(format!("text-{i}"))
            .font(font)
            .color(if l.quiet { p.muted() } else { p.ink() })
            .selectable(true)
            .wrap()
            .w_full()
            .on_link(on_chip)
    };
    // Tool calls and results sit on a quiet fill; messages and reasoning on the page.
    let body = if l.mono {
        col().w_full().pl(35.0).child(
            col()
                .w_full()
                .px(12.0)
                .py(if b.first { 8.0 } else { 0.0 })
                .radius(7.0)
                .fill(p.t.hover)
                .child(body),
        )
    } else {
        col().w_full().pl(35.0).child(body)
    };
    c.child(event.child(body))
}

/// Translate a matched visible substring or a matched cover to the rich text's
/// coordinates. Each cover has a link on its label and one padding character on
/// either side.
fn covered_range(
    source: std::ops::Range<usize>,
    marks: &[cover::Mark],
    covered: &cover::Covered,
) -> Option<std::ops::Range<usize>> {
    let mut src_at = 0;
    let mut out_at = 0;
    for (m, pads) in marks.iter().zip(covered.uncopied.as_chunks::<2>().0) {
        let rendered = pads[0].end..pads[1].start;
        if source.end <= m.start {
            break;
        }
        if source.start < m.end {
            return (source.start == m.start && source.end == m.end).then_some(rendered);
        }
        src_at = m.end;
        out_at = pads[1].end;
    }
    Some(out_at + source.start - src_at..out_at + source.end - src_at)
}

/// `10:00:05` from an RFC 3339 time, in UTC.
fn time_of(ts: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|t| t.with_timezone(&chrono::Utc).format("%H:%M:%S").to_string())
        .unwrap_or_else(|_| ts.to_string())
}

/// Add the tag written in the open session's field.
fn add_tag(s: &mut State) {
    let Some(t) = s
        .sessions
        .open
        .as_ref()
        .map(|o| o.new_tag.text.trim().to_string())
    else {
        return;
    };
    if !t.is_empty() {
        super::retag(s, Some(t), None);
    }
}
