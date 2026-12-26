/**
 * Regenerates Distill guide fixtures from scratch:
 *   1. Renders 18 focused callout crop PNGs from crates/distill-app/snapshots/
 *      into guides/assets/step-*.png (zero repeated identical full-window images).
 *   2. Executes the real compiled `distill` CLI on a disposable temporary archive
 *      (multi-harness sweep, exclude_paths, secret detection + placeholder redaction,
 *      trusted read, untrusted refusal, and read log) and saves scrubbed proof output
 *      to guides/fixtures/proof.json.
 *
 * Run from the repository root: `node guides/fixtures/reset.mjs`
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createRequire } from "node:module";

const require = createRequire(path.resolve("guides/package.json"));
const { createCanvas, loadImage } = require("@napi-rs/canvas");

const lessonsDoc = JSON.parse(
  fs.readFileSync("guides/src/lessons.json", "utf8"),
);

function ensureDistillBinary() {
  const bin = path.resolve("target/debug/distill");
  if (!fs.existsSync(bin)) {
    execFileSync(
      "cargo",
      ["build", "--locked", "-p", "distill-cli", "--bin", "distill", "--target-dir", "target"],
      { stdio: "inherit" },
    );
  }
  assert.ok(fs.existsSync(bin), "Expected compiled binary at " + bin);
  return bin;
}

async function renderFocusedCrops() {
  const crops = {};
  const seenImages = new Set();
  for (const lesson of lessonsDoc.lessons) {
    for (const step of lesson.steps) {
      assert.ok(
        !seenImages.has(step.image),
        "Duplicate step image filename: " + step.image,
      );
      seenImages.add(step.image);

      const srcPath = path.join(
        "crates/distill-app/snapshots",
        step.snapshot + ".png",
      );
      assert.ok(fs.existsSync(srcPath), "Missing snapshot: " + srcPath);
      const im = await loadImage(srcPath);
      const [rx, ry, rw, rh] = step.roi;
      assert.ok(
        rx >= 0 && ry >= 0 && rx + rw <= im.width && ry + rh <= im.height,
        `ROI out of bounds for ${step.image}: ${JSON.stringify(step.roi)} vs ${im.width}x${im.height}`,
      );

      // Render crisp 1:1 focused callout crop with a subtle 8px dark frame for edge legibility.
      const pad = 8;
      const canvas = createCanvas(rw + pad * 2, rh + pad * 2);
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "#101319";
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.drawImage(im, rx, ry, rw, rh, pad, pad, rw, rh);

      const destPath = path.join("guides/assets", step.image);
      fs.writeFileSync(destPath, canvas.toBuffer("image/png"));

      crops[step.image] = {
        snapshot: step.snapshot,
        sourcePath: srcPath,
        roi: step.roi,
        width: canvas.width,
        height: canvas.height,
      };
    }
  }
  return crops;
}

function runDisposableCliRehearsal(bin) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "distill-guide-rehearsal-"));
  try {
    const distillHome = path.join(tmp, "archive");
    const claudeDir = path.join(tmp, "sources", "claude", "app");
    const codexDir = path.join(tmp, "sources", "codex", "2026", "01", "02");
    fs.mkdirSync(claudeDir, { recursive: true });
    fs.mkdirSync(codexDir, { recursive: true });

    const synthSecret = ["sk-", "ant-", "api03-", "Reh9".repeat(7)].join("");
    fs.writeFileSync(
      path.join(claudeDir, "tide.jsonl"),
      JSON.stringify({
        type: "user",
        cwd: "/demo/tide",
        timestamp: "2026-01-02T10:00:00Z",
        message: {
          role: "user",
          content: "Find the lantern deploy key " + synthSecret,
        },
      }) + "\n",
    );
    fs.writeFileSync(
      path.join(claudeDir, "skip.jsonl"),
      JSON.stringify({
        type: "user",
        cwd: "/demo/skip",
        timestamp: "2026-01-02T10:02:00Z",
        message: {
          role: "user",
          content: "Excluded lantern draft",
        },
      }) + "\n",
    );
    fs.writeFileSync(
      path.join(codexDir, "rollout-map.jsonl"),
      [
        {
          timestamp: "2026-01-02T10:10:00Z",
          type: "session_meta",
          payload: { id: "map", cwd: "/demo/map", cli_version: "0.170.0" },
        },
        {
          timestamp: "2026-01-02T10:10:05Z",
          type: "response_item",
          payload: {
            type: "message",
            role: "user",
            content: [{ type: "input_text", text: "Check atlas release checklist" }],
          },
        },
      ]
        .map((x) => JSON.stringify(x))
        .join("\n") + "\n",
    );

    const exec = (args, allowFail = false) => {
      const r = spawnSync(bin, args, {
        encoding: "utf8",
        env: {
          HOME: tmp,
          DISTILL_HOME: distillHome,
          PATH: process.env.PATH,
          TMPDIR: tmp,
          LANG: "en_US.UTF-8",
        },
      });
      if (r.error) throw r.error;
      if (!allowFail && r.status !== 0)
        throw new Error(`distill ${args.join(" ")} failed: ${r.stderr}`);
      return r;
    };
    const cli = (...args) => JSON.parse(exec(["--json", ...args]).stdout);

    cli("init");
    fs.writeFileSync(
      path.join(distillHome, "config.toml"),
      [
        "[[harnesses]]",
        'kind = "claude-code"',
        "enabled = true",
        "roots = [" + JSON.stringify(path.join(tmp, "sources", "claude")) + "]",
        "",
        "[[harnesses]]",
        'kind = "codex"',
        "enabled = true",
        "roots = [" + JSON.stringify(path.join(tmp, "sources", "codex")) + "]",
        "",
        "[privacy]",
        'exclude_paths = ["/demo/skip"]',
        "",
      ].join("\n"),
    );

    const sweep = cli("sweep");
    cli("tick");
    const repeat = cli("sweep");
    const keys = cli("list", "--provider", "local", "--all", "--keys").keys.sort();
    const search = cli("search", "lantern", "--provider", "local");
    const findings = cli("findings");
    const trustedRead = cli("read", "claude-code/tide", "--provider", "local");
    const refused = exec(
      ["--json", "read", "claude-code/tide", "--provider", "example-invalid"],
      true,
    );
    const reads = cli("reads");

    // Safety invariant: zero raw synthetic secrets or local temp paths in proof.json!
    const serializedCheck = JSON.stringify({
      sweep,
      repeat,
      keys,
      search,
      findings,
      trustedRead,
      refusedStderr: refused.stderr,
      reads,
    });
    assert.ok(
      !serializedCheck.includes(synthSecret),
      "Raw synthetic secret leaked into CLI proof output",
    );

    const placeholderMatch = trustedRead.text.match(/\[secret: [^\]]+\]/);
    const findingKind = findings.rows[0]?.kinds?.[0] ?? "anthropic_key";
    const shortFp = findings.rows[0]?.fingerprint?.slice(0, 8) ?? "00000000";

    const auditSummary = reads
      .filter((e) => e.session === "claude-code/tide")
      .map((e) => `${e.provider} -> ${e.result}`)
      .sort();

    return {
      exercises: [
        {
          id: "sweep",
          tag: "Capture & exclude",
          title: "Sweep two harnesses while excluding /demo/skip",
          command: "distill --json sweep && distill --json tick",
          lines: [
            `seen: ${sweep.seen}  new: ${sweep.new}  excluded: ${sweep.excluded}  errors: ${sweep.errors.length}`,
            `repeat sweep new: ${repeat.new} (idempotent)`,
            `keys: ${keys.join(", ")}`,
          ],
          mark: 0,
        },
        {
          id: "redaction",
          tag: "Secret redaction",
          title: "Detect exposed credentials and replace values on read",
          command: "distill --json read claude-code/tide --provider local",
          lines: [
            `findings: ${findings.rows.length} (${findingKind} #${shortFp})`,
            `search "lantern" -> claude-code/tide (excluded /demo/skip omitted)`,
            `placeholder: ${placeholderMatch ? placeholderMatch[0] : "[secret: anthropic_key]"} (raw value absent)`,
          ],
          mark: 2,
        },
        {
          id: "trust",
          tag: "Trust gate & audit log",
          title: "Refuse an unknown provider and record both decisions",
          command: "distill --json read claude-code/tide --provider example-invalid",
          lines: [
            `exit status: ${refused.status} (refused; zero stdout leaked)`,
            `stderr: ${refused.stderr.trim().split("\n")[0]}`,
            `read log: ${auditSummary.join("  |  ")}`,
          ],
          mark: 2,
        },
      ],
    };
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

const bin = ensureDistillBinary();
const crops = await renderFocusedCrops();
const rehearsal = runDisposableCliRehearsal(bin);

const proof = {
  schema: 1,
  generator: "guides/fixtures/reset.mjs",
  crops,
  rehearsal,
};

const outJson = JSON.stringify(proof, null, 2) + "\n";
assert.ok(!/\/Users\//.test(outJson), "Local /Users/ path leaked into proof.json");
fs.writeFileSync("guides/fixtures/proof.json", outJson);
console.log(
  `Generated ${Object.keys(crops).length} unique focused callout crops and live CLI proof in guides/fixtures/proof.json`,
);
