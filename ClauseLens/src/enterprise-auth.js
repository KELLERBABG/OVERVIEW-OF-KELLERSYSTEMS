"use strict";

/**
 * Enterprise identity & governance (MASTER_PLAN § 9.3).
 *
 * OIDC ID-token verification is complete (RS256/ES256, JWKS, iss/aud/exp/nbf).
 * SAML Responses are *condition-validated* only when a trusted signature
 * verifier is supplied by the host: this module never pretends that parsing XML
 * equals verifying a signature.
 */

import { createPublicKey, verify as cryptoVerify } from "node:crypto";

export const ROLES = Object.freeze({
  admin: Object.freeze(["*"]),
  knowledge_lawyer: Object.freeze([
    "analysis:read", "analysis:run", "playbook:read", "playbook:write",
    "export:docx", "export:pdf", "export:xlsx", "audit:read",
  ]),
  partner: Object.freeze([
    "analysis:read", "analysis:run", "playbook:read", "export:docx",
    "export:pdf", "export:xlsx", "triage:escalate", "audit:read",
  ]),
  associate: Object.freeze(["analysis:read", "analysis:run", "export:docx", "export:pdf", "export:xlsx"]),
  auditor: Object.freeze(["analysis:read", "audit:read"]),
});

export class AuthError extends Error {
  constructor(message, code = "AUTH_INVALID") {
    super(message);
    this.name = "AuthError";
    this.code = code;
  }
}

export function authorize(role, action) {
  const permissions = ROLES[role];
  if (!permissions) throw new AuthError(`Unbekannte Rolle: ${role}`, "AUTH_ROLE");
  if (permissions.includes("*")) return true;
  if (permissions.includes(action)) return true;
  const [group] = String(action).split(":");
  return permissions.includes(`${group}:*`);
}

export function assertAuthorized(role, action) {
  if (!authorize(role, action)) {
    throw new AuthError(`Rolle ${role} darf ${action} nicht ausführen.`, "AUTH_FORBIDDEN");
  }
  return true;
}

function decodePart(part) {
  return JSON.parse(Buffer.from(part, "base64url").toString("utf8"));
}

export function parseJwt(token) {
  const parts = String(token || "").split(".");
  if (parts.length !== 3) throw new AuthError("Token ist kein JWT.");
  return {
    header: decodePart(parts[0]),
    payload: decodePart(parts[1]),
    signingInput: Buffer.from(`${parts[0]}.${parts[1]}`, "utf8"),
    signature: Buffer.from(parts[2], "base64url"),
  };
}

function jwksToMap(jwks) {
  const keys = Array.isArray(jwks) ? jwks : jwks?.keys;
  if (!Array.isArray(keys)) throw new AuthError("JWKS enthält keine keys.");
  return new Map(keys.map((key) => [key.kid, key]));
}

export function verifyOidcToken(token, { issuer, audience, jwks, now = Date.now(), clockSkewSeconds = 60 } = {}) {
  if (!issuer || !audience || !jwks) throw new AuthError("issuer, audience und jwks sind erforderlich.");
  const parsed = parseJwt(token);
  const alg = parsed.header.alg;
  if (!["RS256", "ES256"].includes(alg)) throw new AuthError(`Nicht erlaubter Algorithmus: ${alg}`);
  const key = jwksToMap(jwks).get(parsed.header.kid);
  if (!key) throw new AuthError("Kein passender JWKS-Schlüssel.");

  const publicKey = createPublicKey({ key, format: "jwk" });
  const ok = alg === "RS256"
    ? cryptoVerify("RSA-SHA256", parsed.signingInput, publicKey, parsed.signature)
    : cryptoVerify("sha256", parsed.signingInput, { key: publicKey, dsaEncoding: "ieee-p1363" }, parsed.signature);
  if (!ok) throw new AuthError("Token-Signatur ungültig.", "AUTH_SIGNATURE");

  const claims = parsed.payload;
  if (claims.iss !== issuer) throw new AuthError("Token-Issuer stimmt nicht.");
  const audiences = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
  if (!audiences.includes(audience)) throw new AuthError("Token-Audience stimmt nicht.");
  const nowSeconds = Math.floor(now / 1000);
  if (typeof claims.exp !== "number" || claims.exp + clockSkewSeconds < nowSeconds) {
    throw new AuthError("Token ist abgelaufen.", "AUTH_EXPIRED");
  }
  if (typeof claims.nbf === "number" && claims.nbf > nowSeconds + clockSkewSeconds) {
    throw new AuthError("Token ist noch nicht gültig.", "AUTH_NOT_YET");
  }
  if (typeof claims.iat === "number" && claims.iat > nowSeconds + clockSkewSeconds) {
    throw new AuthError("Token-Ausstellungszeit liegt in der Zukunft.");
  }
  const role = claims.role || claims.clauselens_role;
  if (role && !ROLES[role]) throw new AuthError(`Unbekannte Rolle im Token: ${role}`, "AUTH_ROLE");
  return {
    valid: true,
    subject: claims.sub,
    email: claims.email || null,
    role: role || "associate",
    claims,
  };
}

function xmlAttribute(xml, name) {
  const match = new RegExp(`${name}="([^"]+)"`).exec(xml || "");
  return match ? match[1] : null;
}

/**
 * Validates a SAML Response's Conditions/AudienceRestriction/Role.
 * `signatureVerified` must be the result of a trusted XML-signature verifier;
 * without it the assertion is rejected.
 */
export function verifySamlResponse(xml, { audience, now = Date.now(), signatureVerified, roleAttribute } = {}) {
  if (signatureVerified !== true) {
    throw new AuthError(
      "SAML-Signatur nicht durch einen vertrauenswürdigen Verifier bestätigt.",
      "AUTH_SAML_SIGNATURE"
    );
  }
  if (!audience) throw new AuthError("SAML-Audience erforderlich.");
  const conditions = /<saml:Conditions\b[^>]*>/.exec(xml || "");
  if (!conditions) throw new AuthError("SAML-Conditions fehlen.");
  const notBefore = xmlAttribute(conditions[0], "NotBefore");
  const notOnOrAfter = xmlAttribute(conditions[0], "NotOnOrAfter");
  const current = now;
  if (notBefore && current < new Date(notBefore).getTime()) throw new AuthError("SAML-Assertion noch nicht gültig.");
  if (notOnOrAfter && current >= new Date(notOnOrAfter).getTime()) throw new AuthError("SAML-Assertion abgelaufen.");
  const audienceMatch = /<saml:Audience>([^<]+)<\/saml:Audience>/.exec(xml || "");
  if (!audienceMatch || audienceMatch[1].trim() !== audience) {
    throw new AuthError("SAML-Audience stimmt nicht.");
  }
  const subject = /<saml:NameID[^>]*>([^<]+)<\/saml:NameID>/.exec(xml || "");
  let role = "associate";
  if (roleAttribute) {
    const roleMatch = new RegExp(`Name="${roleAttribute}"[^>]*>\\s*<saml:AttributeValue[^>]*>([^<]+)<`).exec(xml);
    if (roleMatch) role = roleMatch[1].trim();
  }
  if (!ROLES[role]) throw new AuthError(`Unbekannte SAML-Rolle: ${role}`, "AUTH_ROLE");
  return { valid: true, subject: subject ? subject[1] : null, role };
}
