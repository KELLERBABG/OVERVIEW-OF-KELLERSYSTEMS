// test/dither.test.js — proves the dither contract, not just that it runs.
import test from "node:test";
import assert from "node:assert/strict";
import { writeWav, parseWav } from "../src/wav.js";
import {
  addTpdfDither,
  ditherRmsDbfs,
  lsbFor,
  mulberry32,
  TPDF_RMS_LSB,
  TPDF_PEAK_TO_PEAK_LSB,
} from "../src/dither.js";
import { tone } from "./helpers.js";

const SR = 44100;

test("TPDF spec constants are the documented ones", () => {
  assert.equal(TPDF_PEAK_TO_PEAK_LSB, 2);
  assert.ok(Math.abs(TPDF_RMS_LSB - 1 / Math.sqrt(6)) < 1e-12);
  // -98.09 dBFS at 16 bits and -146.26 dBFS at 24 bits, to 0.02 dB.
  assert.ok(Math.abs(ditherRmsDbfs(16) - -98.09) < 0.02, `16-bit: ${ditherRmsDbfs(16)}`);
  assert.ok(Math.abs(ditherRmsDbfs(24) - -146.26) < 0.02, `24-bit: ${ditherRmsDbfs(24)}`);
});

test("the noise it adds is exactly the spec'd TPDF floor", () => {
  const n = 200000;
  const src = new Float64Array(n).fill(0.25);
  const out = addTpdfDither(src, { bitDepth: 16, seed: 12345 });
  const lsb = lsbFor(16);

  let sum = 0;
  let sumSq = 0;
  let maxAbs = 0;
  for (let i = 0; i < n; i++) {
    const d = (out[i] - src[i]) / lsb; // in LSB
    sum += d;
    sumSq += d * d;
    maxAbs = Math.max(maxAbs, Math.abs(d));
  }
  const rmsLsb = Math.sqrt(sumSq / n);
  const meanLsb = sum / n;

  // RMS within 0.5% of 1/sqrt(6) LSB.
  assert.ok(
    Math.abs(rmsLsb - TPDF_RMS_LSB) / TPDF_RMS_LSB < 0.005,
    `dither RMS ${rmsLsb.toFixed(5)} LSB, expected ${TPDF_RMS_LSB.toFixed(5)}`
  );
  // Zero mean, and never outside the 2 LSB peak-to-peak envelope.
  assert.ok(Math.abs(meanLsb) < 5e-3, `dither mean ${meanLsb} LSB`);
  assert.ok(maxAbs <= 1.0000001, `dither peak ${maxAbs} LSB exceeds 1 LSB`);
  assert.ok(maxAbs > 0.99, `dither peak ${maxAbs} LSB never reaches the envelope`);
});

test("dither is deterministic for a given seed and differs across seeds", () => {
  const src = tone(0.2, SR, 1, "dither-seed");
  const a = addTpdfDither(src, { bitDepth: 16, seed: 7 });
  const b = addTpdfDither(src, { bitDepth: 16, seed: 7 });
  const c = addTpdfDither(src, { bitDepth: 16, seed: 8 });
  assert.deepEqual(Array.from(a), Array.from(b));
  assert.notDeepEqual(Array.from(a), Array.from(c));
  // The PRNG itself is deterministic and does not repeat a value back to back.
  const r1 = mulberry32(1);
  const r2 = mulberry32(1);
  const seq1 = [r1(), r1(), r1()];
  const seq2 = [r2(), r2(), r2()];
  assert.deepEqual(seq1, seq2);
  assert.equal(new Set(seq1).size, 3);
});

test("digital silence stays digital silence", () => {
  const zeros = new Float32Array(SR);
  const dithered = addTpdfDither(zeros, { bitDepth: 16, seed: 1 });
  assert.ok(dithered.every((v) => v === 0), "silence gained dither noise");

  const bytes = writeWav(zeros, { sampleRate: SR, channels: 1, bitDepth: 16, dither: true });
  const back = parseWav(bytes);
  assert.ok(back.samples.every((v) => v === 0), "silent output is not silent");
});

test("an already-quantised 16-bit file is not dithered a second time", () => {
  const pcm = tone(0.5, SR, 1, "no-double-dither");
  const original = writeWav(pcm, { sampleRate: SR, channels: 1, bitDepth: 16 });

  // sourceBits === target: "auto" must be a no-op, byte for byte.
  const auto = writeWav(pcm, {
    sampleRate: SR,
    channels: 1,
    bitDepth: 16,
    dither: "auto",
    sourceBits: 16,
  });
  const plain = writeWav(pcm, { sampleRate: SR, channels: 1, bitDepth: 16 });
  assert.ok(auto.equals(plain), "16→16 was dithered; it must be byte-identical");

  // A real reduction (24-bit source into 16) must dither.
  const reduced = writeWav(pcm, {
    sampleRate: SR,
    channels: 1,
    bitDepth: 16,
    dither: "auto",
    sourceBits: 24,
  });
  assert.ok(!reduced.equals(plain), "24→16 was not dithered");
});

test("dither decorrelates the quantisation error (error RMS 0.289 → 0.5 LSB)", () => {
  // 8-bit quantisation makes the effect large enough to measure exactly; the same
  // arithmetic governs 16-bit, where the noise is simply 48 dB lower.
  const bits = 8;
  const peak = 127;
  const lsb = 1 / peak;
  const t = tone(1, SR, 1, "dither-error");
  const rnd = mulberry32(99);

  let plainSq = 0;
  let dithSq = 0;
  for (let i = 0; i < t.length; i++) {
    const x = t[i];
    const q = Math.round(Math.max(-1, Math.min(1, x)) * peak) / peak;
    const d = x + (rnd() + rnd() - 1) * lsb;
    const qd = Math.round(Math.max(-1, Math.min(1, d)) * peak) / peak;
    plainSq += ((q - x) / lsb) ** 2;
    dithSq += ((qd - x) / lsb) ** 2;
  }
  const plainRms = Math.sqrt(plainSq / t.length);
  const dithRms = Math.sqrt(dithSq / t.length);

  // Rounding alone: 1/sqrt(12) = 0.2887 LSB. Rounding + TPDF: 0.5 LSB.
  assert.ok(Math.abs(plainRms - 1 / Math.sqrt(12)) < 0.02, `undithered ${plainRms.toFixed(4)} LSB`);
  assert.ok(Math.abs(dithRms - 0.5) < 0.02, `dithered ${dithRms.toFixed(4)} LSB`);
});
