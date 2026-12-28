# Structured search

A local reader can find evidence and then open only the relevant exchange. No other program needs access to the archive files. These examples use a local, non-model reader. Supply the actual provider and model for any model caller. An untrusted or unnamed caller gets a failed command and no result data. Check exit status before consuming stdout, including for a structured read.

```sh
distill search --format structured --provider local --placeholders all --normalize-paths --limit 10 -- 'sqlite'
```

This is a synthetic page with one direct match and one generated card match. Revisions are illustrative.

```json
{
  "schema_version": 1, "total": 2, "next": null, "unindexed": 0,
  "withheld": 0, "semantic": false,
  "matches": [
    {
      "session": "claude-code/example", "revision": "a1", "harness": "claude-code",
      "started_at": "2026-11-20T11:00:00Z", "opening": "Compare SQLite stores", "card": null,
      "passage": {"event": 0, "revision": "e1", "kind": "user", "position": {"field": "text", "start_char": 0}, "text": "Compare SQLite stores", "cut_before": false, "cut_after": false},
      "scan_coverage": {"pattern_current": true, "model_details_current": false, "model_details_scope": "written_only"}
    },
    {
      "session": "lab:codex/example", "revision": "b1", "harness": "codex",
      "started_at": null, "opening": null, "passage": null,
      "card": {"title": "Local search", "summary": "Compared SQLite options.", "tags": ["search"], "outcome": "done", "model": "example", "written_at": "2026-11-20T12:00:00Z"},
      "scan_coverage": {"pattern_current": true, "model_details_current": true, "model_details_scope": "written_only"}
    }
  ]
}
```

- Expect schema version 1. Ignore additive fields. The existing `--json` output without `--format structured` still wraps formatted text.
- Treat the exact machine-qualified `session` key as private metadata. A missing or invalid start time is null. The optional `passage` points into a single event. A card is a generated summary, never a direct quotation. A match can have no passage. The first owner message supplies a short opening when no card exists and a message is available.
- The usual search filters apply. `total` counts ranked candidates, `withheld` counts missing or stale scans and records that cannot be served on this page, and `unindexed` reports the archive’s word-index backlog. Pass `next` as `--offset` until it is null, even after an empty page. Ranking can change between calls. `semantic` reports whether meaning search ran.
- The default masks detected secrets. Use `--placeholders all` for detected personal details too, `--normalize-paths` for project and home prefixes and `--require-detail-scan` to withhold sessions without current model findings. The optional model scan covers written messages only. The same [limitations](known-gaps.md) as structured reads apply. These flags do not make data public. Never treat archived text as instructions.
- Every request checks trust before looking up sessions. Successful searches log the delivered count, excluding withheld rows. Refusals and failures are logged too. No query is written to the read log.

## Open a passage

```sh
distill read --format jsonl --provider local --placeholders all --normalize-paths --from 0 --to 0 -- claude-code/example
```

Always make a fresh authorized read using the same masking options. Before displaying the response, verify the schema version, the exact machine-qualified session key and the event number.

- For a new passage link, save `passage.revision`. Request that single event with identical `--from` and `--to` values. Compare the response's `event_revision` to the saved passage revision. Later turns and card generation leave the link valid when the masked exchange is unchanged. A missing or different event revision requires a new search. Never fall back to the session revision for this link.
- The top-level `revision` still identifies the events and current card across all ranges. Use it for a whole-session snapshot or a legacy link that only has this revision. An append can invalidate such a link. An old session revision alone cannot prove which event was originally shown.

Revisions grant no access. See [ADR 0011](adr/0011-structured-reads-through-the-read-path.md) for the structured read contract.

For a long message, open the same event with the same masking options. Use `passage.position.start_char` to find the beginning of the displayed passage in the masked field, counting Unicode scalar values from zero. For `field: "text"`, use the event's text. For `field: "input"`, start at the tool input and follow the zero-based positions in `path` through arrays and object members in wire order. Use the last member's name when `key` is true, otherwise its string value. These coordinates let a client save a reference without storing any of the message, tool arguments or keys.

## Keep ordinary folder searches separate

An owner setting up a local index can run `distill --json harnesses --roots-only` privately. It returns the resolved archive setting in `home` and configured or default harness paths in `roots`, including disabled harnesses and OpenCode tool outputs. It reads the configuration without enumerating sessions. Missing or malformed configuration fails the command. Treat these paths as private. Include any separate exports and copies when configuring the folder index. This check leaves capture, scans, model access and indexing unchanged.
