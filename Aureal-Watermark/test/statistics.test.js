// M5 — statistical integrity.
//
// These tests pin the blind decision to a null model instead of a statistic that is
// positive by construction, and pin the two places where the old detector could name
// a recipient without evidence: the CRC repair sweep and a two-copy average.

import test from "node:test";
import assert from "node:assert/strict";
import {
  embedWatermark,
  detectWatermark,
  packCodeword,
  evaluateDecision,
  makeDecision,
  generateForensicReport,
  generateSigningKey,
} from "../src/index.js";
import { BLIND_NULL_SD, BLIND_Z_THRESHOLD } from "../src/detect.js";
import { deriveGeometry, buildTemplate, resolveBand } from "../src/signal.js";
import { tone, noise } from "./helpers.js";

const SR = 44100;
const KEY = "m5-key";
const ID = 424242;
const FMT = { sampleRate: SR, channels: 1 };

test("unmarked audio is scored against the null, not against the decisions themselves", () => {
  const clean = tone(3, SR, 1, "m5-unmarked");
  const res = detectWatermark(clean, FMT, { key: KEY });

  assert.equal(res.detected, false);
  assert.equal(res.recoveredPayloadId, null);
  assert.equal(res.details.mode, "blind");
  assert.equal(res.decision.statistic, "z");
  assert.ok(Number.isFinite(res.details.z));
  assert.equal(res.decision.threshold, BLIND_Z_THRESHOLD);
  assert.ok(
    res.details.z < res.decision.threshold,
    `z ${res.details.z} must sit below ${res.decision.threshold}`
  );
  // The old statistic compared the hard decisions to themselves and sat near 11.8 on
  // pure noise; it is still reported, which is exactly why it cannot be the gate.
  assert.ok(res.details.z > 5, `matched-filter z was ${res.details.z}`);
});

test("a marked file clears the blind threshold with a p-value and an interval", () => {
  const host = tone(3, SR, 1, "m5-marked");
  const marked = embedWatermark(host, FMT, { payloadId: ID, key: KEY });
  const res = detectWatermark(marked, FMT, { key: KEY });

  assert.equal(res.detected, true);
  assert.equal(res.recoveredPayloadId, ID);
  const d = res.decision;
  assert.equal(d.statistic, "z");
  assert.ok(d.score >= d.threshold);
  assert.ok(d.pValue > 0 && d.pValue <= 1);
  assert.ok(d.pValue <= d.alpha, `p ${d.pValue} must be <= alpha ${d.alpha}`);
  // The blind acceptance level is the measured null's tail at the gate, not the
  // Gaussian tail: the budget stated in docs/evidence/FALSE-ACCEPT.md is this number.
  assert.ok(d.alpha <= 1e-6, `alpha ${d.alpha} must meet the stated budget`);
  assert.ok(d.scoreCi95[0] <= d.score && d.score <= d.scoreCi95[1]);
  assert.ok(Number.isFinite(d.scoreCi95[0]) && Number.isFinite(d.scoreCi95[1]));
  // Blind z is not unit-variance: its null SD was measured at 3.947, so a ±1.96
  // interval was too narrow by that factor.
  const width = d.scoreCi95[1] - d.scoreCi95[0];
  assert.ok(
    Math.abs(width - 2 * 1.96 * BLIND_NULL_SD) < 0.001,
    `blind interval width ${width} must use the measured null SD ${BLIND_NULL_SD}`
  );
});

test("a score just below the threshold is not rounded up into acceptance", () => {
  const decision = makeDecision({
    mode: "blind",
    statistic: "z",
    score: 18.9996,
    threshold: 19,
    scoreCi95: [10, 28],
    pValue: 1e-6,
    alpha: 1e-6,
    crcOk: true,
    idMatches: true,
  });
  assert.equal(decision.score, 18.9996, "the stored score must keep enough precision to re-derive the verdict");
  assert.equal(decision.accepted, false);
  assert.equal(evaluateDecision(decision), false);
});

test("the decision can be re-derived from the report alone", () => {
  const cases = [
    { pcm: tone(3, SR, 1, "m5-repro-clean"), opts: { key: KEY }, expected: false },
    {
      pcm: embedWatermark(tone(3, SR, 1, "m5-repro-marked"), FMT, { payloadId: ID, key: KEY }),
      opts: { key: KEY },
      expected: true,
    },
    {
      pcm: embedWatermark(tone(3, SR, 1, "m5-repro-wrongkey"), FMT, { payloadId: ID, key: KEY }),
      opts: { payloadId: ID + 1, key: KEY },
      expected: false,
    },
  ];
  const signingKey = generateSigningKey();
  for (const c of cases) {
    const res = detectWatermark(c.pcm, FMT, c.opts);
    assert.equal(res.detected, c.expected);
    assert.equal(evaluateDecision(res.decision), res.detected);
    assert.equal(res.decision.accepted, res.detected);

    // The claim is about the report, not the detector's return object: schema 2.1.0
    // must carry `decision` so a reader can re-derive the verdict from the document.
    const report = generateForensicReport({
      detectionResult: res,
      audioBytes: Buffer.alloc(16),
      signingKey,
    });
    assert.ok(report.decision, "report.decision is missing");
    assert.equal(evaluateDecision(report.decision), c.expected);
    assert.equal(report.decision.accepted, c.expected);
    assert.equal(report.decision.score, res.decision.score);
  }
});

test("blind mode reports no BER; verify mode still reports a real one", () => {
  const host = tone(3, SR, 1, "m5-ber");
  const marked = embedWatermark(host, FMT, { payloadId: ID, key: KEY });
  const blind = detectWatermark(marked, FMT, { key: KEY });
  const verify = detectWatermark(marked, FMT, { payloadId: ID, key: KEY });

  assert.equal(blind.ber, null);
  assert.equal(blind.details.berBasis, "verify-only");
  assert.equal(typeof verify.ber, "number");
  assert.ok(verify.ber >= 0 && verify.ber <= 1);
});

test("CRC-guided repair is verify-only: one flipped v1 symbol is repaired, not blind-accepted", () => {
  // A v1 frame built from the production primitives: packCodeword, the 48-symbol
  // geometry and the keyed template. The v1 emitter is gone by design (M4), so the
  // test builds the signal it needs instead of freezing another audio fixture.
  const n = 4 * SR;
  const geometry = deriveGeometry(SR, n, { bits: 48 });
  const band = resolveBand("high", SR);
  const { template } = buildTemplate({ key: "flip-key", sampleRate: SR, geometry, band });
  const codeword = packCodeword(305419896);
  const AMP = 0.01;
  const pcm = new Float32Array(n);
  for (let r = 0; r < geometry.reps; r++) {
    const base = r * geometry.frameLen;
    for (let b = 0; b < 48; b++) {
      for (let i = 0; i < geometry.slotLen; i++) {
        pcm[base + b * geometry.slotLen + i] +=
          AMP * codeword[b] * template[b * geometry.slotLen + i];
      }
    }
  }

  const BAD = 7;
  const corrupted = Float32Array.from(pcm);
  for (let r = 0; r < geometry.reps; r++) {
    const base = r * geometry.frameLen;
    for (let i = 0; i < geometry.slotLen; i++) {
      corrupted[base + BAD * geometry.slotLen + i] -=
        2 * AMP * codeword[BAD] * template[BAD * geometry.slotLen + i];
    }
  }

  const verify = detectWatermark(corrupted, FMT, { payloadId: 305419896, key: "flip-key" });
  assert.equal(verify.detected, true);
  assert.deepEqual(verify.details.bitsCorrected, [BAD]);

  const blind = detectWatermark(corrupted, FMT, { key: "flip-key" });
  assert.equal(blind.crcOk, false, "blind mode must not brute-force the CRC");
  assert.equal(blind.detected, false);
  assert.equal(blind.recoveredPayloadId, null);
});

test("a two-copy average does not name a recipient", () => {
  const host = tone(3, SR, 1, "m5-two-copy");
  const a = embedWatermark(host, FMT, { payloadId: 111111, key: KEY });
  const b = embedWatermark(host, FMT, { payloadId: 222222, key: KEY });
  const avg = new Float32Array(a.length);
  for (let i = 0; i < a.length; i++) avg[i] = (a[i] + b[i]) / 2;

  const res = detectWatermark(avg, FMT, { key: KEY });
  assert.equal(res.detected, false, "two averaged marks must not decode to a third recipient");
  assert.equal(res.recoveredPayloadId, null);
  assert.equal(res.crcOk, false);
});

test("unmarked synthetic items across rates stay below the calibrated threshold", () => {
  const rates = [8000, 16000, 44100, 48000];
  for (const rate of rates) {
    const channels = rate === 16000 ? 2 : 1;
    for (const pcm of [
      tone(2.5, rate, channels, `m5-null-tone-${rate}`),
      noise(2.5, rate, channels, `m5-null-noise-${rate}`),
    ]) {
      const res = detectWatermark(pcm, { sampleRate: rate, channels }, { key: "m5-calibration-key" });
      assert.equal(res.detected, false, `${rate} Hz unmarked must not detect`);
      assert.ok(
        res.decision.score < res.decision.threshold,
        `${rate} Hz score ${res.decision.score} vs threshold ${res.decision.threshold}`
      );
    }
  }
});
