//! Droid (Factory): `~/.factory/sessions/<project>/<id>.jsonl`, a `session_start` record then
//! `message` records with Anthropic-style content blocks.

use anyhow::Result;
use serde_json::Value;

use super::blocks::{
    PlanTracker, attach_stop_and_usage, first_text, normalize_stop_reason, parse_usage, plan_line,
    push_compaction, push_content, ts,
};
use crate::model::{Event, EventKind, Parsed};

/// Record types the parser skips on purpose. Any other type it skips is reported as format mismatch.
///
/// `session_end` repeats the final assistant message (#104).
pub const IGNORED: &[&str] = &["session_end"];

pub fn parse(bytes: &[u8]) -> Result<Parsed> {
    let mut out = Parsed::default();
    let mut plan = PlanTracker::default();
    let text = String::from_utf8_lossy(bytes);
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
        match ty {
            "session_start" => {
                out.session_id = v.get("id").and_then(Value::as_str).map(str::to_string);
                out.project = v.get("cwd").and_then(Value::as_str).map(str::to_string);
                out.parent_session = v
                    .get("callingSessionId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                out.harness_version = v
                    .get("version")
                    .map(|x| x.to_string().trim_matches('"').to_string());
            }
            "message" => {
                let Some(msg) = v.get("message") else {
                    continue;
                };
                let role = match msg.get("role").and_then(Value::as_str) {
                    Some("assistant") => EventKind::Assistant,
                    Some("system") => EventKind::System,
                    _ => EventKind::User,
                };
                let model = msg.get("model").and_then(Value::as_str);
                if let Some(m) = model {
                    out.add_model(m);
                }
                let start = out.events.len();
                push_content(
                    &mut out,
                    role,
                    msg.get("content").unwrap_or(&Value::Null),
                    ts(&v),
                    model,
                );
                if role == EventKind::Assistant {
                    let stop = msg
                        .get("stop_reason")
                        .or_else(|| msg.get("stopReason"))
                        .or_else(|| v.get("stop_reason"))
                        .or_else(|| v.get("stopReason"))
                        .and_then(Value::as_str)
                        .and_then(normalize_stop_reason);
                    let usage = msg
                        .get("usage")
                        .or_else(|| v.get("usage"))
                        .and_then(parse_usage);
                    attach_stop_and_usage(&mut out, start, stop, usage);
                }
            }
            // The summary the model wrote when the context was compacted.
            "compaction_state" => {
                let body = nested(&v, "compaction_state");
                let summary = first_text(
                    body,
                    &["summaryText", "summary", "compactionSummary", "text"],
                )
                .or_else(|| first_text(&v, &["summaryText", "summary", "text"]));
                push_compaction(&mut out, summary, ts(&v));
            }
            // The model's plan, repeated in full on every update: kept when it changes. Droid
            // writes it as text under `todos.todos` (seen in a real archive); a list of steps
            // is read too.
            "todo_state" => {
                let body = nested(&v, "todo_state");
                let keys = ["todos", "items", "list"];
                let mut items = keys.iter().find_map(|k| body.get(*k).or_else(|| v.get(*k)));
                if let Some(inner) = items.and_then(|i| i.as_object()) {
                    items = keys.iter().find_map(|k| inner.get(*k));
                }
                let lines = match items {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(|t| {
                            let step = first_text(t, &["content", "text", "title", "description"])?;
                            let status = t.get("status").and_then(Value::as_str).unwrap_or("");
                            Some(plan_line(status, step))
                        })
                        .collect(),
                    // A list written as text, one step per line.
                    Some(Value::String(s)) => s.lines().map(|l| l.to_string()).collect(),
                    _ => Vec::new(),
                };
                if let Some(plan) = plan.changed(lines) {
                    out.push(Event::text(EventKind::System, plan).at(ts(&v)));
                }
            }
            _ => out.skip(ty, line.len()),
        }
    }
    Ok(out)
}

/// The object a state record keeps its fields in: under a key named for the record (or
/// `state`, or `data`) when it has one, else the record itself.
fn nested<'a>(v: &'a Value, ty: &str) -> &'a Value {
    let camel: String = ty
        .split('_')
        .enumerate()
        .map(|(i, w)| match (i, w.chars().next()) {
            (0, _) | (_, None) => w.to_string(),
            (_, Some(c)) => c.to_ascii_uppercase().to_string() + &w[c.len_utf8()..],
        })
        .collect();
    [ty, camel.as_str(), "state", "data"]
        .iter()
        .find_map(|k| v.get(*k).filter(|x| x.is_object()))
        .unwrap_or(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_start_and_blocks() {
        let src = r#"{"type":"session_start","id":"d1","cwd":"/r","sessionTitle":"Refactor","version":2}
{"type":"message","timestamp":"2026-10-01T00:00:00Z","message":{"role":"user","content":[{"type":"text","text":"go"}]}}
{"type":"message","timestamp":"2026-10-01T00:00:01Z","message":{"role":"assistant","content":[{"type":"tool_use","id":"u1","name":"Read","input":{"path":"a"}}]}}
{"type":"message","timestamp":"2026-10-01T00:00:02Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"u1","content":"ok"}]}}"#;
        let p = parse(src.as_bytes()).unwrap();
        assert_eq!(p.session_id.as_deref(), Some("d1"));
        assert_eq!(p.events.len(), 3);
        assert_eq!(p.events[2].kind, EventKind::ToolResult);
    }

    #[test]
    fn parses_compaction_summaries_and_plans_once_per_change() {
        let src = r#"{"type":"session_start","id":"d2","cwd":"/r"}
{"type":"compaction_state","timestamp":"2026-10-01T00:00:00Z","summaryText":"We fixed the parser."}
{"type":"todo_state","timestamp":"2026-10-01T00:00:01Z","todos":[{"content":"write test","status":"completed"},{"content":"ship","status":"in_progress"}]}
{"type":"todo_state","timestamp":"2026-10-01T00:00:02Z","todos":[{"content":"write test","status":"completed"},{"content":"ship","status":"in_progress"}]}
{"type":"todo_state","timestamp":"2026-10-01T00:00:03Z","todos":[{"content":"write test","status":"completed"},{"content":"ship","status":"completed"}]}
{"type":"todo_state","id":"t4","messageIndex":9,"timestamp":"2026-10-01T00:00:04Z","todos":{"todos":"1. [completed] write test\n2. [completed] ship\n3. [pending] announce"}}"#;
        let p = parse(src.as_bytes()).unwrap();
        assert!(p.skipped.is_empty(), "{:?}", p.skipped);
        assert_eq!(p.events.len(), 4);
        assert!(p.events.iter().all(|e| e.kind == EventKind::System));
        assert_eq!(p.events[0].text.as_deref(), Some("We fixed the parser."));
        assert_eq!(p.events[0].compaction, Some(true));
        assert_eq!(p.events[1].compaction, None);
        assert_eq!(
            p.events[1].text.as_deref(),
            Some("[done] write test\n[in progress] ship")
        );
        assert_eq!(
            p.events[2].text.as_deref(),
            Some("[done] write test\n[done] ship")
        );
        // The shape Droid writes: the plan as text under `todos.todos`.
        assert_eq!(
            p.events[3].text.as_deref(),
            Some("1. [completed] write test\n2. [completed] ship\n3. [pending] announce")
        );
    }

    #[test]
    fn extracts_assistant_stop_reason_and_usage() {
        let src = r#"{"type":"session_start","id":"d3","cwd":"/r"}
{"type":"message","timestamp":"2026-10-01T00:00:00Z","message":{"role":"user","content":[{"type":"text","text":"go"}]}}
{"type":"compaction_state","timestamp":"2026-10-01T00:00:00Z"}
{"type":"message","timestamp":"2026-10-01T00:00:01Z","message":{"role":"assistant","model":"claude-opus-5-5","stop_reason":"end_turn","usage":{"input_tokens":90,"output_tokens":15,"cache_read_input_tokens":30},"content":[{"type":"thinking","thinking":"hmm"},{"type":"text","text":"done"}]}}"#;
        let p = parse(src.as_bytes()).unwrap();
        assert_eq!(p.events.len(), 4);
        let user_json = serde_json::to_value(&p.events[0]).unwrap();
        assert!(user_json.get("compaction").is_none());
        assert!(user_json.get("stop_reason").is_none());
        assert!(user_json.get("usage").is_none());
        assert_eq!(p.events[1].kind, EventKind::System);
        assert_eq!(p.events[1].compaction, Some(true));
        assert_eq!(p.events[2].usage, None);
        assert_eq!(p.events[3].stop_reason.as_deref(), Some("end_turn"));
        assert_eq!(
            p.events[3].usage,
            Some(crate::model::TokenUsage {
                input: Some(90),
                output: Some(15),
                cache_read: Some(30),
                cache_write: None,
            })
        );
    }
}
