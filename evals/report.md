# DISTILL · Hermetic evaluation report

[Visual guide](../guides/index.html) · [Scorecard](scorecard.json) · [Cases and graders](env/cases.mjs)

Every gate executes the compiled `distill` and `distill-mcp` binaries inside an isolated temporary `HOME` and `DISTILL_HOME` with synthetic archives, zero network access, and clean teardown.

## Observed run (`c1c3ad57`)

- **Commit:** `c1c3ad57f130df951c702d2073ed11395b0c1f4d`
- **Evaluated at:** `2026-12-26T23:56:39.939Z`
- **Environment:** `darwin/arm64 v26.15.1 distill-evals-v2`
- **Hard gates:** `6/6` passed (`0` failed)
- **Adversarial grader calibration:** `24/24` checks passed (`0` false passes, `0` false misses)
- **Retrieval soft metrics:** `hit_at_1 = 1.0`, `recall_at_5 = 1.0`, `mrr = 1.0`, `negative_fp_rate = 0.0`

| Gate | Status | Elapsed | Soft metrics |
| --- | --- | ---: | --- |
| `multi-harness-capture` | PASS | 573 ms | — |
| `secret-detection-and-redaction` | PASS | 285 ms | — |
| `trust-gating-and-audit-log` | PASS | 218 ms | — |
| `reveal-and-mcp-contract` | PASS | 547 ms | — |
| `encrypted-backup-and-restore` | PASS | 581 ms | — |
| `retrieval-quality` | PASS | 463 ms | `hit_at_1=1`, `recall_at_5=1`, `mrr=1`, `negative_fp_rate=0` |

## Hard gates & soft metrics

1. **`multi-harness-capture`** — Seeds synthetic sessions across three harnesses (`claude-code`, `codex`, `pi`) plus an excluded path (`/work/excluded`). Verifies `distill sweep` and `distill tick` ingest all expected harnesses, omit the excluded path, and stay idempotent (`new = 0`) on repeat sweep.
2. **`secret-detection-and-redaction`** — Assembles synthetic credentials at runtime (Anthropic key shared across Claude Code and Codex, GitHub token, Bearer token). Verifies all three kinds are detected with stable SHA-256 fingerprints, cross-harness occurrences group under one fingerprint, default reads emit placeholders, and **zero raw secret substrings** leak across `findings`, `search`, `read`, or `list` outputs.
3. **`trust-gating-and-audit-log`** — Verifies trusted `local` reads succeed with secrets redacted, untrusted/unknown provider reads and searches exit non-zero with zero stdout or session text leakage, and `distill reads` accurately logs both `served` and `refused` decisions.
4. **`reveal-and-mcp-contract`** — Exercises `distill reveal request` (trusted caller files a pending request without releasing values; untrusted caller is refused) and `distill reveal collect` (refused before owner approval in the desktop app), plus `distill-mcp` over stdio JSON-RPC (`initialize`, `tools/list` for all 7 tools, redacted `read_session` with archived-data notice, `list_findings`, and untrusted refusal with zero leakage).
5. **`encrypted-backup-and-restore`** — Generates a backup key (`distill backup init`), runs an encrypted backup to a folder target (`distill backup run`), runs full decrypt verification (`distill backup verify --full`), scans every on-disk backup object to verify zero plaintext keywords or secrets, restores into a fresh empty home (`distill restore`), and verifies all restored sessions, findings, and redacted reads match.
6. **`retrieval-quality`** — Runs 6 positive queries and 3 negative queries (including terms present only in an excluded session) across a 6-session multi-harness corpus, emitting `hit_at_1`, `recall_at_5`, `mrr`, and `negative_fp_rate` alongside deterministic hard gates.

## Adversarial grader calibration

`node evals/verify.mjs validate` runs offline in CI with zero model calls. For each of the 6 gates, it invokes the real `grade()` function on:

- **Known-good** candidate output (must pass)
- **Empty / degenerate** candidate output (must fail)
- **Plausible-wrong** adversarial candidates (2 per gate, e.g., leaking a raw secret despite placeholders, dropping a refusal audit row, allowing unapproved reveal collection, storing plaintext in backup objects, or returning a wrong top-1 search hit — all must fail)

## Reproduce a run

Run from a clean checkout with Node 24+ and stable Rust:

```sh
node evals/verify.mjs validate
node evals/verify.mjs run
```

Each run writes resumable per-gate checkpoints into gitignored `evals/results/<run-id>/`, pinned to the exact git commit, suite/grader SHA-256 digests, and compiled binary SHA-256 digests (`target/debug/distill` and `target/debug/distill-mcp`).

```sh
node evals/verify.mjs resume "$FIRST"
node evals/verify.mjs compare "$FIRST" "$SECOND"
node evals/verify.mjs record "$SECOND"
```

`compare` rejects mismatched suite versions, grader digests, runtimes, or platforms. `record` writes `evals/scorecard.json` only from a clean checkout matching the measured commit and binary digests.
