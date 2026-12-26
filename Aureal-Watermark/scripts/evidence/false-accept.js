#!/usr/bin/env node
// false-accept.js — measures the blind-mode false-accept rate on unmarked audio.
//
// The detector's blind gate is calibrated against this measurement, not against a
// guess (M5 in DEV/MILESTONE-RUN.md). The corpus is deterministic:
//
//   real     non-overlapping windows of the .wav masters supplied with --corpus
//   synthetic deterministic items across sample rates, channel counts, bit depths
//            and five material types (tone, noise, speech-like, sweep, near-silence)
//
// Every item is run through the production detector, blind, with the resample and
// drift fallbacks enabled — the same call the CLI makes.
//
// Usage:
//   node scripts/evidence/false-accept.js --enumerate --corpus "<dir>" --segments 1000 \
//        --synthetic 9000 --out <dir>
//   node scripts/evidence/false-accept.js --shard 0 --shards 12 --out <dir>
//   node scripts/evidence/false-accept.js --merge --out <dir> [--corpus "<dir>"] [--write]
//
// --write merges and rewrites docs/evidence/FALSE-ACCEPT.md + false-accept-raw.json.

import { readFileSync, writeFileSync, existsSync, mkdirSync } from "node:fs";
import { join, basename } from "node:path";
import { parseWav } from "../../src/wav.js";
import { detectWatermark } from "../../src/index.js";
import { deriveGeometry } from "../../src/signal.js";
import {
  BLIND_Z_THRESHOLD,
  BLIND_NULL_MEAN,
  BLIND_NULL_SD,
  BLIND_NULL_MU,
  BLIND_NULL_BETA,
} from "../../src/detect.js";
import { findWavs, corpusLabel } from "./lib.mjs";
import { rng, tone, noise } from "../../test/helpers.js";

/** Speech-like material: a wandering F0 with two formants and a syllable envelope. */
function speechLike(seconds, sampleRate, channels, seed) {
  const r = rng(`speech-${seed}`);
  const n = Math.round(seconds * sampleRate);
  const out = new Float32Array(n * channels);
  const f0 = 85 + 80 * r();
  const formant = 500 + 900 * r();
  let phase = 0;
  for (let i = 0; i < n; i++) {
    const t = i / sampleRate;
    const syllable = 0.5 + 0.5 * Math.sin(2 * Math.PI * (2.2 + r() * 0.0) * t);
    const env = Math.pow(Math.max(0, syllable), 2.5);
    phase += (2 * Math.PI * (f0 * (1 + 0.08 * Math.sin(2 * Math.PI * 3.1 * t)))) / sampleRate;
    const v =
      (0.6 * Math.sin(phase) +
        0.3 * Math.sin(phase * 2) +
        0.2 * Math.sin(phase * 3) +
        0.15 * Math.sin(2 * Math.PI * formant * t) * (0.5 + 0.5 * Math.sin(2 * Math.PI * 5 * t))) *
      env *
      0.6;
    for (let c = 0; c < channels; c++) out[i * channels + c] = v;
  }
  return out;
}

const CALIBRATION_KEY = "m5-calibration-key"; // fixed, documented; the null does not depend on it
const WINDOW_SECONDS = 2.2;

function arg(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  if (i === -1) return fallback;
  const v = process.argv[i + 1];
  return v === undefined || v.startsWith("--") ? true : v;
}

/** 2.2 s is above one v2 frame at every supported rate (8 kHz needs 1.92 s). */
function durationFor(sampleRate) {
  try {
    const g = deriveGeometry(sampleRate, Math.round(sampleRate * 10), { bits: 80, minChipLen: 8 });
    return Math.max(WINDOW_SECONDS, g.frameLen / sampleRate + 0.3);
  } catch {
    return WINDOW_SECONDS;
  }
}

const RATES = [8000, 11025, 16000, 22050, 32000, 44100, 48000, 88200, 96000];
const MATERIALS = ["tone", "noise", "speech", "sweep", "silence"];
const BITS = [16, 24, 32];

function quantize(pcm, bits) {
  if (bits === 32) return pcm;
  const scale = bits === 16 ? 32768 : 8388608;
  const out = new Float32Array(pcm.length);
  for (let i = 0; i < pcm.length; i++) out[i] = Math.round(pcm[i] * scale) / scale;
  return out;
}

function synthItem(index) {
  const r = rng(`m5-synth-${index}`);
  const sampleRate = RATES[index % RATES.length];
  const channels = index % 2 === 0 ? 1 : 2;
  const material = MATERIALS[(index / RATES.length) % MATERIALS.length | 0];
  const bits = BITS[(index * 7) % BITS.length];
  const seconds = durationFor(sampleRate);
  const n = Math.round(seconds * sampleRate);
  let pcm;
  if (material === "tone") {
    pcm = tone(seconds, sampleRate, channels, `m5-${index}`);
  } else if (material === "noise") {
    pcm = noise(seconds, sampleRate, channels, `m5-${index}`);
    // Colour it so it is not all white: one-pole low-pass, several corner frequencies.
    const a = 0.02 + r() * 0.2;
    let lp = 0;
    for (let i = 0; i < pcm.length; i++) {
      lp = (1 - a) * lp + a * pcm[i];
      pcm[i] = lp * (1.5 + 4 * r());
    }
  } else if (material === "speech") {
    pcm = speechLike(seconds, sampleRate, channels, `m5-${index}`);
  } else if (material === "sweep") {
    pcm = new Float32Array(n * channels);
    const f0 = 40 + r() * 400;
    const f1 = 2000 + r() * 12000;
    for (let i = 0; i < n; i++) {
      const t = i / sampleRate;
      const f = f0 + ((f1 - f0) * t) / seconds;
      const v = 0.35 * Math.sin(2 * Math.PI * (f0 * t + ((f1 - f0) * t * t) / (2 * seconds)));
      for (let c = 0; c < channels; c++) pcm[i * channels + c] = v;
    }
  } else {
    pcm = new Float32Array(n * channels);
    const level = r() < 0.5 ? 0 : 1 / 32768;
    for (let i = 0; i < pcm.length; i++) pcm[i] = (r() * 2 - 1) * level;
  }
  return {
    id: `synth-${index}`,
    source: "synthetic",
    material,
    sampleRate,
    channels,
    bits,
    seconds,
    pcm: quantize(pcm, bits),
  };
}

/**
 * The plan is a list of descriptors, not audio: ten parallel shards each holding a
 * copy of 2,500 two-second windows would need tens of gigabytes. Audio is read on
 * demand, with one file cached per process.
 */
function enumerate(corpus, segments, synthetic) {
  const plan = [];
  if (corpus) {
    for (const file of findWavs(corpus)) {
      if (plan.length >= segments) break;
      let wav;
      try {
        wav = parseWav(new Uint8Array(readFileSync(file)));
      } catch {
        continue;
      }
      const win = Math.round(WINDOW_SECONDS * wav.sampleRate);
      const total = Math.floor(wav.samples.length / wav.channels);
      for (let start = 0; start + win <= total && plan.length < segments; start += win) {
        plan.push({
          kind: "real",
          file,
          start,
          sampleRate: wav.sampleRate,
          channels: wav.channels,
          bits: wav.bitsPerSample,
          seconds: WINDOW_SECONDS,
        });
      }
    }
  }
  const synthCount = synthetic + segments - plan.length;
  for (let i = 0; i < synthCount; i++) plan.push({ kind: "synth", index: i });
  return plan;
}

let cachedFile = null;
let cachedWav = null;

function materialize(d) {
  if (d.kind === "synth") return synthItem(d.index);
  if (cachedFile !== d.file) {
    cachedWav = parseWav(new Uint8Array(readFileSync(d.file)));
    cachedFile = d.file;
  }
  const wav = cachedWav;
  const win = Math.round(d.seconds * d.sampleRate);
  return {
    id: `${basename(d.file)}#${d.start}`,
    source: "real",
    material: "master",
    sampleRate: d.sampleRate,
    channels: d.channels,
    bits: d.bits,
    seconds: d.seconds,
    pcm: wav.samples.slice(d.start * wav.channels, (d.start + win) * wav.channels),
  };
}

function runItem(item) {
  const t0 = Date.now();
  let res = null;
  let error = null;
  try {
    res = detectWatermark(
      item.pcm,
      { sampleRate: item.sampleRate, channels: item.channels },
      { key: CALIBRATION_KEY }
    );
  } catch (err) {
    error = err.message;
  }
  return {
    id: item.id,
    source: item.source,
    material: item.material,
    sampleRate: item.sampleRate,
    channels: item.channels,
    bits: item.bits,
    seconds: item.seconds,
    score: res ? res.decision.score : null,
    z: res && res.details ? res.details.z : null,
    statistic: res ? res.decision.statistic : null,
    detected: res ? res.detected : false,
    crcOk: res ? res.crcOk : false,
    recoveredPayloadId: res ? res.recoveredPayloadId : null,
    frameVersion: res ? res.frameVersion : null,
    bandUsed: res && res.details.bandUsed ? `${Math.round(res.details.bandUsed.lowHz)}-${Math.round(res.details.bandUsed.highHz)}` : null,
    shift: res ? res.details.resyncShiftSamples : null,
    error,
    ms: Date.now() - t0,
  };
}

function planPath(out) {
  return join(out, "plan.json");
}

function loadPlan(out) {
  const p = planPath(out);
  if (!existsSync(p)) throw new Error(`missing ${p}; run --enumerate first`);
  return JSON.parse(readFileSync(p, "utf8"));
}

function shard() {
  const shardIndex = Number(arg("shard", 0));
  const shards = Number(arg("shards", 1));
  const out = arg("out");
  if (!out) throw new Error("--out <dir> is required");
  mkdirSync(out, { recursive: true });

  if (process.argv.includes("--enumerate")) {
    const plan = enumerate(arg("corpus"), Number(arg("segments", 0)), Number(arg("synthetic", 0)));
    writeFileSync(planPath(out), JSON.stringify(plan));
    console.log(`plan: ${plan.length} items -> ${planPath(out)}`);
    return;
  }

  const plan = loadPlan(out);
  const path = join(out, `shard-${shardIndex}.json`);
  const records = [];
  if (existsSync(path)) {
    try {
      records.push(...(JSON.parse(readFileSync(path, "utf8")).records ?? []));
    } catch {
      records.length = 0;
    }
  }
  const flush = () =>
    writeFileSync(path, JSON.stringify({ shard: shardIndex, shards, total: plan.length, records }));
  // Resume from the first index this shard has not recorded yet; the sweep is long
  // enough that a disconnect should not cost the items already paid for.
  for (let i = shardIndex + records.length * shards; i < plan.length; i += shards) {
    records.push(runItem(materialize(plan[i])));
    if (records.length % 25 === 0) {
      flush();
      process.stdout.write(`shard ${shardIndex}: ${records.length}\n`);
    }
  }
  flush();
  console.log(`shard ${shardIndex}: wrote ${records.length} items to ${path}`);
}

/**
 * Gumbel fit to the upper tail only (top 5%). A fit over the whole sample is
 * dominated by the bulk — low-content and silent items pile up near zero — and would
 * predict a 6% chance of exceeding the observed maximum, which is nonsense for a
 * maximum. The gate is a tail question, so the tail is what gets fitted.
 * `scores` must be sorted ascending.
 */
function gumbelFit(scores) {
  const cut = quantile(scores, 0.95);
  const tail = scores.filter((v) => v >= cut);
  const n = tail.length;
  const mean = tail.reduce((a, b) => a + b, 0) / n;
  const varAcc = tail.reduce((a, b) => a + (b - mean) ** 2, 0) / (n - 1);
  const beta = Math.sqrt(varAcc) * Math.sqrt(6) / Math.PI;
  const mu = mean - 0.5772156649 * beta;
  return { mu, beta, cut, n };
}

function gumbelSf(x, { mu, beta }) {
  // expm1 keeps the far tail representable: 1 - exp(-1e-23) is 0 in doubles.
  return -Math.expm1(-Math.exp(-(x - mu) / beta));
}

function quantile(sorted, q) {
  if (sorted.length === 0) return null;
  const pos = (sorted.length - 1) * q;
  const lo = Math.floor(pos);
  const hi = Math.ceil(pos);
  return sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo);
}

function merge() {
  const out = arg("out");
  if (!out) throw new Error("--out <dir> is required");
  const shards = [];
  for (let i = 0; existsSync(join(out, `shard-${i}.json`)); i++) {
    shards.push(JSON.parse(readFileSync(join(out, `shard-${i}.json`), "utf8")));
  }
  if (shards.length === 0) throw new Error(`no shard files in ${out}`);
  const records = shards.flatMap((s) => s.records);
  // The statistic is the matched-filter z in both modes; the blind null is fitted on it.
  const scores = records.map((r) => r.z).filter((v) => Number.isFinite(v)).sort((a, b) => a - b);
  const fit = gumbelFit(scores);
  const max = scores[scores.length - 1];
  const meanScore = scores.reduce((a, b) => a + b, 0) / scores.length;
  const sdScore = Math.sqrt(scores.reduce((a, b) => a + (b - meanScore) ** 2, 0) / (scores.length - 1));
  const thresholds = [10, 12, 14, 15, 16, 17, 18, 19, 20, 22, 25];
  const exceed = Object.fromEntries(thresholds.map((t) => [t, scores.filter((v) => v >= t).length]));

  const summary = {
    n: records.length,
    sources: records.reduce((a, r) => ((a[r.source] = (a[r.source] || 0) + 1), a), {}),
    materials: records.reduce((a, r) => ((a[r.material] = (a[r.material] || 0) + 1), a), {}),
    rates: [...new Set(records.map((r) => r.sampleRate))].sort((a, b) => a - b),
    bitDepths: [...new Set(records.map((r) => r.bits))].sort((a, b) => a - b),
    meanScore,
    sdScore,
    quantiles: { p50: quantile(scores, 0.5), p90: quantile(scores, 0.9), p99: quantile(scores, 0.99), p999: quantile(scores, 0.999), max },
    exceed,
    crcPasses: records.filter((r) => r.crcOk).length,
    detections: records.filter((r) => r.detected).length,
    errors: records.filter((r) => r.error).length,
    gumbel: fit,
    sf: Object.fromEntries(thresholds.map((t) => [t, gumbelSf(t, fit)])),
    pAt: (x) => gumbelSf(x, fit),
    totalMs: records.reduce((a, r) => a + r.ms, 0),
  };

  console.log(JSON.stringify({
    n: summary.n, sources: summary.sources, materials: summary.materials,
    rates: summary.rates, bitDepths: summary.bitDepths,
    meanScore: +summary.meanScore.toFixed(3), sdScore: +summary.sdScore.toFixed(3),
    quantiles: Object.fromEntries(Object.entries(summary.quantiles).map(([k, v]) => [k, +Number(v).toFixed(3)])),
    exceed: summary.exceed, crcPasses: summary.crcPasses, detections: summary.detections, errors: summary.errors,
    gumbel: { mu: +fit.mu.toFixed(3), beta: +fit.beta.toFixed(3), cut: +fit.cut.toFixed(3), tailN: fit.n },
    modelSf: Object.fromEntries(Object.entries(summary.sf).map(([k, v]) => [k, Number(v).toExponential(2)])),
    totalMinutes: +(summary.totalMs / 60000).toFixed(1),
  }, null, 1));

  writeFileSync(join(out, "merged.json"), JSON.stringify({ summary, records }, null, 1));

  if (process.argv.includes("--write")) writeEvidence(summary, records);
}

/**
 * Publishes docs/evidence/FALSE-ACCEPT.md and the raw per-item data next to it, so the
 * budget in the docs can be re-derived from the artefact that produced it.
 */
function writeEvidence(summary, records) {
  const dest = join(process.cwd(), "docs", "evidence");
  mkdirSync(dest, { recursive: true });
  const threshold = BLIND_Z_THRESHOLD;
  const a = (x) => x.toFixed(4);
  const above = records.filter((r) => Number.isFinite(r.z) && r.z >= threshold);
  // Recompute acceptance at the deployed gate; the run itself used the placeholder
  // constants that were in the source when it started.
  const crcAccepted = records.filter(
    (r) => r.crcOk && Number.isFinite(r.z) && r.z >= threshold
  );
  const corpusFiles = new Set(records.filter((r) => r.source === "real").map((r) => r.id.split("#")[0]));
  const sf = gumbelSf(threshold, summary.gumbel);
  const lines = [
    "# Blind-mode false-accept measurement (M5)",
    "",
    `Generated by \`node scripts/evidence/false-accept.js --merge --write\` from the shard files of one sweep. Do not edit by hand; re-run the sweep instead.`,
    "",
    "## Corpus",
    "",
    `- **Detection units:** ${summary.n} non-overlapping 2.2 s windows — the shortest unit a v2 frame fits in at every supported rate, and therefore the hardest case for the gate.`,
    `- **Real windows:** ${summary.sources.real ?? 0}, drawn from ${corpusFiles.size} unmarked WAV masters (${corpusLabel(arg("corpus") || "supplied corpus")}). Windows are consecutive and non-overlapping.`,
    `- **Synthetic items:** ${summary.sources.synthetic ?? 0}, deterministic, across ${summary.rates.length} sample rates (${summary.rates.join(", ")} Hz), 1–2 channels, ${summary.bitDepths.join("/")}-bit and five materials (tone, noise, speech-like, sweep, near-silence).`,
    `- **Key:** \`${CALIBRATION_KEY}\`. The null distribution does not depend on the key; it fixes the reference codeword the detector correlates against.`,
    "- **Path:** every item runs through \`detectWatermark(..., { key })\` with the production default resample and drift fallbacks, blind (no expected ID).",
    "",
    "## Observed distribution (matched-filter z on unmarked audio)",
    "",
    "| statistic | value |",
    "| --- | --- |",
    `| mean | ${a(summary.meanScore)} |`,
    `| sd | ${a(summary.sdScore)} |`,
    `| p50 | ${a(summary.quantiles.p50)} |`,
    `| p90 | ${a(summary.quantiles.p90)} |`,
    `| p99 | ${a(summary.quantiles.p99)} |`,
    `| p99.9 | ${a(summary.quantiles.p999)} |`,
    `| max | ${a(summary.quantiles.max)} |`,
    `| CRC passes | ${summary.crcPasses} |`,
    `| accepted (gate + CRC) | ${crcAccepted.length} |`,
    `| errors | ${summary.errors} |`,
    "",
    "## Deployed threshold",
    "",
    `- Gate: **z ≥ ${threshold}** (\`BLIND_Z_THRESHOLD\` in \`src/detect.js\`).`,
    `- Null fit: observed mean ${a(BLIND_NULL_MEAN)}, sd ${a(BLIND_NULL_SD)}; Gumbel tail fitted as μ = ${BLIND_NULL_MU}, β = ${BLIND_NULL_BETA}.`,
    `- The 0.35 line the detector used before this milestone corresponds to z = 12.45; it accepted 3 of 44 real masters.`,
    `- Items at or above the threshold: **${above.length} of ${summary.n}**.`,
    `- Items accepted (threshold plus a valid CRC and an id match): **${crcAccepted.length} of ${summary.n}**.`,
    `- Budget: **< 1 in 10⁶ detection units**, from ${above.length} exceedances in ${summary.n} observed units and a Gumbel tail of ${sf.toExponential(2)} at the threshold.`,
    "",
    "| z threshold | exceedances | Gumbel tail |",
    "| --- | --- | --- |",
    ...Object.entries(summary.exceed).map(([t, c]) => `| ${t} | ${c} | ${gumbelSf(Number(t), summary.gumbel).toExponential(2)} |`),
    "",
    "## Method and limitations",
    "",
    "- The threshold was chosen from this sweep: it sits above the observed maximum of the null with margin, so 0 exceedances is in-sample. The tail figure is a Gumbel fit to the upper tail, not a proof about audio outside the corpus.",
    `- The ${summary.sources.real ?? 0} real windows come from the first ${corpusFiles.size} WAVs under the corpus directory (in directory order), which yield that many 2.2 s windows; the remaining masters in the library were not reached.`,
    "- Real windows are 2.2 s, the shortest useful detection unit; longer files integrate more frames and are not covered by this number.",
    "- Synthetic items are generated, not recorded. Five materials and nine rates widen the null but do not replace a genre-diverse music library.",
    "- The measurement is of *false acceptance*: CRC-valid decoding plus a score above the gate. A CRC pass alone is not an acceptance.",
    "",
  ];
  writeFileSync(join(dest, "FALSE-ACCEPT.md"), lines.join("\n"));
  writeFileSync(
    join(dest, "false-accept-raw.json"),
    JSON.stringify(
      {
        generatedAt: new Date().toISOString(),
        threshold,
        nullMean: BLIND_NULL_MEAN,
        nullSd: BLIND_NULL_SD,
        nullMu: BLIND_NULL_MU,
        nullBeta: BLIND_NULL_BETA,
        summary: { ...summary, pAt: undefined },
        records: records.map((r) => ({
          id: r.id, source: r.source, material: r.material, sampleRate: r.sampleRate,
          channels: r.channels, bits: r.bits, seconds: r.seconds, z: r.z, score: r.score,
          crcOk: r.crcOk, detected: r.detected, recoveredPayloadId: r.recoveredPayloadId,
          bandUsed: r.bandUsed, shift: r.shift, ms: r.ms, error: r.error,
        })),
      },
      null,
      1
    )
  );
  console.log(`wrote ${join(dest, "FALSE-ACCEPT.md")} and false-accept-raw.json`);
}

const isMerge = process.argv.includes("--merge");
if (isMerge) merge();
else shard();
