// frame.js — the 80-symbol v2 payload frame. Normative spec: docs/FRAME-V2.md.
//
// Layout (MSB first, no padding):
//   byte 0      version (0x02)
//   bytes 1..2  keyId   (big-endian, CRC-16 of the base key)
//   byte 3      namespace
//   bytes 4..7  payloadId (big-endian)
//   bytes 8..9  CRC-16 over bytes 0..7 (big-endian)
//
// The v1 48-symbol codec lives in payload.js and is still decoded, never emitted.

import { crc16 } from "./payload.js";

export const FRAME_VERSION = 2;
export const FRAME_V2_BITS = 80;
export const LEGACY_V1_BITS = 48;
export const FRAME_V2_BYTES = 10;

export const FRAME_V2_LAYOUT = Object.freeze([
  Object.freeze({ name: "version", offset: 0, bits: 8 }),
  Object.freeze({ name: "keyId", offset: 8, bits: 16 }),
  Object.freeze({ name: "namespace", offset: 24, bits: 8 }),
  Object.freeze({ name: "payloadId", offset: 32, bits: 32 }),
  Object.freeze({ name: "crc", offset: 64, bits: 16 }),
]);

// Minimal UTF-8 encoder. The generated engine is evaluated in contexts without
// TextEncoder, and the key is the only string that ever passes through here.
// Lone surrogates are replaced with U+FFFD, matching TextEncoder.
function utf8Bytes(str) {
  const s = String(str);
  const out = [];
  for (let i = 0; i < s.length; i++) {
    let cp = s.charCodeAt(i);
    if (cp >= 0xd800 && cp <= 0xdbff) {
      const next = i + 1 < s.length ? s.charCodeAt(i + 1) : 0;
      if (next >= 0xdc00 && next <= 0xdfff) {
        cp = 0x10000 + ((cp - 0xd800) << 10) + (next - 0xdc00);
        i++;
      } else {
        cp = 0xfffd;
      }
    } else if (cp >= 0xdc00 && cp <= 0xdfff) {
      cp = 0xfffd;
    }
    if (cp < 0x80) out.push(cp);
    else if (cp < 0x800) out.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
    else if (cp < 0x10000) out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    else out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
  }
  return out;
}

/** The operator key, without the internal side-channel suffix. */
export function baseKey(key) {
  return String(key ?? "").replace(/\|side$/, "");
}

/**
 * 16-bit key discriminator. CRC-16, not a cryptographic hash: the browser engine
 * has no node:crypto, and this is a hint for an operator's own key set, not a
 * security boundary (a wrong key cannot produce a valid frame anyway).
 */
export function keyId16(key) {
  return crc16(utf8Bytes(baseKey(key))) & 0xffff;
}

function assertPayloadId(payloadId) {
  if (!Number.isInteger(payloadId) || payloadId < 0 || payloadId > 0xffffffff) {
    throw new TypeError(`payloadId must be an integer in [0, 2^32-1], got ${payloadId}`);
  }
}

/** Pack the frame fields into its 10 bytes. */
export function frameV2Bytes({ payloadId, key, namespace = 0 }) {
  assertPayloadId(payloadId);
  const ns = Number(namespace);
  if (!Number.isInteger(ns) || ns < 0 || ns > 0xff) {
    throw new RangeError(`namespace must be an integer in [0, 255], got ${namespace}`);
  }
  const bytes = new Uint8Array(FRAME_V2_BYTES);
  bytes[0] = FRAME_VERSION;
  const kid = keyId16(key);
  bytes[1] = (kid >>> 8) & 0xff;
  bytes[2] = kid & 0xff;
  bytes[3] = ns;
  bytes[4] = (payloadId >>> 24) & 0xff;
  bytes[5] = (payloadId >>> 16) & 0xff;
  bytes[6] = (payloadId >>> 8) & 0xff;
  bytes[7] = payloadId & 0xff;
  const crc = crc16(bytes.subarray(0, 8));
  bytes[8] = (crc >>> 8) & 0xff;
  bytes[9] = crc & 0xff;
  return bytes;
}

/** Pack the frame into 80 ±1 symbols, MSB first. */
export function packFrameV2(opts) {
  const bytes = frameV2Bytes(opts);
  const out = new Int8Array(FRAME_V2_BITS);
  let i = 0;
  for (const byte of bytes) {
    for (let bit = 7; bit >= 0; bit--) {
      out[i++] = (byte >>> bit) & 1 ? 1 : -1;
    }
  }
  return out;
}

/** Recover the fields from 80 hard symbols. `crcOk` is the CRC gate only. */
export function unpackFrameV2(symbols) {
  if (!symbols || symbols.length !== FRAME_V2_BITS) {
    throw new RangeError(`frame requires ${FRAME_V2_BITS} symbols, got ${symbols ? symbols.length : 0}`);
  }
  const bytes = new Uint8Array(FRAME_V2_BYTES);
  for (let i = 0; i < FRAME_V2_BITS; i++) {
    if (symbols[i] > 0) bytes[(i / 8) | 0] |= 1 << (7 - (i % 8));
  }
  const crcRx = ((bytes[8] << 8) | bytes[9]) >>> 0;
  const crcCalc = crc16(bytes.subarray(0, 8));
  const id = (((bytes[4] << 24) | (bytes[5] << 16) | (bytes[6] << 8) | bytes[7]) >>> 0);
  return {
    version: bytes[0],
    keyId: (bytes[1] << 8) | bytes[2],
    namespace: bytes[3],
    id,
    payloadId: id,
    crcOk: crcCalc === crcRx,
  };
}

/**
 * The acceptance gate the detector applies to a decoded v2 frame: valid CRC, the
 * version this engine writes, and the key ID derived from the hypothesis key.
 */
export function isAcceptedFrameV2(frame, key) {
  return Boolean(frame && frame.crcOk && frame.version === FRAME_VERSION && frame.keyId === keyId16(key));
}

/** Hex of the 10 frame bytes, for the golden vector and fixtures. */
export function frameV2Hex(opts) {
  return Array.from(frameV2Bytes(opts), (b) => b.toString(16).padStart(2, "0")).join("");
}
