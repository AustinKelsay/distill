# DISTILL · Production notes

## Brief and delivery

Follow a deployment from its first match to the read log, using a synthetic desktop archive. The intended viewer is using the product for the first time. Watch a short task, inspect each focused crop, then check the decision at the end of the page.

[Full film](out/distill.mp4) · [Six task films](../index.html#chapters) · [Shot list](shots.md) · [Print edition](../distill.pdf)

The master has 2,592 frames at 24 fps in a 1920 × 1080 frame (108 seconds). Six 18-second chapters each contain three 144-frame shots. The first shot introduces the goal, the second isolates the action, and the third shows what to verify. Every Ken-Burns zoom or vertical pan is mathematically bounded to preserve the step's full region of interest so no UI label or timestamp clips at any edge.

## Evidence and sound

The app fixtures in `crates/distill-app/snapshots/` provide the synthetic desktop views. No live archive or schedule is required. [Fixture reset](../fixtures/reset.mjs) generates 18 unique focused callout crops into `guides/assets/step-*.png` (eliminating repeated identical full-window images across web and PDF) and runs the compiled `distill` binary against a disposable temporary archive to record scrubbed CLI evidence in `guides/fixtures/proof.json`.

[Lessons and captions](../src/lessons.json) drive the HTML, Markdown, print PDF, and film editions from one source of truth.

The instrumental score in gitignored `guides/video/score.m4a` (108 seconds, verified zero mid-track silence) is decoded to mono PCM by `render.mjs` so the on-screen waveform bars react directly to per-frame audio RMS energy. No narration or TTS voiceover is used; all guidance appears visually. Local OFL typefaces live in `guides/assets/` (`Sans.ttf`, `Mono.ttf`, and license notices).

## Rebuild

Run from the repository root with Node 24+, FFmpeg/FFprobe (H.264 + AAC), `pdfinfo`/`pdftoppm`, and Ardia (`CHROME_BIN=/Users/plebdev/.local/bin/ardia-automation` on macOS):

```sh
npm install --prefix guides --ignore-scripts
cargo build --locked -p distill-cli --bin distill
node guides/fixtures/reset.mjs
node guides/src/site.mjs
node guides/video/render.mjs proof
node guides/video/render.mjs master
node guides/video/chapters.mjs
CHROME_BIN="$HOME/.local/bin/ardia-automation" node guides/qa.mjs --print
```

Heavy rendered binaries (`guides/video/out/*.mp4`, `guides/video/*.m4a`, `guides/*.pdf`) and `guides/node_modules/` are gitignored so the tracked `guides/` tree stays lean.
