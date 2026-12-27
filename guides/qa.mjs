import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { setTimeout as sleep } from "node:timers/promises";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL, fileURLToPath } from "node:url";

const require = createRequire(path.resolve("guides/package.json"));
const { chromium } = require("playwright-core");

const out = path.resolve("evals/results/qa");
fs.mkdirSync(out, { recursive: true });

const executablePath = process.env.CHROME_BIN;
assert.ok(
  executablePath && path.basename(executablePath) === "ardia-automation",
  "Set CHROME_BIN to the Ardia automation launcher",
);

const { meta, lessons } = JSON.parse(
  fs.readFileSync("guides/src/lessons.json", "utf8"),
);

// 1. Scan tracked guide sources & generated HTML/MD for leaked local /Users/ paths or raw synthetic secrets.
function scanForPii() {
  const scanTargets = [
    "guides/index.html",
    "guides/start.html",
    "guides/print.html",
    "guides/README.md",
    "guides/START.md",
    "guides/src/lessons.json",
    "guides/src/guide.css",
    "guides/src/guide.js",
    "guides/src/site.mjs",
    "guides/fixtures/proof.json",
    "guides/video/shots.md",
    "guides/video/production.md",
    ...lessons.map((l) => `guides/${l.key}.html`),
  ];
  for (const file of scanTargets) {
    const text = fs.readFileSync(file, "utf8");
    assert.ok(
      !/\/Users\/[A-Za-z0-9._-]+/.test(text),
      `Local /Users/ path found in ${file}`,
    );
    assert.ok(
      !/sk-ant-api03-[A-Za-z0-9]{12,}/.test(text),
      `Unredacted secret pattern found in ${file}`,
    );
  }
  // Ensure every step across all 6 chapters uses a distinct image asset by both filename and content hash.
  const stepImages = lessons.flatMap((l) => l.steps.map((s) => s.image));
  assert.equal(
    new Set(stepImages).size,
    stepImages.length,
    "Repeated identical step image filename detected across guide chapters",
  );
  const seenHashes = new Map();
  for (const image of stepImages) {
    const imgPath = path.join("guides/assets", image);
    assert.ok(fs.existsSync(imgPath), `Missing step image asset: ${imgPath}`);
    const digest = createHash("sha256")
      .update(fs.readFileSync(imgPath))
      .digest("hex");
    assert.ok(
      !seenHashes.has(digest),
      `Duplicate step image content detected: ${image} matches ${seenHashes.get(digest)} (${digest})`,
    );
    seenHashes.set(digest, image);
  }
  console.log(
    `PASS PII scrub & unique image check (${stepImages.length} distinct crops by filename and SHA-256)`,
  );
}

// 2. Verify rendered 1080p film decode + chapters + zero mid-track silence.
function verifyVideoAndAudio() {
  const master = path.join("guides/video/out", meta.slug + ".mp4");
  assert.ok(fs.existsSync(master), "Missing master video: " + master);
  execFileSync("node", ["guides/video/chapters.mjs", "--check"], {
    stdio: "inherit",
  });
}

// 3. Verify PDF page count and rasterize every page with pdftoppm for visual inspection.
function verifyPdf(pdfPath) {
  assert.ok(fs.existsSync(pdfPath), "Missing PDF: " + pdfPath);
  const info = execFileSync("pdfinfo", [pdfPath], { encoding: "utf8" });
  const pagesMatch = info.match(/Pages:\s+(\d+)/);
  assert.ok(pagesMatch, "pdfinfo did not report page count");
  assert.equal(
    Number(pagesMatch[1]),
    lessons.length,
    `Expected ${lessons.length}-page PDF, got ${pagesMatch[1]}`,
  );
  const prefix = path.join(out, "pdf-page");
  for (const entry of fs.readdirSync(out)) {
    if (entry.startsWith("pdf-page-") && entry.endsWith(".png")) {
      fs.rmSync(path.join(out, entry), { force: true });
    }
  }
  execFileSync("pdftoppm", ["-png", "-r", "120", pdfPath, prefix]);
  const rendered = fs
    .readdirSync(out)
    .filter((f) => f.startsWith("pdf-page-") && f.endsWith(".png"))
    .sort();
  assert.equal(rendered.length, lessons.length, "pdftoppm page count mismatch");
  console.log(`PASS PDF ${pdfPath}: ${rendered.length} pages verified via pdfinfo + pdftoppm`);
}

scanForPii();
verifyVideoAndAudio();

const profile = fs.mkdtempSync(path.join(out, "profile-"));
try {
  fs.writeFileSync(
    path.join(profile, "onboarding.json"),
    JSON.stringify({ version: 1, completedAt: Date.now() }),
  );
  const proc = spawn(
    executablePath,
    [
      "--user-data-dir=" + profile,
      "--remote-debugging-port=0",
      "--no-first-run",
      "--disable-gpu",
    ],
    {
      env: { ...process.env, ARDIA_DATA_DIR: profile, ARDIA_BACKGROUND: "1" },
      stdio: "ignore",
    },
  );
  await once(proc, "spawn");
  try {
    const portFile = path.join(profile, "DevToolsActivePort");
    for (
      let i = 0;
      i < 150 && !fs.existsSync(portFile) && proc.exitCode === null;
      i++
    ) {
      await sleep(100);
    }
    const [port, endpoint] = fs
      .readFileSync(portFile, "utf8")
      .trim()
      .split("\n");
    const browser = await chromium.connectOverCDP(
      "ws://127.0.0.1:" + port + endpoint,
    );
    const context = browser.contexts()[0];
    await context.setOffline(true);
    const page = await context.newPage();
    page.setDefaultTimeout(9000);

    const errors = [];
    page.on("console", (m) => {
      if (m.type() === "error") errors.push(m.text());
    });
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("requestfailed", (req) => {
      if (req.failure()?.errorText !== "net::ERR_ABORTED") {
        errors.push(req.url());
      }
    });

    async function visit(name) {
      await page.goto(pathToFileURL(path.resolve("guides/" + name + ".html")).href);
      await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all(Array.from(document.images, (i) => i.decode()));
      });
      assert.ok(
        await page.evaluate(() =>
          Array.from(document.images).every((i) => i.naturalWidth > 0),
        ),
        `Broken image on ${name}.html`,
      );
      assert.ok(
        await page.evaluate(() =>
          [...document.fonts].every((f) => f.status === "loaded"),
        ),
        `Unloaded font on ${name}.html`,
      );
    }

    async function checkSiblingOverlaps(selectorList) {
      return page.evaluate((selectors) => {
        const overlaps = [];
        const boxesOverlap = (a, b) =>
          a.width > 0 &&
          a.height > 0 &&
          b.width > 0 &&
          b.height > 0 &&
          a.left < b.right - 1.5 &&
          a.right > b.left + 1.5 &&
          a.top < b.bottom - 1.5 &&
          a.bottom > b.top + 1.5;

        for (const sel of selectors) {
          for (const container of document.querySelectorAll(sel)) {
            const kids = Array.from(container.children).filter((el) => {
              const style = getComputedStyle(el);
              return style.display !== "none" && style.visibility !== "hidden";
            });
            const rects = kids.map((el) => ({
              tag: el.tagName + (el.className ? "." + String(el.className).split(" ")[0] : ""),
              r: el.getBoundingClientRect(),
            }));
            for (let i = 0; i < rects.length; i++) {
              for (let j = i + 1; j < rects.length; j++) {
                if (boxesOverlap(rects[i].r, rects[j].r)) {
                  overlaps.push(`${sel}: ${rects[i].tag} overlaps ${rects[j].tag}`);
                }
              }
            }
          }
        }
        return overlaps;
      }, selectorList);
    }

    // Check print.html geometry & sibling overlaps
    await page.setViewportSize({ width: 1100, height: 1460 });
    await visit("print");
    const printIssues = await page.evaluate(() => {
      const issues = [];
      for (const part of document.querySelectorAll(
        "article, article .step, article .answer, article .pagehead, article .rows",
      )) {
        const r = part.getBoundingClientRect();
        for (const node of part.children) {
          const a = node.getBoundingClientRect();
          if (
            a.top < r.top - 1.5 ||
            a.bottom > r.bottom + 1.5 ||
            node.scrollHeight > node.clientHeight + 2 ||
            node.scrollWidth > node.clientWidth + 2
          ) {
            issues.push([
              part.className || part.tagName,
              (node.innerText || "").slice(0, 50),
              Math.round(node.scrollHeight - node.clientHeight),
            ]);
          }
        }
      }
      return issues;
    });
    assert.deepEqual(printIssues, [], "Print layout overflow: " + JSON.stringify(printIssues));
    const printOverlaps = await checkSiblingOverlaps([
      "article",
      "article .rows",
      "article .step",
      "article .pagehead",
      "article .answer",
    ]);
    assert.deepEqual(printOverlaps, [], "Print sibling overlap: " + JSON.stringify(printOverlaps));

    const pdfPath = path.join("guides", meta.slug + ".pdf");
    if (process.argv.includes("--print")) {
      await page.pdf({
        path: pdfPath,
        preferCSSPageSize: true,
        printBackground: true,
        tagged: true,
      });
    }
    if (fs.existsSync(pdfPath)) {
      verifyPdf(pdfPath);
    }

    // Check all web pages at desktop (1440x900) and mobile (390x844)
    const allPages = [
      { key: "index", type: "index" },
      ...lessons.map((lesson) => ({ key: lesson.key, type: "lesson", lesson })),
      { key: "start", type: "start" },
    ];

    for (const [width, height] of [
      [1440, 900],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      for (const entry of allPages) {
        await visit(entry.key);

        // Verify all relative local links exist on disk
        const links = await page
          .locator("a")
          .evaluateAll((els) => els.map((a) => a.href));
        for (const href of links) {
          if (href.startsWith("file://")) {
            const cleanUrl = href.split("#")[0];
            const targetPath = fileURLToPath(cleanUrl);
            assert.ok(
              fs.existsSync(targetPath),
              `Broken link on ${entry.key}.html: ${href}`,
            );
          }
        }

        // Verify sibling-to-sibling non-overlap across web layout containers
        const webOverlaps = await checkSiblingOverlaps([
          "main",
          ".hero",
          ".grid",
          ".step",
          ".quiz .actions",
          ".pager",
          "header",
          "footer",
        ]);
        assert.deepEqual(
          webOverlaps,
          [],
          `Sibling overlap on ${entry.key}.html @ ${width}px: ${JSON.stringify(webOverlaps)}`,
        );

        // Verify video playback on index & chapter pages
        if (entry.type === "index" || entry.type === "lesson") {
          const video = page.locator("video");
          await video.evaluate((v) => {
            v.muted = true;
            return v.play();
          });
          await page.waitForFunction(
            () => document.querySelector("video").currentTime > 0.08,
          );
          const [duration, res] = await video.evaluate((v) => {
            v.pause();
            return [v.duration, v.videoWidth];
          });
          const expectedDur = entry.type === "index" ? 108 : 18;
          assert.ok(
            Math.abs(duration - expectedDur) < 0.15 && res === 1920,
            `Video metadata mismatch on ${entry.key}.html: dur=${duration}, width=${res}`,
          );
          await video.evaluate((v) => {
            v.currentTime = v.duration - 0.55;
          });
          await page.waitForFunction(() => {
            const v = document.querySelector("video");
            return !v.seeking && v.readyState >= 2;
          });
          await video.evaluate((v) => {
            v.currentTime = 0;
          });
        }

        if (entry.type === "lesson") {
          const { lesson } = entry;
          assert.equal(await page.locator(".step").count(), 3);
          const answers = page.locator(".quiz button");
          for (const choice of [1 - lesson.answer, lesson.answer]) {
            await answers.nth(choice).click();
            const statusText = await page.locator("[role=status]").innerText();
            assert.ok(
              statusText.startsWith(
                choice === lesson.answer ? "Correct." : "Try again.",
              ),
              `Unexpected quiz feedback on ${entry.key}.html: ${statusText}`,
            );
          }
        } else if (entry.type === "index") {
          assert.equal(await page.locator(".card").count(), 6);
        } else if (entry.type === "start") {
          assert.equal(await page.locator(".step").count(), 3);
        }

        assert.ok(
          await page.evaluate(
            () => document.documentElement.scrollWidth <= window.innerWidth,
          ),
          `Horizontal overflow on ${entry.key}.html at ${width}px`,
        );

        await page.evaluate(() => window.scrollTo(0, 0));
        await page.screenshot({
          fullPage: true,
          path: path.join(out, `${entry.key}-${width}.jpg`),
          quality: 83,
        });
      }
      console.log(
        `PASS ${width}x${height}: all ${allPages.length} pages (offline playback, images, links, quizzes, sibling overlap, zero overflow)`,
      );
    }

    assert.deepEqual(errors, [], "Browser console/page errors: " + JSON.stringify(errors));
  } finally {
    if (proc.exitCode === null && proc.kill()) {
      await once(proc, "exit");
    }
  }
} finally {
  fs.rmSync(profile, { recursive: true, force: true });
}
