// src/report.js — forensic detection report, schema 2.1.0.
//
// 2.1.0 (M5): adds `decision` (score, interval, p-value, alpha) and makes
// `verification.ber` nullable — blind mode has no expected codeword and reports null
// instead of the 0 that read like a perfect match. Signature format is unchanged.
//
// Schema 2 replaces the shared-secret HMAC seal (which was forgeable with the
// public default secret) with an Ed25519 public-key signature. The report embeds
// the public key and its key ID, so a third party can verify it with no secret.
// Pinning the key against one the verifier obtained separately is what turns
// "internally consistent" into "produced by the key I trust".
//
// Signed: the entire report body (sections 1-6 below), canonically serialised.
// Not proven by the signature: authorship, ownership, custody before signing, or
// the correctness of the local clock. See `interpretation` and `timestamp`.

import { createHash } from "node:crypto";
import { evaluateDecision } from "./decision.js";
import { keyIdFor, loadOrCreateInstallationKey, signBytes, verifyBytes, SIGNING_ALGORITHM } from "./signing.js";
import { resolveTsaUrl, requestTsaTimestamp, verifyTimeStampToken } from "./tsa.js";

export const REPORT_SCHEMA_VERSION = "2.1.0";
export const ENGINE_NAME = "Aureal Watermark DSP Engine";
export const ENGINE_VERSION = "0.2.8";

const CANONICALIZATION = "sorted-keys-json-v1";

/**
 * Deterministic deep serialisation: object keys are sorted recursively and
 * `undefined` values are dropped, so the same report always produces the same
 * bytes regardless of property insertion order or JSON round-tripping.
 */
function canonicalize(value) {
  if (Array.isArray(value)) return value.map(canonicalize);
  if (value && typeof value === "object") {
    const out = {};
    for (const key of Object.keys(value).sort()) {
      if (value[key] === undefined) continue;
      out[key] = canonicalize(value[key]);
    }
    return out;
  }
  return value;
}

/**
 * Copy the detection decision into the report, re-deriving `accepted` from the stored
 * fields so a reader can check the verdict with `evaluateDecision(report.decision)`.
 * Returns null for a detection result that predates schema 2.1.0.
 */
function reportableDecision(detectionResult) {
  const d = detectionResult?.decision;
  if (!d || typeof d !== "object") return null;
  const pair = Array.isArray(d.scoreCi95) ? d.scoreCi95 : [];
  const decision = {
    mode: d.mode ?? null,
    statistic: d.statistic ?? null,
    score: d.score ?? null,
    scoreCi95: [pair[0] ?? null, pair[1] ?? null],
    threshold: d.threshold ?? null,
    pValue: d.pValue ?? null,
    alpha: d.alpha ?? null,
    crcOk: Boolean(d.crcOk),
    idMatches: Boolean(d.idMatches),
    accepted: false,
  };
  if (!Number.isFinite(decision.score) || !Number.isFinite(decision.threshold)) return null;
  decision.accepted = evaluateDecision(decision);
  return decision;
}

/** Canonical JSON string of a report body (everything except `signature`). */
export function canonicalReportBody(report) {
  const { signature, ...body } = report || {};
  void signature;
  return JSON.stringify(canonicalize(body));
}

/**
 * Generate a structured detection report and sign it with Ed25519.
 *
 * @param {object} params
 * @param {object} params.detectionResult Result returned by detectWatermark()
 * @param {Buffer|Uint8Array} params.audioBytes Raw file bytes of the analyzed audio
 * @param {object} [params.audioMetadata] Audio format metadata
 * @param {string} [params.filePath] Optional path of analyzed file
 * @param {number} [params.expectedPayloadId] Optional expected payload ID
 * @param {string} [params.recipient] Optional recipient name recorded in `subject`
 * @param {object} [params.signingKey] Key from signing.js. Defaults to this installation's key.
 */
export function generateForensicReport({
  detectionResult,
  audioBytes,
  audioMetadata = {},
  filePath = "input.wav",
  expectedPayloadId = null,
  recipient = null,
  signingKey,
  tsaAuthority = null,
}) {
  if (!detectionResult) {
    throw new Error("generateForensicReport requires a valid detectionResult object");
  }

  const key = signingKey ?? loadOrCreateInstallationKey();
  if (!key || typeof key.privateKey !== "string" || typeof key.publicKey !== "string") {
    throw new Error("generateForensicReport requires an Ed25519 signing key (see src/signing.js)");
  }

  const buf = Buffer.isBuffer(audioBytes) ? audioBytes : Buffer.from(audioBytes || []);
  const sha256 = createHash("sha256").update(buf).digest("hex");
  const sha512 = createHash("sha512").update(buf).digest("hex");

  const detected = Boolean(detectionResult.detected);
  const recoveredId = detectionResult.recoveredPayloadId !== undefined ? detectionResult.recoveredPayloadId : null;
  const expectedId = expectedPayloadId !== null && expectedPayloadId !== undefined ? Number(expectedPayloadId) : null;
  const decision = reportableDecision(detectionResult);

  let status = "NO_WATERMARK_FOUND";
  let payloadMatch = null;

  if (detected && expectedId !== null) {
    if (recoveredId === expectedId) {
      status = "WATERMARK_ID_MATCH";
      payloadMatch = true;
    } else {
      status = "PAYLOAD_MISMATCH";
      payloadMatch = false;
    }
  } else if (detected) {
    // Use the calibrated decision, not the confidence display value. Blind mode's gate
    // is z = 19 (confidence 0.5926), so a 0.75 confidence line labelled detections
    // between z 19 and 23.25 as UNCERTAIN even though the detector accepted them (M7 audit).
    const accepted = decision ? decision.accepted : detectionResult.confidence >= 0.75;
    status = accepted && detectionResult.crcOk !== false
      ? "WATERMARK_DETECTED"
      : "DETECTION_UNCERTAIN";
  }

  const details = detectionResult.details || {};
  const bandUsed = details.bandUsed || null;
  const generatedAt = new Date().toISOString();

  const report = {
    schemaVersion: REPORT_SCHEMA_VERSION,
    generatedAt,
    engine: {
      name: ENGINE_NAME,
      version: ENGINE_VERSION,
    },
    subject: {
      payloadId: recoveredId,
      expectedPayloadId: expectedId,
      recipient: recipient ?? null,
      keyId: key.keyId,
    },
    targetFile: {
      path: filePath,
      sizeBytes: buf.length,
      hashes: { sha256, sha512 },
    },
    audioProperties: {
      durationSec: audioMetadata.durationSec ?? detectionResult.durationSec ?? null,
      sampleRate: audioMetadata.sampleRate ?? details.sampleRate ?? null,
      channels: audioMetadata.channels ?? details.channels ?? null,
      format: audioMetadata.format ?? detectionResult.format ?? "unknown",
    },
    verification: {
      status,
      detected,
      recoveredPayloadId: recoveredId,
      expectedPayloadId: expectedId,
      payloadMatch,
      confidence: Number(Number(detectionResult.confidence ?? 0).toFixed(4)),
      // BER needs an expected codeword; blind detections report null instead of a 0
      // that reads like a perfect match (M5).
      ber:
        detectionResult.ber === null || detectionResult.ber === undefined
          ? null
          : Number(Number(detectionResult.ber).toFixed(4)),
      crcOk: Boolean(detectionResult.crcOk),
    },
    // Schema 2.1.0: the decision travels with the report, so the verdict can be
    // re-derived from the document alone (M5; audit found it was never written).
    decision,
    forensicMetrics: {
      ebN0Db: detectionResult.ebN0Db !== undefined ? Number(Number(detectionResult.ebN0Db).toFixed(2)) : null,
      sqnrDb: detectionResult.sqnrDb !== undefined ? Number(Number(detectionResult.sqnrDb).toFixed(2)) : null,
      zScore: details.z !== undefined ? Number(Number(details.z).toFixed(2)) : null,
      repsDetected: detectionResult.reps ?? null,
      carrierBand: bandUsed ? {
        lowHz: bandUsed.lowHz,
        highHz: bandUsed.highHz,
        centerHz: bandUsed.centerHz ?? Math.round((bandUsed.lowHz + bandUsed.highHz) / 2),
      } : null,
      syncMethod: details.syncMethod ?? "unknown",
      resyncShiftSamples: details.resyncShiftSamples ?? 0,
    },
    timestamp: {
      value: generatedAt,
      authority: tsaAuthority,
      note: tsaAuthority
        ? "RFC 3161 timestamp authority token attached in signature.tsa."
        : "Self-asserted local clock. No RFC 3161 timestamp authority is configured; a TSA token, when added, will appear here.",
    },
    interpretation: {
      note: "A watermark match is not proof of authorship, ownership, identity, creation time, or chain of custody.",
      methodology:
        "Direct-sequence spread-spectrum (DSSS) pseudo-random phase modulation with cyclic modulo integration and matched filter rake receiver.",
    },
  };

  report.signature = {
    algorithm: SIGNING_ALGORITHM,
    canonicalization: CANONICALIZATION,
    covers: "entire report body except this signature object",
    keyId: key.keyId,
    publicKey: key.publicKey,
    seal: signBytes(canonicalReportBody(report), key.privateKey),
  };

  return report;
}

/**
 * Generate a signed forensic report and, when `tsa` is set, attach an RFC 3161
 * TimeStampToken over the canonical report body SHA-256.
 */
export async function generateTimestampedForensicReport(params) {
  const authority = resolveTsaUrl(params?.tsa);
  if (!authority) {
    return generateForensicReport(params);
  }
  const report = generateForensicReport({ ...params, tsaAuthority: authority });
  const tsa = await requestTsaTimestamp(canonicalReportBody(report), {
    tsa: authority,
    timeoutMs: params.tsaTimeoutMs,
    fetchImpl: params.tsaFetch,
  });
  report.signature.tsa = tsa;
  return report;
}

/**
 * Verify a report's Ed25519 signature.
 *
 * @param {object} report Parsed report (e.g. from JSON)
 * @param {{publicKey?:string, keyId?:string}} [opts] Pin the key that must have signed it.
 * @returns {{valid:boolean, reason:string, keyId?:string, pinned:boolean}}
 */
export function verifyForensicReport(report, opts = {}) {
  if (!report || typeof report !== "object") {
    return { valid: false, reason: "report is not an object", pinned: false };
  }
  const sig = report.signature;
  if (!sig || typeof sig !== "object" || typeof sig.seal !== "string") {
    return { valid: false, reason: "report has no signature", pinned: false };
  }
  if (sig.algorithm !== SIGNING_ALGORITHM) {
    return {
      valid: false,
      reason: `unsupported signature algorithm '${sig.algorithm ?? "none"}' (schema ${report.schemaVersion ?? "unknown"}); HMAC-sealed reports are not accepted by schema 2`,
      pinned: false,
    };
  }
  if (sig.canonicalization !== CANONICALIZATION) {
    return {
      valid: false,
      reason: `unsupported canonicalisation '${sig.canonicalization ?? "none"}'`,
      pinned: false,
    };
  }
  if (typeof sig.publicKey !== "string" || typeof sig.keyId !== "string") {
    return { valid: false, reason: "signature block is missing the key ID or public key", pinned: false };
  }
  if (keyIdFor(sig.publicKey) !== sig.keyId) {
    return { valid: false, reason: "the embedded public key does not hash to the stated key ID", pinned: false };
  }

  const checkTsa = (bodyStr) => {
    const declaredAuthority = report.timestamp?.authority ?? null;
    if (declaredAuthority && !sig.tsa) {
      return { valid: false, reason: "report declares a timestamp authority but carries no TSA token" };
    }
    if (!sig.tsa) return { valid: true, tsa: null };
    if (typeof sig.tsa !== "object" || typeof sig.tsa.token !== "string") {
      return { valid: false, reason: "signature.tsa block is missing token" };
    }
    if (sig.tsa.authority !== declaredAuthority) {
      return { valid: false, reason: "signature.tsa.authority does not match report.timestamp.authority" };
    }
    const bodyHash = createHash("sha256").update(bodyStr, "utf8").digest("hex");
    const tsaRes = verifyTimeStampToken(sig.tsa.token, bodyHash);
    if (!tsaRes.valid) return { valid: false, reason: tsaRes.reason };
    return { valid: true, tsa: { authority: sig.tsa.authority, genTime: tsaRes.genTime } };
  };

  if (opts.publicKey || opts.keyId) {
    const pinnedId = opts.keyId ?? keyIdFor(opts.publicKey);
    const same = opts.publicKey ? opts.publicKey === sig.publicKey : pinnedId === sig.keyId;
    if (!same) {
      return {
        valid: false,
        reason: `report was signed by key ${sig.keyId}, not the pinned ${pinnedId}`,
        pinned: true,
        keyId: sig.keyId,
      };
    }
    const bodyStr = canonicalReportBody(report);
    const valid = verifyBytes(bodyStr, sig.seal, opts.publicKey ?? sig.publicKey);
    if (!valid) {
      return {
        valid: false,
        reason: "signature does not match the report body",
        keyId: sig.keyId,
        pinned: true,
      };
    }
    const tsaCheck = checkTsa(bodyStr);
    if (!tsaCheck.valid) {
      return { valid: false, reason: tsaCheck.reason, keyId: sig.keyId, pinned: true };
    }
    return {
      valid: true,
      reason: tsaCheck.tsa
        ? "signature matches the report body, pinned key, and RFC 3161 TSA imprint"
        : "signature matches the report body and the pinned key",
      keyId: sig.keyId,
      pinned: true,
      ...(tsaCheck.tsa ? { tsa: tsaCheck.tsa } : {}),
    };
  }

  const bodyStr = canonicalReportBody(report);
  const valid = verifyBytes(bodyStr, sig.seal, sig.publicKey);
  if (!valid) {
    return {
      valid: false,
      reason: "signature does not match the report body (report modified, or signature forged)",
      keyId: sig.keyId,
      pinned: false,
    };
  }
  const tsaCheck = checkTsa(bodyStr);
  if (!tsaCheck.valid) {
    return { valid: false, reason: tsaCheck.reason, keyId: sig.keyId, pinned: false };
  }
  return {
    valid: true,
    reason: tsaCheck.tsa
      ? "signature matches the report body and RFC 3161 TSA imprint (key is embedded, not pinned — use --public-key to establish provenance)"
      : "signature matches the report body (key is embedded, not pinned — use --public-key to establish provenance)",
    keyId: sig.keyId,
    pinned: false,
    ...(tsaCheck.tsa ? { tsa: tsaCheck.tsa } : {}),
  };
}

/**
 * Format a forensic report as a human-readable certificate.
 *
 * @param {object} report Result from generateForensicReport()
 * @returns {string} Human-readable certificate
 */
export function formatForensicReportText(report) {
  const line = "=".repeat(78);
  const subline = "-".repeat(78);
  const statusLabel = `[${report.verification.status}]`;

  return [
    line,
    "              AUREAL WATERMARK — DETECTION AUDIT REPORT               ",
    "                 Watermark ID Matching Results                        ",
    line,
    `Date/Time (UTC) : ${report.generatedAt}`,
    `Engine          : ${report.engine.name} v${report.engine.version}`,
    `Report Schema   : v${report.schemaVersion}`,
    subline,
    "1. TARGET EVIDENCE FILE",
    `   Path         : ${report.targetFile.path}`,
    `   Size         : ${report.targetFile.sizeBytes.toLocaleString("en-US")} bytes`,
    `   SHA-256      : ${report.targetFile.hashes.sha256}`,
    `   SHA-512      : ${report.targetFile.hashes.sha512.slice(0, 48)}...`,
    subline,
    "2. WATERMARK DETECTION RESULT",
    `   Result       : ${statusLabel}`,
    `   Detected     : ${report.verification.detected ? "YES" : "NO"}`,
    `   Payload ID   : ${report.verification.recoveredPayloadId ?? "None"}`,
    report.verification.expectedPayloadId !== null
      ? `   Expected ID  : ${report.verification.expectedPayloadId} (Match: ${report.verification.payloadMatch ? "PASS" : "FAIL"})`
      : null,
    report.subject?.recipient ? `   Recipient    : ${report.subject.recipient}` : null,
    `   Confidence   : ${(report.verification.confidence * 100).toFixed(1)}%`,
    report.decision
      ? `   Decision     : ${report.decision.accepted ? "ACCEPTED" : "REJECTED"} ` +
        `(${report.decision.statistic} ${report.decision.score} vs threshold ${report.decision.threshold}; ` +
        `p ${report.decision.pValue}, alpha ${report.decision.alpha})`
      : null,
    report.verification.ber === null
      ? "   Bit Error Rate: n/a (blind mode, no expected codeword)"
      : `   Bit Error Rate: ${(report.verification.ber * 100).toFixed(2)}%`,
    `   CRC Integrity: ${report.verification.crcOk ? "VALID (OK)" : "FAIL / UNCHECKED"}`,
    subline,
    "3. PHYSICAL-LAYER DSP METRICS",
    `   Eb/N0        : ${report.forensicMetrics.ebN0Db !== null ? `${report.forensicMetrics.ebN0Db} dB` : "N/A"}`,
    `   SQNR         : ${report.forensicMetrics.sqnrDb !== null ? `${report.forensicMetrics.sqnrDb} dB` : "N/A"}`,
    `   Z-Score      : ${report.forensicMetrics.zScore ?? "N/A"}`,
    `   Carrier Band : ${report.forensicMetrics.carrierBand ? `${report.forensicMetrics.carrierBand.lowHz} - ${report.forensicMetrics.carrierBand.highHz} Hz` : "N/A"}`,
    `   Sync Method  : ${report.forensicMetrics.syncMethod}`,
    subline,
    "4. TIMESTAMP",
    `   Recorded     : ${report.timestamp?.value ?? report.generatedAt}`,
    `   Authority    : ${report.timestamp?.authority ?? "none (self-asserted local clock)"}`,
    report.signature?.tsa?.genTime ? `   TSA Time     : ${report.signature.tsa.genTime}` : null,
    subline,
    "5. REPORT SIGNATURE (Ed25519 public-key, not a shared secret)",
    `   Key ID       : ${report.signature.keyId}`,
    `   Public Key   : ${String(report.signature.publicKey).slice(0, 32)}...`,
    `   Covers       : ${report.signature.covers || "entire report body"}`,
    `   Seal         : ${report.signature.seal}`,
    "   Verify with  : auralwatermark verify-report <file> --public-key <key.json>",
    line,
    "Note: A watermark match is not proof of authorship or legal attribution.",
    line,
  ].filter(Boolean).join("\n");
}
