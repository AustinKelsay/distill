// Run from the repository root. Renders the 1080p 24fps DISTILL walkthrough film locally.
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { createRequire } from "node:module";

const require = createRequire(path.resolve("guides/package.json"));
const { createCanvas, loadImage, GlobalFonts } = require("@napi-rs/canvas");

const { meta, lessons } = JSON.parse(
  fs.readFileSync("guides/src/lessons.json", "utf8"),
);
const {
  product,
  slug,
  accent: mint,
  mid,
  dark: night,
  gold,
  source,
} = meta;

const mode = process.argv[2] || "proof";
const scale = mode === "draft" ? 1 / 3 : 1;
const fps = mode === "draft" ? 12 : 24;
const width = Math.round(1920 * scale);
const height = Math.round(1080 * scale);

const videoDir = "guides/video";
const outDir = "guides/video/out";
const tempDir = "evals/results/qa";
fs.mkdirSync(outDir, { recursive: true });
fs.mkdirSync(tempDir, { recursive: true });

for (const fontName of ["Sans", "Mono"]) {
  if (
    !GlobalFonts.registerFromPath(
      path.join("guides/assets", fontName + ".ttf"),
      "Field" + fontName,
    )
  ) {
    throw new Error("Failed to register font: " + fontName);
  }
}

// Load source desktop snapshots directly from crates/distill-app/snapshots/
const snapshots = new Map();
for (const lesson of lessons) {
  for (const step of lesson.steps) {
    if (!snapshots.has(step.snapshot)) {
      const p = path.join("crates/distill-app/snapshots", step.snapshot + ".png");
      snapshots.set(step.snapshot, await loadImage(p));
    }
  }
}

// Decode the audio score to mono 8 kHz f32le PCM for genuine audio-reactive waveform bars.
// Static `proof` renders may run on a clean checkout without `score.m4a` using a deterministic
// preview envelope; `draft` and `master` video renders require an audio score via `SCORE_PATH`
// or `guides/video/score.m4a` (see `guides/video/production.md`).
const scorePath = process.env.SCORE_PATH || path.join(videoDir, "score.m4a");
const hasScore = fs.existsSync(scorePath);
if (mode !== "proof") {
  assert.ok(
    hasScore,
    `Missing audio track at ${scorePath}. Set SCORE_PATH or generate a 108s score per guides/video/production.md.`,
  );
}

const STEP_MS = 10;
let envLen;
let rmsEnv;
let rmsPeak;

if (hasScore) {
  const PCM_RATE = 8000;
  const pcmBuf = execFileSync(
    "ffmpeg",
    [
      "-v",
      "error",
      "-i",
      scorePath,
      "-ac",
      "1",
      "-ar",
      String(PCM_RATE),
      "-f",
      "f32le",
      "-",
    ],
    { maxBuffer: 32 * 1024 * 1024 },
  );
  const pcm = new Float32Array(
    pcmBuf.buffer,
    pcmBuf.byteOffset,
    Math.floor(pcmBuf.byteLength / 4),
  );
  assert.ok(
    pcm.length >= PCM_RATE * 107,
    `Decoded PCM too short (${pcm.length} samples)`,
  );

  // Precompute 10ms RMS envelope and global 95th-percentile ceiling for responsive normalization.
  const STEP_SAMPLES = Math.floor((PCM_RATE * STEP_MS) / 1000);
  envLen = Math.floor(pcm.length / STEP_SAMPLES);
  rmsEnv = new Float32Array(envLen);
  for (let i = 0; i < envLen; i++) {
    let sumSq = 0;
    const start = i * STEP_SAMPLES;
    for (let k = 0; k < STEP_SAMPLES; k++) {
      const v = pcm[start + k];
      sumSq += v * v;
    }
    rmsEnv[i] = Math.sqrt(sumSq / STEP_SAMPLES);
  }
  const sortedRms = Float32Array.from(rmsEnv).sort();
  rmsPeak = Math.max(0.01, sortedRms[Math.floor(sortedRms.length * 0.95)]);

  // Verify every 18-second chapter has real audio energy (guards against silent sections).
  for (let ch = 0; ch < 6; ch++) {
    const from = Math.floor((ch * 18 * 1000) / STEP_MS);
    const to = Math.min(envLen, Math.floor(((ch + 1) * 18 * 1000) / STEP_MS));
    let maxCh = 0;
    for (let i = from; i < to; i++) if (rmsEnv[i] > maxCh) maxCh = rmsEnv[i];
    assert.ok(maxCh > 0.005, `Chapter ${ch + 1} audio energy is near zero`);
  }
} else {
  // Deterministic preview envelope for static `proof` contact sheets when score.m4a is absent.
  envLen = Math.floor((108 * 1000) / STEP_MS);
  rmsEnv = new Float32Array(envLen);
  for (let i = 0; i < envLen; i++) {
    const t = (i * STEP_MS) / 1000;
    rmsEnv[i] =
      0.35 +
      0.28 * Math.abs(Math.sin(t * 2.1)) +
      0.18 * Math.abs(Math.cos(t * 5.3));
  }
  rmsPeak = 0.8;
}

function sampleAudioBar(timeSec, barIndex, barCount) {
  // Sample a 1.5s sliding window of real audio energy centered around `timeSec`.
  const offsetSec = (barIndex / (barCount - 1) - 0.5) * 1.5;
  const t = Math.max(0, Math.min(107.98, timeSec + offsetSec));
  const idx = Math.min(envLen - 1, Math.max(0, Math.floor((t * 1000) / STEP_MS)));
  // Average 3 adjacent 10ms bins (30ms window) for smooth, responsive motion.
  let acc = 0;
  let cnt = 0;
  for (let d = -1; d <= 1; d++) {
    const j = idx + d;
    if (j >= 0 && j < envLen) {
      acc += rmsEnv[j];
      cnt += 1;
    }
  }
  const normalized = Math.min(1, (acc / cnt) / rmsPeak);
  return Math.pow(normalized, 0.72);
}

const canvas = createCanvas(width, height);
const c = canvas.getContext("2d");
c.scale(scale, scale);

const { sin, cos, PI } = Math;
const twopi = 2 * PI;
const clip = (v) => Math.max(0, Math.min(1, v));
const ease = (v) => 1 - (1 - clip(v)) ** 4;
const smooth = (v) => clip(v) ** 2 * (3 - 2 * clip(v));
const num = (n) => String(n).padStart(2, "0");

function rect(x, y, w, h, color, r = 0) {
  c.beginPath();
  c.roundRect(x, y, w, h, r);
  c.fillStyle = color;
  c.fill();
}

function word(text, x, y, size, color = "#ffffff", face = "Sans", max = 1700) {
  c.font = size + "px Field" + face;
  const measured = c.measureText(text).width;
  if (measured > max) {
    c.font = (size * max) / measured + "px Field" + face;
  }
  c.fillStyle = color;
  c.fillText(text, x, y);
}

function wrap(text, size, w, face = "Sans") {
  c.font = size + "px Field" + face;
  const rows = [];
  let lineText = "";
  for (const token of text.split(" ")) {
    if (c.measureText((lineText + " " + token).trim()).width > w) {
      if (lineText) rows.push(lineText);
      lineText = "";
    }
    for (const letter of (lineText ? " " : "") + token) {
      if (c.measureText(lineText + letter).width > w) {
        rows.push(lineText);
        lineText = "";
      }
      lineText += letter;
    }
  }
  if (lineText) rows.push(lineText);
  return rows;
}

function circle(x, y, r, fill) {
  c.beginPath();
  c.arc(x, y, r, 0, twopi);
  c.fillStyle = fill;
  c.fill();
}

function line(x, y, X, Y, color, w) {
  c.strokeStyle = color;
  c.lineWidth = w;
  c.beginPath();
  c.moveTo(x, y);
  c.lineTo(X, Y);
  c.stroke();
}

function stroke(color, w) {
  c.strokeStyle = color;
  c.lineWidth = w;
  c.stroke();
}

// Generative topographic horizon artwork for DISTILL chapter openers and card art.
function art(index, time) {
  const v = index * 0.61 + time * 0.26;
  c.save();
  c.translate(1400, 523);
  const glow = c.createRadialGradient(0, 0, 30, 0, 0, 635);
  glow.addColorStop(0, mid);
  glow.addColorStop(1, night);
  rect(-660, -550, 1320, 1140, glow);

  circle(75 + 110 * sin(v), -119, 172, gold);
  for (let i = 0; i < 52; i++) {
    c.beginPath();
    for (let x = -640; x <= 690; x += 8) {
      const y =
        110 +
        6 * i +
        108 * sin(x / 180 + v + i * 0.055) +
        48 * cos(x / 92 - v - 0.042 * i) +
        31 * sin(x / 61 + v);
      if (x === -640) c.moveTo(x, y);
      else c.lineTo(x, y);
    }
    c.lineTo(690, 640);
    c.lineTo(-640, 640);
    c.fillStyle = night;
    c.fill();
    stroke(i % 8 === 0 ? gold : mint + "94", i % 8 === 0 ? 3 : 1.6);
  }
  for (let i = 0; i < 12; i++) {
    line(-424, -326 + i * 18, -412, -326 + i * 18, mint, 2);
  }
  c.restore();
}

function headline(text, x, y, size, w, color, t) {
  const rows = wrap(text, size, w);
  for (const [m, row] of rows.entries()) {
    const v = ease((t - m * 0.042) / 0.54);
    c.save();
    c.globalAlpha *= 0.22 + v * 0.78;
    word(row, x, y + size * 1.09 * m + 32 * (1 - v), size, color, "Sans", w);
    c.restore();
  }
  return rows.length;
}

function topper(j, lesson) {
  word(product, 100, 102, 39, mint);
  word(
    "FIELD GUIDE     /     " + num(j + 1) + "    " + lesson.title.toUpperCase(),
    100,
    172,
    25,
    "#d2d6e4",
    "Mono",
    1250,
  );
  word(source.toUpperCase(), 1435, 100, 24, "#edecef", "Mono", 395);
  line(100, 209, 1820, 209, "#ffffff38", 2);
}

function cover(j, time) {
  const chapter = lessons[j];
  rect(0, 0, 1920, 1080, night);
  art(j, time);
  const grad = c.createLinearGradient(800, 0, 1110, 0);
  grad.addColorStop(0, night);
  grad.addColorStop(1, night + "00");
  rect(720, 0, 400, 1080, grad);
  word(product, 106, 130, 50, mint);
  word("CHAPTER    " + num(j + 1) + "    /    06", 110, 320, 32, gold, "Mono");
  const n = headline(
    chapter.title,
    102,
    475,
    100,
    895,
    "#ffffff",
    time + 0.17,
  );
  rect(
    110,
    475 + 114 * (n - 1) + 79,
    120 * ease((time + 0.15) * 2),
    9,
    mint,
    5,
  );
  word(source.toUpperCase(), 110, 960, 30, mint, "Mono");
}

/**
 * Computes a mathematically safe aspect-matched crop rectangle inside `im` that
 * strictly contains the step's ROI (never clipping UI labels or timestamps at edges).
 */
function safeBoxForRoi(im, roi, targetAspect) {
  const [rx, ry, rw, rh] = roi;
  const padX = 10;
  const padY = 10;
  const needW = Math.min(im.width, rw + padX * 2);
  const needH = Math.min(im.height, rh + padY * 2);

  let sw = Math.min(im.width, Math.max(needW, needH * targetAspect));
  let sh = sw / targetAspect;
  if (sh > im.height) {
    sh = im.height;
    sw = sh * targetAspect;
  }

  const cx = rx + rw / 2;
  const cy = ry + rh / 2;
  let left = Math.max(0, Math.min(im.width - sw, cx - sw / 2));
  let top = Math.max(0, Math.min(im.height - sh, cy - sh / 2));

  // Ensure the entire ROI fits horizontally whenever sw >= rw.
  if (sw >= rw) {
    if (left > rx) left = Math.max(0, rx - 4);
    if (left + sw < rx + rw) left = Math.min(im.width - sw, rx + rw - sw + 4);
  }
  if (sh >= rh) {
    if (top > ry) top = Math.max(0, ry - 4);
    if (top + sh < ry + rh) top = Math.min(im.height - sh, ry + rh - sh + 4);
  }

  return [left, top, sw, sh];
}

function drawSafeSnapshot(step, x, y, w, h, progress) {
  const im = snapshots.get(step.snapshot);
  const targetAspect = w / h;
  let sx, sy, sw, sh;

  if (step.videoPan) {
    // Explicit safe pan between two full-width aspect-matched frames (e.g. sessions-open).
    const [a, b] = step.videoPan;
    sx = a[0] + (b[0] - a[0]) * progress;
    sy = a[1] + (b[1] - a[1]) * progress;
    sw = a[2] + (b[2] - a[2]) * progress;
    sh = a[3] + (b[3] - a[3]) * progress;
  } else {
    const [endX, endY, endW, endH] = safeBoxForRoi(im, step.roi, targetAspect);
    // Start 6% wider than the ROI-fitted box and ease smoothly in -> ROI is NEVER clipped.
    const startW = Math.min(im.width, endW * 1.06);
    const startH = startW / targetAspect;
    const endCx = endX + endW / 2;
    const endCy = endY + endH / 2;
    const startX = Math.max(0, Math.min(im.width - startW, endCx - startW / 2));
    const startY = Math.max(0, Math.min(im.height - startH, endCy - startH / 2));

    sx = startX + (endX - startX) * progress;
    sy = startY + (endY - startY) * progress;
    sw = startW + (endW - startW) * progress;
    sh = startH + (endH - startH) * progress;
  }

  c.drawImage(im, sx, sy, sw, sh, x, y, w, h);

  if (step.highlight) {
    const [hx, hy, hw, hh] = step.highlight;
    const rx = x + ((hx - sx) / sw) * w;
    const ry = y + ((hy - sy) / sh) * h;
    const rw = (hw / sw) * w;
    const rh = (hh / sh) * h;
    c.save();
    c.globalAlpha *= 0.92 * ease(progress * 1.4 + 0.15);
    c.beginPath();
    c.roundRect(rx, ry, rw, rh, 12);
    c.fillStyle = mint + "14";
    c.fill();
    stroke(mint, 2.5);
    c.restore();
  }
}

function scene(j, i, t, globalSec) {
  const lesson = lessons[j];
  const step = lesson.steps[i];
  const enter = ease(t / 0.65);

  rect(0, 0, 1920, 1080, night);
  const light = c.createRadialGradient(1375, 400, 10, 1375, 400, 1200);
  light.addColorStop(0, mid);
  light.addColorStop(1, night);
  rect(0, 0, 1920, 1080, light);
  topper(j, lesson);

  for (let n = 0; n < 3; n++) {
    circle(124 + n * 65, 313, 20, n === i ? mint : "#ffffff20");
    word(
      String(n + 1),
      117 + n * 65,
      322,
      23,
      n === i ? night : "#eef1f5",
      "Mono",
    );
  }

  const count = headline(step.title, 97, 445, 73, 633, "#fff", t);
  const bottom = 445 + (count - 1) * 80;
  const rows = wrap(step.caption, 42, 604);
  if (bottom + 98 + (rows.length - 1) * 56 > 929) {
    throw new Error("Caption overflow " + step.title);
  }
  for (const [k, row] of rows.entries()) {
    word(row, 103, bottom + 98 + (1 - enter) * 30 + k * 56, 42, mint);
  }

  // Right-hand capture viewport (1008 x 648)
  c.save();
  c.translate((1 - enter) * 58, 0);
  rect(789, 263, 1034, 674, mint + "48", 35);
  rect(791, 265, 1030, 670, "#101319", 33);
  c.beginPath();
  c.roundRect(802, 276, 1008, 648, 25);
  c.clip();
  const motion = smooth((t - 0.15) / 2.6);
  drawSafeSnapshot(step, 802, 276, 1008, 648, motion);
  c.restore();

  // Audio-reactive waveform driven by real decoded PCM energy from guides/video/score.m4a
  if (bottom + 98 + (rows.length - 1) * 56 < 824) {
    c.save();
    c.translate(105, 898);
    const barCount = 54;
    for (let a = 0; a < barCount; a++) {
      const u = a / (barCount - 1);
      const amp = sampleAudioBar(globalSec, a, barCount);
      const envelope = 0.25 + 0.75 * Math.sin(u * PI);
      const ext = 4 + amp * envelope * 36;
      line(
        10 * a,
        -ext,
        10 * a,
        ext,
        u <= clip(t / 5.5) ? mint : mint + "48",
        3,
      );
    }
    c.restore();
  }

  // Corner framing brackets
  const bracketMove = ease((t - 0.13) / 1.5);
  const bw = 74 + 66 * bracketMove;
  for (const dir of [-1, 1]) {
    const x = dir < 0 ? 787 : 1825;
    const y = dir < 0 ? 261 : 939;
    line(x, y, x - dir * bw, y, mint, 5);
    line(x, y, x, y - dir * 46, mint, 5);
  }
}

function frame(s) {
  const j = Math.min(5, Math.floor(s / 18));
  const local = s - j * 18;
  const i = Math.floor(local / 6);
  const t = local - i * 6;
  const delay = i === 0 ? 1.65 : 0;

  if (t >= delay) scene(j, i, t - delay, s);
  else cover(j, t);

  if (i === 0 && t >= delay && t < delay + 0.55) {
    c.save();
    c.beginPath();
    c.rect(0, 0, 1920 * (1 - smooth((t - delay) / 0.55)), 1080);
    c.clip();
    cover(j, t);
    c.restore();
  }

  if (i !== 0 && t < 0.43) {
    const x = 1920 * smooth(t / 0.43);
    c.save();
    c.beginPath();
    c.rect(x, 0, 1920 - x, 1080);
    c.clip();
    scene(j, i - 1, 6 + t, s);
    c.restore();
    rect(x, 0, 7, 1080, mint);
  }

  for (let k = 0; k < 6; k++) {
    rect(105 + k * 289, 1011, 269, 6, "#ffffff30", 3);
    const progress = clip((s - k * 18) / 18);
    if (progress) rect(105 + k * 289, 1011, 269 * progress, 6, mint, 3);
  }

  if (s > 107.42) {
    rect(
      0,
      0,
      1920,
      1080,
      "rgba(0,0,0," + smooth((s - 107.42) / 0.58) + ")",
    );
  }
}

function jpg(dest) {
  fs.writeFileSync(dest, canvas.toBuffer("image/jpeg", 94));
}

if (mode === "proof") {
  for (let j = 0; j < 6; j++) {
    rect(0, 0, 1920, 1080, night);
    art(j, 1.2);
    const card = createCanvas(640, 640);
    card
      .getContext("2d")
      .drawImage(canvas, 910, 32, 980, 980, 0, 0, 640, 640);
    fs.writeFileSync(
      path.join(videoDir, lessons[j].key + "-art.jpg"),
      card.toBuffer("image/jpeg", 90),
    );
    cover(j, 1.2);
    jpg(path.join(videoDir, lessons[j].key + ".jpg"));
    for (let i = 0; i < 3; i++) {
      frame(j * 18 + i * 6 + 4.5);
      jpg(path.join(tempDir, "frame-" + num(3 * j + i) + ".jpg"));
    }
  }
  console.log("Rendered 6 chapter posters, 6 card art thumbnails, and 18 proof frames");
} else {
  const movie =
    mode === "draft"
      ? path.join(tempDir, "draft.mp4")
      : path.join(outDir, slug + ".mp4");
  const metaFile = path.join(tempDir, "chapters.ffmeta");
  fs.writeFileSync(
    metaFile,
    ";FFMETADATA1\n" +
      lessons
        .map(
          (l, j) =>
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART=" +
            18000 * j +
            "\nEND=" +
            18000 * (j + 1) +
            "\ntitle=" +
            l.title +
            "\n",
        )
        .join(""),
  );

  const proc = spawn(
    "ffmpeg",
    [
      "-v",
      "error",
      "-y",
      "-f",
      "rawvideo",
      "-pixel_format",
      "rgba",
      "-video_size",
      width + "x" + height,
      "-framerate",
      String(fps),
      "-i",
      "-",
      "-i",
      scorePath,
      "-f",
      "ffmetadata",
      "-i",
      metaFile,
      "-map",
      "0:v",
      "-map",
      "1:a",
      "-map_chapters",
      "2",
      "-c:v",
      "libx264",
      "-threads",
      "4",
      "-crf",
      mode === "draft" ? "25" : "17",
      "-pix_fmt",
      "yuv420p",
      "-preset",
      "veryfast",
      "-g",
      String(2 * fps),
      "-force_key_frames",
      "expr:gte(t,n_forced*6)",
      "-movflags",
      "+faststart",
      "-c:a",
      "aac",
      "-b:a",
      "192k",
      "-ar",
      "48000",
      "-shortest",
      movie,
    ],
    { stdio: ["pipe", "inherit", "inherit"] },
  );
  const done = once(proc, "exit");
  for (let f = 0; f < 108 * fps; f++) {
    frame(f / fps);
    if (!proc.stdin.write(canvas.data())) {
      await once(proc.stdin, "drain");
    }
  }
  proc.stdin.end();
  const [code] = await done;
  if (code !== 0) throw new Error("Encoder failed " + code);
  console.log(movie, 108 * fps, "frames rendered");
}
