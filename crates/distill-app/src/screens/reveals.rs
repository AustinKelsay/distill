//! Reveals (#87): the reveal requests waiting for the owner, and the one place a request is
//! approved or denied (ADR 0004). Each request shows exactly what it asks for: the caller, each
//! secret by kind and fingerprint, the session, the reason in the caller's words, and the time
//! left before it expires. A request names secrets by fingerprint and holds no value, so no value
//! is ever on this screen.
//!
//! Approving takes two presses: the first names what will be released and to whom, the second
//! approves. Denying takes one. Both call core (`reveal::approve`, `reveal::deny`) on one request,
//! then reload the list; a request answered elsewhere, or expired, says so.

use distill_core::reveal::{self, Request};
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::State;
use crate::cover::chip;
use crate::jobs::{self, Job};
use crate::nav::Screen;
use crate::screens::{read_log, sessions};
use crate::ui::{Paint, ago, count, left, pill};

/// How often the list reloads while it shows: requests arrive while the app is open.
const REFRESH_SECS: f64 = 30.0;

#[derive(Default)]
pub struct RevealsState {
    /// The requests waiting, newest first; None until the first list lands.
    pub requests: Option<Vec<Request>>,
    pub loading: bool,
    /// Why the list could not be read.
    pub list_error: Option<String>,
    /// Why the last answer, or opening a session, failed.
    pub error: Option<String>,
    /// The request whose approval waits for its second press.
    pub confirming: Option<String>,
    /// The request being answered, so a second press does nothing.
    pub answering: Option<String>,
    /// What the last answer did.
    pub notice: Option<String>,
    pub next_refresh: f64,
}

pub fn open(s: &mut State) {
    s.reveals.confirming = None;
    s.reveals.error = None;
    load(s);
}

/// Ask core for the requests waiting.
pub fn load(s: &mut State) {
    s.reveals.loading = true;
    s.ask(Job::new("reveals", |core| {
        let r = reveal::pending(&core.home).map_err(jobs::line);
        Box::new(move |s: &mut State| {
            let st = &mut s.reveals;
            st.loading = false;
            match r {
                Ok(list) => {
                    if st
                        .confirming
                        .as_ref()
                        .is_some_and(|id| !list.iter().any(|r| &r.id == id))
                    {
                        st.confirming = None;
                    }
                    // The navigation's count follows the list as soon as it changes.
                    if let Some(status) = s.overview.status.as_mut() {
                        status.pending_reveals = list.len() as u64;
                    }
                    s.reveals.requests = Some(list);
                    s.reveals.list_error = None;
                }
                Err(e) => st.list_error = Some(format!("Could not list the requests: {e}")),
            }
        })
    }));
}

/// Reload every [`REFRESH_SECS`] while the screen shows; returns how long to sleep.
pub fn refresh(s: &mut State, clock: f64) -> Option<f64> {
    if s.screen != Screen::Reveals {
        return None;
    }
    if clock >= s.reveals.next_refresh {
        if s.reveals.next_refresh > 0.0 && !s.reveals.loading {
            load(s);
        }
        s.reveals.next_refresh = clock + REFRESH_SECS;
    }
    Some((s.reveals.next_refresh - clock).max(0.5))
}

/// The first press on Approve: name what will be released, and wait for the second.
fn ask_to_approve(s: &mut State, id: &str) {
    s.reveals.confirming = Some(id.to_string());
    s.reveals.notice = None;
}

fn cancel(s: &mut State) {
    s.reveals.confirming = None;
}

/// Approve or deny request `id`, then reload the list.
fn answer(s: &mut State, id: &str, approve: bool) {
    let st = &mut s.reveals;
    if st.answering.is_some() || (approve && st.confirming.as_deref() != Some(id)) {
        return;
    }
    st.answering = Some(id.to_string());
    st.confirming = None;
    let id = id.to_string();
    let what = if approve {
        "approve reveal"
    } else {
        "deny reveal"
    };
    s.ask(Job::new(what, move |core| {
        let r = if approve {
            reveal::approve(&core.home, &id)
        } else {
            reveal::deny(&core.home, &id)
        }
        .map_err(jobs::line);
        Box::new(move |s: &mut State| {
            let st = &mut s.reveals;
            st.answering = None;
            match r {
                Ok(r) if approve => {
                    st.notice = Some(format!(
                        "Approved. {} may collect {} from {} once, until {}.",
                        r.caller,
                        count(r.secrets.len() as u64, "secret"),
                        r.session,
                        when(&r.expires_at)
                    ));
                    st.error = None;
                }
                Ok(r) => {
                    st.notice = Some(format!(
                        "Denied. {} gets nothing from request {}.",
                        r.caller, r.id
                    ));
                    st.error = None;
                }
                Err(e) => {
                    st.notice = None;
                    st.error = Some(format!(
                        "Could not {} it: {e}",
                        if approve { "approve" } else { "deny" }
                    ));
                }
            }
            load(s);
        })
    }));
}

/// `Nov 16, 14:05 UTC` from an RFC 3339 time.
fn when(rfc3339: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .map(|t| {
            t.with_timezone(&chrono::Utc)
                .format("%b %-d, %H:%M UTC")
                .to_string()
        })
        .unwrap_or_else(|_| rfc3339.to_string())
}

pub fn view(s: &State, p: &Paint, _: &mut Vec<El>) -> El {
    let st = &s.reveals;
    let mut head = col()
        .key("header")
        .w_full()
        .px(28.0)
        .pt(20.0)
        .pb(16.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .h(37.0)
                .center_y()
                .gap(10.0)
                .child(
                    text("Reveals")
                        .key("heading")
                        .font(p.title())
                        .color(p.ink()),
                )
                .children(
                    st.requests
                        .as_ref()
                        .filter(|rs| !rs.is_empty())
                        .map(|rs| pill(p, &format!("{} pending", rs.len()), p.k.c.warning)),
                )
                .child(el().grow(1.0))
                .child(
                    Button::new("View history")
                        .variant(ButtonVariant::Ghost)
                        .on_press(read_log::reveal_history)
                        .build(&p.k)
                        .key("reveal-history"),
                ),
        )
        .child(p.note(
            "Only you can approve a release. Opening a session keeps the requested values covered.",
        ));
    if let Some(n) = &st.notice {
        head = head.child(
            text(n.clone())
                .key("notice")
                .font(p.text())
                .color(p.good())
                .wrap(),
        );
    }
    for (key, e) in [("list-error", &st.list_error), ("error", &st.error)] {
        let Some(e) = e else { continue };
        head = head.child(
            text(e.clone())
                .key(key)
                .font(p.text())
                .color(p.bad())
                .wrap(),
        );
    }
    let mut list = col().key("requests").w_full().px(28.0).py(16.0).gap(12.0);
    match &st.requests {
        None => list = list.child(p.empty("loading", "Reading the requests…")),
        Some(rs) if rs.is_empty() => {
            list = list.child(p.empty("none", "No reveal requests are waiting."))
        }
        Some(rs) => {
            for r in rs {
                list = list.child(request(s, r, p));
            }
        }
    }
    col()
        .w_full()
        .h_full()
        .child(head)
        .child(p.separator())
        .child(
            col()
                .key("body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        )
}

fn request(s: &State, r: &Request, p: &Paint) -> El {
    let st = &s.reveals;
    let n = r.secrets.len() as u64;
    let caller = r.caller.to_string();
    let head = row()
        .key("head")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            row()
                .size(38.0, 38.0)
                .radius(9.0)
                .fill(p.t.hover)
                .center()
                .child(p.icon("cloud", 18.0, p.k.c.info.icon)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(caller.clone())
                        .key("caller")
                        .font(rune::TextStyle::new(18.0, 620.0).lh(23.0))
                        .color(p.ink())
                        .wrap(),
                )
                .child(p.note(format!(
                    "Requests {} · Asked {}",
                    count(n, "secret"),
                    ago(&r.made_at, s.now())
                ))),
        )
        .child(pill(p, &left(&r.expires_at, s.now()), p.k.c.warning).key("left"));

    let mut secrets = row().flex_wrap().gap(6.0).grow(1.0).min_w(0.0);
    for (i, x) in r.secrets.iter().enumerate() {
        secrets = secrets.child(
            row()
                .key(format!("secret-{i}"))
                .gap(7.0)
                .center_y()
                .px(9.0)
                .py(5.0)
                .radius(6.0)
                .fill(p.t.hover)
                .child(p.icon("lock", 13.0, p.muted()))
                .child(
                    text(format!("{}  #{}", chip(x.kind), x.fingerprint.short()))
                        .font(p.mono())
                        .color(p.ink())
                        .wrap(),
                ),
        );
    }
    let id = r.id.clone();
    let key = r.session.clone();
    let scope = row()
        .key("secrets")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(secrets)
        .child(
            Button::new("Open session")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| {
                    sessions::open_key(s, &key, Screen::Reveals, |s, e| s.reveals.error = Some(e))
                })
                .build(&p.k)
                .key(format!("open-session-{id}")),
        );
    let session = row()
        .key("where")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(p.note("Session"))
        .child(
            text(r.session.clone())
                .key("session")
                .font(p.mono())
                .color(p.ink())
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(p.note("Request"))
        .child(
            text(r.id.clone())
                .key("request-id")
                .font(p.mono())
                .color(p.muted()),
        );
    let reason = row()
        .key("why")
        .w_full()
        .gap(11.0)
        .child(el().w(2.0).h_full().fill(p.t.separator).a11y_hidden())
        .child(
            col()
                .gap(4.0)
                .grow(1.0)
                .min_w(0.0)
                .child(p.note("Reason from the model"))
                .child(
                    text(format!("“{}”", r.reason))
                        .key("reason")
                        .font(p.text())
                        .color(p.ink())
                        .wrap()
                        .selectable(true),
                ),
        );

    let busy = st.answering.as_deref() == Some(r.id.as_str());
    let actions = if st.confirming.as_deref() == Some(r.id.as_str()) {
        let (yes, no) = (r.id.clone(), r.id.clone());
        row()
            .key("confirm")
            .w_full()
            .gap(8.0)
            .center_y()
            .padding(10.0)
            .radius(8.0)
            .fill(p.k.c.warning.bg)
            .border(p.hair, p.k.c.warning.border)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        text(format!("Release {} to {caller} once?", count(n, "secret")))
                            .key("confirm-text")
                            .font(p.heading())
                            .color(p.k.c.warning.fg)
                            .wrap(),
                    )
                    .child(p.note(format!(
                        "The caller can collect only these values before {}.",
                        when(&r.expires_at)
                    ))),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .on_press(cancel)
                    .build(&p.k)
                    .key(format!("cancel-{}", r.id)),
            )
            .child(
                Button::new("Release once")
                    .variant(ButtonVariant::Warning)
                    .on_press(move |s: &mut State| answer(s, &yes, true))
                    .build(&p.k)
                    .key(format!("confirm-{no}")),
            )
    } else {
        let (a, d) = (r.id.clone(), r.id.clone());
        row()
            .key("actions")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(p.note(format!("Expires {}", when(&r.expires_at))))
            .child(el().grow(1.0))
            .child(
                Button::new("Deny")
                    .disabled(busy)
                    .on_press(move |s: &mut State| answer(s, &d, false))
                    .build(&p.k)
                    .key(format!("deny-{}", r.id)),
            )
            .child(
                Button::new(if busy {
                    "Answering…"
                } else {
                    "Review release…"
                })
                .disabled(busy)
                .on_press(move |s: &mut State| ask_to_approve(s, &a))
                .build(&p.k)
                .key(format!("approve-{}", r.id)),
            )
    };

    p.card()
        .key(format!("request-{}", r.id))
        .role("group")
        .label(format!("Reveal request {} from {}", r.id, r.caller))
        .w_full()
        .padding(19.0)
        .gap(12.0)
        .child(head)
        .child(scope)
        .child(session)
        .child(reason)
        .child(p.separator())
        .child(actions)
}
