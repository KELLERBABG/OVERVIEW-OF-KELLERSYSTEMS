// src/tsa.js — minimal zero-dependency RFC 3161 Time-Stamp Protocol client & token parser.
//
// Sends only a 32-byte SHA-256 digest (never audio or keys) to an RFC 3161 TSA over HTTP(S),
// parses the DER TimeStampResp, and extracts the TimeStampToken + TSTInfo (genTime and
// messageImprint) so verify-report can check that the token binds to the report body hash.

import { createHash, randomBytes } from "node:crypto";

export const TSA_PRESETS = Object.freeze({
  digicert: "http://timestamp.digicert.com",
  freetsa: "https://freetsa.org/tsr",
});

// SHA-256 OID: 2.16.840.1.101.3.4.2.1
const SHA256_OID_DER = Buffer.from([0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01]);
const OID_TST_INFO = "1.2.840.113549.1.9.16.1.4";

export function resolveTsaUrl(value) {
  if (!value) return null;
  const raw = String(value).trim();
  if (!raw) return null;
  const preset = TSA_PRESETS[raw.toLowerCase()];
  const urlStr = preset || raw;
  let parsed;
  try {
    parsed = new URL(urlStr);
  } catch {
    throw new RangeError(`invalid TSA URL or preset '${raw}'`);
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new RangeError(`TSA URL must use http: or https:, got '${parsed.protocol}'`);
  }
  return parsed.toString();
}

function derLength(len) {
  if (len < 0x80) return Buffer.from([len]);
  const bytes = [];
  let n = len;
  while (n > 0) {
    bytes.unshift(n & 0xff);
    n >>>= 8;
  }
  return Buffer.from([0x80 | bytes.length, ...bytes]);
}

function derTag(tag, content) {
  const buf = Buffer.isBuffer(content) ? content : Buffer.from(content);
  return Buffer.concat([Buffer.from([tag]), derLength(buf.length), buf]);
}

function derInteger(buf) {
  let b = Buffer.isBuffer(buf) ? buf : Buffer.from([buf]);
  while (b.length > 1 && b[0] === 0 && (b[1] & 0x80) === 0) b = b.subarray(1);
  if (b[0] & 0x80) b = Buffer.concat([Buffer.from([0x00]), b]);
  return derTag(0x02, b);
}

/**
 * Build a DER-encoded RFC 3161 TimeStampReq for a 32-byte SHA-256 digest.
 * @param {Buffer|string} sha256Digest 32-byte Buffer or 64-char hex string
 */
export function buildTimeStampReq(sha256Digest, { nonce = randomBytes(8), certReq = true } = {}) {
  const digest = Buffer.isBuffer(sha256Digest)
    ? sha256Digest
    : Buffer.from(String(sha256Digest), "hex");
  if (digest.length !== 32) {
    throw new RangeError(`SHA-256 digest must be 32 bytes, got ${digest.length}`);
  }

  const algId = derTag(0x30, Buffer.concat([SHA256_OID_DER, Buffer.from([0x05, 0x00])]));
  const messageImprint = derTag(0x30, Buffer.concat([algId, derTag(0x04, digest)]));
  const parts = [derInteger(1), messageImprint];
  if (nonce) parts.push(derInteger(nonce));
  if (certReq) parts.push(Buffer.from([0x01, 0x01, 0xff]));
  return derTag(0x30, Buffer.concat(parts));
}

function readTlv(buf, offset = 0) {
  if (offset >= buf.length) throw new Error("unexpected end of DER input");
  const tag = buf[offset];
  let pos = offset + 1;
  if (pos >= buf.length) throw new Error("truncated DER length");
  let len = buf[pos++];
  if (len & 0x80) {
    const count = len & 0x7f;
    if (count === 0 || count > 4 || pos + count > buf.length) {
      throw new Error("unsupported or truncated DER length");
    }
    len = 0;
    for (let i = 0; i < count; i++) len = (len << 8) | buf[pos++];
  }
  const end = pos + len;
  if (end > buf.length) throw new Error("DER element exceeds buffer");
  return { tag, headerEnd: pos, end, value: buf.subarray(pos, end), raw: buf.subarray(offset, end) };
}

function readChildren(buf) {
  const out = [];
  let pos = 0;
  while (pos < buf.length) {
    const tlv = readTlv(buf, pos);
    out.push(tlv);
    pos = tlv.end;
  }
  return out;
}

function decodeOid(buf) {
  if (!buf.length) return "";
  const first = buf[0];
  const parts = [Math.floor(first / 40), first % 40];
  let val = 0;
  for (let i = 1; i < buf.length; i++) {
    val = (val << 7) | (buf[i] & 0x7f);
    if ((buf[i] & 0x80) === 0) {
      parts.push(val);
      val = 0;
    }
  }
  return parts.join(".");
}

function parseGeneralizedTime(buf) {
  const s = buf.toString("ascii").trim();
  const m = /^(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})(?:\.(\d+))?Z$/.exec(s);
  if (!m) return s;
  const frac = m[7] ? `.${m[7].slice(0, 3).padEnd(3, "0")}` : "";
  return `${m[1]}-${m[2]}-${m[3]}T${m[4]}:${m[5]}:${m[6]}${frac}Z`;
}

/**
 * Parse a DER RFC 3161 TimeStampToken (ContentInfo) and extract TSTInfo fields.
 * @param {Buffer|string} token DER Buffer or base64 string
 */
export function parseTimeStampToken(token) {
  const buf = Buffer.isBuffer(token) ? token : Buffer.from(String(token), "base64");
  const contentInfo = readTlv(buf, 0);
  if (contentInfo.tag !== 0x30) throw new Error("TimeStampToken is not a DER SEQUENCE");
  const ciChildren = readChildren(contentInfo.value);
  if (ciChildren.length < 2 || ciChildren[1].tag !== 0xa0) {
    throw new Error("TimeStampToken missing SignedData content");
  }
  const signedData = readTlv(ciChildren[1].value, 0);
  const sdChildren = readChildren(signedData.value);
  // SignedData: version, digestAlgorithms, encapContentInfo, ...
  const encap = sdChildren[2];
  if (!encap || encap.tag !== 0x30) throw new Error("SignedData missing encapContentInfo");
  const encapChildren = readChildren(encap.value);
  const contentType = decodeOid(encapChildren[0]?.value || Buffer.alloc(0));
  if (contentType !== OID_TST_INFO) {
    throw new Error(`unexpected eContentType ${contentType}, expected TSTInfo (${OID_TST_INFO})`);
  }
  if (!encapChildren[1] || encapChildren[1].tag !== 0xa0) {
    throw new Error("encapContentInfo missing eContent");
  }
  const eContentOctet = readTlv(encapChildren[1].value, 0);
  const tstInfo = readTlv(eContentOctet.value, 0);
  const tstChildren = readChildren(tstInfo.value);
  // TSTInfo: [0] version, [1] policy, [2] messageImprint, [3] serialNumber, [4] genTime
  if (tstChildren.length < 5) throw new Error("TSTInfo has fewer than 5 fields");
  const policy = decodeOid(tstChildren[1].value);
  const miChildren = readChildren(tstChildren[2].value);
  if (miChildren.length < 2 || miChildren[1].tag !== 0x04) {
    throw new Error("TSTInfo messageImprint missing hashedMessage");
  }
  const messageImprintHex = miChildren[1].value.toString("hex");
  const genTime = parseGeneralizedTime(tstChildren[4].value);

  return {
    policy,
    messageImprintHex,
    genTime,
    tokenBase64: buf.toString("base64"),
  };
}

/**
 * Parse a DER RFC 3161 TimeStampResp, throwing on non-granted status.
 * @param {Buffer|Uint8Array} respBytes
 */
export function parseTimeStampResp(respBytes) {
  const buf = Buffer.isBuffer(respBytes) ? respBytes : Buffer.from(respBytes);
  const resp = readTlv(buf, 0);
  if (resp.tag !== 0x30) throw new Error("TimeStampResp is not a DER SEQUENCE");
  const children = readChildren(resp.value);
  if (!children.length || children[0].tag !== 0x30) {
    throw new Error("TimeStampResp missing PKIStatusInfo");
  }
  const statusInfo = readChildren(children[0].value);
  const statusCode = statusInfo[0]?.value?.length ? statusInfo[0].value[0] : -1;
  if (statusCode !== 0 && statusCode !== 1) {
    throw new Error(`TSA rejected request with PKIStatus ${statusCode}`);
  }
  if (children.length < 2) throw new Error("TSA response granted without timeStampToken");
  return parseTimeStampToken(children[1].raw);
}

/**
 * Verify that an encoded TimeStampToken's TSTInfo binds to `expectedSha256Hex`.
 */
export function verifyTimeStampToken(tokenBase64, expectedSha256Hex) {
  try {
    const parsed = parseTimeStampToken(tokenBase64);
    const match = parsed.messageImprintHex.toLowerCase() === String(expectedSha256Hex).toLowerCase();
    return {
      valid: match,
      genTime: parsed.genTime,
      messageImprintHex: parsed.messageImprintHex,
      reason: match
        ? "TSA token messageImprint matches report SHA-256"
        : "TSA token messageImprint does not match report SHA-256",
    };
  } catch (err) {
    return { valid: false, reason: `invalid TSA token: ${err.message}` };
  }
}

/**
 * Request an RFC 3161 timestamp from `tsa` (URL or preset) for a canonical string or SHA-256 hex.
 * Only the 32-byte SHA-256 hash leaves the machine.
 */
export async function requestTsaTimestamp(dataOrHash, { tsa, timeoutMs = 10_000, fetchImpl = fetch } = {}) {
  const url = resolveTsaUrl(tsa);
  if (!url) throw new Error("TSA URL or preset is required");
  const isHex = typeof dataOrHash === "string" && /^[0-9a-f]{64}$/i.test(dataOrHash);
  const digestHex = isHex
    ? dataOrHash.toLowerCase()
    : createHash("sha256").update(dataOrHash, "utf8").digest("hex");

  const reqDer = buildTimeStampReq(digestHex);
  const res = await fetchImpl(url, {
    method: "POST",
    headers: { "Content-Type": "application/timestamp-query" },
    body: reqDer,
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (!res.ok) {
    throw new Error(`TSA HTTP ${res.status} from ${url}`);
  }
  const respBuf = Buffer.from(await res.arrayBuffer());
  const parsed = parseTimeStampResp(respBuf);
  if (parsed.messageImprintHex !== digestHex) {
    throw new Error("TSA returned a token for a different digest");
  }
  return {
    authority: url,
    genTime: parsed.genTime,
    imprintSha256: digestHex,
    token: parsed.tokenBase64,
  };
}
