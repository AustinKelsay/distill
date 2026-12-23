//! Task-oriented help with links into the app. The Guide searches only its built-in text.

use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};

use crate::State;
use crate::nav::{self, Screen};
use crate::screens::setup;
use crate::ui::Paint;

#[derive(Default)]
pub struct GuideState {
    query: TextEdit,
    topic: Topic,
}

impl GuideState {
    pub fn focus_findings(&mut self) {
        self.query.clear();
        self.topic = Topic::Findings;
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Topic {
    #[default]
    Intro,
    Sessions,
    Findings,
    Reveals,
    ReadLog,
    Models,
    Setup,
    Backups,
    Machines,
    Integrations,
}

struct Article {
    topic: Topic,
    title: &'static str,
    intro: &'static str,
    steps: &'static [(&'static str, &'static str)],
    note: Option<(&'static str, &'static str)>,
    commands: &'static [&'static str],
    links: &'static [(&'static str, Screen, Option<usize>)],
}

const ARTICLES: &[Article] = &[
    Article {
        topic: Topic::Intro,
        title: "How it works",
        intro: "DISTILL keeps a private, searchable archive of your agent sessions. The app is where you search, inspect findings, and decide who gets access.",
        steps: &[
            (
                "Capture",
                "On each scheduled run, DISTILL copies sessions from Claude Code, Codex, Cursor, and other selected harnesses. Captures stay in your archive after a harness drops its local copy.",
            ),
            (
                "Find",
                "DISTILL scans sessions for secrets such as keys and tokens and personal details such as email addresses. Findings become visible as their scans complete.",
            ),
            (
                "Organize",
                "Optional models add titles, summaries, tags, and search by meaning. Word search works without those models.",
            ),
        ],
        note: None,
        commands: &[],
        links: &[("Open sessions", Screen::Sessions, None)],
    },
    Article {
        topic: Topic::Sessions,
        title: "Search sessions",
        intro: "Search by the words you remember or, when you have a semantic index, by meaning.",
        steps: &[
            (
                "Narrow the archive",
                "Filter by harness, project, date, and tag. Clear filters to broaden your search.",
            ),
            (
                "Open a match",
                "Open the session or jump to a matched event. Find in session lets you move through matches in the reader.",
            ),
        ],
        note: None,
        commands: &[],
        links: &[("Open sessions", Screen::Sessions, None)],
    },
    Article {
        topic: Topic::Findings,
        title: "Find exposed secrets",
        intro: "Findings groups each detected secret by fingerprint. The same value can appear in several sessions. A match tells you where it appeared in your archive. It doesn’t tell you whether anyone else saw it.",
        steps: &[
            (
                "Search by type or fingerprint",
                "Try “GitHub token” or a short fingerprint like #7e4b9c2a. Use the fingerprint from a placeholder when you have it. Leave the secret value out of the search.",
            ),
            (
                "Choose a session",
                "Check the project, harness, and date. Open a matching event to see what happened around it.",
            ),
            (
                "Inspect a covered value if needed",
                "Select its cover to view the value. Leaving the session covers it again.",
            ),
        ],
        note: Some((
            "Viewing and releasing are separate actions",
            "A model needs a separate, one-time approval in Reveals.",
        )),
        commands: &[],
        links: &[
            ("Open Findings", Screen::Findings, None),
            ("Review reveals", Screen::Reveals, None),
        ],
    },
    Article {
        topic: Topic::Reveals,
        title: "Review reveal requests",
        intro: "A caller at a trusted provider can ask DISTILL for a specific value. Only the owner can approve it in the app.",
        steps: &[
            (
                "Check the recipient",
                "Read the provider, model, and reason before making a decision. The reason is supplied by the requester.",
            ),
            (
                "Check the requested values",
                "Use the fingerprints and the linked session to identify what would be released.",
            ),
            (
                "Release once or deny",
                "Approval lets that caller collect the named values once before the request expires. Denial releases nothing.",
            ),
        ],
        note: Some((
            "Open the Read log for history",
            "The log records requests, approvals, denials, and collections.",
        )),
        commands: &[],
        links: &[
            ("Open Reveals", Screen::Reveals, None),
            ("Open Read log", Screen::ReadLog, None),
        ],
    },
    Article {
        topic: Topic::ReadLog,
        title: "Understand the read log",
        intro: "The Read log records reads, refusals, and reveal decisions. Entries identify the action and caller without including session text or secret values.",
        steps: &[
            (
                "Find an entry",
                "Search by caller, session, request ID, or fingerprint. Narrow the result with dates or an action filter.",
            ),
            (
                "Trace a request",
                "Find the request in the log and follow its ID to check whether it was approved, denied, or collected.",
            ),
        ],
        note: None,
        commands: &[],
        links: &[("Open Read log", Screen::ReadLog, None)],
    },
    Article {
        topic: Topic::Models,
        title: "Models and privacy",
        intro: "Cards and the detail scan can use a local model or a trusted remote provider chosen in Setup. Search by meaning uses embeddings generated on this machine.",
        steps: &[
            (
                "You, in the app",
                "Detected secrets and personal details are covered until you choose to view a value.",
            ),
            (
                "Trusted providers",
                "Readers receive secret placeholders by default. Personal details stay as written by default. A model needs your approval to collect a secret value.",
            ),
            (
                "Untrusted callers",
                "DISTILL refuses their reads and records them in the Read log.",
            ),
        ],
        note: Some((
            "Check where processing runs",
            "The Models step explains where your current choices send session text.",
        )),
        commands: &[],
        links: &[(
            "Open model settings",
            Screen::Setup,
            Some(setup::MODELS_STEP),
        )],
    },
    Article {
        topic: Topic::Setup,
        title: "Set up your archive",
        intro: "Choose what to capture, where it lives, and how often DISTILL runs. You can revisit Setup after your first run.",
        steps: &[
            (
                "Choose your harnesses and archive location",
                "Capture from the harnesses you use. The Home folder step shows where DISTILL keeps your archive.",
            ),
            (
                "Review access and privacy",
                "Check trusted providers, model runtimes, and privacy options. Models are optional.",
            ),
            (
                "Configure your schedule",
                "Choose an interval and select Finish to save the draft and install the schedule. Setup also lets you add backup targets and linked machines.",
            ),
        ],
        note: None,
        commands: &[],
        links: &[("Open Setup", Screen::Setup, Some(0))],
    },
    Article {
        topic: Topic::Backups,
        title: "Backups and recovery",
        intro: "Add an external drive, mounted share, or synced folder in Setup to keep another copy. DISTILL encrypts the backup before it leaves this machine.",
        steps: &[
            (
                "Keep your backup key",
                "Save a copy of the key somewhere separate from the machine and your backup target. You need it to restore.",
            ),
            (
                "Review and verify",
                "Use Overview to check the latest backup, run a backup, or verify a target.",
            ),
        ],
        note: None,
        commands: &[],
        links: &[
            ("Open backup settings", Screen::Setup, Some(setup::BACKUPS)),
            ("Open Overview", Screen::Overview, None),
        ],
    },
    Article {
        topic: Topic::Machines,
        title: "Linked machines",
        intro: "A linked machine captures its own sessions. The primary machine pulls those captures over SSH on each scheduled run.",
        steps: &[
            (
                "Configure the linked machine",
                "Initialize it as linked and install the capture schedule there.",
            ),
            (
                "Set up SSH and check the connection",
                "Follow docs/machines.md to authorize the primary machine’s key for capture exports. Add the linked machine in Setup, then select Check.",
            ),
        ],
        note: None,
        commands: &["distill init --linked <name>", "distill schedule install"],
        links: &[(
            "Open machine settings",
            Screen::Setup,
            Some(setup::MACHINES),
        )],
    },
    Article {
        topic: Topic::Integrations,
        title: "Terminal and MCP",
        intro: "Search from a terminal or give an agent access through the MCP server. Pass the provider name that the agent runs at.",
        steps: &[],
        note: None,
        commands: &[
            "distill search \"<words>\" --provider <provider>",
            "claude mcp add distill -- distill-mcp --provider <provider>",
        ],
        links: &[("Open trusted providers", Screen::Setup, Some(2))],
    },
];

pub fn open(_: &mut State) {}

pub fn open_topic(s: &mut State, topic: Topic) {
    s.guide.query.clear();
    s.guide.topic = topic;
    nav::go(s, Screen::Guide);
}

fn relevant(article: &Article, query: &str) -> bool {
    let contents = std::iter::once(article.title)
        .chain(std::iter::once(article.intro))
        .chain(article.steps.iter().flat_map(|(name, desc)| [*name, *desc]))
        .chain(
            article
                .note
                .into_iter()
                .flat_map(|(name, desc)| [name, desc]),
        )
        .chain(article.commands.iter().copied())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    query.split_whitespace().all(|word| contents.contains(word))
}

pub fn view(s: &State, p: &Paint, _: &mut Vec<El>) -> El {
    let set_up = s.config.is_some();
    let start = Button::new(if set_up { "Open Setup" } else { "Start setup" })
        .variant(if set_up {
            ButtonVariant::Ghost
        } else {
            ButtonVariant::Submit
        })
        .on_press(|s: &mut State| nav::go(s, Screen::Setup))
        .build(&p.k)
        .key("start");
    let query = s.guide.query.text.to_lowercase();
    let matches: Vec<&Article> = ARTICLES
        .iter()
        .filter(|article| relevant(article, &query))
        .collect();
    let selected = matches
        .iter()
        .find(|a| a.topic == s.guide.topic)
        .or(matches.first())
        .copied();
    let search = TextInput::new(&s.guide.query)
        .label("Search the guide")
        .placeholder("Search the guide")
        .leading_icon(crate::icons::glyph("search"))
        .height(43.0)
        .on_action(|s: &mut State, _: &mut Tx| s.guide.query.clear())
        .width(None)
        .on_edit(|s: &mut State| &mut s.guide.query)
        .on_submit(|s: &mut State, _: &mut Tx| {
            let query = s.guide.query.text.to_lowercase();
            if let Some(first) = ARTICLES.iter().find(|article| relevant(article, &query)) {
                s.guide.topic = first.topic;
            }
        });
    let search = if query.is_empty() {
        search
    } else {
        search.clear_button()
    };
    let mut search_kit = p.k.clone();
    search_kit.c.bg_base = p.t.card;
    let search = search
        .build(&search_kit)
        .key("guide-search")
        .border(p.hair, p.t.separator);

    col()
        .key("scroll")
        .w_full()
        .h_full()
        .px(if p.width < 980.0 { 22.0 } else { 30.0 })
        .pb(24.0)
        .gap(18.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            row()
                .w_full()
                .h(62.0)
                .center_y()
                .justify_between()
                .child(text("Guide").key("title").font(p.title()).color(p.ink()))
                .child(start),
        )
        .child(hero(p))
        .child(search)
        .child(if let Some(selected) = selected {
            row()
                .w_full()
                .gap(if p.width < 980.0 { 15.0 } else { 26.0 })
                .child(topics(p, &matches, selected.topic))
                .child(el().w(p.hair).h_full().fill(p.t.separator).a11y_hidden())
                .child(article(p, selected))
        } else {
            p.empty(
                "guide-empty",
                "No topics match your search. Try “backups” or “secrets”.",
            )
        })
}

fn hero(p: &Paint) -> El {
    p.card()
        .key("hero")
        .padding(19.0)
        .gradient(p.t.card.mix(p.brand, 0.08), p.t.card)
        .child(
            row()
                .w_full()
                .gap(18.0)
                .center_y()
                .child(p.logo(54.0))
                .child(
                    col()
                        .gap(5.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            text("Your private session archive")
                                .font(rune::TextStyle::new(19.0, 650.0).lh(23.0))
                                .color(p.ink())
                                .wrap(),
                        )
                        .child(p.note(
                            "Learn what DISTILL captures, how to find it, and who can read it.",
                        )),
                ),
        )
}

fn topics(p: &Paint, articles: &[&Article], current: Topic) -> El {
    let mut list = col()
        .key("topics")
        .role("list")
        .label("Guide topics")
        .w(if p.width < 980.0 { 160.0 } else { 208.0 })
        .gap(4.0)
        .child(
            text("TOPICS")
                .font(p.caption().tracking(1.0))
                .color(p.muted())
                .px(8.0)
                .pb(7.0),
        );
    for &a in articles {
        let topic = a.topic;
        let chosen = topic == current;
        list = list.child(
            p.k.interactive(
                row()
                    .key(format!("topic-{}", a.topic as usize))
                    .role("button")
                    .label(a.title)
                    .checked(chosen)
                    .focusable(true)
                    .on_press(move |s: &mut State| s.guide.topic = topic)
                    .center_y()
                    .h(36.0)
                    .radius(7.0)
                    .px(8.0)
                    .gap(4.0)
                    .fill(if chosen {
                        p.brand_soft()
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(
                        text(a.title)
                            .font(if chosen { p.k.ty.ui_medium } else { p.text() })
                            .color(if chosen { p.brand } else { p.muted() })
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                            .a11y_hidden(),
                    )
                    .child(if chosen {
                        p.icon("right", 14.0, p.brand)
                    } else {
                        el()
                    }),
            ),
        );
    }
    list
}

fn article(p: &Paint, a: &Article) -> El {
    let mut body = col()
        .key("article")
        .grow(1.0)
        .min_w(0.0)
        .gap(13.0)
        .child(
            text(a.title)
                .key("article-title")
                .font(rune::TextStyle::new(21.0, 650.0))
                .color(p.ink())
                .wrap(),
        )
        .child(text(a.intro).font(p.text()).color(p.muted()).wrap());
    for (i, (name, desc)) in a.steps.iter().enumerate() {
        body = body.child(
            row()
                .w_full()
                .gap(9.0)
                .child(
                    row()
                        .size(23.0, 23.0)
                        .center()
                        .radius(12.0)
                        .fill(p.brand_soft())
                        .child(text((i + 1).to_string()).font(p.caption()).color(p.brand))
                        .a11y_hidden(),
                )
                .child(
                    col()
                        .gap(3.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(*name).font(p.heading()).color(p.ink()).wrap())
                        .child(text(*desc).font(p.text()).color(p.muted()).wrap()),
                ),
        );
    }
    if let Some((heading, note)) = a.note {
        body = body.child(
            p.card().padding(13.0).child(
                row()
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(p.icon("lock", 17.0, p.brand))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(text(heading).font(p.heading()).color(p.ink()).wrap())
                            .child(p.note(note)),
                    ),
            ),
        );
    }
    for cmd in a.commands {
        body = body.child(
            p.card()
                .padding(10.0)
                .child(text(*cmd).font(p.mono()).color(p.ink()).wrap()),
        );
    }
    let mut links = row().key("guide-links").w_full().flex_wrap().gap(9.0);
    for (i, &(label, screen, step)) in a.links.iter().enumerate() {
        links = links.child(
            Button::new(label)
                .variant(if i == 0 {
                    ButtonVariant::Submit
                } else {
                    ButtonVariant::Ghost
                })
                .on_press(move |s: &mut State| {
                    nav::go(s, screen);
                    if let Some(index) = step {
                        s.setup.go(index);
                    }
                })
                .build(&p.k)
                .key(format!("guide-link-{i}")),
        );
    }
    body.child(p.separator()).child(links)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;
    use crate::tests::{press, runtime_sized, settle, shows, text_of};

    #[test]
    fn guide_search_finds_help_from_the_body_of_an_article() {
        let mut rt = runtime_sized(fixture::fresh(), (860.0, 600.0));
        press(&mut rt, "nav-guide");
        press(&mut rt, "guide-search/value/input");
        rt.paste("GITHUB TOKEN");
        settle(&mut rt);
        assert_eq!(text_of(&rt, "article-title"), "Find exposed secrets");
        assert!(!shows(&rt, "How it works"));

        rt.update(|s, _| s.guide.query.replace_text("impossible guide query"));
        settle(&mut rt);
        assert!(shows(&rt, "No topics match your search"));
        press(&mut rt, "guide-search/action");
        assert_eq!(text_of(&rt, "article-title"), "How it works");
    }

    #[test]
    fn guide_links_to_findings_and_to_individual_setup_steps() {
        let mut state = fixture::running();
        state.screen = Screen::Guide;
        state.guide.focus_findings();
        let mut rt = runtime_sized(state, (1080.0, 860.0));
        press(&mut rt, "guide-link-0");
        assert_eq!(rt.state.screen, Screen::Findings);

        rt.update(|s, _| open_topic(s, Topic::Backups));
        settle(&mut rt);
        press(&mut rt, "guide-link-0");
        assert_eq!(rt.state.screen, Screen::Setup);
        assert_eq!(rt.state.setup.step, setup::BACKUPS);
        press(&mut rt, "setup-guide");
        assert_eq!(rt.state.screen, Screen::Guide);
        assert_eq!(text_of(&rt, "article-title"), "Set up your archive");
    }
}
