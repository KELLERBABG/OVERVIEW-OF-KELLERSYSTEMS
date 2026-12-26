// ledger.js — signed, append-only embedding ledger.
//
// Each line is a JSON entry:
//   { seq, at, engine, keyId, recipient, payloadId, file:{name,sha256,bytes},
//     prev, sig }
// `prev` is the SHA-256 of the previous line, so removing or reordering a line
// breaks the chain. `sig` is an Ed25519 signature over the canonical entry body
// (everything except `sig`) with this installation's key.
//
// What the ledger proves: a file with hash H was embedded with payload P for
// recipient R by key K at the time recorded — as asserted by the holder of K.
// What it does not prove: that the audio still exists, that the recipient leaked
// it, or that the clock was correct. That is stated in the report and the docs.

import { createHash } from "node:crypto";
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { keyIdFor, signBytes, verifyBytes, loadOrCreateInstallationKey, SIGNING_ALGORITHM } from "./signing.js";

function canonical(value) {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === "object") {
    const out = {};
    for (const k of Object.keys(value).sort()) {
      if (value[k] === undefined) continue;
      out[k] = canonical(value[k]);
    }
    return out;
  }
  return value;
}

export function canonicalEntryBody(entry) {
  const { sig, ...body } = entry || {};
  void sig;
  return JSON.stringify(canonical(body));
}

export function ledgerEntryHash(line) {
  return createHash("sha256").update(line.endsWith("\n") ? line : line + "\n").digest("hex");
}

/** Read and parse a ledger file. Returns raw lines alongside parsed entries. */
export function readLedger(path) {
  if (!existsSync(path)) return { lines: [], entries: [] };
  const raw = readFileSync(path, "utf8");
  const lines = raw.split("\n").filter((l) => l.trim().length > 0);
  return {
    lines,
    entries: lines.map((line, i) => {
      try {
        return JSON.parse(line);
      } catch (err) {
        throw new Error(`ledger line ${i + 1} is not valid JSON: ${err.message}`);
      }
    }),
  };
}

/**
 * Append one entry, signing and chaining it to the previous line.
 * @param {string} path
 * @param {{file:{name:string,sha256:string,bytes:number}, payloadId:number,
 *          recipient?:string|null, engine?:string, at?:string}} record
 * @param {{privateKey:string, publicKey:string, keyId:string}} [key]
 */
export function appendLedgerEntry(path, record, key = loadOrCreateInstallationKey()) {
  const { lines } = readLedger(path);
  const prev = lines.length ? ledgerEntryHash(lines[lines.length - 1]) : null;
  const body = {
    seq: lines.length + 1,
    at: record.at ?? new Date().toISOString(),
    engine: record.engine ?? null,
    algorithm: SIGNING_ALGORITHM,
    keyId: key.keyId,
    // Embedded so a third party can verify an entry with no secret and no prior
    // contact; pinning against a known public key is what establishes trust.
    publicKey: key.publicKey,
    recipient: record.recipient ?? null,
    payloadId: record.payloadId,
    file: {
      name: record.file.name,
      sha256: record.file.sha256,
      bytes: record.file.bytes,
    },
    prev,
  };
  const entry = { ...body, sig: signBytes(canonicalEntryBody(body), key.privateKey) };
  appendFileSync(path, JSON.stringify(entry) + "\n", "utf8");
  return entry;
}

/**
 * Verify the whole chain and every signature.
 * @param {string} path
 * @param {{publicKey?:string, keyId?:string}} [opts] optional pin
 * @returns {{valid:boolean, entries:number, reason:string, brokenAt?:number}}
 */
export function verifyLedger(path, opts = {}) {
  let parsed;
  try {
    parsed = readLedger(path);
  } catch (err) {
    return { valid: false, entries: 0, reason: err.message };
  }
  const { lines, entries } = parsed;

  let prev = null;
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i];
    if (entry.seq !== i + 1) {
      return { valid: false, entries: entries.length, brokenAt: i + 1, reason: `entry ${i + 1} has seq ${entry.seq}` };
    }
    if ((entry.prev ?? null) !== prev) {
      return {
        valid: false,
        entries: entries.length,
        brokenAt: i + 1,
        reason: `entry ${i + 1} does not chain to the previous line (a line was removed, inserted or reordered)`,
      };
    }
    if (entry.algorithm !== SIGNING_ALGORITHM || typeof entry.sig !== "string") {
      return { valid: false, entries: entries.length, brokenAt: i + 1, reason: `entry ${i + 1} is not Ed25519-signed` };
    }
    if (opts.keyId && entry.keyId !== opts.keyId) {
      return {
        valid: false,
        entries: entries.length,
        brokenAt: i + 1,
        reason: `entry ${i + 1} was signed by key ${entry.keyId}, not the pinned ${opts.keyId}`,
      };
    }
    const publicKey = opts.publicKey ?? entry.publicKey;
    if (typeof entry.publicKey !== "string" || keyIdFor(entry.publicKey) !== entry.keyId) {
      return {
        valid: false,
        entries: entries.length,
        brokenAt: i + 1,
        reason: `entry ${i + 1} carries a public key that does not hash to its keyId`,
      };
    }
    if (!publicKey || !verifyBytes(canonicalEntryBody(entry), entry.sig, publicKey)) {
      return { valid: false, entries: entries.length, brokenAt: i + 1, reason: `entry ${i + 1} signature is invalid` };
    }
    prev = ledgerEntryHash(lines[i]);
  }

  return { valid: true, entries: entries.length, reason: `${entries.length} entries chain and verify` };
}
