#!/usr/bin/env node
// Generate docs/evidence/CODEC-MATRIX.md + codec-raw.json.
//
// For each codec/bitrate: encode the marked master with a real encoder, decode it
// back to PCM, run detection on the decoded audio, and record the result. A codec
// that cannot be run here is listed as UNMEASURED with the reason — never as a pass.
//
// Usage:
//   node scripts/evidence/codec-matrix.js --corpus "<dir>" [--limit 10] [--seconds 30]
//                                         [--out docs/evidence] [--ffmpeg <path>]

import { mkdirSync, writeFileSync, mkdtempSync, rmSync, readFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, basename, extname } from "node:path";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { parseWav, writeWav } from "../../src/wav.js";
import { embedWatermark, detectWatermark } from "../../src/index.js";
import { findWavs, corpusLabel } from "./lib.mjs";

const require = createRequire(import.meta.url);

function arg(name, fallback = undefined) {
  const i = process.argv.indexOf(`--${name}`);
  return i >= 0 ? process.argv[i + 1] : fallback;
}

function findFfmpeg() {
  const explicit = arg("ffmpeg") || process.env.FFMPEG;
  if (explicit && existsSync(explicit)) return explicit;
  try {
    const p = require("ffmpeg-static");
    if (p && existsSync(p)) return p;
  } catch {}
  try {
    execFileSync("ffmpeg", ["-version"], { stdio: "ignore" });
    return "ffmpeg";
  } catch {}
  return null;
}

const CODECS = [
  { id: "mp3-128", ext: "mp3", args: ["-c:a", "libmp3lame", "-b:a", "128k"], label: "MP3 128 kbps" },
  { id: "mp3-192", ext: "mp3", args: ["-c:a", "libmp3lame", "-b:a", "192k"], label: "MP3 192 kbps" },
  { id: "mp3-320", ext: "mp3", args: ["-c:a", "libmp3lame", "-b:a", "320k"], label: "MP3 320 kbps" },
  { id: "aac-96", ext: "m4a", args: ["-c:a", "aac", "-b:a", "96k"], label: "AAC 96 kbps" },
  { id: "aac-128", ext: "m4a", args: ["-c:a", "aac", "-b:a", "128k"], label: "AAC 128 kbps" },
  { id: "aac-256", ext: "m4a", args: ["-c:a", "aac", "-b:a", "256k"], label: "AAC 256 kbps" },
  { id: "opus-64", ext: "opus", args: ["-c:a", "libopus", "-b:a", "64k"], label: "Opus 64 kbps" },
  { id: "opus-96", ext: "opus", args: ["-c:a", "libopus", "-b:a", "96k"], label: "Opus 96 kbps" },
  { id: "opus-128", ext: "opus", args: ["-c:a", "libopus", "-b:a", "128k"], label: "Opus 128 kbps" },
  { id: "vorbis-q4", ext: "ogg", args: ["-c:a", "libvorbis", "-q:a", "4"], label: "Vorbis q4 (~128 kbps)" },
];

const corpus = arg("corpus");
const limit = Number(arg("limit", "10"));
const seconds = Number(arg("seconds", "30"));
const outDir = arg("out", "docs/evidence");
const payloadId = 0xa0e0a1;

if (!corpus) {
  console.error("codec-matrix: --corpus <dir> is required");
  process.exit(2);
}

const ffmpeg = findFfmpeg();
// Keep absolute machine paths out of the committed artifact; only the encoder
// label is recorded.
const ffmpegLabel = ffmpeg ? (ffmpeg.includes("ffmpeg-static") ? "ffmpeg-static" : basename(ffmpeg)) : null;
const files = findWavs(corpus).slice(0, limit);
if (files.length === 0) {
  console.error(`codec-matrix: no .wav files under ${corpus}`);
  process.exit(2);
}

const results = [];
const tmp = mkdtempSync(join(tmpdir(), "aureal-codecs-"));
let fixtureIndex = 0;

for (const file of files) {
  const name = basename(file);
  const wav = parseWav(new Uint8Array(readFileSync(file)));
  const maxFrames = Math.min(wav.numFrames, Math.round(seconds * wav.sampleRate));
  const trimmed = wav.samples.subarray(0, maxFrames * wav.channels);
  const fmt = { sampleRate: wav.sampleRate, channels: wav.channels };
  const marked = embedWatermark(trimmed, fmt, { payloadId, strength: 0.5 });
  const srcPath = join(tmp, `f${fixtureIndex}.wav`);
  writeFileSync(srcPath, writeWav(marked, { ...fmt, bitDepth: 16, dither: "auto", sourceBits: wav.bitsPerSample }));
  fixtureIndex++;

  for (const codec of CODECS) {
    const row = { fixture: name, codec: codec.id, label: codec.label, status: "unmeasured", reason: "", detected: false, confidence: null };
    if (!ffmpeg) {
      row.reason = "no ffmpeg binary (not on PATH, no FFMPEG env, no ffmpeg-static installed)";
      results.push(row);
      continue;
    }
    const encPath = join(tmp, `${row.fixture.replace(/\W+/g, "_")}-${codec.id}.${codec.ext}`);
    const decPath = join(tmp, `${row.fixture.replace(/\W+/g, "_")}-${codec.id}-dec.wav`);
    try {
      execFileSync(ffmpeg, ["-hide_banner", "-loglevel", "error", "-y", "-i", srcPath, ...codec.args, encPath], { stdio: "ignore" });

      // Decode at the source rate and depth so detection sees what a listener would.
      execFileSync(
        ffmpeg,
        ["-hide_banner", "-loglevel", "error", "-y", "-i", encPath, "-c:a", "pcm_s16le", "-ar", String(wav.sampleRate), decPath],
        { stdio: "ignore" }
      );
      const decoded = parseWav(new Uint8Array(readFileSync(decPath)));
      const det = detectWatermark(decoded.samples, { sampleRate: decoded.sampleRate, channels: decoded.channels }, { payloadId });
      row.status = "measured";
      row.detected = det.detected;
      row.confidence = Number(det.confidence.toFixed(4));
      row.recoveredPayloadId = det.recoveredPayloadId;
      row.crcOk = det.crcOk;
      row.bytes = readFileSync(encPath).length;
    } catch (err) {
      row.reason = `encoder failed: ${String(err.message).split("\n")[0].slice(0, 200)}`;
    }
    results.push(row);
    process.stdout.write(".");
  }
  process.stdout.write(` ${name}\n`);
}

rmSync(tmp, { recursive: true, force: true });

const codecs = [...new Set(CODECS.map((c) => c.id))].map((id) => {
  const c = CODECS.find((x) => x.id === id);
  const rows = results.filter((r) => r.codec === id);
  const measured = rows.filter((r) => r.status === "measured");
  const passed = measured.filter((r) => r.detected);
  return {
    id,
    label: c.label,
    status: measured.length === 0 ? "unmeasured" : measured.length === rows.length ? "measured" : "partial",
    reason: measured.length === 0 ? rows[0]?.reason || "not run" : "",
    fixtures: rows.length,
    measured: measured.length,
    detected: passed.length,
    passRate: measured.length ? Number((passed.length / measured.length).toFixed(3)) : null,
    meanConfidence: measured.length
      ? Number((measured.reduce((a, r) => a + (r.confidence ?? 0), 0) / measured.length).toFixed(3))
      : null,
    minConfidence: measured.length ? Math.min(...measured.map((r) => r.confidence ?? 0)) : null,
    failReason: "",
  };
});

const summary = {
  generatedAt: new Date().toISOString(),
  node: process.version,
  // Only the label is committed: an absolute machine path is not evidence.
  ffmpeg: ffmpegLabel,
  corpus: corpusLabel(corpus),
  fixtures: files.length,
  clipSeconds: seconds,
  payloadId,
  strength: 0.5,
  codecs,
  results,
};

mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "codec-raw.json"), JSON.stringify(summary, null, 2) + "\n");

const tableRows = codecs
  .map((c) =>
    c.status === "unmeasured"
      ? `| ${c.label} | unmeasured | — | — | — | ${c.reason.replace(/\|/g, "\\|")} |`
      : `| ${c.label} | ${c.detected}/${c.measured} (${Math.round(c.passRate * 100)}%) | ${c.meanConfidence} | ${c.minConfidence} | ${c.fixtures} | ${c.detected === c.measured ? "all recovered" : "**partial recovery**"} |`
  )
  .join("\n");

const md = `# M2 Real-Codec Robustness Matrix

**Generated by:** \`node scripts/evidence/codec-matrix.js --corpus <dir> --limit ${files.length} --seconds ${seconds}\`
**Generated at:** ${summary.generatedAt} · Node ${process.version}
**Encoder:** ${ffmpeg ? `\`${ffmpegLabel}\`` : "**none available**"}
**Fixtures:** ${files.length} marked masters, first ${seconds}s each, default strength 0.5
**Signal path:** embed → 16-bit WAV → encode → decode to PCM → detect (verify mode, payload ${payloadId})

| codec | pass rate | mean confidence | min confidence | fixtures | note |
| :--- | ---: | ---: | ---: | ---: | :--- |
${tableRows}

${codecs.some((c) => c.status === "unmeasured")
    ? `## Unmeasured codecs\n\n${codecs
        .filter((c) => c.status === "unmeasured")
        .map((c) => `* **${c.label}** — unmeasured: ${c.reason}`)
        .join("\n")}\n`
    : "Every codec in the list was measured end to end.\n"}

## Method

* Encode and decode use a real encoder (\`libmp3lame\`, \`aac\`, \`libopus\`, \`libvorbis\`) — not a
  digital filter standing in for a codec.
* Detection runs on the decoded PCM at the source sample rate, in verify mode with the
  expected payload ID, so a pass means the ID was recovered, not merely that energy was found.
* Confidence is the detector's own score; a pass at low confidence is still a pass but is
  flagged by the min-confidence column.
* Pass rate is per fixture for one clip length and one strength. It is not a claim about
  every master, bitrate or encoder build.

## Reproduce

\`\`\`bash
node scripts/evidence/codec-matrix.js --corpus "<dir of masters>" --limit ${files.length} --seconds ${seconds}
\`\`\`

Raw per-fixture results: \`docs/evidence/codec-raw.json\`.
`;

writeFileSync(join(outDir, "CODEC-MATRIX.md"), md);
console.log(`\nwrote ${join(outDir, "CODEC-MATRIX.md")} and codec-raw.json`);
for (const c of codecs) {
  console.log(`  ${c.label.padEnd(24)} ${c.status === "measured" ? `${c.detected}/${c.measured}` : "unmeasured"}`);
}
