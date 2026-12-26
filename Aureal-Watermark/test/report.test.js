import test from "node:test";
import assert from "node:assert/strict";
import {
  embedWatermark,
  detectWatermark,
  generateForensicReport,
  verifyForensicReport,
  canonicalReportBody,
  formatForensicReportText,
  generateSigningKey,
  keyIdFor,
  evaluateDecision,
  REPORT_SCHEMA_VERSION,
} from "../src/index.js";
import { tone, wavBuffer } from "./helpers.js";

const SR = 44100;
const ID = 555444;
const KEY = "test-secret";
const FMT = { sampleRate: SR, channels: 2 };
const SIGNING_KEY = generateSigningKey();

function fixture() {
  const clean = tone(6, SR, 2, "report");
  const marked = embedWatermark(clean, FMT, { payloadId: ID, key: KEY });
  const res = detectWatermark(marked, FMT, { payloadId: ID, key: KEY });
  const report = generateForensicReport({
    detectionResult: res,
    audioBytes: wavBuffer(marked, SR, 2),
    audioMetadata: { durationSec: 6, sampleRate: SR, channels: 2, format: "PCM 16-bit" },
    filePath: "evidence.wav",
    expectedPayloadId: ID,
    recipient: "A&R / Zane",
    signingKey: SIGNING_KEY,
  });
  return { clean, marked, res, report };
}

test("report carries a versioned schema, hashes and the expected verdict", () => {
  const { report } = fixture();
  assert.equal(report.schemaVersion, REPORT_SCHEMA_VERSION);
  assert.equal(report.schemaVersion, "2.1.0");
  assert.equal(report.verification.status, "WATERMARK_ID_MATCH");
  assert.equal(report.verification.recoveredPayloadId, ID);
  assert.match(report.targetFile.hashes.sha256, /^[0-9a-f]{64}$/);
  assert.match(report.targetFile.hashes.sha512, /^[0-9a-f]{128}$/);
  assert.equal(report.targetFile.sizeBytes, wavBuffer(tone(6, SR, 2, "report"), SR, 2).length);
  assert.equal(report.signature.algorithm, "Ed25519");
  assert.equal(report.signature.canonicalization, "sorted-keys-json-v1");
  assert.equal(report.signature.keyId, SIGNING_KEY.keyId);
  assert.equal(report.subject.recipient, "A&R / Zane");
  assert.equal(report.timestamp.authority, null);
});

test("schema 2.1.0 carries the decision and the verdict re-derives from the report", () => {
  const { report, res } = fixture();
  assert.ok(report.decision, "report.decision must be present in schema 2.1.0");
  assert.equal(report.decision.mode, "verify");
  assert.equal(report.decision.statistic, "z");
  assert.equal(report.decision.score, res.decision.score);
  assert.deepEqual(report.decision.scoreCi95, res.decision.scoreCi95);
  assert.equal(report.decision.threshold, res.decision.threshold);
  assert.equal(report.decision.pValue, res.decision.pValue);
  assert.equal(report.decision.alpha, res.decision.alpha);
  assert.equal(report.decision.accepted, true);
  assert.equal(evaluateDecision(report.decision), report.verification.detected);

  const roundTripped = JSON.parse(JSON.stringify(report));
  assert.equal(evaluateDecision(roundTripped.decision), true, "a third party must be able to re-check the JSON");
});

test("a blind detection between the old 0.75 line and the calibrated gate is WATERMARK_DETECTED", () => {
  // The M5 blind gate is z = 19 (confidence 0.5926); the report used to demand 0.75
  // (z >= 23.25) and label accepted detections in between as UNCERTAIN.
  const report = generateForensicReport({
    detectionResult: {
      detected: true,
      confidence: 0.62,
      recoveredPayloadId: null,
      crcOk: true,
      ber: null,
      decision: {
        mode: "blind",
        statistic: "z",
        score: 20.1,
        scoreCi95: [12.36, 27.84],
        threshold: 19,
        pValue: 1e-7,
        alpha: 3.32e-7,
        crcOk: true,
        idMatches: true,
        accepted: true,
      },
    },
    audioBytes: Buffer.alloc(16),
    signingKey: SIGNING_KEY,
  });
  assert.equal(report.verification.status, "WATERMARK_DETECTED");
  assert.equal(report.decision.accepted, true);
  assert.equal(evaluateDecision(report.decision), true);
});

test("the private key never appears in the report", () => {
  const { report } = fixture();
  const json = JSON.stringify(report);
  assert.ok(!json.includes(SIGNING_KEY.privateKey), "report leaked the private key");
  assert.ok(json.includes(SIGNING_KEY.publicKey), "report should carry the public key");
  assert.equal(keyIdFor(report.signature.publicKey), report.signature.keyId);
});

test("verification needs no secret; pinning proves which key signed it", () => {
  const { report } = fixture();
  const unpinned = verifyForensicReport(report);
  assert.equal(unpinned.valid, true);
  assert.equal(unpinned.pinned, false);

  const pinned = verifyForensicReport(report, { publicKey: SIGNING_KEY.publicKey });
  assert.equal(pinned.valid, true);
  assert.equal(pinned.pinned, true);

  const other = generateSigningKey();
  const wrongPin = verifyForensicReport(report, { publicKey: other.publicKey });
  assert.equal(wrongPin.valid, false);
  assert.match(wrongPin.reason, /pinned/);
});

test("verification survives a JSON round-trip (third-party use)", () => {
  const { report } = fixture();
  const roundTripped = JSON.parse(JSON.stringify(report));
  assert.equal(verifyForensicReport(roundTripped).valid, true);
});

test("editing any of 20 fields breaks the signature", () => {
  const { report } = fixture();
  const tamperers = [
    (r) => { r.verification.recoveredPayloadId = 999999; },
    (r) => { r.verification.detected = false; },
    (r) => { r.verification.status = "PAYLOAD_MISMATCH"; },
    (r) => { r.verification.confidence = 0.12; },
    (r) => { r.verification.ber = 0.5; },
    (r) => { r.verification.crcOk = false; },
    (r) => { r.targetFile.hashes.sha256 = "0".repeat(64); },
    (r) => { r.targetFile.hashes.sha512 = "0".repeat(128); },
    (r) => { r.targetFile.sizeBytes += 1; },
    (r) => { r.targetFile.path = "other.wav"; },
    (r) => { r.forensicMetrics.zScore = 4321; },
    (r) => { r.forensicMetrics.ebN0Db = 99; },
    (r) => { r.forensicMetrics.carrierBand.lowHz = 1; },
    (r) => { r.audioProperties.durationSec = 1; },
    (r) => { r.audioProperties.sampleRate = 8000; },
    (r) => { r.generatedAt = "2000-01-01T00:00:00.000Z"; },
    (r) => { r.subject.recipient = "someone else"; },
    (r) => { r.subject.payloadId = 1; },
    (r) => { r.engine.version = "9.9.9"; },
    (r) => { r.interpretation.note = "ownership proven"; },
  ];
  let broken = 0;
  for (const tamper of tamperers) {
    const forged = JSON.parse(JSON.stringify(report));
    tamper(forged);
    if (verifyForensicReport(forged).valid === false) broken++;
  }
  assert.equal(broken, tamperers.length, `only ${broken}/${tamperers.length} tampered reports were rejected`);
});

test("a report without a signature, or with a legacy HMAC seal, is rejected", () => {
  const { report } = fixture();
  const noSeal = JSON.parse(JSON.stringify(report));
  delete noSeal.signature;
  assert.equal(verifyForensicReport(noSeal).valid, false);

  const legacy = JSON.parse(JSON.stringify(report));
  legacy.signature.algorithm = "HMAC-SHA256";
  const res = verifyForensicReport(legacy);
  assert.equal(res.valid, false);
  assert.match(res.reason, /HMAC|unsupported/i);

  // A substituted public key (re-signed body with an attacker key, old keyId kept).
  const forged = JSON.parse(JSON.stringify(report));
  const attacker = generateSigningKey();
  forged.signature.publicKey = attacker.publicKey;
  assert.equal(verifyForensicReport(forged).valid, false);

  assert.equal(verifyForensicReport(null).valid, false);
  assert.equal(verifyForensicReport("nope").valid, false);
});

test("verification never reads the system clock", () => {
  const { report } = fixture();
  const realNow = Date.now;
  Date.now = () => { throw new Error("verification consulted the clock"); };
  try {
    assert.equal(verifyForensicReport(report).valid, true);
  } finally {
    Date.now = realNow;
  }
});

test("the canonical body is stable regardless of property order", () => {
  const { report } = fixture();
  const reordered = {};
  for (const key of Object.keys(report).reverse()) reordered[key] = report[key];
  assert.equal(canonicalReportBody(reordered), canonicalReportBody(report));
});

test("an unmarked file yields NO_WATERMARK_FOUND and is still signed", () => {
  const clean = tone(6, SR, 2, "clean-report");
  const res = detectWatermark(clean, FMT, { payloadId: ID, key: KEY });
  const report = generateForensicReport({
    detectionResult: res,
    audioBytes: wavBuffer(clean, SR, 2),
    expectedPayloadId: ID,
    signingKey: SIGNING_KEY,
  });
  assert.equal(report.verification.status, "NO_WATERMARK_FOUND");
  assert.equal(report.verification.detected, false);
  assert.equal(report.decision.accepted, false);
  assert.equal(evaluateDecision(report.decision), false);
  assert.equal(verifyForensicReport(report).valid, true);
});

test("two tenants' reports cannot be confused", () => {
  const a = generateSigningKey();
  const b = generateSigningKey();
  assert.notEqual(a.keyId, b.keyId);
  const res = detectWatermark(tone(4, SR, 2, "tenant"), FMT, { payloadId: 5, key: KEY });
  const ra = generateForensicReport({ detectionResult: res, audioBytes: Buffer.alloc(16), signingKey: a });
  const rb = generateForensicReport({ detectionResult: res, audioBytes: Buffer.alloc(16), signingKey: b });
  assert.notEqual(ra.signature.keyId, rb.signature.keyId);
  assert.equal(verifyForensicReport(ra, { publicKey: b.publicKey }).valid, false);
  assert.equal(verifyForensicReport(rb, { publicKey: b.publicKey }).valid, true);
});

test("the text certificate names the signature and how to verify it", () => {
  const { report } = fixture();
  const text = formatForensicReportText(report);
  assert.match(text, /REPORT SIGNATURE \(Ed25519/);
  assert.match(text, /Decision\s+: ACCEPTED/);
  assert.match(text, /Key ID/);
  assert.match(text, /verify-report/);
  assert.match(text, /not proof of authorship/i);
});

test("generateForensicReport requires a detection result", () => {
  assert.throws(() => generateForensicReport({ audioBytes: Buffer.alloc(0) }), /detectionResult/);
});
