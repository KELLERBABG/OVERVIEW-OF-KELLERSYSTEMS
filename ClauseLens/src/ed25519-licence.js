"use strict";

/**
 * Ed25519 offline enterprise licence (MASTER_PLAN § 9.3).
 *
 * A licence is a signed JSON envelope. Verification needs only the public key
 * shipped with the product, so it works on an air-gapped host with
 * `--network=none`. There is no activation call and no seat server.
 */

import { createHash, createPublicKey, sign, verify } from "node:crypto";

export const LICENCE_VERSION = 1;
export const PRODUCT_ID = "clauselens-enterprise";

export class LicenceError extends Error {
  constructor(message, code = "LICENCE_INVALID") {
    super(message);
    this.name = "LicenceError";
    this.code = code;
  }
}

function canonical(value) {
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(canonical).join(",")}]`;
  const keys = Object.keys(value).sort();
  return `{${keys.map((k) => `${JSON.stringify(k)}:${canonical(value[k])}`).join(",")}}`;
}

export function canonicalLicencePayload(payload) {
  return canonical(payload);
}

export function licencePayloadHash(payload) {
  return createHash("sha256").update(canonical(payload)).digest("hex");
}

export function signLicence(payload, privateKeyPem) {
  if (!payload || typeof payload !== "object") throw new LicenceError("Lizenz-Payload fehlt.");
  if (!payload.licenceId) throw new LicenceError("licenceId fehlt.");
  if (!payload.expiresAt) throw new LicenceError("expiresAt fehlt.");
  const envelope = {
    version: LICENCE_VERSION,
    algorithm: "Ed25519",
    payload,
  };
  const signature = sign(null, Buffer.from(canonical(payload), "utf8"), privateKeyPem);
  return {
    ...envelope,
    signature: signature.toString("base64url"),
  };
}

export function verifyLicence(licence, publicKeyPem, options = {}) {
  try {
    if (!licence || typeof licence !== "object") throw new LicenceError("Lizenzdatei ist leer.");
    if (licence.version !== LICENCE_VERSION) throw new LicenceError("Unbekannte Lizenzversion.");
    if (licence.algorithm !== "Ed25519") throw new LicenceError("Nicht unterstütztes Signaturverfahren.");
    const payload = licence.payload || {};
    if (!licence.signature) throw new LicenceError("Signatur fehlt.");

    const key = createPublicKey(publicKeyPem);
    const ok = verify(
      null,
      Buffer.from(canonical(payload), "utf8"),
      key,
      Buffer.from(String(licence.signature), "base64url")
    );
    if (!ok) throw new LicenceError("Signatur ungültig.", "LICENCE_SIGNATURE");

    if (payload.product !== PRODUCT_ID) {
      throw new LicenceError(`Lizenz gilt nicht für ${PRODUCT_ID}.`, "LICENCE_PRODUCT");
    }

    const now = options.now ? new Date(options.now).getTime() : Date.now();
    const notBefore = payload.notBefore ? new Date(payload.notBefore).getTime() : null;
    const expiresAt = new Date(payload.expiresAt).getTime();
    if (Number.isNaN(expiresAt)) throw new LicenceError("expiresAt ist kein Datum.");
    if (notBefore && now < notBefore) throw new LicenceError("Lizenz ist noch nicht gültig.", "LICENCE_NOT_YET");
    if (now > expiresAt) throw new LicenceError("Lizenz ist abgelaufen.", "LICENCE_EXPIRED");

    if (options.machineId && payload.machineId && payload.machineId !== options.machineId) {
      throw new LicenceError("Lizenz ist an ein anderes Gerät gebunden.", "LICENCE_MACHINE");
    }

    return {
      valid: true,
      claims: { ...payload },
      fingerprint: licencePayloadHash(payload).slice(0, 16),
      daysRemaining: Math.max(0, Math.ceil((expiresAt - now) / 86400000)),
    };
  } catch (error) {
    if (error instanceof LicenceError) {
      return { valid: false, error: error.message, code: error.code };
    }
    return { valid: false, error: error.message, code: "LICENCE_INVALID" };
  }
}

export function parseLicenceFile(content) {
  let parsed;
  try {
    parsed = JSON.parse(String(content));
  } catch (error) {
    throw new LicenceError(`Lizenzdatei ist kein JSON: ${error.message}`);
  }
  return parsed;
}
