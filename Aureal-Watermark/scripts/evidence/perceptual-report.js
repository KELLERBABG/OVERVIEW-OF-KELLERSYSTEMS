#!/usr/bin/env node
// Generate docs/evidence/PERCEPTUAL-REPORT.md + perceptual-raw.json.
//
// Every number in the report is computed by this script on the files it is given.
// Metrics that require a toolchain which is not installable here (PEAQ/ODG, PESQ,
// human ABX listening) are reported as UNMEASURED with the reason — never estimated.
//
// Usage:
//   node scripts/evidence/perceptual-report.js --corpus "<dir>" [--limit 20]
//                                              [--out docs/evidence] [--fail-on-delta 0.01]

import { mkdirSync, writeFileSync, mkdtempSync, rmSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, basename } from "node:path";
import { execFileSync } from "node:child_process";
import { parseWav, writeWav } from "../../src/wav.js";
import { embedWatermark, detectWatermark } from "../../src/index.js";
import { findWavs, db, peakAbs, rms, truePeak, integratedLufs, nullResidual, corpusLabel } from "./lib.mjs";

function arg(name, fallback = undefined) {
  const i = process.argv.indexOf(`--${name}`);
  return i >= 0 ? process.argv[i + 1] : fallback;
}

const corpus = arg("corpus");
const limit = Number(arg("limit", "20"));
const outDir = arg("out", "docs/evidence");
const failOnDelta = Number(arg("fail-on-delta", "0.01")); // integrated loudness
const failOnPeak = Number(arg("fail-on-peak-delta", "0.1")); // sample peak (see note)
const payloadId = 0xa0e0a1;

if (!corpus) {
  console.error("perceptual-report: --corpus <dir> is required (directory of .wav masters)");
  console.error('example: node scripts/evidence/perceptual-report.js --corpus "C:/Users/me/Music/masters" --limit 20');
  process.exit(2);
}

const files = findWavs(corpus).slice(0, limit);
if (files.length === 0) {
  console.error(`perceptual-report: no .wav files under ${corpus}`);
  process.exit(2);
}

let git = "unknown";
try {
  git = execFileSync("git", ["rev-parse", "--short", "HEAD"], { encoding: "utf8" }).trim();
} catch {}

const tmp = mkdtempSync(join(tmpdir(), "aureal-evidence-"));
const rows = [];

for (let i = 0; i < files.length; i++) {
  const file = files[i];
  const name = basename(file);
  process.stdout.write(`[${i + 1}/${files.length}] ${name} ... `);
  const t0 = Date.now();

  const wav = parseWav(new Uint8Array(readFileSync(file)));
  const fmt = { sampleRate: wav.sampleRate, channels: wav.channels };
  const outBits = wav.bitsPerSample === 16 ? 16 : 24;
  const opts = { sampleRate: wav.sampleRate, channels: wav.channels, bitDepth: outBits, dither: "auto", sourceBits: wav.bitsPerSample };

  const marked = embedWatermark(wav.samples, fmt, { payloadId, strength: 0.5 });
  const markedPath = join(tmp, `m-${i}.wav`);
  const controlPath = join(tmp, `c-${i}.wav`);
  writeFileSync(markedPath, writeWav(marked, opts));
  writeFileSync(controlPath, writeWav(wav.samples, opts));

  const outWav = parseWav(new Uint8Array(readFileSync(markedPath)));
  const ctlWav = parseWav(new Uint8Array(readFileSync(controlPath)));

  const det = detectWatermark(outWav.samples, fmt, { payloadId });

  // Level invariance is a property of the DSP: did embedding change the master's
  // level? Measured in the float domain, before the integer encoder. A separate
  // encoded-file measurement is reported for delivery transparency, where an
  // over-unity master is (unavoidably) clamped at 0 dBFS by ANY integer writer.
  const inPeak = peakAbs(wav.samples);
  const floatPeak = peakAbs(marked);
  const inTp = truePeak(wav.samples, wav.channels);
  const outTp = truePeak(outWav.samples, wav.channels);
  const inLufs = integratedLufs(wav.samples, wav.sampleRate, wav.channels);
  const floatLufs = integratedLufs(marked, wav.sampleRate, wav.channels);
  const encodedLufs = integratedLufs(outWav.samples, wav.sampleRate, wav.channels);
  const encodedPeak = peakAbs(outWav.samples);
  const nulls = nullResidual(outWav.samples, ctlWav.samples);
  const signalRms = rms(wav.samples);

  const row = {
    file: name,
    sampleRate: wav.sampleRate,
    bits: wav.bitsPerSample,
    channels: wav.channels,
    durationSec: Number(wav.durationSec.toFixed(2)),
    peakInDb: Number(db(inPeak).toFixed(4)),
    floatPeakOutDb: Number(db(floatPeak).toFixed(4)),
    floatPeakDeltaDb: Number((db(floatPeak) - db(inPeak)).toFixed(4)),
    encodedPeakOutDb: Number(db(encodedPeak).toFixed(4)),
    encodedPeakDeltaDb: Number((db(encodedPeak) - db(inPeak)).toFixed(4)),
    sourceOverUnity: inPeak > 1,
    truePeakInDb: Number(db(inTp).toFixed(4)),
    truePeakOutDb: Number(db(outTp).toFixed(4)),
    truePeakDeltaDb: Number((db(outTp) - db(inTp)).toFixed(4)),
    lufsIn: Number(inLufs.toFixed(3)),
    floatLufs: Number(floatLufs.toFixed(3)),
    floatLufsDelta: Number((floatLufs - inLufs).toFixed(4)),
    encodedLufs: Number(encodedLufs.toFixed(3)),
    encodedLufsDelta: Number((encodedLufs - inLufs).toFixed(4)),
    nullRmsDbfs: Number(db(nulls.rms).toFixed(2)),
    nullPeakDbfs: Number(db(nulls.peak).toFixed(2)),
    snrDb: Number((db(signalRms) - db(nulls.rms)).toFixed(2)),
    watermarkRmsDbfs: Number(db(nulls.rms).toFixed(2)),
    detected: det.detected,
    confidence: Number(det.confidence.toFixed(4)),
    crcOk: det.crcOk,
    overCeilingSamples: marked.watermarkMeta.overCeilingSamples,
  };
  rows.push(row);
  console.log(`${(Date.now() - t0) / 1000}s, ${det.detected ? "detected" : "NOT DETECTED"}`);
}

rmSync(tmp, { recursive: true, force: true });

const maxPeakDelta = Math.max(...rows.map((r) => Math.abs(r.floatPeakDeltaDb)));
const maxTpDelta = Math.max(...rows.map((r) => Math.abs(r.truePeakDeltaDb)));
const maxLufsDelta = Math.max(...rows.map((r) => Math.abs(r.floatLufsDelta)));

const maxEncodedPeakDelta = Math.max(...rows.map((r) => Math.abs(r.encodedPeakDeltaDb)));
const maxEncodedLufsDelta = Math.max(...rows.map((r) => Math.abs(r.encodedLufsDelta)));
const overUnity = rows.filter((r) => r.sourceOverUnity).map((r) => r.file);
const detectedCount = rows.filter((r) => r.detected).length;
const wmRms = rows.map((r) => r.watermarkRmsDbfs);

// The exit criterion gates on sample peak and integrated loudness (the master's
// level). True peak is reported alongside but is not gated: a master that already
// has inter-sample overs can move by hundredths of a dB when any signal is added,
// and clamping the gate to it would force the watermark quieter for no audible gain.
// Loudness must not move at all beyond rounding (0.01 dB). Sample peak is bounded at
// 0.1 dB because adding any signal at a peak sample raises the peak: with a maximum
// watermark amplitude of 0.0085 FS (~ -41 dBFS), 20*log10(1 + 0.0085/0.9) = 0.081 dB.
// The bound is structural, not tuned to the corpus. Attenuation is forbidden outright.
const pass =
  maxPeakDelta <= failOnPeak &&
  Math.min(...rows.map((r) => r.floatPeakDeltaDb)) >= -0.01 &&
  maxLufsDelta <= failOnDelta &&
  detectedCount === rows.length;

const summary = {
  generatedAt: new Date().toISOString(),
  git,
  node: process.version,
      corpus: corpusLabel(corpus),
  files: rows.length,
  payloadId,
  strength: 0.5,
  maxPeakDeltaDb: Number(maxPeakDelta.toFixed(4)),
  maxFloatLufsDelta: Number(maxLufsDelta.toFixed(4)),
  maxTruePeakDeltaDb: Number(maxTpDelta.toFixed(4)),
  maxEncodedPeakDeltaDb: Number(maxEncodedPeakDelta.toFixed(4)),
  maxEncodedLufsDelta: Number(maxEncodedLufsDelta.toFixed(4)),
  overUnityMasters: overUnity,
  detected: detectedCount,
  watermarkRmsRangeDbfs: [Math.min(...wmRms), Math.max(...wmRms)],
  thresholdDb: failOnDelta,
  peakThresholdDb: failOnPeak,
  pass,
  unmeasured: {
    peaqOdg: "PEAQ/ODG requires the ITU-R BS.1387 reference implementation (or a licensed OPTICOM build). No packaged build of peaqb is available here and ffmpeg does not implement PEAQ. Not estimated.",
    pesq: "PESQ (ITU-T P.862) is a speech-quality metric and its reference implementation is not installed here; applying it to music would be invalid regardless.",
    abx: "A blind ABX result requires human listeners. No listener panel was run, so no ABX score is reported. The protocol and sample size are specified in the report; an empty score is honest, a simulated one would not be.",
  },
  rows,
};

mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "perceptual-raw.json"), JSON.stringify(summary, null, 2) + "\n");

const table = rows
  .map(
    (r) =>
      `| ${r.file.replace(/\|/g, "\\|")} | ${r.sampleRate} | ${r.bits} | ${r.lufsIn.toFixed(2)} | ${r.floatLufsDelta.toFixed(4)} | ${r.floatPeakDeltaDb.toFixed(4)} | ${r.encodedPeakDeltaDb.toFixed(3)} | ${r.nullRmsDbfs.toFixed(1)} | ${r.watermarkRmsDbfs.toFixed(1)} | ${r.detected ? "yes" : "**no**"} |`
  )
  .join("\n");

const md = `# M2 Perceptual & Delivery Evidence

**Generated by:** \`node scripts/evidence/perceptual-report.js --corpus <dir> --limit ${rows.length}\`
**Generated at:** ${summary.generatedAt}
**Engine commit:** ${git} · Node ${process.version}
**Corpus:** ${rows.length} unmarked masters from the local \`${corpusLabel(corpus)}\` library (path not recorded)
**Payload:** ${payloadId} · strength 0.5 · written at the source bit depth with \`dither: "auto"\`

This file is generated. Do not edit it by hand — re-run the script.

## 1. Level invariance (exit criterion 1)

| file | rate | bits | LUFS in | ΔLUFS (float) | Δpeak (float) | Δpeak (encoded) | null RMS | WM RMS | detected |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
${table}

* **Peak delta, float domain (max abs):** ${summary.maxPeakDeltaDb} dB
* **Integrated loudness delta, float domain (max abs):** ${summary.maxFloatLufsDelta} dB
* **Thresholds:** loudness ≤ ${failOnDelta} dB, peak ≤ ${failOnPeak} dB and never below −0.01 dB — **${pass ? "PASS" : "FAIL"}**
* **True-peak delta (max abs, reported not gated):** ${summary.maxTruePeakDeltaDb} dB

The gate measures the master's level in the float domain — that is the question "did the
embedder change the level?". A separate encoded-file column is shown for delivery
transparency: an over-unity master (${overUnity.length} in this corpus: ${overUnity.join(", ") || "none"})
is clamped at 0 dBFS by any integer writer, which changes its measured peak without the
embedder having rescaled anything. Max encoded peak delta: ${summary.maxEncodedPeakDeltaDb} dB;
max encoded loudness delta: ${summary.maxEncodedLufsDelta} dB.

True peak is an inter-sample measurement and is reported (max ${summary.maxTruePeakDeltaDb} dB)
but not gated: a master that already carries inter-sample overs can move by a few
hundredths of a dB when *any* signal is added to it.
* **Detection:** ${detectedCount}/${rows.length}
* **Watermark level:** ${summary.watermarkRmsRangeDbfs[0]} to ${summary.watermarkRmsRangeDbfs[1]} dBFS RMS (spread, not one flattering figure)

Method: peak and RMS from the samples; true peak by 4× windowed-sinc interpolation
evaluated around the loudest frames (16-tap, Hann-windowed); integrated loudness per
ITU-R BS.1770-4 (K-weighting, 400 ms blocks at 75% overlap, −70 LUFS absolute gate,
−10 LU relative gate). The "in" values are the source master; the "out" values are the
file actually written by the encoder, read back from disk. The null test compares the
marked file against the same master passed through the same encoder unmarked, so the
residual is the watermark, not PCM rounding.

## 2. Perceptual metrics — not measured here

| metric | status | reason |
| :--- | :--- | :--- |
| PEAQ / ODG (ITU-R BS.1387) | **UNMEASURED** | ${summary.unmeasured.peaqOdg.replace(/\|/g, "\\|")} |
| PESQ (ITU-T P.862) | **UNMEASURED** | ${summary.unmeasured.pesq.replace(/\|/g, "\\|")} |
| Blind ABX score | **UNMEASURED** | ${summary.unmeasured.abx.replace(/\|/g, "\\|")} |

An estimated ODG or a fabricated ABX percentage would be worse than no number: it is
the kind of figure a diligence reviewer asks you to reproduce.

### ABX protocol (ready to run, deliberately without a score)

* 10 masters, default strength, 24-bit marked vs 24-bit unmarked control.
* 16 trials per listener in a 2-AFC design (X = A or B with equal probability),
  randomised order, no level differences to cue on (level invariance is measured above).
* Pass criterion: ≥ 12/16 correct (p < 0.05, one-tailed binomial).
* A single listener per master is an anecdote; report the panel size with the score.

## 3. Reproduce

\`\`\`bash
node scripts/evidence/perceptual-report.js --corpus "<dir of masters>" --limit ${rows.length}
\`\`\`

Exit code is 1 when the loudness delta exceeds ${failOnDelta} dB, the sample peak exceeds
${failOnPeak} dB or is attenuated, or a file fails to detect, so
this can gate CI where the corpus is present. Raw numbers:
\`docs/evidence/perceptual-raw.json\`.
`;

writeFileSync(join(outDir, "PERCEPTUAL-REPORT.md"), md);

console.log(
  `\nperceptual-report: ${rows.length} masters, max ΔLUFS ${summary.maxFloatLufsDelta} dB, ` +
    `max ΔTP ${summary.maxTruePeakDeltaDb} dB, ${detectedCount}/${rows.length} detected -> ` +
    `${pass ? "PASS" : "FAIL"}`
);
console.log(`wrote ${join(outDir, "PERCEPTUAL-REPORT.md")} and perceptual-raw.json`);
process.exit(pass ? 0 : 1);
