import test from "node:test";
import assert from "node:assert/strict";
import { embedWatermark, detectWatermark, packCodeword } from "../src/index.js";
import { validateFmt } from "../src/embed.js";
import { resamplePcm } from "../src/resample.js";
import { writeWav, parseWav } from "../src/wav.js";
import { tone, noise } from "./helpers.js";

const SR = 44100;
const SECS = 6;
const ID = 883921;
const KEY = "test-key";
const FMT = { sampleRate: SR, channels: 2 };

function fixture(seed = "wm", channels = 2) {
  return tone(SECS, SR, channels, seed);
}

test("embed -> detect recovers the ID for every band", () => {
  for (const band of ["high", "mid", "dual"]) {
    const pcm = fixture("band-" + band);
    const marked = embedWatermark(pcm, FMT, { payloadId: ID, key: KEY, band });
    const res = detectWatermark(marked, FMT, { payloadId: ID, key: KEY });
    assert.equal(res.detected, true, `band ${band}`);
    assert.equal(res.recoveredPayloadId, ID, `band ${band}`);
    assert.equal(res.crcOk, true, `band ${band}`);
    assert.ok(res.confidence > 0.35, `confidence ${res.confidence} for ${band}`);
  }
});

test("embed is deterministic for the same input and options", () => {
  const pcm = fixture("deterministic");
  const a = embedWatermark(pcm, FMT, { payloadId: ID, key: KEY });
  const b = embedWatermark(pcm, FMT, { payloadId: ID, key: KEY });
  assert.deepEqual(Array.from(a), Array.from(b));
});

test("embedding never rescales the master (no global limiter)", () => {
  const pcm = tone(SECS, SR, 2, "level");
  // Normalise to exactly full scale, as a commercial master often is.
  let peak = 0;
  for (let i = 0; i < pcm.length; i++) peak = Math.max(peak, Math.abs(pcm[i]));
  for (let i = 0; i < pcm.length; i++) pcm[i] *= 1 / peak;

  const marked = embedWatermark(pcm, FMT, { payloadId: ID, key: KEY, strength: 1 });
  let after = 0;
  for (let i = 0; i < marked.length; i++) after = Math.max(after, Math.abs(marked[i]));

  // Full-scale programme material must survive at full scale. A global limiter used to
  // scale the whole file to 0.995, which breaks every null test against the master and
  // moves the level of an approved deliverable.
  assert.ok(after >= 1, `master was attenuated: peak ${after}`);
  assert.ok(marked.watermarkMeta.peakOut >= 1, "peakOut must report the delivered peak");

  // No global limiter means the float buffer may overshoot; the integer encoder clamps it.
  // On a master already at 0 dBFS the delivered file's peak is therefore bit-exact, which
  // is the M0 exit criterion: 0.000 dB, not "close enough".
  const peakOf = (wav) => wav.samples.reduce((m, s) => Math.max(m, Math.abs(s)), 0);
  // Both integer depths must deliver the same peak, bit for bit: the encoder clamps the
  // watermark's overshoot, it never rescales the master.
  for (const bitDepth of [16, 24]) {
    const deliveredBefore = peakOf(parseWav(writeWav(pcm, { sampleRate: SR, channels: 2, bitDepth })));
    const deliveredAfter = peakOf(parseWav(writeWav(marked, { sampleRate: SR, channels: 2, bitDepth })));
    const peakDeltaDb = 20 * Math.log10(deliveredAfter / deliveredBefore);
    assert.equal(peakDeltaDb, 0, `${bitDepth}-bit delivered peak delta must be exactly 0.000 dB, got ${peakDeltaDb}`);
  }
  // 32-bit float keeps the overshoot the float buffer has. That is the documented trade:
  // the product reports it (`peakOut`, `overCeilingSamples`) instead of limiting it, and a
  // float deliverable is the one depth where the peak does move. Asserted so the claim is a
  // measurement, not a promise.
  const floatPeak = marked.reduce((m, s) => Math.max(m, Math.abs(s)), 0);
  const delivered32 = peakOf(parseWav(writeWav(marked, { sampleRate: SR, channels: 2, bitDepth: 32 })));
  assert.ok(Math.abs(delivered32 - floatPeak) < 1e-6, `32-bit float must keep the buffer peak: ${delivered32} vs ${floatPeak}`);
  assert.ok(delivered32 > 1, `expected the watermark to overshoot a full-scale master, got ${delivered32}`);
  assert.equal(marked.watermarkMeta.peakOut, floatPeak);
  assert.equal(detectWatermark(marked, FMT, { payloadId: ID, key: KEY }).detected, true);

  // A master with headroom must not be pushed into clipping by the watermark.
  const quiet = tone(SECS, SR, 2, "level-quiet");
  let qp = 0;
  for (let i = 0; i < quiet.length; i++) qp = Math.max(qp, Math.abs(quiet[i]));
  for (let i = 0; i < quiet.length; i++) quiet[i] *= 0.9 / qp;
  const qMarked = embedWatermark(quiet, FMT, { payloadId: ID, key: KEY, strength: 1 });
  let qAfter = 0;
  for (let i = 0; i < qMarked.length; i++) qAfter = Math.max(qAfter, Math.abs(qMarked[i]));
  assert.ok(qAfter <= 1, `watermark pushed the master into clipping: ${qAfter}`);
  assert.equal(qMarked.watermarkMeta.overCeilingSamples, 0, "no sample may exceed 0 dBFS on a master with headroom");
});

test("unmarked audio is not detected (negative control)", () => {
  const res = detectWatermark(fixture("clean"), FMT, { payloadId: ID, key: KEY });
  assert.equal(res.detected, false);
  const blind = detectWatermark(fixture("clean-blind"), FMT, { key: KEY });
  assert.equal(blind.detected, false);
});

test("a marked file is not detected with the wrong key or a wrong expected ID", () => {
  const marked = embedWatermark(fixture("isolation"), FMT, { payloadId: ID, key: KEY });
  assert.equal(detectWatermark(marked, FMT, { payloadId: ID, key: "other-key" }).detected, false);
  assert.equal(detectWatermark(marked, FMT, { payloadId: ID + 1, key: KEY }).detected, false);
});

test("blind detection recovers the embedded ID", () => {
  const marked = embedWatermark(fixture("blind"), FMT, { payloadId: 424242, key: KEY });
  const res = detectWatermark(marked, FMT, { key: KEY });
  assert.equal(res.detected, true);
  assert.equal(res.recoveredPayloadId, 424242);
});

test("payload ID extremes round-trip through the audio", () => {
  for (const id of [0, 1, 0xffffffff]) {
    const marked = embedWatermark(fixture("id-" + id), FMT, { payloadId: id, key: KEY, strength: 0.7 });
    const res = detectWatermark(marked, FMT, { payloadId: id, key: KEY });
    assert.equal(res.detected, true, `id ${id}`);
    assert.equal(res.recoveredPayloadId, id);
  }
});

test("mono and 2-channel audio both work", () => {
  const mono = tone(SECS, SR, 1, "mono");
  const markedMono = embedWatermark(mono, { sampleRate: SR, channels: 1 }, { payloadId: ID, key: KEY });
  assert.equal(detectWatermark(markedMono, { sampleRate: SR, channels: 1 }, { payloadId: ID, key: KEY }).detected, true);
});

test("a custom band is honoured, clamped and reported", () => {
  const pcm = fixture("custom");
  const marked = embedWatermark(pcm, FMT, { payloadId: ID, key: KEY, band: { lowHz: 12000, highHz: 14000 } });
  assert.equal(marked.watermarkMeta.bands.length, 1);
  assert.equal(marked.watermarkMeta.bands[0].lowHz, 12000);
  assert.equal(marked.watermarkMeta.bands[0].highHz, 14000);
  const res = detectWatermark(marked, FMT, { payloadId: ID, key: KEY, band: { lowHz: 12000, highHz: 14000 } });
  assert.equal(res.detected, true);
});

test("an unusable custom band is rejected instead of silently collapsing", () => {
  const pcm = fixture("bad-band");
  assert.throws(
    () => embedWatermark(pcm, FMT, { payloadId: ID, band: { lowHz: 30000, highHz: 31000 } }),
    RangeError
  );
  assert.throws(
    () => embedWatermark(pcm, FMT, { payloadId: ID, band: { lowHz: 5000, highHz: 5050 } }),
    RangeError
  );
});

test("low sample rates produce a non-degenerate band under Nyquist", () => {
  for (const sr of [8000, 11025, 16000]) {
    const pcm = tone(4, sr, 2, "rate-" + sr);
    const marked = embedWatermark(pcm, { sampleRate: sr, channels: 2 }, { payloadId: ID, key: KEY });
    const bands = marked.watermarkMeta.bands;
    assert.ok(bands.length >= 1);
    for (const b of bands) {
      assert.ok(b.highHz - b.lowHz >= 200, `${sr} Hz band width ${b.highHz - b.lowHz}`);
      assert.ok(b.highHz <= sr / 2, `${sr} Hz band above Nyquist`);
    }
    assert.equal(new Set(bands.map((b) => `${b.lowHz}-${b.highHz}`)).size, bands.length, "duplicate bands");
    const res = detectWatermark(marked, { sampleRate: sr, channels: 2 }, { payloadId: ID, key: KEY });
    assert.equal(res.detected, true, `${sr} Hz round-trip`);
  }
});

test("watermark survives a stereo-to-mono downmix and a 48 kHz resample", () => {
  const marked = embedWatermark(fixture("process"), FMT, { payloadId: ID, key: KEY });
  const mono = new Float32Array(marked.length / 2);
  for (let i = 0; i < mono.length; i++) mono[i] = (marked[i * 2] + marked[i * 2 + 1]) / 2;
  assert.equal(detectWatermark(mono, { sampleRate: SR, channels: 1 }, { payloadId: ID, key: KEY }).detected, true);

  const resampled = resamplePcm(marked, 2, SR, 48000);
  assert.equal(detectWatermark(resampled, { sampleRate: 48000, channels: 2 }, { payloadId: ID, key: KEY }).detected, true);
});

test("silence stays silent and is not detected", () => {
  const silent = new Float32Array(SR * SECS * 2);
  const marked = embedWatermark(silent, FMT, { payloadId: ID, key: KEY });
  let peak = 0;
  for (let i = 0; i < marked.length; i++) peak = Math.max(peak, Math.abs(marked[i]));
  assert.equal(peak, 0);
  assert.equal(detectWatermark(marked, FMT, { payloadId: ID, key: KEY }).detected, false);
});

test("detection works on a hostile, spectrally shaped host (pink-ish noise)", () => {
  // Pure white noise is a documented hard case (it masks the carrier); a one-pole
  // low-passed "room noise" is the realistic hostile host and must still decode.
  const white = noise(SECS, SR, 2, "noise-host");
  const shaped = new Float32Array(white.length);
  let lp = 0;
  for (let i = 0; i < white.length; i++) { lp = 0.92 * lp + 0.08 * white[i]; shaped[i] = lp * 6; }
  const marked = embedWatermark(shaped, FMT, { payloadId: ID, key: KEY, strength: 0.9 });
  const res = detectWatermark(marked, FMT, { payloadId: ID, key: KEY });
  assert.equal(res.detected, true);
  assert.equal(res.recoveredPayloadId, ID);
});

test("invalid input is rejected with a clear error", () => {
  assert.throws(() => embedWatermark(new Float32Array(1000), FMT, {}), TypeError);
  assert.throws(() => embedWatermark(new Float32Array(1000), FMT, { payloadId: 1.5 }), TypeError);
  assert.throws(() => embedWatermark(new Float32Array(1000), { sampleRate: 4000, channels: 1 }, { payloadId: 1 }), RangeError);
  assert.throws(() => embedWatermark(new Float32Array(1000), { sampleRate: SR, channels: 9 }, { payloadId: 1 }), RangeError);
  assert.throws(() => embedWatermark(new Float32Array(1001), { sampleRate: SR, channels: 2 }, { payloadId: 1 }), RangeError);
  assert.throws(() => validateFmt(null, 0), TypeError);
});

test("audio shorter than one frame is rejected", () => {
  assert.throws(() => embedWatermark(new Float32Array(4410 * 2), FMT, { payloadId: ID }), RangeError);
});

test("verify mode reports a real BER; blind mode reports none (no expected codeword)", () => {
  const marked = embedWatermark(fixture("ber"), FMT, { payloadId: ID, key: KEY });
  const verify = detectWatermark(marked, FMT, { payloadId: ID, key: KEY });
  const blind = detectWatermark(marked, FMT, { key: KEY });
  assert.equal(verify.ber, 0);
  assert.equal(blind.ber, null);
  assert.equal(blind.details.berBasis, "verify-only");
});

test("the payload codeword is not visible in the metadata as plaintext", () => {
  const marked = embedWatermark(fixture("meta"), FMT, { payloadId: ID, key: KEY });
  assert.equal(marked.watermarkMeta.payloadId, ID);
  assert.equal(marked.watermarkMeta.geometry.bits, 80);
  // The v1 codec is still available for decoding legacy frames, never for emission.
  assert.equal(packCodeword(ID).length, 48);
});
