//! Findings: exposed secrets and personal details, with the findings command's grouping and
//! filters, and the sessions each fingerprint appears in, opened in the Sessions screen. Driven
//! against a temporary home whose sessions hold fake secrets.

use distill_core::detect::Kind;
use distill_core::read::{Kinds, Order};
use distill_core::readlog::{self, ReadResult};
use distill_core::trust::Caller;

use super::home::*;
use super::*;
use crate::nav::Screen;

fn on_findings(core: &crate::jobs::Core) -> Runtime<State> {
    let mut rt = window(core);
    press(&mut rt, "nav-findings");
    assert_eq!(rt.state.screen, Screen::Findings);
    assert_eq!(run_jobs(&mut rt, core), ["findings"]);
    rt
}

/// The short fingerprints listed, in order.
fn listed(rt: &Runtime<State>) -> Vec<String> {
    rt.state
        .findings
        .list
        .as_ref()
        .map(|l| {
            l.rows
                .iter()
                .map(|r| r.fingerprint.short().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn rerun(rt: &mut Runtime<State>, core: &crate::jobs::Core, f: impl FnOnce(&mut State)) {
    rt.update(|s, _| f(s));
    press(rt, "apply");
    run_jobs(rt, core);
}

#[test]
fn the_rotation_list_groups_secrets_by_fingerprint_most_sessions_first() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let rt = on_findings(&core);
    let key = short(&core, Kind::AnthropicKey);
    let pass = short(&core, Kind::AssignedSecret);
    assert_eq!(listed(&rt), [key.clone(), pass.clone()]);
    assert_eq!(rt.state.findings.totals, Some((2, 1)));
    let all = everything(&rt);
    assert!(all.contains(&format!("#{key}")), "{all}");
    assert!(all.contains("Anthropic key"), "{all}");
    assert!(all.contains("2 sessions"), "{all}");
    assert!(all.contains("Nov 12"), "{all}");
    assert!(all.contains("2 fingerprints"), "{all}");
    assert!(!all.contains("‹email›"), "secrets only by default: {all}");
    assert_no_value(&rt, "findings");
    let log = readlog::list(&core.home, Some("owner"), 50).unwrap();
    assert!(
        log.iter().any(|e| e.caller == Caller::Owner
            && e.result
                == ReadResult::Findings {
                    fingerprints: 2,
                    sessions: 0
                }),
        "{log:?}"
    );
}

#[test]
fn the_filters_are_the_findings_commands() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let mut rt = on_findings(&core);
    press(&mut rt, "findings-more-filters");
    for key in [
        "filter-kind-trigger",
        "filter-harness-trigger",
        "filter-since",
        "filter-until",
        "filter-order-trigger",
    ] {
        assert!(rt.find(key).is_some(), "no {key}: {:?}", texts(&rt));
    }
    let (key, pass, email) = (
        short(&core, Kind::AnthropicKey),
        short(&core, Kind::AssignedSecret),
        short(&core, Kind::Email),
    );
    rerun(&mut rt, &core, |s| {
        s.findings.filters.kinds = Kinds::PersonalDetails
    });
    assert_eq!(listed(&rt), [email]);
    assert!(shows(&rt, "Email"));
    rerun(&mut rt, &core, |s| {
        s.findings.filters.kinds = Kinds::Only(Kind::AssignedSecret)
    });
    assert_eq!(listed(&rt), [pass]);
    rerun(&mut rt, &core, |s| s.findings.filters.kinds = Kinds::All);
    assert_eq!(listed(&rt).len(), 3);
    rerun(&mut rt, &core, |s| {
        s.findings.filters.kinds = Kinds::Secrets;
        s.findings.filters.since.replace_text("2026-11-11");
    });
    assert_eq!(listed(&rt), [key], "only the later session");
    rerun(&mut rt, &core, |s| {
        s.findings.filters.since.replace_text("");
        s.findings.filters.until.replace_text("2026-11-10");
        s.findings.filters.order = Order::Recent;
    });
    assert_eq!(listed(&rt).len(), 2);
    rerun(&mut rt, &core, |s| {
        s.findings.filters.until.replace_text("");
        s.findings.filters.harness = Some(distill_core::Harness::Codex);
    });
    assert!(listed(&rt).is_empty());
    assert!(shows(&rt, "No fingerprints match"), "{:?}", texts(&rt));

    rt.update(|s, _| s.findings.filters.since.replace_text("last week"));
    press(&mut rt, "apply");
    assert!(run_jobs(&mut rt, &core).is_empty(), "nothing is asked");
    assert!(shows(&rt, "Write dates as YYYY-MM-DD"), "{:?}", texts(&rt));
    assert_no_value(&rt, "findings filtered");
}

#[test]
fn replacing_the_search_scope_drops_previous_category_totals() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let mut rt = on_findings(&core);
    assert_eq!(rt.state.findings.totals, Some((2, 1)));
    rt.update(|s, _| s.findings.filters.harness = Some(distill_core::Harness::Codex));
    press(&mut rt, "findings-submit");
    assert!(rt.state.findings.loading);
    assert_eq!(rt.state.findings.totals, None);
    run_jobs(&mut rt, &core);
    assert_eq!(rt.state.findings.totals, Some((0, 0)));
}

#[test]
fn clearing_a_specific_type_keeps_only_its_category() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let mut rt = on_findings(&core);
    press(&mut rt, "findings-more-filters");
    for (kind, category, total) in [
        (Kind::AssignedSecret, Kinds::Secrets, 2),
        (Kind::Email, Kinds::PersonalDetails, 1),
    ] {
        rerun(&mut rt, &core, |s| {
            s.findings.filters.kinds = Kinds::Only(kind)
        });
        press(&mut rt, "findings-clear");
        run_jobs(&mut rt, &core);
        assert_eq!(rt.state.findings.filters.kinds, category);
        assert_eq!(listed(&rt).len(), total);
        assert!(rt.find("findings-clear").is_none());
    }
}

#[test]
fn a_fingerprint_lists_its_sessions_and_opens_one_in_the_sessions_screen() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let mut rt = on_findings(&core);
    press(&mut rt, "finding-0");
    assert_eq!(run_jobs(&mut rt, &core), ["where found"]);
    let all = everything(&rt);
    assert!(all.contains("claude-code/aaaa"), "{all}");
    assert!(all.contains("claude-code/bbbb"), "{all}");
    assert!(all.contains("/work/ops"), "{all}");
    assert!(all.contains("Open event 0"), "{all}");
    assert_no_value(&rt, "where found");

    // Newest first: bbbb, then aaaa.
    press(&mut rt, "where-1-event-0");
    assert_eq!(run_jobs(&mut rt, &core), ["read session"]);
    assert_eq!(rt.state.screen, Screen::Sessions);
    let open = rt.state.sessions.open.as_ref().expect("a session open");
    assert_eq!(open.key, "claude-code/aaaa");
    let all = everything(&rt);
    assert!(
        all.contains("deploy the app with ‹anthropic key› please"),
        "{all}"
    );
    assert_no_value(&rt, "the session opened from findings");
    assert!(
        readlog::list(&core.home, Some("owner"), 50)
            .unwrap()
            .iter()
            .any(|e| e.session.as_deref() == Some("claude-code/aaaa")
                && matches!(e.result, ReadResult::Served { .. }))
    );

    // Back returns to the findings, still showing where it was found.
    press(&mut rt, "back");
    assert_eq!(rt.state.screen, Screen::Findings);
    run_jobs(&mut rt, &core);
    assert!(shows(&rt, "claude-code/bbbb"), "{:?}", texts(&rt));
    assert!(rt.state.sessions.open.is_none());
}

#[test]
fn returning_from_an_event_refreshes_the_submitted_search_and_selected_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let mut rt = on_findings(&core);
    rt.update(|s, _| s.findings.query.replace_text("anthropic"));
    press(&mut rt, "findings-submit");
    run_jobs(&mut rt, &core);
    press(&mut rt, "finding-0");
    run_jobs(&mut rt, &core);
    let selected = rt.state.findings.selected.clone().unwrap();
    rt.update(|s, _| {
        s.findings.query.replace_text("not submitted");
        s.findings.filters.since.replace_text("2026-12-01");
    });
    press(&mut rt, "open-first-event");
    run_jobs(&mut rt, &core);
    assert_eq!(rt.state.screen, Screen::Sessions);

    // A new session has the selected key and a new password while the reader is open.
    let root = dir.path().join("harness/claude/-w");
    let sample = std::fs::read_to_string(root.join("aaaa.jsonl")).unwrap();
    std::fs::write(
        root.join("cccc.jsonl"),
        sample.replace(&fake_password(), &format!("{}-new", fake_password())),
    )
    .unwrap();
    let config = core.home.load_config().unwrap();
    distill_core::tick::tick_with(&core.home, &config, &core.runtime).unwrap();

    press(&mut rt, "back");
    run_jobs(&mut rt, &core);
    let st = &rt.state.findings;
    assert_eq!(st.totals, Some((3, 1)));
    assert_eq!(st.submitted, "anthropic");
    assert_eq!(st.query.text, "not submitted");
    assert_eq!(st.filters.since.text, "2026-12-01");
    assert_eq!(st.selected.as_ref(), Some(&selected));
    let page = st.list.as_ref().unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.rows[0].sessions, 3);
    assert!(shows(&rt, "claude-code/cccc"));
    assert_no_value(&rt, "refreshed findings");
}

#[test]
fn unscanned_sessions_note_refers_to_the_next_scheduled_run() {
    let rt = runtime_sized(crate::fixture::findings_listed(), (1080.0, 1200.0));
    assert!(
        shows(&rt, "waiting for the next scheduled scan"),
        "{:?}",
        texts(&rt)
    );
    assert!(!shows(&rt, "next tick"), "{:?}", texts(&rt));
}

#[test]
fn search_combines_fingerprints_types_and_session_filters() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let mut rt = on_findings(&core);
    let fp = short(&core, Kind::AnthropicKey);

    // A second search queued before the first lands replaces it.
    rt.update(|s, _| s.findings.query.replace_text("does not match"));
    press(&mut rt, "findings-submit");
    rt.update(|s, _| s.findings.query.replace_text("ANTHROPIC"));
    press(&mut rt, "findings-submit");
    run_jobs(&mut rt, &core);
    assert_eq!(listed(&rt), std::slice::from_ref(&fp));

    press(&mut rt, "findings-more-filters");
    rerun(&mut rt, &core, |s| {
        s.findings
            .query
            .replace_text(format!("#{}", fp.to_uppercase()));
        s.findings.filters.since.replace_text("2026-11-11");
    });
    assert_eq!(listed(&rt), [fp]);
    press(&mut rt, "finding-0");
    run_jobs(&mut rt, &core);
    assert!(shows(&rt, "claude-code/bbbb"));
    assert!(
        !shows(&rt, "claude-code/aaaa"),
        "the inspector shares the list filter"
    );
    assert_no_value(&rt, "findings search");

    press(&mut rt, "findings-tab-details");
    run_jobs(&mut rt, &core);
    assert!(listed(&rt).is_empty());
    assert!(rt.state.findings.selected.is_none());
    press(&mut rt, "findings-clear");
    run_jobs(&mut rt, &core);
    assert_eq!(listed(&rt), [short(&core, Kind::Email)]);
}

#[test]
fn a_selected_fingerprint_can_be_inspected_beyond_the_refreshed_first_page() {
    let mut s = crate::fixture::findings_where();
    let selected = s.findings.selected.as_ref().unwrap();
    let page = s.findings.list.as_mut().unwrap();
    page.rows.retain(|row| row.fingerprint.as_str() != selected);
    page.next = Some(page.rows.len());
    let mut rt = runtime_sized(s, (1080.0, 780.0));
    assert!(rt.find("inspector").is_some());
    assert!(rt.find("open-first-event").is_some());
    press(&mut rt, "close-inspector");
    assert!(rt.find("inspector").is_none());
}

#[test]
fn off_page_lookup_errors_keep_the_inspector_open_without_event_actions() {
    let dir = tempfile::tempdir().unwrap();
    let core = home(dir.path());
    let mut rt = on_findings(&core);
    let fp = listed(&rt)[0].clone();
    press(&mut rt, "finding-0");
    // The refreshed first page no longer includes the pending selection.
    rt.update(|s, _| {
        let page = s.findings.list.as_mut().unwrap();
        page.rows.remove(0);
        page.next = Some(page.rows.len());
    });
    settle(&mut rt);
    assert!(shows(&rt, "Looking for matching sessions"));
    assert!(rt.find("open-first-event").is_none());

    // Make the audited lookup fail in the temporary home.
    let log = core.home.read_log_path();
    std::fs::rename(&log, log.with_extension("saved")).unwrap();
    std::fs::create_dir(log).unwrap();
    assert_eq!(run_jobs(&mut rt, &core), ["where found"]);
    assert!(shows(&rt, &format!("#{fp}")));
    assert!(shows(&rt, "Could not find its sessions"));
    assert!(rt.find("open-first-event").is_none());
    assert!(rt.find("finding-history").is_none());
    press(&mut rt, "close-inspector");
    assert!(rt.find("inspector").is_none());
    assert!(rt.find("finding-0").is_some());
}

#[test]
fn narrow_findings_can_return_from_the_inspector_to_results() {
    let mut rt = runtime_sized(crate::fixture::findings_where(), (860.0, 600.0));
    assert!(rt.find("inspector").is_some());
    assert!(rt.find("finding-0").is_none());
    press(&mut rt, "close-inspector");
    assert!(rt.find("finding-0").is_some());
    assert!(rt.find("inspector").is_none());
}

#[test]
fn split_view_gives_both_panes_room_to_read() {
    for width in [980.0, 1080.0] {
        let rt = runtime_sized(crate::fixture::findings_where(), (width, 780.0));
        let rect = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .expect("pane present")
                .rect
        };
        let [list_x, _, list_w, _] = rect("results");
        let [pane_x, _, pane_w, _] = rect("inspector");
        assert!(list_w >= 300.0, "{list_w}");
        assert!(pane_w >= 340.0, "{pane_w}");
        assert!(pane_x >= list_x + list_w && pane_x + pane_w <= width);
    }
}
