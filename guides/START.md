# DISTILL · Archive rehearsal

[Back to visual guide](index.html) · [Text edition](README.md) · [Eval report](../evals/report.md)

These excerpts were captured directly by `node guides/fixtures/reset.mjs` running the compiled `distill` binary inside a disposable temporary `HOME` and `DISTILL_HOME`. Each command block below runs in its own disposable subshell and cleans up automatically.

```sh
cargo build --locked -p distill-cli
node guides/fixtures/reset.mjs
```

## 1. Sweep two harnesses while excluding /demo/skip

```sh
(
  set -euo pipefail
  REHEARSAL="$(mktemp -d "${TMPDIR:-/tmp}/distill-rehearsal.XXXXXX")"
  trap 'rm -rf "$REHEARSAL"' EXIT
  node guides/fixtures/reset.mjs --sandbox "$REHEARSAL"
  export HOME="$REHEARSAL" DISTILL_HOME="$REHEARSAL/archive" PATH="$PWD/target/debug:$PATH"
  distill --json sweep && distill --json tick
)
```

```text
seen: 3  new: 2  excluded: 1  errors: 0
repeat sweep new: 0 (idempotent)
keys: claude-code/tide, codex/map
```

## 2. Detect exposed credentials and replace values on read

```sh
(
  set -euo pipefail
  REHEARSAL="$(mktemp -d "${TMPDIR:-/tmp}/distill-rehearsal.XXXXXX")"
  trap 'rm -rf "$REHEARSAL"' EXIT
  node guides/fixtures/reset.mjs --sandbox "$REHEARSAL" --swept
  export HOME="$REHEARSAL" DISTILL_HOME="$REHEARSAL/archive" PATH="$PWD/target/debug:$PATH"
  distill --json read claude-code/tide --provider local
)
```

```text
findings: 1 (anthropic_key #7abc90c4)
search "lantern" -> claude-code/tide (excluded /demo/skip omitted)
placeholder: [secret: anthropic_key #7abc90c4] (raw value absent)
```

## 3. Refuse an unknown provider and record both decisions

```sh
(
  set -euo pipefail
  REHEARSAL="$(mktemp -d "${TMPDIR:-/tmp}/distill-rehearsal.XXXXXX")"
  trap 'rm -rf "$REHEARSAL"' EXIT
  node guides/fixtures/reset.mjs --sandbox "$REHEARSAL" --swept
  export HOME="$REHEARSAL" DISTILL_HOME="$REHEARSAL/archive" PATH="$PWD/target/debug:$PATH"
  distill --json read claude-code/tide --provider local >/dev/null && { distill --json read claude-code/tide --provider example-invalid && exit 1 || true; } && distill --json reads
)
```

```text
exit status: 1 (refused; zero stdout leaked)
stderr: error: refused: Provider "example-invalid" is not listed. The owner can add it as a trusted remote provider with `distill providers add example-invalid --trusted`.
read log: example-invalid -> refused  |  local -> served
```
