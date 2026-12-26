// index.js — public API surface of the auralwatermark core engine.

export { embedWatermark } from "./embed.js";
export { detectWatermark } from "./detect.js";
export { parseWav, writeWav, readWavFile, writeWavFile, WavError } from "./wav.js";
export { synthesizeSpeechLike } from "./synth.js";
export { crc16, packCodeword, unpackCodeword, isValidPayloadId } from "./payload.js";
export { normalSurvival, evaluateDecision, makeDecision } from "./decision.js";
export {
  FRAME_VERSION,
  FRAME_V2_BITS,
  LEGACY_V1_BITS,
  FRAME_V2_LAYOUT,
  keyId16,
  baseKey,
  frameV2Bytes,
  frameV2Hex,
  packFrameV2,
  unpackFrameV2,
  isAcceptedFrameV2
} from "./frame.js";
export { DEFAULT_BAND, BITS_PER_CODEWORD } from "./signal.js";
export {
  validatePolarKey,
  activatePolarKey,
  loadLocalLicense,
  saveLocalLicense,
  clearLocalLicense,
  refreshLocalLicense,
  getLicenseStatus,
  maskKey,
  POLAR_ORGANIZATION_ID,
  LICENSE_CHECK_TTL_MS
} from "./license.js";
export {
  generateForensicReport,
  generateTimestampedForensicReport,
  verifyForensicReport,
  canonicalReportBody,
  formatForensicReportText,
  REPORT_SCHEMA_VERSION,
  ENGINE_NAME,
  ENGINE_VERSION
} from "./report.js";
export {
  TSA_PRESETS,
  resolveTsaUrl,
  buildTimeStampReq,
  parseTimeStampToken,
  parseTimeStampResp,
  verifyTimeStampToken,
  requestTsaTimestamp
} from "./tsa.js";
export {
  generateTardosCodebook,
  accuseCoalition
} from "./tardos.js";
export {
  SIGNING_ALGORITHM,
  generateSigningKey,
  saveSigningKey,
  loadSigningKey,
  loadPublicKey,
  loadOrCreateInstallationKey,
  keyDirectory,
  keyIdFor,
  signBytes,
  verifyBytes
} from "./signing.js";
export {
  appendLedgerEntry,
  verifyLedger,
  readLedger,
  ledgerEntryHash,
  canonicalEntryBody
} from "./ledger.js";
