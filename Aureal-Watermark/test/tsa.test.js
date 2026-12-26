import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  TSA_PRESETS,
  resolveTsaUrl,
  buildTimeStampReq,
  parseTimeStampResp,
  verifyTimeStampToken,
  generateSigningKey,
  generateTimestampedForensicReport,
  verifyForensicReport,
  canonicalReportBody,
  formatForensicReportText,
} from "../src/index.js";

function derLen(len) {
  if (len < 0x80) return Buffer.from([len]);
  const bytes = [];
  let n = len;
  while (n > 0) {
    bytes.unshift(n & 0xff);
    n >>>= 8;
  }
  return Buffer.from([0x80 | bytes.length, ...bytes]);
}

function der(tag, body) {
  const b = Buffer.isBuffer(body) ? body : Buffer.from(body);
  return Buffer.concat([Buffer.from([tag]), derLen(b.length), b]);
}

// Build a synthetic DER TimeStampResp whose TSTInfo embeds the SHA-256 digest from the request.
function mockTsaResponseFor(reqDer, genTimeStr = "20261201144500Z") {
  // Locate the 32-byte OCTET STRING inside TimeStampReq -> messageImprint
  const sha256Oid = Buffer.from([0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01]);
  const idx = reqDer.indexOf(sha256Oid);
  assert.ok(idx >= 0, "request must carry SHA-256 OID");
  // After sha256Oid + NULL (05 00), next TLV is OCTET STRING (04 20 <32 bytes>)
  const digestStart = idx + sha256Oid.length + 2 + 2;
  const digest = reqDer.subarray(digestStart, digestStart + 32);

  const algId = der(0x30, Buffer.concat([sha256Oid, Buffer.from([0x05, 0x00])]));
  const messageImprint = der(0x30, Buffer.concat([algId, der(0x04, digest)]));
  const policyOid = Buffer.from([0x06, 0x04, 0x2a, 0x03, 0x04, 0x01]); // 1.2.3.4.1
  const tstInfo = der(
    0x30,
    Buffer.concat([
      der(0x02, Buffer.from([0x01])), // version 1
      policyOid,
      messageImprint,
      der(0x02, Buffer.from([0x01])), // serialNumber 1
      der(0x18, Buffer.from(genTimeStr, "ascii")), // GeneralizedTime
    ])
  );
  // OID_TST_INFO: 1.2.840.113549.1.9.16.1.4
  const tstInfoOid = Buffer.from([0x06, 0x0b, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x10, 0x01, 0x04]);
  const encapContentInfo = der(0x30, Buffer.concat([tstInfoOid, der(0xa0, der(0x04, tstInfo))]));
  const signedData = der(
    0x30,
    Buffer.concat([der(0x02, Buffer.from([0x03])), der(0x31, Buffer.alloc(0)), encapContentInfo])
  );
  // OID_SIGNED_DATA: 1.2.840.113549.1.7.2
  const signedDataOid = Buffer.from([0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02]);
  const contentInfo = der(0x30, Buffer.concat([signedDataOid, der(0xa0, signedData)]));
  const pkiStatusInfo = der(0x30, der(0x02, Buffer.from([0x00])));
  return der(0x30, Buffer.concat([pkiStatusInfo, contentInfo]));
}

function sampleDetection() {
  return {
    detected: true,
    confidence: 0.92,
    ber: 0,
    recoveredPayloadId: 123456,
    crcOk: true,
    reps: 10,
    ebN0Db: 14.2,
    sqnrDb: 24.2,
    decision: {
      mode: "verify",
      statistic: "z",
      score: 28,
      scoreCi95: [26.04, 29.96],
      threshold: 12.45,
      pValue: 1e-12,
      alpha: 1e-10,
      crcOk: true,
      idMatches: true,
      accepted: true,
    },
    details: {
      z: 28,
      sampleRate: 44100,
      channels: 2,
      bandUsed: { lowHz: 17000, highHz: 19500 },
      syncMethod: "preamble",
      resyncShiftSamples: 0,
    },
  };
}

test("resolveTsaUrl resolves presets, validates protocols, and handles empty input", () => {
  assert.equal(resolveTsaUrl(null), null);
  assert.equal(resolveTsaUrl(""), null);
  assert.equal(resolveTsaUrl("digicert"), `${TSA_PRESETS.digicert}/`);
  assert.equal(resolveTsaUrl("freetsa"), TSA_PRESETS.freetsa);
  assert.equal(resolveTsaUrl("https://tsa.example.com/tsr"), "https://tsa.example.com/tsr");
  assert.throws(() => resolveTsaUrl("ftp://tsa.example.com"), RangeError);
  assert.throws(() => resolveTsaUrl("not-a-url"), RangeError);
});

test("buildTimeStampReq and parseTimeStampResp round-trip SHA-256 digest and genTime", () => {
  const digest = createHash("sha256").update("aureal-tsa-test").digest("hex");
  const reqDer = buildTimeStampReq(digest);
  const respDer = mockTsaResponseFor(reqDer, "20261201144500Z");
  const parsed = parseTimeStampResp(respDer);

  assert.equal(parsed.messageImprintHex, digest);
  assert.equal(parsed.genTime, "2026-12-01T14:45:00Z");
  assert.equal(verifyTimeStampToken(parsed.tokenBase64, digest).valid, true);
  assert.equal(verifyTimeStampToken(parsed.tokenBase64, "0".repeat(64)).valid, false);
});

test("generateTimestampedForensicReport attaches a verifiable RFC 3161 token without breaking Ed25519", async () => {
  const key = generateSigningKey();
  const report = await generateTimestampedForensicReport({
    detectionResult: sampleDetection(),
    audioBytes: Buffer.from("audio-bytes"),
    expectedPayloadId: 123456,
    signingKey: key,
    tsa: "freetsa",
    tsaFetch: async (_url, init) => {
      const respDer = mockTsaResponseFor(Buffer.from(init.body), "20261201144530Z");
      return new Response(respDer, { status: 200 });
    },
  });

  assert.equal(report.timestamp.authority, TSA_PRESETS.freetsa);
  assert.equal(report.signature.tsa.authority, TSA_PRESETS.freetsa);
  assert.equal(report.signature.tsa.genTime, "2026-12-01T14:45:30Z");

  const expectedBodyHash = createHash("sha256").update(canonicalReportBody(report), "utf8").digest("hex");
  assert.equal(report.signature.tsa.imprintSha256, expectedBodyHash);

  const verified = verifyForensicReport(report, { publicKey: key.publicKey, keyId: key.keyId });
  assert.equal(verified.valid, true);
  assert.deepEqual(verified.tsa, { authority: TSA_PRESETS.freetsa, genTime: "2026-12-01T14:45:30Z" });

  const text = formatForensicReportText(report);
  assert.match(text, /Authority\s+:\s+https:\/\/freetsa\.org\/tsr/);
  assert.match(text, /TSA Time\s+:\s+2026-12-01T14:45:30Z/);

  // Tampering with the TSA token or stripping it must fail verification.
  const tampered = structuredClone(report);
  tampered.signature.tsa.token = Buffer.from("corrupted").toString("base64");
  assert.equal(verifyForensicReport(tampered).valid, false);

  const stripped = structuredClone(report);
  delete stripped.signature.tsa;
  assert.equal(verifyForensicReport(stripped).valid, false);
});
