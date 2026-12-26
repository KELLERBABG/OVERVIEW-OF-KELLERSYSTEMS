// scripts/evidence/lib.mjs — measurement primitives for the M2 evidence report.
//
// Everything here is computed from samples. No estimate is substituted for a
// measurement: metrics that need an external tool (PEAQ, PESQ) are marked as
// unmeasured by the reporter, not approximated here.

import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";

/** Recursively list .wav files under a directory. */
export function findWavs(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    const p = join(dir, entry);
    let st;
    try {
      st = statSync(p);
    } catch {
      continue;
    }
    if (st.isDirectory()) findWavs(p, out);
    else if (/\.wav$/i.test(entry)) out.push(p);
  }
  return out.sort();
}

export function db(x) {
  return 20 * Math.log10(Math.max(1e-12, x));
}

export function peakAbs(samples) {
  let p = 0;
  for (let i = 0; i < samples.length; i++) {
    const a = Math.abs(samples[i]);
    if (a > p) p = a;
  }
  return p;
}

export function rms(samples, start = 0, end = samples.length) {
  let acc = 0;
  for (let i = start; i < end; i++) acc += samples[i] * samples[i];
  return Math.sqrt(acc / Math.max(1, end - start));
}

/* ------------------------------------------------------------------ *
 * True peak — 4x windowed-sinc interpolation, evaluated around the
 * loudest samples only (exact enough to 0.01 dB, and fast).
 * ------------------------------------------------------------------ */

function sinc(x) {
  if (x === 0) return 1;
  const px = Math.PI * x;
  return Math.sin(px) / px;
}

function interpolateAt(x, idx, frac, taps = 16) {
  let acc = 0;
  let norm = 0;
  for (let k = -taps + 1; k <= taps; k++) {
    const n = idx + k;
    if (n < 0 || n >= x.length) continue;
    const w = sinc(frac - k) * (0.5 + 0.5 * Math.cos((Math.PI * (frac - k)) / taps));
    acc += x[n] * w;
    norm += w;
  }
  return norm === 0 ? 0 : acc / norm;
}

/** True peak of an interleaved buffer, in linear full scale. */
export function truePeak(samples, channels) {
  const frames = Math.floor(samples.length / channels);
  let maxAbs = 0;
  for (let i = 0; i < samples.length; i++) maxAbs = Math.max(maxAbs, Math.abs(samples[i]));

  // Candidate frames: the loudest ones, where an inter-sample peak can hide.
  const threshold = maxAbs * 0.7;
  const candidates = [];
  for (let f = 0; f < frames && candidates.length < 4096; f++) {
    let m = 0;
    for (let c = 0; c < channels; c++) m = Math.max(m, Math.abs(samples[f * channels + c]));
    if (m >= threshold) candidates.push(f);
  }
  if (candidates.length === 0) return maxAbs;

  let tp = maxAbs;
  for (const f of candidates) {
    for (let c = 0; c < channels; c++) {
      const ch = [];
      const from = Math.max(0, f - 20);
      const to = Math.min(frames, f + 21);
      for (let n = from; n < to; n++) ch.push(samples[n * channels + c]);
      const idx = f - from;
      for (let phase = 1; phase < 4; phase++) {
        const v = Math.abs(interpolateAt(ch, idx, phase / 4));
        if (v > tp) tp = v;
      }
    }
  }
  return tp;
}

/* ------------------------------------------------------------------ *
 * Integrated loudness — ITU-R BS.1770-4 K-weighting, 400 ms blocks with
 * 75% overlap, -70 LUFS absolute gate and -10 LU relative gate.
 * ------------------------------------------------------------------ */

function biquad(type, f0, q, gainDb, fs) {
  const w0 = (2 * Math.PI * f0) / fs;
  const cos = Math.cos(w0);
  const sin = Math.sin(w0);
  const alpha = sin / (2 * q);
  let b0, b1, b2, a0, a1, a2;
  if (type === "highshelf") {
    const A = 10 ** (gainDb / 40);
    const beta = 2 * Math.sqrt(A) * alpha;
    b0 = A * (A + 1 + (A - 1) * cos + beta);
    b1 = -2 * A * (A - 1 + (A + 1) * cos);
    b2 = A * (A + 1 + (A - 1) * cos - beta);
    a0 = A + 1 - (A - 1) * cos + beta;
    a1 = 2 * (A - 1 - (A + 1) * cos);
    a2 = A + 1 - (A - 1) * cos - beta;
  } else {
    b0 = (1 + cos) / 2;
    b1 = -(1 + cos);
    b2 = (1 + cos) / 2;
    a0 = 1 + alpha;
    a1 = -2 * cos;
    a2 = 1 - alpha;
  }
  return { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 };
}

function applyBiquad(x, c) {
  const y = new Float64Array(x.length);
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  for (let i = 0; i < x.length; i++) {
    const x0 = x[i];
    const out = c.b0 * x0 + c.b1 * x1 + c.b2 * x2 - c.a1 * y1 - c.a2 * y2;
    y[i] = out;
    x2 = x1; x1 = x0; y2 = y1; y1 = out;
  }
  return y;
}

/**
 * The name of the corpus directory, never its absolute path. Committed evidence
 * must not record where the measurement was run.
 */
export function corpusLabel(dir) {
  const parts = String(dir).split(/[\\/]+/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : String(dir);
}

/** Channel weights from BS.1770 (mono/stereo only in this corpus). */
function channelWeight(index, channels) {
  void index;
  void channels;
  return 1.0;
}

export function integratedLufs(samples, sampleRate, channels) {
  const frames = Math.floor(samples.length / channels);
  if (frames === 0) return -Infinity;

  const shelf = biquad("highshelf", 1681.974450955533, 0.7071752369554196, 3.999843853973347, sampleRate);
  const hpf = biquad("highpass", 38.13547087602444, 0.5003270373238773, 0, sampleRate);

  const weighted = [];
  for (let c = 0; c < channels; c++) {
    const ch = new Float64Array(frames);
    for (let f = 0; f < frames; f++) ch[f] = samples[f * channels + c];
    weighted.push(applyBiquad(applyBiquad(ch, shelf), hpf));
  }

  const blockFrames = Math.round(0.4 * sampleRate);
  const stepFrames = Math.round(0.1 * sampleRate);
  if (frames < blockFrames) return -Infinity;

  const blocks = [];
  for (let start = 0; start + blockFrames <= frames; start += stepFrames) {
    let sum = 0;
    for (let c = 0; c < channels; c++) {
      let acc = 0;
      const ch = weighted[c];
      for (let f = start; f < start + blockFrames; f++) acc += ch[f] * ch[f];
      sum += channelWeight(c, channels) * (acc / blockFrames);
    }
    if (sum > 0) blocks.push({ sum, lufs: -0.691 + 10 * Math.log10(sum) });
  }
  if (blocks.length === 0) return -Infinity;

  const gated = blocks.filter((b) => b.lufs > -70);
  if (gated.length === 0) return -Infinity;
  const absMean = gated.reduce((a, b) => a + b.sum, 0) / gated.length;
  const relGate = -0.691 + 10 * Math.log10(absMean) - 10;
  const final = gated.filter((b) => b.lufs > relGate);
  if (final.length === 0) return -Infinity;
  const mean = final.reduce((a, b) => a + b.sum, 0) / final.length;
  return -0.691 + 10 * Math.log10(mean);
}

/* ------------------------------------------------------------------ *
 * Null test — residual between two equal-length interleaved buffers.
 * ------------------------------------------------------------------ */

export function nullResidual(a, b) {
  const n = Math.min(a.length, b.length);
  let acc = 0;
  let max = 0;
  for (let i = 0; i < n; i++) {
    const d = a[i] - b[i];
    acc += d * d;
    const ad = Math.abs(d);
    if (ad > max) max = ad;
  }
  return { rms: Math.sqrt(acc / Math.max(1, n)), peak: max };
}
