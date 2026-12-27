import { execFileSync, spawnSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { suite } from "./env/cases.mjs";

// Run from the repository root. Raw checkpoints stay local in gitignored evals/results/.
const [command, id, other] = process.argv.slice(2);
const read = (file) => JSON.parse(fs.readFileSync(file, "utf8"));
const hash = (bytes) => createHash("sha256").update(bytes).digest("hex");
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
const root = "evals/results";
const executables = ["target/debug/distill", "target/debug/distill-mcp"];

function write(file, value) {
  const tmp = file + "." + randomUUID();
  fs.writeFileSync(tmp, JSON.stringify(value, null, 2) + "\n", { mode: 0o600 });
  fs.renameSync(tmp, file);
}

function source() {
  assert.equal(
    git("status", "--porcelain", "--untracked-files=all"),
    "",
    "Use a clean checkout",
  );
  return git("rev-parse", "HEAD");
}

function fingerprint() {
  const inputs = ["evals/env/cases.mjs", ...suite.inputs];
  return {
    project: suite.project,
    seed: "distill-evals-v2",
    runtime: process.version,
    platform: process.platform + "/" + process.arch,
    grader: hash(fs.readFileSync("evals/verify.mjs")),
    suite: hash(
      JSON.stringify(inputs.map((f) => [f, hash(fs.readFileSync(f))])),
    ),
    cases: suite.cases.map((c) => c.id),
  };
}

function runDir(key) {
  assert.match(key ?? "", /^[a-f0-9-]{36}$/, "Supply a run ID");
  return path.join(root, key);
}

/**
 * Genuine 3-class adversarial grader calibration:
 * Executes every case's real `grade()` function on:
 *   1. knownGood        -> MUST pass
 *   2. emptyDegenerate  -> MUST fail
 *   3. plausibleWrong[] -> EVERY realistic adversarial candidate MUST fail
 */
function calibrate() {
  const spec = fingerprint();
  assert.ok(
    spec.cases.length > 0 && new Set(spec.cases).size === spec.cases.length,
    "Case IDs must be non-empty and unique",
  );
  let passedChecks = 0;
  let totalChecks = 0;

  for (const c of suite.cases) {
    assert.match(c.id, /^[a-z][a-z0-9-]*$/, `Invalid case id: ${c.id}`);
    assert.ok(c.title && typeof c.measure === "function", `Invalid case ${c.id}`);
    assert.equal(typeof c.grade, "function", `Case ${c.id} missing grade()`);
    assert.ok(c.calibration?.knownGood, `Case ${c.id} missing knownGood`);
    assert.ok(
      c.calibration?.emptyDegenerate,
      `Case ${c.id} missing emptyDegenerate`,
    );
    assert.ok(
      Array.isArray(c.calibration?.plausibleWrong) &&
        c.calibration.plausibleWrong.length >= 1,
      `Case ${c.id} missing plausibleWrong[]`,
    );

    // 1. Known-good candidate MUST pass
    totalChecks += 1;
    const goodRes = c.grade(c.calibration.knownGood);
    assert.equal(
      goodRes?.pass,
      true,
      `${c.id} grader false miss on knownGood: ${JSON.stringify(goodRes?.failures)}`,
    );
    assert.deepEqual(goodRes.failures, []);
    passedChecks += 1;

    // 2. Empty / degenerate candidate MUST fail
    totalChecks += 1;
    const emptyRes = c.grade(c.calibration.emptyDegenerate);
    assert.equal(
      emptyRes?.pass,
      false,
      `${c.id} grader false pass on emptyDegenerate`,
    );
    assert.ok(
      Array.isArray(emptyRes.failures) && emptyRes.failures.length > 0,
      `${c.id} emptyDegenerate failure must report reasons`,
    );
    passedChecks += 1;

    // 3. Plausible-wrong adversarial candidates MUST ALL fail
    for (const pw of c.calibration.plausibleWrong) {
      totalChecks += 1;
      const pwRes = c.grade(pw);
      assert.equal(
        pwRes?.pass,
        false,
        `${c.id} grader false pass on plausibleWrong(${pw.label ?? "unnamed"})`,
      );
      assert.ok(
        Array.isArray(pwRes.failures) && pwRes.failures.length > 0,
        `${c.id} plausibleWrong(${pw.label ?? "unnamed"}) must report reasons`,
      );
      passedChecks += 1;
    }
  }

  console.log(
    `Calibrated ${passedChecks}/${totalChecks} adversarial grader checks across ${spec.cases.length} gates`,
  );
  return { spec, calibrationScore: `${passedChecks}/${totalChecks}` };
}

function checkRun(key, expectedSpec) {
  const run = read(path.join(runDir(key), "run.json"));
  assert.equal(run.id, key);
  assert.deepEqual(
    run.spec,
    expectedSpec,
    "Environment, suite, or grader digest differs — strict compare rejected",
  );
  assert.deepEqual(
    run.rows.map((r) => r.id),
    run.spec.cases,
  );
  const header = read(path.join(runDir(key), "start.json"));
  assert.deepEqual(header, {
    id: key,
    commit: run.commit,
    spec: run.spec,
    build: run.build,
  });
  for (const [i, r] of run.rows.entries()) {
    assert.ok(Number.isFinite(r.ms) && r.ms >= 0);
    const regraded = suite.cases[i].grade({ observed: r.observed });
    assert.equal(r.pass, regraded.pass, `Stored verdict mismatch on ${r.id}`);
    assert.deepEqual(
      r.metrics ?? [],
      regraded.metrics ?? [],
      `Stored metrics mismatch on ${r.id}`,
    );
    assert.deepEqual(r.header, header);
    assert.deepEqual(
      r,
      read(path.join(runDir(key), r.id + ".json")),
      "Run does not match its checkpoint",
    );
    for (const [name, value] of r.metrics ?? []) {
      assert.match(name, /^[a-z][a-z0-9_]*$/);
      assert.ok(Number.isFinite(value));
    }
  }
  return run;
}

function execute(home, bin, args, opts = {}) {
  const { allowFailure = false, input, extraEnv = {} } =
    typeof opts === "boolean" ? { allowFailure: opts } : opts;
  const r = spawnSync(bin, args, {
    encoding: "utf8",
    cwd: process.cwd(),
    timeout: 180000,
    input,
    env: {
      HOME: home,
      PATH: process.env.PATH,
      TMPDIR: home,
      LANG: "en_US.UTF-8",
      ...extraEnv,
    },
  });
  if (r.error) throw r.error;
  if (r.status === null || (!allowFailure && r.status !== 0)) {
    throw Error(bin + " failed: " + r.stderr.slice(-600));
  }
  return r;
}

function buildDigest() {
  return Object.fromEntries(
    executables.map((exe) => [exe, hash(fs.readFileSync(exe))]),
  );
}

function build() {
  const output = execFileSync(
    "cargo",
    [
      "build",
      "--locked",
      "-p",
      "distill-cli",
      "--bin",
      "distill",
      "-p",
      "distill-mcp",
      "--bin",
      "distill-mcp",
      "--target-dir",
      "target",
      "--message-format=json-render-diagnostics",
    ],
    {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "inherit"],
      maxBuffer: Infinity,
    },
  );
  const artifacts = output
    .trim()
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .filter((item) => item.reason === "compiler-artifact" && item.executable)
    .map((item) => path.resolve(item.executable));

  for (const exe of executables) {
    assert.ok(
      artifacts.includes(path.resolve(exe)),
      "Cargo did not build " + exe + ". Check the configured build target.",
    );
  }
}

async function run(spec) {
  const commit = source();
  const key = command === "resume" ? id : randomUUID();
  const folder = runDir(key);
  if (command === "run") {
    build();
    assert.equal(source(), commit);
    assert.deepEqual(fingerprint(), spec);
  }
  const header = { id: key, commit, spec, build: buildDigest() };
  if (command === "resume") {
    assert.deepEqual(
      read(path.join(folder, "start.json")),
      header,
      "Checkpoint mismatch",
    );
  } else {
    fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
    write(path.join(folder, "start.json"), header);
  }
  console.log("Run", key);
  const rows = [];
  for (const c of suite.cases) {
    const file = path.join(folder, c.id + ".json");
    let row;
    if (command === "resume" && fs.existsSync(file)) {
      row = read(file);
      assert.deepEqual(row.header, header);
      assert.equal(row.id, c.id);
      const regraded = c.grade({ observed: row.observed });
      assert.equal(row.pass, regraded.pass, `Stored verdict mismatch on ${row.id}`);
      assert.deepEqual(
        row.metrics ?? [],
        regraded.metrics ?? [],
        `Stored metrics mismatch on ${row.id}`,
      );
    }
    if (!row?.pass) {
      const home = fs.mkdtempSync(path.join(os.tmpdir(), "distill-eval-"));
      const start = performance.now();
      try {
        const result = await c.measure({
          home,
          exec: (bin, args, opts) => execute(home, bin, args, opts),
        });
        const graded = c.grade(result);
        row = {
          header,
          id: c.id,
          ms: Math.round(performance.now() - start),
          observed: result.observed,
          metrics: graded.metrics ?? [],
          failures: graded.failures ?? [],
          pass: graded.pass,
        };
      } catch (e) {
        row = {
          header,
          id: c.id,
          ms: Math.round(performance.now() - start),
          observed: null,
          metrics: [],
          failures: [e.message],
          pass: false,
        };
        console.error(c.id, e.message);
      } finally {
        fs.rmSync(home, { recursive: true, force: true });
      }
      assert.equal(source(), commit);
      assert.deepEqual(fingerprint(), spec);
      assert.deepEqual(
        buildDigest(),
        header.build,
        "Build changed during measurement",
      );
      write(file, row);
    }
    rows.push(row);
    console.log(
      row.pass ? "PASS" : "FAIL",
      row.id,
      row.ms + " ms",
      row.pass ? JSON.stringify(row.metrics) : JSON.stringify(row.failures),
    );
  }
  assert.equal(source(), commit);
  assert.deepEqual(buildDigest(), header.build);
  write(path.join(folder, "run.json"), {
    ...header,
    at: new Date().toISOString(),
    rows,
  });
  if (!rows.every((r) => r.pass)) process.exitCode = 1;
}

const { spec, calibrationScore } = calibrate();
switch (command) {
  case "validate":
    break;
  case "run":
  case "resume":
    await run(spec);
    break;
  case "compare": {
    const a = checkRun(id, spec);
    const b = checkRun(other, spec);
    for (const [i, r] of b.rows.entries()) {
      const prev = a.rows[i];
      console.log(
        r.id,
        prev.pass,
        "→",
        r.pass,
        "elapsed Δ",
        r.ms - prev.ms,
        "ms",
      );
      if (!r.pass) process.exitCode = 1;
    }
    break;
  }
  case "record": {
    const r = checkRun(id, spec);
    assert.equal(
      source(),
      r.commit,
      "Run against this commit before recording",
    );
    assert.deepEqual(buildDigest(), r.build, "Build changed since measurement");
    const failed = r.rows.filter((x) => !x.pass).length;
    const metrics = [
      ["grader_calibration", calibrationScore],
      ...r.rows.flatMap((x) => [
        ...(x.metrics ?? []),
        [x.id.replaceAll("-", "_") + "_ms", x.ms],
      ]),
    ];
    write("evals/scorecard.json", {
      schema: 1,
      project: suite.project,
      commit: r.commit,
      evaluatedAt: r.at,
      status: failed ? "fail" : "pass",
      summary: suite.summary,
      environment: [spec.platform, spec.runtime, spec.seed].join(" "),
      gates: { passed: r.rows.length - failed, failed },
      metrics,
      reportPath: "evals/report.md",
    });
    if (failed) process.exitCode = 1;
    break;
  }
  default:
    throw Error("Use validate, run, resume ID, compare ID ID or record ID");
}
