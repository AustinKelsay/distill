# DISTILL · Archive rehearsal

[Back to visual guide](index.html) · [Text edition](README.md) · [Eval report](../evals/report.md)

These excerpts were captured directly by `node guides/fixtures/reset.mjs` running the compiled `distill` binary inside a disposable temporary `HOME` and `DISTILL_HOME`.

```sh
cargo build --locked -p distill-cli
node guides/fixtures/reset.mjs
```

## 1. Sweep two harnesses while excluding /demo/skip

```sh
distill --json sweep && distill --json tick
```

```text
seen: 3  new: 2  excluded: 1  errors: 0
repeat sweep new: 0 (idempotent)
keys: claude-code/tide, codex/map
```

## 2. Detect exposed credentials and replace values on read

```sh
distill --json read claude-code/tide --provider local
```

```text
findings: 1 (anthropic_key #158131e6)
search "lantern" -> claude-code/tide (excluded /demo/skip omitted)
placeholder: [secret: anthropic_key #158131e6] (raw value absent)
```

## 3. Refuse an unknown provider and record both decisions

```sh
distill --json read claude-code/tide --provider example-invalid
```

```text
exit status: 1 (refused; zero stdout leaked)
stderr: error: refused: Provider "example-invalid" is not listed. The owner can add it as a trusted remote provider with `distill providers add example-invalid --trusted`.
read log: example-invalid -> refused  |  local -> served
```
