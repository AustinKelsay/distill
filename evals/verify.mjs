import { execFileSync, spawnSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { isDeepStrictEqual as same } from "node:util";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { suite } from "./env/cases.mjs";

// Run from the repository root. Raw checkpoints stay local.
const [command, id, other] = process.argv.slice(2);
const read = (file) => JSON.parse(fs.readFileSync(file, "utf8"));
const hash = (bytes) => createHash("sha256").update(bytes).digest("hex");
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
const root = "evals/results";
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
    seed: "guide-v1",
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
function calibrate() {
  const spec = fingerprint();
  assert.ok(
    spec.cases.length && new Set(spec.cases).size === spec.cases.length,
  );
  for (const c of suite.cases) {
    assert.match(c.id, /^[a-z][a-z0-9-]*$/);
    assert.ok(
      c.title &&
        typeof c.measure === "function" &&
        Object.keys(c.expected).length,
    );
    assert.ok(same(JSON.parse(JSON.stringify(c.expected)), c.expected));
    assert.ok(!same({}, c.expected));
    assert.deepEqual(
      Object.keys(c.wrong).sort(),
      Object.keys(c.expected).sort(),
    );
    assert.ok(!same(c.wrong, c.expected), c.id + " accepts wrong result");
  }
  console.log("Calibrated", spec.cases.length * 3, "checks");
  return spec;
}
function checkRun(key) {
  const run = read(runDir(key) + "/run.json");
  assert.equal(run.id, key);
  assert.deepEqual(
    run.spec,
    fingerprint(),
    "Environment, suite or grader differs",
  );
  assert.deepEqual(
    run.rows.map((r) => r.id),
    run.spec.cases,
  );
  for (const [i, r] of run.rows.entries()) {
    assert.ok(Number.isFinite(r.ms) && r.ms >= 0);
    assert.equal(r.pass, same(r.observed, suite.cases[i].expected));
  }
  const header = read(runDir(key) + "/start.json");
  assert.deepEqual(header, {
    id: key,
    commit: run.commit,
    spec: run.spec,
    build: run.build,
  });
  for (const row of run.rows) {
    assert.deepEqual(row.header, header);
    assert.deepEqual(
      row,
      read(runDir(key) + "/" + row.id + ".json"),
      "Run does not match its checkpoint",
    );
    for (const [name, value] of row.metrics ?? []) {
      assert.match(name, /^[a-z][a-z0-9_]*$/);
      assert.ok(Number.isFinite(value));
    }
  }
  return run;
}
function execute(home, bin, args, allowFailure = false) {
  const r = spawnSync(bin, args, {
    encoding: "utf8",
    cwd: process.cwd(),
    timeout: 180000,
    env: {
      HOME: home,
      PATH: process.env.PATH,
      TMPDIR: home,
      LANG: "en_US.UTF-8",
      NOSTR_JSON_ONLY: "true",
    },
  });
  if (r.error) throw r.error;
  if (r.status === null || (!allowFailure && r.status !== 0))
    throw Error(bin + " failed: " + r.stderr.slice(-600));
  return r;
}
const executable = "target/debug/distill";
function buildDigest() {
  return hash(fs.readFileSync(executable));
}
function build() {
  // Override redirected target directories. Cargo can also add a target
  // triple, so verify the reported binary before trusting an existing file.
  const output = execFileSync(
    "cargo",
    [
      "build",
      "--locked",
      "-p",
      "distill-cli",
      "--bin",
      "distill",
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
    .map((line) => JSON.parse(line))
    .filter((item) => item.reason === "compiler-artifact" && item.executable)
    .map((item) => item.executable);
  assert.ok(
    artifacts.includes(path.resolve(executable)),
    "Cargo did not build " +
      executable +
      ". Check the configured build target.",
  );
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
  if (command === "resume")
    assert.deepEqual(
      read(folder + "/start.json"),
      header,
      "Checkpoint mismatch",
    );
  else {
    fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
    write(folder + "/start.json", header);
  }
  console.log("Run", key);
  const rows = [];
  for (const c of suite.cases) {
    const file = folder + "/" + c.id + ".json";
    let row;
    if (command === "resume" && fs.existsSync(file)) {
      row = read(file);
      assert.deepEqual(row.header, header);
      assert.equal(row.id, c.id);
      assert.equal(row.pass, same(row.observed, c.expected));
    }
    if (!row?.pass) {
      const home = fs.mkdtempSync(path.join(os.tmpdir(), "guide-eval-"));
      const start = performance.now();
      try {
        const result = await c.measure({
          home,
          exec: (...a) => execute(home, ...a),
        });
        row = {
          header,
          id: c.id,
          ms: Math.round(performance.now() - start),
          ...result,
          pass: same(result.observed, c.expected),
        };
      } catch (e) {
        row = {
          header,
          id: c.id,
          ms: Math.round(performance.now() - start),
          observed: null,
          pass: false,
        };
        console.error(c.id, e.message);
      } finally {
        fs.rmSync(home, { recursive: true, force: true });
      }
      assert.equal(source(), commit);
      assert.deepEqual(fingerprint(), spec);
      assert.equal(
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
      JSON.stringify(row.observed).slice(0, 240),
    );
  }
  assert.equal(source(), commit);
  assert.equal(buildDigest(), header.build);
  write(folder + "/run.json", {
    ...header,
    at: new Date().toISOString(),
    rows,
  });
  if (!rows.every((r) => r.pass)) process.exitCode = 1;
}
const spec = calibrate();
switch (command) {
  case "validate":
    break;
  case "run":
  case "resume":
    await run(spec);
    break;
  case "compare": {
    const a = checkRun(id),
      b = checkRun(other);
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
    const r = checkRun(id);
    assert.equal(
      source(),
      r.commit,
      "Run against this commit before recording",
    );
    assert.equal(buildDigest(), r.build, "Build changed since measurement");
    const failed = r.rows.filter((x) => !x.pass).length;
    write("evals/scorecard.json", {
      schema: 1,
      project: suite.project,
      commit: r.commit,
      evaluatedAt: r.at,
      status: failed ? "fail" : "pass",
      summary: suite.summary,
      environment: [spec.platform, spec.runtime, spec.seed].join(" "),
      gates: { passed: r.rows.length - failed, failed },
      metrics: r.rows.flatMap((x) => [
        [x.id + "_ms", x.ms],
        ...(x.metrics ?? []),
      ]),
      reportPath: "evals/REPORT.md",
    });
    if (failed) process.exitCode = 1;
    break;
  }
  default:
    throw Error("Use validate, run, resume ID, compare ID ID or record ID");
}
