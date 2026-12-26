// signing.js — Ed25519 evidence signing.
//
// KEY MODEL (documented default, see DEV/MILESTONE-RUN.md §M3):
//   * One Ed25519 keypair per installation, created on first use and stored at
//     `~/.aureal/keys/installation.json` (mode 0600). Override the directory with
//     AUREAL_KEY_DIR, or supply a key file with --signing-key / AUREAL_SIGNING_KEY_FILE.
//   * The key ID is the first 16 hex characters of SHA-256 over the public key DER.
//     It is not secret and is what a report and a ledger entry carry.
//   * The private key never leaves the machine and is never written into a report.
//     The public key IS embedded in every report, so a third party needs no secret
//     and no prior contact to check that the report is internally consistent.
//   * Pinning (opts.publicKey / --public-key) is what turns "self-consistent" into
//     "produced by the key I trust". A report signed by an unknown key verifies as
//     unpinned and says so.
//
// This replaces the old public HMAC default secret, which anyone could use to forge
// a seal. There is no fallback to it.

import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";

export const SIGNING_ALGORITHM = "Ed25519";
export const KEY_FILE_VERSION = 1;

/** Directory holding this installation's keys. */
export function keyDirectory() {
  return process.env.AUREAL_KEY_DIR || join(homedir(), ".aureal", "keys");
}

/** First 16 hex of SHA-256 over the public key DER. */
export function keyIdFor(publicKeyBase64) {
  return createHash("sha256").update(Buffer.from(publicKeyBase64, "base64")).digest("hex").slice(0, 16);
}

/** Create a fresh Ed25519 keypair object (not written to disk). */
export function generateSigningKey() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const pub = publicKey.export({ type: "spki", format: "der" }).toString("base64");
  const priv = privateKey.export({ type: "pkcs8", format: "der" }).toString("base64");
  return {
    algorithm: SIGNING_ALGORITHM,
    keyId: keyIdFor(pub),
    publicKey: pub,
    privateKey: priv,
    createdAt: new Date().toISOString(),
  };
}

/** Persist a keypair as JSON with owner-only permissions where the OS allows it. */
export function saveSigningKey(key, path) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, JSON.stringify({ version: KEY_FILE_VERSION, ...key }, null, 2) + "\n", { mode: 0o600 });
  try {
    chmodSync(path, 0o600);
  } catch {}
  return path;
}

/** Read a keypair file and validate it. */
export function loadSigningKey(path) {
  if (!existsSync(path)) throw new Error(`signing key not found: ${path}`);
  let parsed;
  try {
    parsed = JSON.parse(readFileSync(path, "utf8"));
  } catch (err) {
    throw new Error(`signing key '${path}' is not valid JSON: ${err.message}`);
  }
  if (!parsed || typeof parsed.privateKey !== "string" || typeof parsed.publicKey !== "string") {
    throw new Error(`signing key '${path}' is missing privateKey/publicKey`);
  }
  if (parsed.algorithm && parsed.algorithm !== SIGNING_ALGORITHM) {
    throw new Error(`signing key '${path}' uses ${parsed.algorithm}, expected ${SIGNING_ALGORITHM}`);
  }
  const keyId = keyIdFor(parsed.publicKey);
  if (parsed.keyId && parsed.keyId !== keyId) {
    throw new Error(`signing key '${path}' has keyId ${parsed.keyId} but its public key hashes to ${keyId}`);
  }
  return { ...parsed, algorithm: SIGNING_ALGORITHM, keyId };
}

let cachedInstallationKey = null;

/**
 * The documented default: load this installation's key, creating it on first use.
 * Honours AUREAL_SIGNING_KEY_FILE when set.
 */
export function loadOrCreateInstallationKey() {
  const explicit = process.env.AUREAL_SIGNING_KEY_FILE;
  if (explicit) return loadSigningKey(explicit);
  if (cachedInstallationKey) return cachedInstallationKey;

  const path = join(keyDirectory(), "installation.json");
  if (existsSync(path)) {
    cachedInstallationKey = loadSigningKey(path);
    return cachedInstallationKey;
  }
  const key = generateSigningKey();
  try {
    saveSigningKey(key, path);
  } catch (err) {
    throw new Error(
      `cannot create a signing key at ${path} (${err.message}). ` +
        "Pass an explicit key file with --signing-key, or set AUREAL_SIGNING_KEY_FILE. " +
        "Unsigned reports are not produced: the old public HMAC secret was forgeable."
    );
  }
  cachedInstallationKey = key;
  return key;
}

/** Load a public key only (a pin file), as written by `auralwatermark keygen --public`. */
export function loadPublicKey(path) {
  const parsed = JSON.parse(readFileSync(path, "utf8"));
  if (!parsed || typeof parsed.publicKey !== "string") {
    throw new Error(`public key file '${path}' has no publicKey field`);
  }
  const keyId = keyIdFor(parsed.publicKey);
  if (parsed.keyId && parsed.keyId !== keyId) {
    throw new Error(`public key file '${path}' declares keyId ${parsed.keyId} but hashes to ${keyId}`);
  }
  return { keyId, publicKey: parsed.publicKey, algorithm: SIGNING_ALGORITHM };
}

/** Sign a UTF-8 string. Returns base64url. */
export function signBytes(data, privateKeyBase64) {
  const key = createPrivateKey({
    key: Buffer.from(privateKeyBase64, "base64"),
    format: "der",
    type: "pkcs8",
  });
  return sign(null, Buffer.from(data, "utf8"), key).toString("base64url");
}

/** Verify a base64url signature over a UTF-8 string. */
export function verifyBytes(data, signatureBase64Url, publicKeyBase64) {
  try {
    const key = createPublicKey({
      key: Buffer.from(publicKeyBase64, "base64"),
      format: "der",
      type: "spki",
    });
    return verify(null, Buffer.from(data, "utf8"), key, Buffer.from(signatureBase64Url, "base64url"));
  } catch {
    return false;
  }
}

/** True when two key descriptors name the same key. */
export function sameKey(a, b) {
  return Boolean(a && b && a.keyId === b.keyId && a.publicKey === b.publicKey);
}
