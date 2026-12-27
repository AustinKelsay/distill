import fs from "node:fs";
import path from "node:path";
import { execFileSync, spawnSync } from "node:child_process";

const { meta, lessons } = JSON.parse(
  fs.readFileSync("guides/src/lessons.json", "utf8"),
);
const movie = (name) => path.join("guides/video/out", name + ".mp4");

function checkSilence(file) {
  const res = spawnSync(
    "ffmpeg",
    [
      "-hide_banner",
      "-i",
      file,
      "-af",
      "silencedetect=noise=-45dB:d=0.6",
      "-f",
      "null",
      "-",
    ],
    { encoding: "utf8" },
  );
  if (res.error) throw res.error;
  if (res.status !== 0) {
    throw new Error(
      `silencedetect failed on ${file} (exit ${res.status}): ${(res.stderr ?? "").trim().slice(-300)}`,
    );
  }
  const durationProbe = JSON.parse(
    execFileSync(
      "ffprobe",
      ["-v", "error", "-show_entries", "format=duration", "-of", "json", file],
      { encoding: "utf8" },
    ),
  );
  const totalDur = Number(durationProbe.format.duration);
  if (!Number.isFinite(totalDur) || totalDur <= 0) {
    throw new Error(`Invalid duration probed for ${file}: ${totalDur}`);
  }

  // Parse full silencedetect intervals (start, end, duration), including unterminated EOF spans.
  const intervals = [];
  let openStart = null;
  for (const line of (res.stderr ?? "").split(/\r?\n/)) {
    const startMatch = line.match(/silence_start:\s*(-?[0-9.]+)/);
    if (startMatch) {
      if (openStart !== null) {
        intervals.push({
          start: openStart,
          end: totalDur,
          duration: Math.max(0, totalDur - openStart),
        });
      }
      openStart = Math.max(0, Number(startMatch[1]));
      continue;
    }
    const endMatch = line.match(
      /silence_end:\s*(-?[0-9.]+)\s*\|\s*silence_duration:\s*([0-9.]+)/,
    );
    if (endMatch) {
      const end = Number(endMatch[1]);
      const duration = Number(endMatch[2]);
      const start = openStart !== null ? openStart : Math.max(0, end - duration);
      intervals.push({ start, end, duration });
      openStart = null;
    }
  }
  if (openStart !== null) {
    intervals.push({
      start: openStart,
      end: totalDur,
      duration: Math.max(0, totalDur - openStart),
    });
  }

  // Permit only brief opening/closing edge fades; reject any mid-track or extended edge silence.
  for (const { start, end, duration } of intervals) {
    const briefOpeningFade = start <= 0.1 && end <= 0.8 && duration <= 0.8;
    const briefClosingFade =
      start >= totalDur - 1.2 && end >= totalDur - 0.1 && duration <= 1.2;
    if (!briefOpeningFade && !briefClosingFade) {
      throw new Error(
        `Unexpected silence detected in ${file}: ${start.toFixed(2)}s–${end.toFixed(2)}s (duration ${duration.toFixed(2)}s)`,
      );
    }
  }
}

function check(file, frames) {
  const probe = JSON.parse(
    execFileSync(
      "ffprobe",
      ["-v", "error", "-show_streams", "-show_chapters", "-of", "json", file],
      { encoding: "utf8" },
    ),
  );
  const v = probe.streams.find((s) => s.codec_type === "video");
  const a = probe.streams.find((s) => s.codec_type === "audio");
  if (
    !v ||
    !a ||
    v.width !== 1920 ||
    v.height !== 1080 ||
    v.avg_frame_rate !== "24/1" ||
    Number(v.nb_frames) !== frames ||
    Math.abs(Number(a.duration) - frames / 24) > 0.08 ||
    a.codec_name !== "aac" ||
    v.codec_name !== "h264"
  ) {
    throw new Error(file + " stream verification failed");
  }
  if (
    frames === 2592 &&
    (probe.chapters.length !== 6 ||
      probe.chapters.some(
        (chapter, i) =>
          chapter.tags.title !== lessons[i].title ||
          Number(chapter.start_time) !== i * 18,
      ))
  ) {
    throw new Error(file + " chapter markers failed");
  }
  execFileSync("ffmpeg", [
    "-v",
    "error",
    "-xerror",
    "-i",
    file,
    "-map",
    "0:v",
    "-map",
    "0:a",
    "-f",
    "null",
    "-",
  ]);
  checkSilence(file);
  console.log(file, frames, "frames decoded, zero mid-track silence");
}

check(movie(meta.slug), 2592);
for (const [j, lesson] of lessons.entries()) {
  if (!process.argv.includes("--check")) {
    execFileSync("ffmpeg", [
      "-v",
      "error",
      "-y",
      "-ss",
      String(j * 18),
      "-i",
      movie(meta.slug),
      "-map",
      "0:v",
      "-map",
      "0:a",
      "-map_chapters",
      "-1",
      "-frames:v",
      "432",
      "-t",
      "18",
      "-c:v",
      "copy",
      "-c:a",
      "aac",
      "-af",
      "afade=t=in:d=0.12,afade=t=out:st=17.6:d=0.4",
      "-b:a",
      "192k",
      "-movflags",
      "+faststart",
      movie(lesson.key),
    ]);
  }
  check(movie(lesson.key), 432);
}
