//! Codex: `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` with `session_meta`, `turn_context`,
//! `response_item` and `event_msg` records.

use std::borrow::Cow;
use std::io::BufRead;

use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};

use super::blocks::{
    COMPACTION_MARKER, each_line, first_text, normalize_stop_reason, parse_usage, push_compaction,
    result_text, ts,
};
use crate::model::{Event, EventKind, Parsed, TokenUsage};

/// Record types the parser skips on purpose: unhandled `event_msg` subtypes repeat what the
/// response items hold, for the harness's own display; a ghost snapshot is the git state Codex
/// keeps to undo a turn; `compacted` replays the history the parser already read (only its narrow
/// `message` summary is read when present); and the rest are environment snapshots, tool
/// manifests and settings. Checked against parsed sessions in a real archive (#104). Any other
/// type it skips is reported as format mismatch.
pub const IGNORED: &[&str] = &[
    "event_msg",
    "response_item:ghost_snapshot",
    "compacted",
    "world_state",
    "inter_agent_communication_metadata",
    "realtime_item",
    "response_item:additional_tools",
    "response_item:configuration_update",
];

/// Fast-path classification of one JSONL line from its top-level `type` (and `payload.type` for
/// `event_msg`), without building a full `Value` tree for skipped or giant records.
enum LineAction {
    Skip,
    Compacted,
    Parse,
}

fn classify_line(line: &str) -> LineAction {
    #[derive(Deserialize)]
    struct Head<'a> {
        #[serde(borrow)]
        r#type: Option<Cow<'a, str>>,
        #[serde(borrow)]
        payload: Option<Payload<'a>>,
    }
    #[derive(Deserialize)]
    struct Payload<'a> {
        #[serde(borrow)]
        r#type: Option<Cow<'a, str>>,
    }
    let Ok(head) = serde_json::from_str::<Head>(line) else {
        return LineAction::Parse;
    };
    match head.r#type.as_deref() {
        Some("compacted") => LineAction::Compacted,
        Some("event_msg") => match head.payload.and_then(|p| p.r#type).as_deref() {
            Some(
                "context_compacted" | "token_count" | "turn_aborted" | "task_started"
                | "task_complete",
            ) => LineAction::Parse,
            _ => LineAction::Skip,
        },
        Some(ty) if IGNORED.contains(&ty) => LineAction::Skip,
        _ => LineAction::Parse,
    }
}

/// Narrow deserializer for a `compacted` checkpoint: reads only `timestamp` and `payload.message`,
/// skipping multi-megabyte `replacement_history` arrays without allocating them.
#[derive(Deserialize)]
struct CompactedRecord {
    timestamp: Option<Value>,
    payload: Option<CompactedPayload>,
}

#[derive(Deserialize)]
struct CompactedPayload {
    message: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompactionSource {
    Compacted,
    ContextCompacted,
}

/// Push a compaction seam, coalescing only when a `compacted` checkpoint and its paired legacy
/// `context_compacted` event appear back-to-back without intervening turn or response records.
fn record_compaction(
    out: &mut Parsed,
    pending: &mut Option<CompactionSource>,
    source: CompactionSource,
    summary: Option<&str>,
    at: Option<String>,
) {
    let text = summary.filter(|s| !s.trim().is_empty());
    let paired = match source {
        CompactionSource::Compacted => CompactionSource::ContextCompacted,
        CompactionSource::ContextCompacted => CompactionSource::Compacted,
    };
    if *pending == Some(paired)
        && let Some(prev) = out.events.last_mut()
        && prev.kind == EventKind::System
        && prev.compaction == Some(true)
    {
        if let Some(s) = text
            && prev.text.as_deref().is_none_or(|t| t == COMPACTION_MARKER)
        {
            prev.text = Some(s.to_string());
        }
        if prev.ts.is_none() {
            prev.ts = at;
        }
        *pending = None;
        return;
    }
    push_compaction(out, text, at);
    *pending = Some(source);
}

pub fn parse(bytes: &[u8]) -> Result<Parsed> {
    parse_reader(bytes)
}

/// [`parse`] over a stream, one line at a time: the capture is never held whole, and a record
/// of a type the parser skips on purpose is recognised from its head, without building a tree.
pub fn parse_reader(reader: impl BufRead) -> Result<Parsed> {
    let mut out = Parsed::default();
    let mut model: Option<String> = None;
    let mut seen_session_meta = false;
    let mut last_model_event: Option<usize> = None;
    let mut current_turn_id: Option<String> = None;
    let mut last_total_usage: Option<TokenUsage> = None;
    let mut pending_compaction: Option<CompactionSource> = None;
    each_line(reader, |line| {
        match classify_line(line) {
            LineAction::Skip => return,
            LineAction::Compacted => {
                if let Ok(rec) = serde_json::from_str::<CompactedRecord>(line)
                    && let Some(msg) = rec.payload.and_then(|p| p.message)
                {
                    let at = rec.timestamp.as_ref().and_then(|t| match t {
                        Value::String(s) => Some(s.clone()),
                        Value::Number(n) => n.as_i64().map(super::blocks::millis_to_rfc3339),
                        _ => None,
                    });
                    record_compaction(
                        &mut out,
                        &mut pending_compaction,
                        CompactionSource::Compacted,
                        Some(msg.as_str()),
                        at,
                    );
                    last_model_event = None;
                }
                return;
            }
            LineAction::Parse => {}
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
        let Some(p) = v.get("payload") else { return };
        let at = ts(&v);
        match ty {
            "session_meta" => {
                // Subagent and forked rollouts can emit a second `session_meta` carrying the
                // source thread's fork context; treat only the rollout's own (first) `session_meta`
                // as authoritative, including absent optional fields like `parent_session` and
                // `git_branch`.
                if !seen_session_meta {
                    seen_session_meta = true;
                    out.session_id = p.get("id").and_then(Value::as_str).map(str::to_string);
                    out.project = p.get("cwd").and_then(Value::as_str).map(str::to_string);
                    out.harness_version = p
                        .get("cli_version")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    if let Some(b) = p.pointer("/git/branch").and_then(Value::as_str) {
                        out.git_branch = Some(b.to_string());
                    }
                    if let Some(parent) = p
                        .pointer("/source/subagent/thread_spawn/parent_thread_id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        out.parent_session = Some(parent.to_string());
                    }
                }
                if let Some(instr) = p
                    .get("base_instructions")
                    .and_then(|b| b.get("text").or(Some(b)))
                    .and_then(Value::as_str)
                {
                    out.push(Event::text(EventKind::System, instr).at(at));
                }
            }
            "turn_context" => {
                if let Some(m) = p.get("model").and_then(Value::as_str) {
                    model = Some(m.to_string());
                    out.add_model(m);
                }
                if out.project.is_none() {
                    out.project = p.get("cwd").and_then(Value::as_str).map(str::to_string);
                }
            }
            "response_item" => {
                pending_compaction = None;
                let start = out.events.len();
                push_item(&mut out, p, at, model.as_deref());
                for (offset, e) in out.events[start..].iter().enumerate() {
                    match e.kind {
                        EventKind::Assistant | EventKind::ToolCall | EventKind::Reasoning => {
                            last_model_event = Some(start + offset);
                        }
                        EventKind::User => {
                            last_model_event = None;
                        }
                        // Keep `last_model_event` across tool results: Codex can emit
                        // `token_count` after `function_call_output` or an inline
                        // `image_generation_call` result.
                        EventKind::ToolResult | EventKind::System => {}
                    }
                }
            }
            "token_usage_record" => {
                if let Some(idx) = last_model_event
                    && out.events[idx].usage.is_none()
                    && let Some(u) = p.get("usage").and_then(parse_usage)
                {
                    out.events[idx].usage = Some(u);
                }
            }
            "event_msg" => match p.get("type").and_then(Value::as_str).unwrap_or("") {
                "task_started" => {
                    pending_compaction = None;
                    current_turn_id = p.get("turn_id").and_then(Value::as_str).map(str::to_string);
                    last_model_event = None;
                }
                "context_compacted" => {
                    record_compaction(
                        &mut out,
                        &mut pending_compaction,
                        CompactionSource::ContextCompacted,
                        first_text(p, &["message", "summary", "text"]),
                        at,
                    );
                    last_model_event = None;
                }
                "token_count" => {
                    let total = p.pointer("/info/total_token_usage").and_then(parse_usage);
                    if total.is_some() && total == last_total_usage {
                        return;
                    }
                    if total.is_some() {
                        last_total_usage = total;
                    }
                    if let Some(idx) = last_model_event
                        && out.events[idx].usage.is_none()
                        && let Some(u) = p.pointer("/info/last_token_usage").and_then(parse_usage)
                    {
                        out.events[idx].usage = Some(u);
                    }
                }
                "turn_aborted" => {
                    if let Some(idx) = last_model_event {
                        let reason = p
                            .get("reason")
                            .and_then(Value::as_str)
                            .and_then(normalize_stop_reason)
                            .unwrap_or_else(|| "aborted".to_string());
                        out.events[idx].stop_reason = Some(reason);
                    }
                }
                "task_complete" => {
                    pending_compaction = None;
                    let turn_matches = match (
                        current_turn_id.as_deref(),
                        p.get("turn_id").and_then(Value::as_str),
                    ) {
                        (Some(cur), Some(done)) => cur == done,
                        _ => true,
                    };
                    if !turn_matches {
                        return;
                    }
                    if let Some(err) = p.get("error").filter(|e| !e.is_null()) {
                        let reason = err
                            .get("codex_error_info")
                            .and_then(Value::as_str)
                            .and_then(normalize_stop_reason)
                            .unwrap_or_else(|| "error".to_string());
                        if let Some(idx) = last_model_event {
                            out.events[idx].stop_reason = Some(reason);
                        } else {
                            let mut e = Event::new(EventKind::Assistant).at(at);
                            e.model = model.clone();
                            e.stop_reason = Some(reason);
                            out.push(e);
                        }
                    } else if let Some(idx) = last_model_event
                        && out.events[idx].kind == EventKind::Assistant
                        && out.events[idx].stop_reason.is_none()
                        && p.get("last_agent_message").is_none_or(|m| !m.is_null())
                    {
                        out.events[idx].stop_reason = Some("end_turn".to_string());
                    }
                }
                _ => out.skip(ty, line.len()),
            },
            _ => out.skip(ty, line.len()),
        }
    })?;
    Ok(out)
}

fn push_item(out: &mut Parsed, p: &Value, at: Option<String>, model: Option<&str>) {
    let ptype = p.get("type").and_then(Value::as_str).unwrap_or("");
    match ptype {
        "message" => {
            let role = match p.get("role").and_then(Value::as_str) {
                Some("user") => EventKind::User,
                Some("assistant") => EventKind::Assistant,
                _ => EventKind::System,
            };
            let text = result_text(p.get("content").unwrap_or(&Value::Null));
            let mut e = Event::text(role, text).at(at);
            if role == EventKind::Assistant {
                e.model = model.map(str::to_string);
                e.stop_reason = p
                    .pointer("/incomplete_details/reason")
                    .or_else(|| p.get("stop_reason"))
                    .or_else(|| p.get("finish_reason"))
                    .and_then(Value::as_str)
                    .and_then(normalize_stop_reason);
                e.usage = p.get("usage").and_then(parse_usage);
            }
            out.push(e);
        }
        "reasoning" => {
            // Codex stores reasoning encrypted; only the summary is readable.
            let summary = p
                .get("summary")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|s| s.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            out.push(Event::text(EventKind::Reasoning, summary).at(at));
        }
        "function_call" | "custom_tool_call" | "local_shell_call" | "web_search_call" => {
            let mut e = Event::new(EventKind::ToolCall).at(at);
            e.tool = p
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| Some(ptype.trim_end_matches("_call").to_string()));
            e.call_id = p.get("call_id").and_then(Value::as_str).map(str::to_string);
            e.input = match p
                .get("arguments")
                .or_else(|| p.get("input"))
                .or_else(|| p.get("action"))
            {
                // Function arguments are a JSON string; keep them structured when they parse.
                Some(Value::String(s)) => {
                    Some(serde_json::from_str(s).unwrap_or_else(|_| Value::String(s.clone())))
                }
                other => other.cloned(),
            };
            e.model = model.map(str::to_string);
            out.push(e);
        }
        "function_call_output" | "custom_tool_call_output" | "local_shell_call_output" => {
            let mut e = Event::new(EventKind::ToolResult).at(at);
            e.call_id = p.get("call_id").and_then(Value::as_str).map(str::to_string);
            let output = p.get("output").unwrap_or(&Value::Null);
            e.text = Some(match output {
                Value::String(s) => match serde_json::from_str::<Value>(s) {
                    Ok(Value::Object(o)) if o.contains_key("output") => o
                        .get("output")
                        .and_then(Value::as_str)
                        .unwrap_or(s)
                        .to_string(),
                    _ => s.clone(),
                },
                Value::Object(o) => o
                    .get("content")
                    .map(result_text)
                    .unwrap_or_else(|| output.to_string()),
                other => result_text(other),
            });
            out.push(e);
        }
        "agent_message" => {
            // Between agents (their ids): the text is the assistant's, so the ids stay in it.
            let text = p
                .get("content")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|b| b.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            let id = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("?").to_string();
            if !text.trim().is_empty() {
                let mut e = Event::text(
                    EventKind::Assistant,
                    format!("[{} \u{2192} {}] {text}", id("author"), id("recipient")),
                )
                .at(at);
                e.model = model.map(str::to_string);
                out.push(e);
            }
        }
        "tool_search_call" => {
            let mut e = Event::new(EventKind::ToolCall).at(at);
            e.tool = Some("tool_search".into());
            e.call_id = item_call_id(p);
            e.input = p.get("arguments").cloned();
            e.model = model.map(str::to_string);
            out.push(e);
        }
        "tool_search_output" => {
            let mut e = Event::new(EventKind::ToolResult).at(at);
            e.tool = Some("tool_search".into());
            e.call_id = item_call_id(p);
            let mut lines = Vec::new();
            if let Some(tools) = p.get("tools").and_then(Value::as_array) {
                list_tools(tools, &mut lines);
            }
            e.text = Some(bounded_tool_list(lines));
            e.is_error =
                (p.get("status").and_then(Value::as_str) == Some("failed")).then_some(true);
            out.push(e);
        }
        "image_generation_call" => {
            // The image itself (`result`, base64) is never kept: a placeholder stands in.
            let call_id = item_call_id(p);
            let mut call = Event::new(EventKind::ToolCall).at(at.clone());
            call.tool = Some("image_generation".into());
            call.call_id = call_id.clone();
            call.input = Some(json!({"prompt": p.get("revised_prompt")}));
            call.model = model.map(str::to_string);
            out.push(call);
            let mut res = Event::text(EventKind::ToolResult, "[image generated]").at(at);
            res.tool = Some("image_generation".into());
            res.call_id = call_id;
            res.is_error =
                (p.get("status").and_then(Value::as_str) == Some("failed")).then_some(true);
            out.push(res);
        }
        _ => out.skip_in("response_item", ptype, p),
    }
}

/// How a call and its result are paired: the `call_id`, else the item's own id. Codex writes a
/// null `call_id` for a tool search the server ran, which counts as none.
fn item_call_id(p: &Value) -> Option<String> {
    p.get("call_id")
        .and_then(Value::as_str)
        .or_else(|| p.get("id").and_then(Value::as_str))
        .map(str::to_string)
}

/// The most tools a tool search's result lists, and the longest description kept for each.
const TOOLS_LISTED: usize = 40;
const DESCRIPTION_MAX: usize = 160;

/// A tool search's result as one line per tool (`name: short description`), going into the
/// tools a namespace holds. The schemas are left out.
fn list_tools(tools: &[Value], lines: &mut Vec<String>) {
    for t in tools {
        if let Some(inner) = t.get("tools").and_then(Value::as_array) {
            list_tools(inner, lines);
            continue;
        }
        let name = t
            .get("name")
            .or_else(|| t.pointer("/function/name"))
            .and_then(Value::as_str);
        let Some(name) = name else { continue };
        let desc = t
            .get("description")
            .or_else(|| t.pointer("/function/description"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let short: String = desc
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(DESCRIPTION_MAX)
            .collect();
        lines.push(if short.is_empty() {
            name.to_string()
        } else {
            format!("{name}: {short}")
        });
    }
}

fn bounded_tool_list(mut lines: Vec<String>) -> String {
    if lines.is_empty() {
        return "[no tools found]".into();
    }
    let more = lines.len().saturating_sub(TOOLS_LISTED);
    lines.truncate(TOOLS_LISTED);
    if more > 0 {
        lines.push(format!("... and {more} more"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_meta_calls_and_outputs() {
        let src = r#"{"timestamp":"2026-11-03T08:30:53Z","type":"session_meta","payload":{"id":"abc","cwd":"/r","cli_version":"0.169.0"}}
{"timestamp":"2026-11-03T08:30:54Z","type":"turn_context","payload":{"model":"gpt-6","cwd":"/r"}}
{"timestamp":"2026-11-03T08:30:55Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"list files"}]}}
{"timestamp":"2026-11-03T08:30:56Z","type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{\"cmd\":[\"ls\"]}","call_id":"c1"}}
{"timestamp":"2026-11-03T08:30:57Z","type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"{\"output\":\"a.txt\\n\",\"metadata\":{}}"}}
{"timestamp":"2026-11-03T08:30:58Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"One file."}]}}"#;
        let p = parse(src.as_bytes()).unwrap();
        assert_eq!(p.session_id.as_deref(), Some("abc"));
        assert_eq!(p.models, vec!["gpt-6"]);
        assert_eq!(p.events.len(), 4);
        assert_eq!(p.events[1].input.as_ref().unwrap()["cmd"][0], "ls");
        assert_eq!(p.events[2].text.as_deref(), Some("a.txt\n"));
        assert_eq!(p.events[3].model.as_deref(), Some("gpt-6"));
    }

    #[test]
    fn a_null_call_id_falls_back_to_the_items_id() {
        let id = |v: serde_json::Value| item_call_id(&v);
        assert_eq!(
            id(serde_json::json!({"call_id": null, "id": "tsc_1"})).as_deref(),
            Some("tsc_1")
        );
        assert_eq!(
            id(serde_json::json!({"id": "tsc_2"})).as_deref(),
            Some("tsc_2")
        );
        assert_eq!(
            id(serde_json::json!({"call_id": "c1", "id": "tsc_3"})).as_deref(),
            Some("c1")
        );
        assert_eq!(id(serde_json::json!({"call_id": null})), None);
    }

    #[test]
    fn parses_agent_messages_tool_search_and_image_generation() {
        let src = r#"{"timestamp":"2026-11-03T08:30:54Z","type":"turn_context","payload":{"model":"gpt-6"}}
{"timestamp":"2026-11-03T08:31:00Z","type":"response_item","payload":{"type":"agent_message","author":"/root","recipient":"/root/worker","content":[{"type":"input_text","text":"check the build"}]}}
{"timestamp":"2026-11-03T08:31:01Z","type":"response_item","payload":{"type":"tool_search_call","call_id":"s1","execution":"client","arguments":{"query":"calendar","limit":2}}}
{"timestamp":"2026-11-03T08:31:02Z","type":"response_item","payload":{"type":"tool_search_output","call_id":"s1","status":"completed","execution":"client","tools":[{"type":"function","name":"cal_list","description":"List events.\nLong schema notes","parameters":{"type":"object"}},{"type":"namespace","name":"mail","tools":[{"type":"function","name":"mail_send"}]}]}}
{"timestamp":"2026-11-03T08:31:03Z","type":"response_item","payload":{"type":"image_generation_call","id":"ig_1","status":"completed","revised_prompt":"a gray cat","result":"QUJDREVGRw=="}}"#;
        let p = parse(src.as_bytes()).unwrap();
        assert!(p.skipped.is_empty(), "{:?}", p.skipped);
        let e = &p.events;
        assert_eq!(e.len(), 5);
        assert_eq!(e[0].kind, EventKind::Assistant);
        assert_eq!(
            e[0].text.as_deref(),
            Some("[/root \u{2192} /root/worker] check the build")
        );
        assert_eq!(e[1].input.as_ref().unwrap()["query"], "calendar");
        assert_eq!(e[2].call_id, e[1].call_id);
        assert_eq!(
            e[2].text.as_deref(),
            Some("cal_list: List events.\nmail_send")
        );
        assert_eq!(e[3].input.as_ref().unwrap()["prompt"], "a gray cat");
        assert_eq!(e[4].text.as_deref(), Some("[image generated]"));
        assert_eq!(e[4].call_id.as_deref(), Some("ig_1"));
        assert!(!serde_json::to_string(e).unwrap().contains("QUJD"));
    }

    #[test]
    fn preserves_compaction_token_usage_and_abort_or_finish_reasons() {
        let src = r#"{"timestamp":"2026-11-03T08:30:54Z","type":"turn_context","payload":{"model":"gpt-6"}}
{"timestamp":"2026-11-03T08:30:55Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t1"}}
{"timestamp":"2026-11-03T08:30:55Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"run checks"}]}}
{"timestamp":"2026-11-03T08:30:56Z","type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{}","call_id":"c1"}}
{"timestamp":"2026-11-03T08:30:57Z","type":"token_usage_record","payload":{"turn_id":"t1","response_id":"r1","usage":{"input_tokens":500,"cached_input_tokens":200,"cache_write_input_tokens":7,"output_tokens":30}}}
{"timestamp":"2026-11-03T08:30:58Z","type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"ok"}}
{"timestamp":"2026-11-03T08:30:58Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":500,"output_tokens":30},"last_token_usage":{"input_tokens":500,"output_tokens":30}}}}
{"timestamp":"2026-11-03T08:30:59Z","type":"compacted","payload":{"message":"Earlier work summary","replacement_history":[]}}
{"timestamp":"2026-11-03T08:30:59Z","type":"event_msg","payload":{"type":"context_compacted"}}
{"timestamp":"2026-11-03T08:31:00Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"truncated"}],"incomplete_details":{"reason":"max_output_tokens"}}}
{"timestamp":"2026-11-03T08:31:01Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"aborted turn"}]}}
{"timestamp":"2026-11-03T08:31:01Z","type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}
{"timestamp":"2026-11-03T08:31:02Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t2"}}
{"timestamp":"2026-11-03T08:31:02Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"partial commentary"}]}}
{"timestamp":"2026-11-03T08:31:02Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":500,"output_tokens":30},"last_token_usage":{"input_tokens":500,"output_tokens":30}}}}
{"timestamp":"2026-11-03T08:31:03Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t2","last_agent_message":null,"error":{"message":"failed","codex_error_info":"contextWindowExceeded"}}}
{"timestamp":"2026-11-03T08:31:04Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t3"}}
{"timestamp":"2026-11-03T08:31:04Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"all green"}]}}
{"timestamp":"2026-11-03T08:31:05Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1200,"output_tokens":75},"last_token_usage":{"input_tokens":700,"output_tokens":45}}}}
{"timestamp":"2026-11-03T08:31:06Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t3","last_agent_message":"all green"}}"#;
        let p = parse(src.as_bytes()).unwrap();
        assert!(p.skipped.is_empty(), "{:?}", p.skipped);
        assert_eq!(p.events.len(), 8);
        let user_json = serde_json::to_value(&p.events[0]).unwrap();
        assert!(user_json.get("compaction").is_none());
        assert!(user_json.get("stop_reason").is_none());
        assert!(user_json.get("usage").is_none());
        // ToolCall gets token_usage_record (including cache_write_input_tokens).
        assert_eq!(
            p.events[1].usage,
            Some(TokenUsage {
                input: Some(500),
                output: Some(30),
                cache_read: Some(200),
                cache_write: Some(7),
            })
        );
        // Compacted + legacy context_compacted coalesce into one seam keeping the summary.
        assert_eq!(p.events[3].kind, EventKind::System);
        assert_eq!(p.events[3].compaction, Some(true));
        assert_eq!(p.events[3].text.as_deref(), Some("Earlier work summary"));
        // incomplete_details maps to max_tokens; turn_aborted maps to aborted.
        assert_eq!(p.events[4].stop_reason.as_deref(), Some("max_tokens"));
        assert_eq!(p.events[5].stop_reason.as_deref(), Some("aborted"));
        // Stale token_count is ignored and terminal error does not become end_turn.
        assert_eq!(p.events[6].usage, None);
        assert_eq!(
            p.events[6].stop_reason.as_deref(),
            Some("context_window_exceeded")
        );
        // Advancing token_count and clean task_complete attach to the final assistant event.
        assert_eq!(p.events[7].stop_reason.as_deref(), Some("end_turn"));
        assert_eq!(p.events[7].usage.as_ref().unwrap().input, Some(700));
        assert_eq!(p.events[7].usage.as_ref().unwrap().output, Some(45));
    }

    #[test]
    fn preserves_usage_error_and_distinct_compaction_edge_cases() {
        let src = r#"{"timestamp":"2026-11-03T08:30:54Z","type":"turn_context","payload":{"model":"gpt-6"}}
{"timestamp":"2026-11-03T08:30:55Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t1"}}
{"timestamp":"2026-11-03T08:30:56Z","type":"response_item","payload":{"type":"function_call","name":"echo","arguments":"{}","call_id":"c1"}}
{"timestamp":"2026-11-03T08:30:57Z","type":"token_usage_record","payload":{"turn_id":"t1","response_id":"r1","usage":{"input_tokens":100,"output_tokens":20}}}
{"timestamp":"2026-11-03T08:30:58Z","type":"token_usage_record","payload":{"turn_id":"t1","response_id":"r2","usage":{"input_tokens":150,"output_tokens":0}}}
{"timestamp":"2026-11-03T08:30:59Z","type":"compacted","payload":{"message":"First summary","replacement_history":[]}}
{"timestamp":"2026-11-03T08:30:59Z","type":"turn_context","payload":{"model":"gpt-6"}}
{"timestamp":"2026-11-03T08:30:59Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"output_tokens":20},"last_token_usage":{"input_tokens":100,"output_tokens":20}}}}
{"timestamp":"2026-11-03T08:30:59Z","type":"event_msg","payload":{"type":"context_compacted"}}
{"timestamp":"2026-11-03T08:31:00Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t1"}}
{"timestamp":"2026-11-03T08:31:01Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t2"}}
{"timestamp":"2026-11-03T08:31:02Z","type":"compacted","payload":{"message":"Second summary","replacement_history":[]}}
{"timestamp":"2026-11-03T08:31:03Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"next"}]}}
{"timestamp":"2026-11-03T08:31:04Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t2","last_agent_message":null,"error":{"message":"boom","codex_error_info":"contextWindowExceeded"}}}"#;
        let p = parse(src.as_bytes()).unwrap();
        assert_eq!(p.events.len(), 5);
        // Second token_usage_record does not clobber the first response's recorded usage.
        assert_eq!(p.events[0].usage.as_ref().unwrap().input, Some(100));
        assert_eq!(p.events[0].usage.as_ref().unwrap().output, Some(20));
        // Distinct compactions separated by turn lifecycle records both remain.
        assert_eq!(p.events[1].compaction, Some(true));
        assert_eq!(p.events[1].text.as_deref(), Some("First summary"));
        assert_eq!(p.events[2].compaction, Some(true));
        assert_eq!(p.events[2].text.as_deref(), Some("Second summary"));
        // Terminal error before any model output still records an assistant stop_reason.
        assert_eq!(p.events[3].kind, EventKind::User);
        assert_eq!(p.events[4].kind, EventKind::Assistant);
        assert_eq!(
            p.events[4].stop_reason.as_deref(),
            Some("context_window_exceeded")
        );
    }

    #[test]
    fn parses_subagent_parent_thread_id() {
        let root = r#"{"timestamp":"2026-11-03T08:30:53Z","type":"session_meta","payload":{"id":"parent-1","cwd":"/r","cli_version":"0.169.0"}}
{"timestamp":"2026-11-03T08:30:54Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"hi"}]}}"#;
        assert_eq!(parse(root.as_bytes()).unwrap().parent_session, None);

        let sub = r#"{"timestamp":"2026-11-03T08:31:00Z","type":"session_meta","payload":{"id":"child-1","cwd":"/r/child","cli_version":"0.169.0","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent-1"}}}}}
{"timestamp":"2026-11-03T08:31:00Z","type":"session_meta","payload":{"id":"parent-1","cwd":"/r/parent","cli_version":"0.168.0"}}
{"timestamp":"2026-11-03T08:31:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"work"}]}}"#;
        let parsed_sub = parse(sub.as_bytes()).unwrap();
        assert_eq!(parsed_sub.session_id.as_deref(), Some("child-1"));
        assert_eq!(parsed_sub.parent_session.as_deref(), Some("parent-1"));
        assert_eq!(parsed_sub.project.as_deref(), Some("/r/child"));
        assert_eq!(parsed_sub.harness_version.as_deref(), Some("0.169.0"));

        let grandchild = r#"{"timestamp":"2026-11-03T08:32:00Z","type":"session_meta","payload":{"id":"grand-1","cwd":"/r/grand","cli_version":"0.169.0","source":{"subagent":{"thread_spawn":{"parent_thread_id":"child-1"}}}}}
{"timestamp":"2026-11-03T08:32:00Z","type":"session_meta","payload":{"id":"child-1","cwd":"/r/child","cli_version":"0.169.0","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent-1"}}}}}
{"timestamp":"2026-11-03T08:32:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"deep"}]}}"#;
        let parsed_grand = parse(grandchild.as_bytes()).unwrap();
        assert_eq!(parsed_grand.session_id.as_deref(), Some("grand-1"));
        assert_eq!(parsed_grand.parent_session.as_deref(), Some("child-1"));

        // A CLI fork whose own (first) `session_meta` has no subagent parent or git branch must
        // not inherit those optional fields from a copied worker `session_meta` later in the file.
        let cli_fork = r#"{"timestamp":"2026-11-03T08:33:00Z","type":"session_meta","payload":{"id":"fork-1","cwd":"/r/fork","cli_version":"0.170.0","source":"cli"}}
{"timestamp":"2026-11-03T08:33:00Z","type":"session_meta","payload":{"id":"child-1","cwd":"/r/child","cli_version":"0.169.0","git":{"branch":"worker-branch"},"source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent-1"}}}}}
{"timestamp":"2026-11-03T08:33:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"forked"}]}}"#;
        let parsed_fork = parse(cli_fork.as_bytes()).unwrap();
        assert_eq!(parsed_fork.session_id.as_deref(), Some("fork-1"));
        assert_eq!(parsed_fork.parent_session, None);
        assert_eq!(parsed_fork.git_branch, None);
        assert_eq!(parsed_fork.project.as_deref(), Some("/r/fork"));
    }
}
