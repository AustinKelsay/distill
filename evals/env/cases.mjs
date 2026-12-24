import fs from "node:fs";
import path from "node:path";

function archive({ home, exec }) {
  const cli = (...args) =>
    JSON.parse(exec("target/debug/distill", ["--json", ...args]).stdout);
  const samples = path.join(home, "samples");
  fs.mkdirSync(path.join(samples, "pages"), { recursive: true });
  for (const [name, word] of [
    ["tide", "lantern"],
    ["map", "atlas"],
    ["skip", "lantern"],
  ]) {
    const event = {
      type: "user",
      cwd: "/demo/" + name,
      timestamp: "2026-01-01T10:00:00Z",
      message: { role: "user", content: "Find the " + word },
    };
    fs.writeFileSync(
      path.join(samples, "pages", name + ".jsonl"),
      JSON.stringify(event) + "\n",
    );
  }
  cli("init");
  fs.writeFileSync(
    path.join(home, "distill/config.toml"),
    '[[harnesses]]\nkind="claude-code"\nenabled=true\nroots=[' +
      JSON.stringify(samples) +
      ']\n[privacy]\nexclude_paths=["/demo/skip"]\n',
  );
  const sweep = cli("sweep");
  cli("tick");
  return { cli, sweep };
}
export const suite = {
  project: "distill",
  inputs: ["Cargo.lock"],
  summary:
    "Synthetic Claude Code capture, exclusions, word search and local read decisions. No model or live archive.",
  cases: [
    {
      id: "capture",
      title: "Exclude a project and sweep twice",
      expected: {
        seen: 3,
        added: 2,
        excluded: 1,
        errors: 0,
        repeat: 0,
        keys: ["claude-code/map", "claude-code/tide"],
      },
      wrong: {
        seen: 3,
        added: 2,
        excluded: 1,
        errors: 0,
        repeat: 0,
        keys: ["claude-code/map", "claude-code/skip"],
      },
      measure(ctx) {
        const { cli, sweep } = archive(ctx);
        return {
          observed: {
            seen: sweep.seen,
            added: sweep.new,
            excluded: sweep.excluded,
            errors: sweep.errors.length,
            repeat: cli("sweep").new,
            keys: cli(
              "list",
              "--provider",
              "local",
              "--all",
              "--keys",
            ).keys.sort(),
          },
        };
      },
    },
    {
      id: "search",
      title: "Find one word across three sessions",
      expected: { hits: ["claude-code/tide"], absent: [] },
      wrong: { hits: ["claude-code/tide", "claude-code/skip"], absent: [] },
      measure(ctx) {
        const { cli } = archive(ctx);
        const find = (q) => [
          ...new Set(
            cli("search", q, "--provider", "local").text.match(
              /claude-code\/[\w-]+/g,
            ) ?? [],
          ),
        ];
        return {
          observed: { hits: find("lantern"), absent: find("absentword") },
        };
      },
    },
    {
      id: "reads",
      title: "Check the read log for both outcomes",
      expected: {
        served: true,
        refused: true,
        silent: true,
        log: ["example-invalid/refused", "local/served"],
      },
      wrong: {
        served: true,
        refused: true,
        silent: false,
        log: ["example-invalid/refused", "local/served"],
      },
      measure(ctx) {
        const { cli } = archive(ctx);
        const served = cli(
          "read",
          "claude-code/tide",
          "--provider",
          "local",
        ).text.includes("Find the lantern");
        const denied = ctx.exec(
          "target/debug/distill",
          [
            "--json",
            "read",
            "claude-code/tide",
            "--provider",
            "example-invalid",
          ],
          true,
        );
        return {
          observed: {
            served,
            refused: denied.status !== 0 && denied.stderr.includes("refused"),
            silent: !denied.stdout.trim() && !denied.stderr.includes("lantern"),
            log: cli("reads")
              .filter((e) => e.session === "claude-code/tide")
              .map((e) => e.provider + "/" + e.result)
              .sort(),
          },
        };
      },
    },
  ],
};
