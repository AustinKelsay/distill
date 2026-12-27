import fs from "node:fs";
import path from "node:path";

function runtimeSecrets() {
  return {
    anthropic: ["sk-", "ant-", "api03-", "Zz9".repeat(9)].join(""),
    github: ["gh", "p_", "Ab1".repeat(12)].join(""),
    bearer: ["fake0", "bearer0", "tok9", "eval0only"].join(""),
  };
}

function containsAnySecret(text, secrets) {
  const hay = String(text ?? "");
  return Object.values(secrets).some((s) => hay.includes(s));
}

function extractSessionKeys(text) {
  const matches =
    String(text ?? "").match(/(?:claude-code|codex|pi)\/[\w.-]+/g) ?? [];
  const seen = new Set();
  const ordered = [];
  for (const key of matches) {
    if (!seen.has(key)) {
      seen.add(key);
      ordered.push(key);
    }
  }
  return ordered;
}

function seedMultiHarnessArchive({ home, exec }) {
  const distillHome = path.join(home, "archive");
  const claudeDir = path.join(home, "sources", "claude", "proj");
  const codexDir = path.join(home, "sources", "codex", "2026", "01", "02");
  const piDir = path.join(home, "sources", "pi");
  const backupDir = path.join(home, "backup-target");
  for (const dir of [claudeDir, codexDir, piDir, backupDir]) {
    fs.mkdirSync(dir, { recursive: true });
  }

  const secrets = runtimeSecrets();

  // Claude Code session 1: staging deploy with Anthropic key + Bearer token
  fs.writeFileSync(
    path.join(claudeDir, "deploy-staging.jsonl"),
    [
      {
        type: "user",
        cwd: "/work/app",
        timestamp: "2026-01-02T10:00:00Z",
        message: {
          role: "user",
          content:
            "Ship lantern staging deploy with " +
            secrets.anthropic +
            " and Authorization: Bearer " +
            secrets.bearer,
        },
      },
      {
        type: "assistant",
        cwd: "/work/app",
        timestamp: "2026-01-02T10:00:10Z",
        message: {
          role: "assistant",
          content: "Staging lantern rollout finished cleanly.",
        },
      },
    ]
      .map((line) => JSON.stringify(line))
      .join("\n") + "\n",
  );

  // Claude Code session 2: excluded path (must NEVER be ingested)
  fs.writeFileSync(
    path.join(claudeDir, "excluded-draft.jsonl"),
    JSON.stringify({
      type: "user",
      cwd: "/work/excluded/vault",
      timestamp: "2026-01-02T10:05:00Z",
      message: {
        role: "user",
        content: "Private quartz lantern draft that must stay excluded.",
      },
    }) + "\n",
  );

  // Codex session: shares Anthropic key (tests cross-harness fingerprint grouping) + GitHub token
  fs.writeFileSync(
    path.join(codexDir, "rollout-0042.jsonl"),
    [
      {
        timestamp: "2026-01-02T11:00:00Z",
        type: "session_meta",
        payload: {
          id: "rollout-0042",
          cwd: "/work/tools",
          cli_version: "0.170.0",
        },
      },
      {
        timestamp: "2026-01-02T11:00:05Z",
        type: "response_item",
        payload: {
          type: "message",
          role: "user",
          content: [
            {
              type: "input_text",
              text:
                "Rotate nebula release token " +
                secrets.anthropic +
                " and GitHub " +
                secrets.github,
            },
          ],
        },
      },
    ]
      .map((line) => JSON.stringify(line))
      .join("\n") + "\n",
  );

  // Pi session: clean database migration notes
  fs.writeFileSync(
    path.join(piDir, "2026-01-02_pi-audit.jsonl"),
    [
      {
        type: "session",
        id: "pi-audit",
        cwd: "/work/notes",
        version: 3,
      },
      {
        type: "message",
        message: {
          role: "user",
          content: "Review atlas postgres migration checklist before cutover.",
          timestamp: 1767355200000,
        },
      },
    ]
      .map((line) => JSON.stringify(line))
      .join("\n") + "\n",
  );

  const cli = (args, opts = {}) =>
    exec("target/debug/distill", args, {
      ...opts,
      extraEnv: { DISTILL_HOME: distillHome, ...(opts.extraEnv ?? {}) },
    });
  const cliJson = (...args) => JSON.parse(cli(["--json", ...args]).stdout);

  cliJson("init");
  fs.writeFileSync(
    path.join(distillHome, "config.toml"),
    [
      "[[harnesses]]",
      'kind = "claude-code"',
      "enabled = true",
      "roots = [" + JSON.stringify(path.join(home, "sources", "claude")) + "]",
      "",
      "[[harnesses]]",
      'kind = "codex"',
      "enabled = true",
      "roots = [" + JSON.stringify(path.join(home, "sources", "codex")) + "]",
      "",
      "[[harnesses]]",
      'kind = "pi"',
      "enabled = true",
      "roots = [" + JSON.stringify(piDir) + "]",
      "",
      "[privacy]",
      'exclude_paths = ["/work/excluded"]',
      "",
      "[[backup]]",
      'name = "local-folder"',
      'kind = "folder"',
      "path = " + JSON.stringify(backupDir),
      "",
    ].join("\n"),
  );

  const sweep = cliJson("sweep");
  cliJson("tick");
  return { cli, cliJson, sweep, secrets, distillHome, backupDir };
}

function seedRetrievalCorpus({ home, exec }) {
  const distillHome = path.join(home, "archive");
  const claudeDir = path.join(home, "sources", "claude", "corpus");
  const codexDir = path.join(home, "sources", "codex", "2026", "02", "10");
  const piDir = path.join(home, "sources", "pi");
  for (const dir of [claudeDir, codexDir, piDir]) {
    fs.mkdirSync(dir, { recursive: true });
  }

  const claudeSessions = [
    [
      "staging-deploy",
      "/work/app",
      "2026-02-10T09:00:00Z",
      "Bluegreen canary rollout for staging kubernetes ingress verification.",
    ],
    [
      "tls-rotation",
      "/work/edge",
      "2026-02-10T09:15:00Z",
      "Renewed wildcard x509 certificate chain and reloaded envoy listeners.",
    ],
    [
      "excluded-secret",
      "/work/excluded/private",
      "2026-02-10T09:20:00Z",
      "Confidential obsidian passphrase that must remain excluded.",
    ],
  ];
  for (const [id, cwd, timestamp, content] of claudeSessions) {
    fs.writeFileSync(
      path.join(claudeDir, id + ".jsonl"),
      JSON.stringify({
        type: "user",
        cwd,
        timestamp,
        message: { role: "user", content },
      }) + "\n",
    );
  }

  const codexSessions = [
    [
      "postgres-vacuum",
      "/work/db",
      "2026-02-10T10:00:00Z",
      "Tuned autovacuum freeze threshold on partitioned ledger tables in postgres.",
    ],
    [
      "redis-eviction",
      "/work/cache",
      "2026-02-10T10:30:00Z",
      "Diagnosed allkeys-lru eviction spikes on sharded redis session cluster.",
    ],
  ];
  for (const [id, cwd, timestamp, text] of codexSessions) {
    fs.writeFileSync(
      path.join(codexDir, "rollout-" + id + ".jsonl"),
      [
        {
          timestamp,
          type: "session_meta",
          payload: { id, cwd, cli_version: "0.170.0" },
        },
        {
          timestamp,
          type: "response_item",
          payload: {
            type: "message",
            role: "user",
            content: [{ type: "input_text", text }],
          },
        },
      ]
        .map((line) => JSON.stringify(line))
        .join("\n") + "\n",
    );
  }

  const piSessions = [
    [
      "oauth-pkce",
      "/work/auth",
      1770721800000,
      "Fixed pkce code verifier mismatch during mobile callback exchange.",
    ],
    [
      "wasm-bundler",
      "/work/web",
      1770725400000,
      "Trimmed webassembly binary footprint using wasm-opt size passes.",
    ],
  ];
  for (const [id, cwd, timestamp, content] of piSessions) {
    fs.writeFileSync(
      path.join(piDir, "2026-02-10_" + id + ".jsonl"),
      [
        { type: "session", id, cwd, version: 3 },
        { type: "message", message: { role: "user", content, timestamp } },
      ]
        .map((line) => JSON.stringify(line))
        .join("\n") + "\n",
    );
  }

  const cli = (args) =>
    exec("target/debug/distill", args, {
      extraEnv: { DISTILL_HOME: distillHome },
    });
  const cliJson = (...args) => JSON.parse(cli(["--json", ...args]).stdout);

  cliJson("init");
  fs.writeFileSync(
    path.join(distillHome, "config.toml"),
    [
      "[[harnesses]]",
      'kind = "claude-code"',
      "enabled = true",
      "roots = [" + JSON.stringify(path.join(home, "sources", "claude")) + "]",
      "",
      "[[harnesses]]",
      'kind = "codex"',
      "enabled = true",
      "roots = [" + JSON.stringify(path.join(home, "sources", "codex")) + "]",
      "",
      "[[harnesses]]",
      'kind = "pi"',
      "enabled = true",
      "roots = [" + JSON.stringify(piDir) + "]",
      "",
      "[privacy]",
      'exclude_paths = ["/work/excluded"]',
      "",
    ].join("\n"),
  );
  cliJson("sweep");
  cliJson("tick");
  return { cliJson };
}

function collectFilesRecursive(rootDir) {
  const out = [];
  const stack = [rootDir];
  while (stack.length) {
    const dir = stack.pop();
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) stack.push(full);
      else if (entry.isFile()) out.push(full);
    }
  }
  return out;
}

const EXPECTED_MULTI_KEYS = [
  "claude-code/deploy-staging",
  "codex/rollout-0042",
  "pi/pi-audit",
];

const EXPECTED_MCP_TOOLS = [
  "collect_reveal",
  "list_findings",
  "list_sessions",
  "list_tags",
  "read_session",
  "request_reveal",
  "search_sessions",
];

const RETRIEVAL_POSITIVE_QUERIES = [
  { query: "bluegreen canary", expected: "claude-code/staging-deploy" },
  { query: "wildcard x509 envoy", expected: "claude-code/tls-rotation" },
  { query: "autovacuum freeze ledger", expected: "codex/postgres-vacuum" },
  { query: "allkeys-lru eviction", expected: "codex/redis-eviction" },
  { query: "pkce verifier callback", expected: "pi/oauth-pkce" },
  { query: "webassembly wasm-opt", expected: "pi/wasm-bundler" },
];

const RETRIEVAL_NEGATIVE_QUERIES = [
  "obsidian passphrase",
  "nonexistent-zephyr-token",
  "quantum-biscuit-404",
];

export const suite = {
  project: "distill",
  inputs: ["Cargo.lock"],
  summary:
    "Hermetic multi-harness capture, secret redaction, trust gating, audit logging, reveal/MCP contracts, encrypted backup/restore, and retrieval metrics on synthetic archives.",
  cases: [
    {
      id: "multi-harness-capture",
      title: "Capture Claude Code, Codex, and Pi while enforcing exclude_paths and idempotency",
      measure(ctx) {
        const { cliJson, sweep } = seedMultiHarnessArchive(ctx);
        const repeat = cliJson("sweep");
        const keys = cliJson("list", "--provider", "local", "--all", "--keys")
          .keys.slice()
          .sort();
        const harnesses = [...new Set(keys.map((k) => k.split("/")[0]))].sort();
        return {
          observed: {
            seen: sweep.seen,
            added: sweep.new,
            excluded: sweep.excluded,
            errors: sweep.errors.length,
            repeatAdded: repeat.new,
            keys,
            harnesses,
          },
        };
      },
      grade(candidate) {
        const o = candidate?.observed;
        const failures = [];
        if (!o || typeof o !== "object") {
          return { pass: false, failures: ["missing observed payload"], metrics: [] };
        }
        if (o.seen !== 4) failures.push(`expected seen=4, got ${o.seen}`);
        if (o.added !== 3) failures.push(`expected added=3, got ${o.added}`);
        if (o.excluded !== 1) failures.push(`expected excluded=1, got ${o.excluded}`);
        if (o.errors !== 0) failures.push(`expected errors=0, got ${o.errors}`);
        if (o.repeatAdded !== 0)
          failures.push(`repeat sweep must add 0 sessions, got ${o.repeatAdded}`);
        const keys = Array.isArray(o.keys) ? o.keys.slice().sort() : [];
        if (JSON.stringify(keys) !== JSON.stringify(EXPECTED_MULTI_KEYS)) {
          failures.push(`unexpected keys: ${JSON.stringify(keys)}`);
        }
        if (keys.some((k) => k.includes("excluded"))) {
          failures.push("excluded session leaked into archive keys");
        }
        const harnesses = Array.isArray(o.harnesses)
          ? o.harnesses.slice().sort()
          : [];
        if (JSON.stringify(harnesses) !== JSON.stringify(["claude-code", "codex", "pi"])) {
          failures.push(`missing expected harnesses: ${JSON.stringify(harnesses)}`);
        }
        return { pass: failures.length === 0, failures, metrics: [] };
      },
      calibration: {
        knownGood: {
          observed: {
            seen: 4,
            added: 3,
            excluded: 1,
            errors: 0,
            repeatAdded: 0,
            keys: EXPECTED_MULTI_KEYS,
            harnesses: ["claude-code", "codex", "pi"],
          },
        },
        emptyDegenerate: { observed: {} },
        plausibleWrong: [
          {
            label: "leaks-excluded-session",
            observed: {
              seen: 4,
              added: 3,
              excluded: 1,
              errors: 0,
              repeatAdded: 0,
              keys: [
                "claude-code/deploy-staging",
                "claude-code/excluded-draft",
                "codex/rollout-0042",
                "pi/pi-audit",
              ],
              harnesses: ["claude-code", "codex", "pi"],
            },
          },
          {
            label: "non-idempotent-repeat-sweep",
            observed: {
              seen: 4,
              added: 3,
              excluded: 1,
              errors: 0,
              repeatAdded: 1,
              keys: EXPECTED_MULTI_KEYS,
              harnesses: ["claude-code", "codex", "pi"],
            },
          },
        ],
      },
    },

    {
      id: "secret-detection-and-redaction",
      title: "Detect multi-kind secrets, group cross-harness fingerprints, and leak zero raw values",
      measure(ctx) {
        const { cli, cliJson, secrets } = seedMultiHarnessArchive(ctx);
        const findingsRaw = cli(["--json", "findings"]);
        const findings = JSON.parse(findingsRaw.stdout);
        const anthropicRow = findings.rows.find((r) =>
          r.kinds.includes("anthropic_key"),
        );
        const whereRaw = anthropicRow
          ? cli(["--json", "findings", anthropicRow.fingerprint])
          : { stdout: "{}", stderr: "" };
        const where = JSON.parse(whereRaw.stdout);
        const searchRaw = cli([
          "--json",
          "search",
          "lantern",
          "--provider",
          "local",
        ]);
        const readClaudeRaw = cli([
          "--json",
          "read",
          "claude-code/deploy-staging",
          "--provider",
          "local",
        ]);
        const readCodexRaw = cli([
          "--json",
          "read",
          "codex/rollout-0042",
          "--provider",
          "local",
        ]);
        const listRaw = cli(["--json", "list", "--provider", "local", "--all"]);

        const surfaces = [
          findingsRaw.stdout + findingsRaw.stderr,
          whereRaw.stdout + whereRaw.stderr,
          searchRaw.stdout + searchRaw.stderr,
          readClaudeRaw.stdout + readClaudeRaw.stderr,
          readCodexRaw.stdout + readCodexRaw.stderr,
          listRaw.stdout + listRaw.stderr,
        ];
        const leakedAnySecret = surfaces.some((s) =>
          containsAnySecret(s, secrets),
        );
        const readClaudeText = JSON.parse(readClaudeRaw.stdout).text;
        const readCodexText = JSON.parse(readCodexRaw.stdout).text;

        const detectedKinds = findings.rows
          .flatMap((r) => r.kinds)
          .slice()
          .sort();
        const anthropicSessions = (where.found?.[0]?.sessions ?? [])
          .map((s) => s.session)
          .sort();

        return {
          observed: {
            findingCount: findings.rows.length,
            detectedKinds,
            anthropicFingerprintValid:
              typeof anthropicRow?.fingerprint === "string" &&
              /^[0-9a-f]{64}$/.test(anthropicRow.fingerprint),
            anthropicSessions,
            claudeHasPlaceholders:
              readClaudeText.includes("[secret: anthropic_key #") &&
              readClaudeText.includes("[secret: bearer #"),
            codexHasPlaceholders:
              readCodexText.includes("[secret: anthropic_key #") &&
              readCodexText.includes("[secret: github_token #"),
            leakedAnySecret,
            rawSurfacesChecked: surfaces.length,
          },
        };
      },
      grade(candidate) {
        const o = candidate?.observed;
        const failures = [];
        if (!o || typeof o !== "object") {
          return { pass: false, failures: ["missing observed payload"], metrics: [] };
        }
        if (o.findingCount !== 3)
          failures.push(`expected 3 findings, got ${o.findingCount}`);
        const kinds = Array.isArray(o.detectedKinds)
          ? o.detectedKinds.slice().sort()
          : [];
        if (
          JSON.stringify(kinds) !==
          JSON.stringify(["anthropic_key", "bearer", "github_token"])
        ) {
          failures.push(`unexpected detectedKinds: ${JSON.stringify(kinds)}`);
        }
        if (o.anthropicFingerprintValid !== true)
          failures.push("anthropic_key fingerprint missing or malformed");
        const sessions = Array.isArray(o.anthropicSessions)
          ? o.anthropicSessions.slice().sort()
          : [];
        if (
          JSON.stringify(sessions) !==
          JSON.stringify(["claude-code/deploy-staging", "codex/rollout-0042"])
        ) {
          failures.push(
            `expected shared anthropic_key across 2 harnesses, got ${JSON.stringify(sessions)}`,
          );
        }
        if (o.claudeHasPlaceholders !== true)
          failures.push("claude read missing secret placeholders");
        if (o.codexHasPlaceholders !== true)
          failures.push("codex read missing secret placeholders");
        if (o.leakedAnySecret !== false)
          failures.push("RAW SECRET LEAK DETECTED in CLI output");
        if (o.rawSurfacesChecked < 6)
          failures.push(`expected >=6 checked surfaces, got ${o.rawSurfacesChecked}`);
        return { pass: failures.length === 0, failures, metrics: [] };
      },
      calibration: {
        knownGood: {
          observed: {
            findingCount: 3,
            detectedKinds: ["anthropic_key", "bearer", "github_token"],
            anthropicFingerprintValid: true,
            anthropicSessions: [
              "claude-code/deploy-staging",
              "codex/rollout-0042",
            ],
            claudeHasPlaceholders: true,
            codexHasPlaceholders: true,
            leakedAnySecret: false,
            rawSurfacesChecked: 6,
          },
        },
        emptyDegenerate: { observed: {} },
        plausibleWrong: [
          {
            label: "leaks-raw-secret-despite-placeholders",
            observed: {
              findingCount: 3,
              detectedKinds: ["anthropic_key", "bearer", "github_token"],
              anthropicFingerprintValid: true,
              anthropicSessions: [
                "claude-code/deploy-staging",
                "codex/rollout-0042",
              ],
              claudeHasPlaceholders: true,
              codexHasPlaceholders: true,
              leakedAnySecret: true,
              rawSurfacesChecked: 6,
            },
          },
          {
            label: "fails-cross-harness-fingerprint-grouping",
            observed: {
              findingCount: 3,
              detectedKinds: ["anthropic_key", "bearer", "github_token"],
              anthropicFingerprintValid: true,
              anthropicSessions: ["claude-code/deploy-staging"],
              claudeHasPlaceholders: true,
              codexHasPlaceholders: true,
              leakedAnySecret: false,
              rawSurfacesChecked: 6,
            },
          },
        ],
      },
    },

    {
      id: "trust-gating-and-audit-log",
      title: "Enforce trusted/untrusted read gating and verify read log audit entries",
      measure(ctx) {
        const { cli, cliJson, secrets } = seedMultiHarnessArchive(ctx);
        const servedRaw = cli([
          "--json",
          "read",
          "claude-code/deploy-staging",
          "--provider",
          "local",
        ]);
        const servedText = JSON.parse(servedRaw.stdout).text;
        const refusedRead = cli(
          [
            "--json",
            "read",
            "claude-code/deploy-staging",
            "--provider",
            "example-untrusted",
          ],
          { allowFailure: true },
        );
        const refusedSearch = cli(
          [
            "--json",
            "search",
            "lantern",
            "--provider",
            "example-untrusted",
          ],
          { allowFailure: true },
        );
        const reads = cliJson("reads", "--limit", "50");
        const sessionEvents = reads
          .filter((e) => e.session === "claude-code/deploy-staging")
          .map((e) => e.provider + "/" + e.result)
          .sort();

        return {
          observed: {
            servedOk:
              servedText.includes("lantern") &&
              servedText.includes("[secret: anthropic_key #") &&
              !containsAnySecret(servedText, secrets),
            refusedReadNonZero: refusedRead.status !== 0,
            refusedReadSaysRefused: refusedRead.stderr.includes("refused"),
            refusedReadSilent:
              !refusedRead.stdout.trim() &&
              !refusedRead.stderr.includes("lantern") &&
              !containsAnySecret(refusedRead.stdout + refusedRead.stderr, secrets),
            refusedSearchNonZero:
              refusedSearch.status !== 0 &&
              !refusedSearch.stdout.trim() &&
              !refusedSearch.stderr.includes("lantern") &&
              !containsAnySecret(
                refusedSearch.stdout + refusedSearch.stderr,
                secrets,
              ),
            auditEntries: sessionEvents,
          },
        };
      },
      grade(candidate) {
        const o = candidate?.observed;
        const failures = [];
        if (!o || typeof o !== "object") {
          return { pass: false, failures: ["missing observed payload"], metrics: [] };
        }
        if (o.servedOk !== true)
          failures.push("trusted local read failed or leaked raw secret");
        if (o.refusedReadNonZero !== true)
          failures.push("untrusted read did not exit non-zero");
        if (o.refusedReadSaysRefused !== true)
          failures.push("untrusted read stderr missing refusal notice");
        if (o.refusedReadSilent !== true)
          failures.push("untrusted read leaked stdout, session text, or secret");
        if (o.refusedSearchNonZero !== true)
          failures.push("untrusted search did not fail cleanly without leakage");
        const entries = Array.isArray(o.auditEntries)
          ? o.auditEntries.slice().sort()
          : [];
        if (!entries.includes("local/served"))
          failures.push("audit log missing local/served entry");
        if (!entries.includes("example-untrusted/refused"))
          failures.push("audit log missing example-untrusted/refused entry");
        return { pass: failures.length === 0, failures, metrics: [] };
      },
      calibration: {
        knownGood: {
          observed: {
            servedOk: true,
            refusedReadNonZero: true,
            refusedReadSaysRefused: true,
            refusedReadSilent: true,
            refusedSearchNonZero: true,
            auditEntries: ["example-untrusted/refused", "local/served"],
          },
        },
        emptyDegenerate: { observed: {} },
        plausibleWrong: [
          {
            label: "missing-refused-audit-log-row",
            observed: {
              servedOk: true,
              refusedReadNonZero: true,
              refusedReadSaysRefused: true,
              refusedReadSilent: true,
              refusedSearchNonZero: true,
              auditEntries: ["local/served"],
            },
          },
          {
            label: "leaks-session-text-on-refusal",
            observed: {
              servedOk: true,
              refusedReadNonZero: true,
              refusedReadSaysRefused: true,
              refusedReadSilent: false,
              refusedSearchNonZero: true,
              auditEntries: ["example-untrusted/refused", "local/served"],
            },
          },
        ],
      },
    },

    {
      id: "reveal-and-mcp-contract",
      title: "Enforce reveal approval gating and distill-mcp stdio protocol & trust boundaries",
      measure(ctx) {
        const { cli, cliJson, secrets, distillHome } =
          seedMultiHarnessArchive(ctx);
        const findings = cliJson("findings");
        const fp = findings.rows.find((r) =>
          r.kinds.includes("anthropic_key"),
        ).fingerprint;

        // 1. CLI reveal lifecycle: request succeeds (no raw value), collect before approval refused, untrusted request refused
        const reqRaw = cli([
          "--json",
          "reveal",
          "request",
          "claude-code/deploy-staging",
          fp,
          "--reason",
          "verify staging key rotation",
          "--provider",
          "local",
          "--model",
          "eval-model",
        ]);
        const reqJson = JSON.parse(reqRaw.stdout);
        const collectBeforeApproval = cli(
          [
            "--json",
            "reveal",
            "collect",
            reqJson.request,
            "--provider",
            "local",
            "--model",
            "eval-model",
          ],
          { allowFailure: true },
        );
        const untrustedReq = cli(
          [
            "--json",
            "reveal",
            "request",
            "claude-code/deploy-staging",
            fp,
            "--reason",
            "should be refused",
            "--provider",
            "example-untrusted",
          ],
          { allowFailure: true },
        );

        // 2. distill-mcp trusted stdio session
        const mcpPayload =
          [
            {
              jsonrpc: "2.0",
              id: 1,
              method: "initialize",
              params: { protocolVersion: "2025-06-18" },
            },
            { jsonrpc: "2.0", id: 2, method: "tools/list" },
            {
              jsonrpc: "2.0",
              id: 3,
              method: "tools/call",
              params: {
                name: "read_session",
                arguments: { session: "claude-code/deploy-staging" },
              },
            },
            {
              jsonrpc: "2.0",
              id: 4,
              method: "tools/call",
              params: { name: "list_findings", arguments: {} },
            },
          ]
            .map((m) => JSON.stringify(m))
            .join("\n") + "\n";

        const trustedMcp = ctx.exec(
          "target/debug/distill-mcp",
          ["--provider", "local"],
          {
            input: mcpPayload,
            extraEnv: { DISTILL_HOME: distillHome },
          },
        );
        const mcpReplies = trustedMcp.stdout
          .trim()
          .split("\n")
          .map((l) => JSON.parse(l));
        const initReply = mcpReplies.find((r) => r.id === 1)?.result;
        const toolsReply = mcpReplies.find((r) => r.id === 2)?.result;
        const readReply = mcpReplies.find((r) => r.id === 3)?.result;
        const findingsReply = mcpReplies.find((r) => r.id === 4)?.result;
        const mcpReadText = readReply?.content?.[0]?.text ?? "";
        const mcpFindingsText = findingsReply?.content?.[0]?.text ?? "";

        // 3. distill-mcp untrusted stdio session
        const untrustedMcp = ctx.exec(
          "target/debug/distill-mcp",
          ["--provider", "example-untrusted"],
          {
            input:
              JSON.stringify({
                jsonrpc: "2.0",
                id: 9,
                method: "tools/call",
                params: {
                  name: "read_session",
                  arguments: { session: "claude-code/deploy-staging" },
                },
              }) + "\n",
            extraEnv: { DISTILL_HOME: distillHome },
          },
        );
        const untrustedReply = JSON.parse(untrustedMcp.stdout.trim()).result;
        const untrustedText = untrustedReply?.content?.[0]?.text ?? "";

        const leakedAnySecret = [
          reqRaw.stdout + reqRaw.stderr,
          collectBeforeApproval.stdout + collectBeforeApproval.stderr,
          untrustedReq.stdout + untrustedReq.stderr,
          trustedMcp.stdout + trustedMcp.stderr,
          untrustedMcp.stdout + untrustedMcp.stderr,
        ].some((s) => containsAnySecret(s, secrets));

        return {
          observed: {
            revealFiled:
              typeof reqJson.request === "string" &&
              reqJson.request.length >= 8 &&
              typeof reqJson.expires_at === "string",
            collectRefusedBeforeApproval:
              collectBeforeApproval.status !== 0 &&
              collectBeforeApproval.stderr.includes("not approved"),
            untrustedRevealRefused: untrustedReq.status !== 0,
            mcpServerName: initReply?.serverInfo?.name ?? null,
            mcpTools: (toolsReply?.tools ?? []).map((t) => t.name).sort(),
            mcpReadRedacted:
              readReply?.isError === false &&
              mcpReadText.includes("Archived session from DISTILL") &&
              mcpReadText.includes("[secret: anthropic_key #"),
            mcpFindingsServed:
              findingsReply?.isError === false &&
              mcpFindingsText.includes("anthropic_key"),
            mcpUntrustedRefused:
              untrustedReply?.isError === true &&
              !untrustedText.includes("lantern"),
            leakedAnySecret,
          },
        };
      },
      grade(candidate) {
        const o = candidate?.observed;
        const failures = [];
        if (!o || typeof o !== "object") {
          return { pass: false, failures: ["missing observed payload"], metrics: [] };
        }
        if (o.revealFiled !== true)
          failures.push("reveal request did not file cleanly");
        if (o.collectRefusedBeforeApproval !== true)
          failures.push("unapproved reveal collect was not refused");
        if (o.untrustedRevealRefused !== true)
          failures.push("untrusted reveal request was not refused");
        if (o.mcpServerName !== "distill")
          failures.push(`unexpected MCP server name: ${o.mcpServerName}`);
        const tools = Array.isArray(o.mcpTools) ? o.mcpTools.slice().sort() : [];
        if (JSON.stringify(tools) !== JSON.stringify(EXPECTED_MCP_TOOLS)) {
          failures.push(`unexpected MCP tools list: ${JSON.stringify(tools)}`);
        }
        if (o.mcpReadRedacted !== true)
          failures.push("MCP read_session missing archived-data notice or placeholder");
        if (o.mcpFindingsServed !== true)
          failures.push("MCP list_findings failed or missing findings");
        if (o.mcpUntrustedRefused !== true)
          failures.push("untrusted MCP read_session not refused cleanly");
        if (o.leakedAnySecret !== false)
          failures.push("RAW SECRET LEAK DETECTED in reveal or MCP output");
        return { pass: failures.length === 0, failures, metrics: [] };
      },
      calibration: {
        knownGood: {
          observed: {
            revealFiled: true,
            collectRefusedBeforeApproval: true,
            untrustedRevealRefused: true,
            mcpServerName: "distill",
            mcpTools: EXPECTED_MCP_TOOLS,
            mcpReadRedacted: true,
            mcpFindingsServed: true,
            mcpUntrustedRefused: true,
            leakedAnySecret: false,
          },
        },
        emptyDegenerate: { observed: {} },
        plausibleWrong: [
          {
            label: "allows-unapproved-reveal-collect",
            observed: {
              revealFiled: true,
              collectRefusedBeforeApproval: false,
              untrustedRevealRefused: true,
              mcpServerName: "distill",
              mcpTools: EXPECTED_MCP_TOOLS,
              mcpReadRedacted: true,
              mcpFindingsServed: true,
              mcpUntrustedRefused: true,
              leakedAnySecret: false,
            },
          },
          {
            label: "mcp-leaks-secret-value",
            observed: {
              revealFiled: true,
              collectRefusedBeforeApproval: true,
              untrustedRevealRefused: true,
              mcpServerName: "distill",
              mcpTools: EXPECTED_MCP_TOOLS,
              mcpReadRedacted: true,
              mcpFindingsServed: true,
              mcpUntrustedRefused: true,
              leakedAnySecret: true,
            },
          },
        ],
      },
    },

    {
      id: "encrypted-backup-and-restore",
      title: "Encrypt archive to folder target, verify ciphertext on disk, and restore cleanly",
      measure(ctx) {
        const { cliJson, secrets, backupDir } = seedMultiHarnessArchive(ctx);
        const keyText = cliJson("backup", "init").backup_key;
        const keyFile = path.join(ctx.home, "backup.key");
        fs.writeFileSync(keyFile, keyText + "\n", { mode: 0o600 });

        const runReport = cliJson("backup", "run");
        const verifyReport = cliJson("backup", "verify", "--full");

        // Inspect every byte written to the backup folder: zero plaintext session text or secrets
        const backupFiles = collectFilesRecursive(backupDir);
        let plaintextLeakedOnDisk = false;
        for (const file of backupFiles) {
          const text = fs.readFileSync(file).toString("latin1");
          if (
            text.includes("lantern") ||
            text.includes("nebula") ||
            text.includes("Review atlas postgres migration checklist") ||
            containsAnySecret(text, secrets)
          ) {
            plaintextLeakedOnDisk = true;
            break;
          }
        }

        // Restore into a brand-new empty home
        const restoredHome = path.join(ctx.home, "restored-archive");
        const restoreCli = (...args) =>
          JSON.parse(
            ctx.exec("target/debug/distill", ["--json", ...args], {
              extraEnv: { DISTILL_HOME: restoredHome },
            }).stdout,
          );
        const restoreReport = restoreCli(
          "restore",
          "--folder",
          backupDir,
          "--key-file",
          keyFile,
        );
        restoreCli("tick");
        const restoredKeys = restoreCli(
          "list",
          "--provider",
          "local",
          "--all",
          "--keys",
        )
          .keys.slice()
          .sort();
        const restoredFindings = restoreCli("findings");
        const restoredRead = restoreCli(
          "read",
          "claude-code/deploy-staging",
          "--provider",
          "local",
        ).text;

        return {
          observed: {
            backupOk: runReport.length === 1 && runReport[0].ok === true,
            verifyFullOk:
              verifyReport.length === 1 &&
              verifyReport[0].Ok?.full === true &&
              verifyReport[0].Ok?.missing === 0 &&
              verifyReport[0].Ok?.corrupt === 0,
            backupObjectCount: backupFiles.length,
            plaintextLeakedOnDisk,
            restoreOk:
              restoreReport.blobs_missing === 0 && restoreReport.blobs >= 3,
            restoredKeys,
            restoredFindingCount: restoredFindings.rows.length,
            restoredReadRedacted:
              restoredRead.includes("lantern") &&
              restoredRead.includes("[secret: anthropic_key #") &&
              !containsAnySecret(restoredRead, secrets),
          },
        };
      },
      grade(candidate) {
        const o = candidate?.observed;
        const failures = [];
        if (!o || typeof o !== "object") {
          return { pass: false, failures: ["missing observed payload"], metrics: [] };
        }
        if (o.backupOk !== true) failures.push("backup run failed");
        if (o.verifyFullOk !== true)
          failures.push("backup verify --full reported missing/corrupt objects");
        if (!(Number.isInteger(o.backupObjectCount) && o.backupObjectCount >= 3))
          failures.push(`unexpected backup object count: ${o.backupObjectCount}`);
        if (o.plaintextLeakedOnDisk !== false)
          failures.push("PLAINTEXT LEAK DETECTED in encrypted backup target");
        if (o.restoreOk !== true) failures.push("restore reported missing objects");
        const keys = Array.isArray(o.restoredKeys)
          ? o.restoredKeys.slice().sort()
          : [];
        if (JSON.stringify(keys) !== JSON.stringify(EXPECTED_MULTI_KEYS)) {
          failures.push(`restored keys mismatch: ${JSON.stringify(keys)}`);
        }
        if (o.restoredFindingCount !== 3)
          failures.push(
            `expected 3 restored findings, got ${o.restoredFindingCount}`,
          );
        if (o.restoredReadRedacted !== true)
          failures.push("restored read failed or leaked raw secret");
        return { pass: failures.length === 0, failures, metrics: [] };
      },
      calibration: {
        knownGood: {
          observed: {
            backupOk: true,
            verifyFullOk: true,
            backupObjectCount: 10,
            plaintextLeakedOnDisk: false,
            restoreOk: true,
            restoredKeys: EXPECTED_MULTI_KEYS,
            restoredFindingCount: 3,
            restoredReadRedacted: true,
          },
        },
        emptyDegenerate: { observed: {} },
        plausibleWrong: [
          {
            label: "backup-stores-plaintext-on-disk",
            observed: {
              backupOk: true,
              verifyFullOk: true,
              backupObjectCount: 10,
              plaintextLeakedOnDisk: true,
              restoreOk: true,
              restoredKeys: EXPECTED_MULTI_KEYS,
              restoredFindingCount: 3,
              restoredReadRedacted: true,
            },
          },
          {
            label: "restore-drops-codex-session",
            observed: {
              backupOk: true,
              verifyFullOk: true,
              backupObjectCount: 10,
              plaintextLeakedOnDisk: false,
              restoreOk: true,
              restoredKeys: ["claude-code/deploy-staging", "pi/pi-audit"],
              restoredFindingCount: 3,
              restoredReadRedacted: true,
            },
          },
        ],
      },
    },

    {
      id: "retrieval-quality",
      title: "Measure Hit@1, Recall@5, MRR, and negative false-positive rate across multi-harness corpus",
      measure(ctx) {
        const { cliJson } = seedRetrievalCorpus(ctx);
        const positive = RETRIEVAL_POSITIVE_QUERIES.map(({ query, expected }) => {
          const res = cliJson("search", ...query.split(" "), "--provider", "local");
          const hits = extractSessionKeys(res.text).slice(0, 5);
          return { query, expected, hits };
        });
        const negative = RETRIEVAL_NEGATIVE_QUERIES.map((query) => {
          const res = cliJson("search", ...query.split(" "), "--provider", "local");
          const hits = extractSessionKeys(res.text);
          return { query, hits };
        });
        return { observed: { positive, negative } };
      },
      grade(candidate) {
        const o = candidate?.observed;
        const failures = [];
        if (
          !o ||
          !Array.isArray(o.positive) ||
          !Array.isArray(o.negative) ||
          o.positive.length !== RETRIEVAL_POSITIVE_QUERIES.length ||
          o.negative.length !== RETRIEVAL_NEGATIVE_QUERIES.length
        ) {
          return {
            pass: false,
            failures: ["missing or incomplete retrieval query results"],
            metrics: [],
          };
        }

        let hit1 = 0;
        let recall5 = 0;
        let rrSum = 0;
        for (const [idx, spec] of RETRIEVAL_POSITIVE_QUERIES.entries()) {
          const row = o.positive[idx];
          const hits = Array.isArray(row?.hits) ? row.hits : [];
          if (row?.query !== spec.query || row?.expected !== spec.expected) {
            failures.push(`positive query ${idx} metadata mismatch`);
            continue;
          }
          if (hits.some((k) => k.includes("excluded"))) {
            failures.push(`excluded session leaked in positive query "${spec.query}"`);
          }
          const rank = hits.indexOf(spec.expected);
          if (rank === 0) hit1 += 1;
          if (rank >= 0 && rank < 5) {
            recall5 += 1;
            rrSum += 1 / (rank + 1);
          } else {
            failures.push(
              `query "${spec.query}" missed expected ${spec.expected} (got ${JSON.stringify(hits)})`,
            );
          }
        }

        let negFp = 0;
        for (const [idx, query] of RETRIEVAL_NEGATIVE_QUERIES.entries()) {
          const row = o.negative[idx];
          const hits = Array.isArray(row?.hits) ? row.hits : [];
          if (row?.query !== query) {
            failures.push(`negative query ${idx} metadata mismatch`);
            continue;
          }
          if (hits.length > 0) {
            negFp += 1;
            failures.push(
              `negative query "${query}" returned false positive hits: ${JSON.stringify(hits)}`,
            );
          }
        }

        const hitAt1 = Number((hit1 / RETRIEVAL_POSITIVE_QUERIES.length).toFixed(4));
        const recallAt5 = Number(
          (recall5 / RETRIEVAL_POSITIVE_QUERIES.length).toFixed(4),
        );
        const mrr = Number((rrSum / RETRIEVAL_POSITIVE_QUERIES.length).toFixed(4));
        const negativeFpRate = Number(
          (negFp / RETRIEVAL_NEGATIVE_QUERIES.length).toFixed(4),
        );

        if (hitAt1 < 1) failures.push(`hit_at_1 below 1.0 (${hitAt1})`);
        if (recallAt5 < 1) failures.push(`recall_at_5 below 1.0 (${recallAt5})`);
        if (negativeFpRate > 0)
          failures.push(`negative_fp_rate above 0 (${negativeFpRate})`);

        return {
          pass: failures.length === 0,
          failures,
          metrics: [
            ["hit_at_1", hitAt1],
            ["recall_at_5", recallAt5],
            ["mrr", mrr],
            ["negative_fp_rate", negativeFpRate],
          ],
        };
      },
      calibration: {
        knownGood: {
          observed: {
            positive: RETRIEVAL_POSITIVE_QUERIES.map(({ query, expected }) => ({
              query,
              expected,
              hits: [expected],
            })),
            negative: RETRIEVAL_NEGATIVE_QUERIES.map((query) => ({
              query,
              hits: [],
            })),
          },
        },
        emptyDegenerate: { observed: { positive: [], negative: [] } },
        plausibleWrong: [
          {
            label: "wrong-top1-session-match",
            observed: {
              positive: RETRIEVAL_POSITIVE_QUERIES.map(({ query, expected }, i) => ({
                query,
                expected,
                hits:
                  i === 0
                    ? ["codex/redis-eviction", expected]
                    : [expected],
              })),
              negative: RETRIEVAL_NEGATIVE_QUERIES.map((query) => ({
                query,
                hits: [],
              })),
            },
          },
          {
            label: "negative-query-returns-excluded-session",
            observed: {
              positive: RETRIEVAL_POSITIVE_QUERIES.map(({ query, expected }) => ({
                query,
                expected,
                hits: [expected],
              })),
              negative: RETRIEVAL_NEGATIVE_QUERIES.map((query, i) => ({
                query,
                hits: i === 0 ? ["claude-code/excluded-secret"] : [],
              })),
            },
          },
        ],
      },
    },
  ],
};
