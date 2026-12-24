# DISTILL · Local evaluation

[Visual guide](../guides/index.html) · [Scorecard](scorecard.json) · [Cases and expected outcomes](env/cases.mjs)

- **Capture** reads three sample logs, skips `/demo/skip`, stores only `map` and `tide`, then adds zero sessions on a second sweep.
- **Search** finds `lantern` only in `claude-code/tide`. A missing term returns no keys.
- **Reads** checks for the served text, a refused unknown caller with no output, and both log entries. This exercises local word search and access decisions. Semantic retrieval and background scheduling are outside this run.

## Reproduce a run

Start in a clean checkout at the commit in the scorecard. Use Node 24 or newer. Install stable Rust and use a disposable home for archive work. The runner gives every case its own temporary home and config.

```sh
cargo build --locked -p distill-cli
node evals/verify.mjs validate
node evals/verify.mjs run
```

The runner overrides `CARGO_TARGET_DIR` and checks that Cargo produced `target/debug/distill` before fingerprinting the binary and printing a run ID. If your Cargo configuration adds a target triple, use a native build without a target override. It checks a correct observation, an empty result and a plausible wrong result for every case. Each measurement gets a temporary directory. Checkpoints and raw measurements stay under the ignored `evals/results/<id>/`.

## Compare or publish

Replace the example variables with the printed IDs. Resume retries only unfinished or failed cases on the same revision and setup. Compare two complete runs with the same case definitions, grader, runtime and platform. A failed candidate exits nonzero. Elapsed times include startup and fixture work. Compare on the same machine under similar load.

```sh
node evals/verify.mjs resume "$FIRST"
node evals/verify.mjs run
node evals/verify.mjs compare "$FIRST" "$SECOND"
node evals/verify.mjs record "$SECOND"
```

Record only from a clean tree at the measured revision. A failed run writes a failing scorecard and exits nonzero. Inspect the per-case observations before accepting any change. After [guide QA](../guides/README.md), pin `guides/manifest.json` and `evals/scorecard.json` to that same revision and commit the two receipts together.
