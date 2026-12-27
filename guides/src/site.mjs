import fs from "node:fs";

const read = (f) => JSON.parse(fs.readFileSync("guides/" + f, "utf8"));
const write = (file, data) =>
  fs.writeFileSync("guides/" + file, data.trim() + "\n");

const { meta, lessons, prep } = read("src/lessons.json");
const proof = read("fixtures/proof.json");
const {
  product: name,
  slug,
  hero,
  summary,
  accent,
  mid,
  dark,
  gold,
  source,
  practice,
} = meta;

const esc = (s) =>
  String(s)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
const num = (i) => String(i + 1).padStart(2, "0");
const label = (s) => '<span class="label">' + esc(s) + "</span>";
const anchor = (url, text, cls = "") =>
  '<a class="' + cls + '" href="' + url + '">' + esc(text) + "</a>";

const pdfLink = anchor(slug + ".pdf", "PDF ↗");
const labLink = anchor("start.html", practice + " ↗");

const topNav =
  "<header>" +
  anchor("index.html", name, "brand") +
  "<nav>" +
  anchor("index.html#chapters", "Chapters") +
  labLink +
  pdfLink +
  "</nav></header>";

const bottomNav =
  "<footer>" +
  anchor("index.html", name + " / Field guide") +
  anchor("README.md", "Text edition") +
  anchor("../evals/report.md", "Eval report") +
  anchor("start.html", practice + " ↗") +
  "</footer>";

const doc = (heading, body) =>
  '<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>' +
  esc(heading) +
  " · " +
  esc(name) +
  '</title><link rel="stylesheet" href="src/guide.css"><style>:root{--ink:' +
  dark +
  ";--deep:" +
  mid +
  ";--accent:" +
  accent +
  ";--warm:" +
  gold +
  '}</style><script src="src/guide.js" defer></script></head><body>' +
  body +
  "</body></html>";

function intro(heading, desc, j) {
  const full = j === undefined;
  const key = full ? slug : lessons[j].key;
  const poster = lessons[j ?? 0].key;
  const film = "video/out/" + key + ".mp4";
  return (
    '<section class="hero"><div>' +
    label(
      full
        ? source + "   /   Field guide"
        : source + "   /   " + num(j) + " of 06",
    ) +
    "<h1>" +
    esc(heading) +
    "</h1><p>" +
    esc(desc) +
    '</p><div class="actions">' +
    anchor(
      full ? lessons[0].key + ".html" : "#steps",
      full ? "Start here  →" : "Follow the steps  ↓",
      "solid",
    ) +
    anchor(film, "Open film ↗") +
    '</div></div><figure><video controls playsinline preload="metadata" aria-label="' +
    esc(heading) +
    '" poster="video/' +
    poster +
    '.jpg" src="' +
    film +
    '"></video><figcaption>' +
    label(full ? "Complete film   /   01:48" : "Task film   /   00:18") +
    "<span>Music only · All steps on screen</span></figcaption></figure></section>"
  );
}

function stepHtml(s, i, print = false) {
  const imgTag =
    '<a class="capture" href="assets/' +
    s.image +
    '"><img src="assets/' +
    s.image +
    '" alt="' +
    esc(s.title + ". " + s.caption) +
    '"></a>';
  return (
    '<section class="step"><div>' +
    label("Step " + num(i)) +
    "<h3>" +
    esc(s.title) +
    "</h3><p>" +
    esc(s.body) +
    "</p></div><figure>" +
    imgTag +
    (print
      ? ""
      : "<figcaption>" +
        esc(s.caption) +
        " · Open image to enlarge</figcaption>") +
    "</figure></section>"
  );
}

const prepAside =
  "<aside>" +
  label("Before you begin") +
  "<p>" +
  esc(prep) +
  "</p>" +
  labLink +
  "</aside>";

const cards = lessons
  .map(
    (lesson, j) =>
      '<a class="card" href="' +
      lesson.key +
      '.html"><div class="art" style="background-image:url(video/' +
      lesson.key +
      '-art.jpg)"></div><div>' +
      label("Chapter " + num(j) + "    /    18 s") +
      "<h3>" +
      esc(lesson.title) +
      " ↗</h3><p>" +
      esc(lesson.intro) +
      "</p></div></a>",
  )
  .join("");

write(
  "index.html",
  doc(
    "Field guide",
    topNav +
      '<main id="collection">' +
      intro(hero, summary) +
      '<section id="chapters"><h2>Choose a task</h2><div class="grid">' +
      cards +
      "</div></section>" +
      prepAside +
      "</main>" +
      bottomNav,
  ),
);

let printBody = "";
let md =
  "# " +
  name +
  " · " +
  hero +
  "\n\n" +
  summary +
  "\n\n[Visual guide](index.html) · [Complete film](video/out/" +
  slug +
  ".mp4) · [PDF](" +
  slug +
  ".pdf) · [" +
  practice +
  "](start.html) · [Eval report](../evals/report.md)\n\n" +
  prep +
  "\n\n" +
  lessons
    .map((l, i) => num(i) + " [" + l.title + "](" + l.key + ".html)")
    .join("\n\n") +
  "\n";

let shotsRows = "";

for (const [j, lesson] of lessons.entries()) {
  const quiz =
    '<section class="quiz" data-right="' +
    lesson.answer +
    '" data-answer="' +
    esc(lesson.explanation) +
    '">' +
    label("Quick check") +
    "<h2>" +
    esc(lesson.question) +
    '</h2><div class="actions">' +
    lesson.choices
      .map(
        (choice) =>
          '<button aria-pressed="false" type="button">' +
          esc(choice) +
          "</button>",
      )
      .join("") +
    '</div><p role="status" aria-live="polite"></p><noscript>' +
    esc(lesson.choices[lesson.answer] + ". " + lesson.explanation) +
    "</noscript></section>";

  const prev = j
    ? anchor(lessons[j - 1].key + ".html", "← " + lessons[j - 1].title)
    : anchor("index.html", "← All chapters");
  const next =
    j < lessons.length - 1
      ? anchor(lessons[j + 1].key + ".html", lessons[j + 1].title + " →")
      : anchor("start.html", practice + " →");

  write(
    lesson.key + ".html",
    doc(
      lesson.title,
      topNav +
        "<main>" +
        intro(lesson.title, lesson.intro, j) +
        '<div id="steps">' +
        prepAside +
        lesson.steps.map((s, i) => stepHtml(s, i)).join("") +
        "</div>" +
        quiz +
        '<nav class="pager">' +
        prev +
        next +
        "</nav></main>" +
        bottomNav,
    ),
  );

  printBody +=
    '<article><div class="pagehead">' +
    label(name + "   /   " + source) +
    label(num(j) + "   /   06") +
    "</div><h2>" +
    esc(lesson.title) +
    "</h2><p>" +
    esc(lesson.intro) +
    '</p><div class="rows">' +
    lesson.steps.map((s, i) => stepHtml(s, i, true)).join("") +
    '</div><div class="answer"><strong>' +
    esc(lesson.question) +
    "</strong><p>" +
    esc(lesson.choices[lesson.answer] + ". " + lesson.explanation) +
    "</p></div></article>";

  md +=
    "\n## " +
    num(j) +
    " · " +
    lesson.title +
    "\n\n" +
    lesson.intro +
    "\n\n[Watch this task](video/out/" +
    lesson.key +
    ".mp4)\n";

  for (const [i, s] of lesson.steps.entries()) {
    md +=
      "\n### " +
      (i + 1) +
      ". " +
      s.title +
      "\n\n" +
      s.body +
      "\n\n![" +
      s.caption +
      "](assets/" +
      s.image +
      ")\n";
    const startFrame = (j * 3 + i) * 144;
    shotsRows +=
      "| " +
      startFrame +
      "–" +
      (startFrame + 144) +
      " | " +
      lesson.title +
      " | " +
      s.title +
      " | " +
      s.snapshot +
      " (`" +
      s.image +
      "`) |\n";
  }

  md +=
    "\n**" +
    lesson.question +
    "** " +
    lesson.choices[lesson.answer] +
    ". " +
    lesson.explanation +
    "\n";
}

write(
  "print.html",
  doc("Print edition", '<main class="paper">' + printBody + "</main>"),
);

write(
  "README.md",
  md +
    "\n[Practice with the sample](START.md) · [Sources and reproduction](video/production.md)",
);

write(
  "video/shots.md",
  "# " +
    name +
    " shot list\n\n24 fps. Ranges include the first frame and exclude the end frame. Each first shot begins with the chapter title. Source snapshots live in `crates/distill-app/snapshots/` and focused crops are generated by [fixtures/reset.mjs](../fixtures/reset.mjs) into `guides/assets/`.\n\n| Frames | Chapter | Action | Source |\n| --- | --- | --- | --- |\n" +
    shotsRows,
);

// Generate Archive rehearsal page (start.html) + START.md from real CLI proof in fixtures/proof.json
// Wrap every copyable rehearsal command in a self-contained disposable subshell with isolated
// HOME + DISTILL_HOME so pasting any command can never touch the user's live archive.
function isolatedRehearsalCommand(ex) {
  const seedFlag = ex.id === "sweep" ? "" : " --swept";
  return [
    "(",
    "  set -euo pipefail",
    '  REHEARSAL="$(mktemp -d "${TMPDIR:-/tmp}/distill-rehearsal.XXXXXX")"',
    "  trap 'rm -rf \"$REHEARSAL\"' EXIT",
    `  node guides/fixtures/reset.mjs --sandbox "$REHEARSAL"${seedFlag}`,
    '  export HOME="$REHEARSAL" DISTILL_HOME="$REHEARSAL/archive" PATH="$PWD/target/debug:$PATH"',
    `  ${ex.command}`,
    ")",
  ].join("\n");
}

const exercises = proof.rehearsal.exercises;
const exerciseHtml = exercises
  .map(
    (ex, idx) =>
      '<section class="step"><div>' +
      label("Exercise " + num(idx) + "   /   " + ex.tag) +
      "<h3>" +
      esc(ex.title) +
      '</h3><div class="command"><pre><code>' +
      esc(isolatedRehearsalCommand(ex)) +
      '</code></pre><button type="button">Copy command</button></div></div>' +
      '<div class="terminal">' +
      label(ex.tag) +
      "<strong>" +
      esc(ex.title) +
      "</strong>" +
      ex.lines
        .map(
          (line, i) =>
            '<pre><code class="' +
            (i === ex.mark ? "mark" : "") +
            '">' +
            esc(line) +
            "</code></pre>",
        )
        .join("") +
      "</div></section>",
  )
  .join("");

write(
  "start.html",
  doc(
    practice,
    topNav +
      "<main>" +
      '<section class="hero"><div>' +
      label("Disposable CLI rehearsal   /   Zero live archive risk") +
      "<h1>" +
      esc(practice) +
      "</h1><p>Rehearse multi-harness sweep, secret redaction, and untrusted caller refusal inside a disposable temporary HOME and DISTILL_HOME using the compiled DISTILL binary.</p>" +
      '<div class="actions">' +
      anchor("#exercises", "Inspect recorded run  ↓", "solid") +
      anchor("index.html", "← Back to Field guide") +
      "</div></div>" +
      '<div class="terminal">' +
      label("Reproduce locally") +
      "<strong>Run against an isolated temporary archive</strong>" +
      '<pre><code>cargo build --locked -p distill-cli</code></pre>' +
      '<pre><code class="mark">node guides/fixtures/reset.mjs</code></pre>' +
      '<pre><code>node evals/verify.mjs validate</code></pre>' +
      "</div></section>" +
      '<div id="exercises">' +
      exerciseHtml +
      "</div>" +
      '<nav class="pager">' +
      anchor("audit.html", "← Audit the read log") +
      anchor("index.html", "All chapters →") +
      "</nav></main>" +
      bottomNav,
  ),
);

const tick = "`".repeat(3);
const startMd = [
  `# ${name} · ${practice}`,
  "",
  "[Back to visual guide](index.html) · [Text edition](README.md) · [Eval report](../evals/report.md)",
  "",
  "These excerpts were captured directly by `node guides/fixtures/reset.mjs` running the compiled `distill` binary inside a disposable temporary `HOME` and `DISTILL_HOME`. Each command block below runs in its own disposable subshell and cleans up automatically.",
  "",
  `${tick}sh`,
  "cargo build --locked -p distill-cli",
  "node guides/fixtures/reset.mjs",
  tick,
  "",
  ...exercises.flatMap((ex, idx) => [
    `## ${idx + 1}. ${ex.title}`,
    "",
    `${tick}sh`,
    isolatedRehearsalCommand(ex),
    tick,
    "",
    `${tick}text`,
    ...ex.lines,
    tick,
    "",
  ]),
].join("\n");

write("START.md", startMd);
console.log("Built guides HTML, Markdown, print.html, start.html, START.md, and video/shots.md");
