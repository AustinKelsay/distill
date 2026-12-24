# DISTILL · Find the moment you shipped.

[Open the visual guide](index.html) · [Run the evals](../evals/REPORT.md)

You remember the deploy, but the chat is buried. Jump straight to the matching event, check what was hidden and see who read the session.

The desktop scenes come from [the synthetic app snapshots](../crates/distill-app/snapshots/README.md). The CLI exercise creates a separate archive with two sessions, `tide` and `map`, and excludes a third.

## Follow one sample archive

Recorded CLI outcomes from three synthetic logs. The app screenshots below use a separate desktop fixture.

- **First sweep** — 3 seen   /   2 added   /   1 excluded · map and tide enter the archive. The excluded session also mentions lantern.
- **Repeat sweep** — 0 new sessions · The same files do not create duplicate sessions.
- **Search lantern** — claude-code/tide · Only the included session appears.
- **Unknown caller** — example-invalid  →  refused · The local reader receives the text. The unknown caller gets no session content.

Install stable Rust and use a disposable home for archive work. The runner gives every case its own temporary home and config.

```sh
cargo build --locked -p distill-cli
```

## 1. Search for the word you remember

Open Sessions, type deploy and choose Search. The highlighted match comes from a tool result. Choose Jump to event 4 to open the conversation there.

An empty list can mean a filter is still active. Use Clear all and try a single word.

![Sessions shows one result for deploy and a link to event 4.](../crates/distill-app/snapshots/sessions-search.png)

## 2. Check what the archive caught

Open Findings and choose Exposed secrets. Start with a fingerprint and its session count. In this example, one key appears in four sessions.

Switch to Personal details to review a different category. The desktop hides values. Trusted callers can still read personal details unless they request placeholders for all findings.

![Findings groups four fingerprints by the number of sessions.](../crates/distill-app/snapshots/findings.png)

## 3. Follow a read back to its caller

Open Read log. Find the row marked Refused and read across to Caller. Compare it with a Read row that reports how many events were served.

A request and a successful read are different events. Use the caller and time to trace both before changing any access setting.

![Read log with a refused unknown caller and served reads.](../crates/distill-app/snapshots/read-log.png)

## Check the guide

Open `guides/index.html` from disk. Run these checks with Node 24+ and the Ardia automation launcher on macOS. The pinned browser driver goes into the ignored results directory.

```sh
npm install --prefix evals/results/qa --ignore-scripts --no-save playwright-core@1.66.0
CHROME_BIN="$HOME/.local/bin/ardia-automation" node guides/qa.mjs
```

Review both screenshots in `evals/results/qa`. Repeat after changing the copy, examples or captures. Keep the visual and text editions in sync with the cases.
