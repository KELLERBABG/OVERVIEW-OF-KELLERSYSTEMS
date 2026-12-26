// ClauseLens licence API on Cloudflare Workers: seat verification for CL- keys
// and Polar licence keys, plus the Polar order webhook.

const POLAR_API_BASE = "https://api.polar.sh/v1/customer-portal/license-keys";
const POLAR_ORGANIZATION_ID = "6898f4c5-7bc8-4ec5-bc97-a16b69b0498c";
const POLAR_BENEFIT_IDS = [
  "2911df21-0aed-41a9-807c-bff4c8f38483",
  "acbe441a-7161-42de-9a0f-4e8000d37846",
];
const TOKEN_TTL_SECONDS = 7 * 24 * 60 * 60;
const WEBHOOK_TOLERANCE_SECONDS = 300;
const RESEND_ENDPOINT = "https://api.resend.com/emails";
const SITE_ORIGIN = "https://clause.kellersystems.dev";
const TIER_LABELS = {
  pro: "ClauseLens Pro",
  team: "ClauseLens Team",
  enterprise: "ClauseLens Enterprise",
};

const CORS_HEADERS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Headers": "Content-Type, Authorization, X-License-Key",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
};

function json(status, body) {
  return new Response(JSON.stringify(body, null, 2), {
    status,
    headers: { "Content-Type": "application/json; charset=utf-8", ...CORS_HEADERS },
  });
}

// Secrets pasted via CLIs can carry a trailing newline; a stray newline would
// silently break HMAC and RSA verification, so every secret is trimmed on read.
function secretOf(value) {
  return typeof value === "string" ? value.trim() : "";
}

function bytesToBase64(bytes) {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

function base64ToBytes(text) {
  const binary = atob(String(text));
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

function base64UrlToText(value) {
  const normalized = String(value).replace(/-/g, "+").replace(/_/g, "/");
  const padded = normalized + "=".repeat((4 - (normalized.length % 4)) % 4);
  return new TextDecoder().decode(base64ToBytes(padded));
}

function bytesToBase64Url(bytes) {
  return bytesToBase64(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function bytesToHex(bytes) {
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

async function hmacKey(secret) {
  return crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
}

// Matches signPayload() in src/licensing.js: first 32 hex chars (128 bit) of
// HMAC-SHA256. Keys minted with the former 16-char (64-bit) signature no longer
// verify; rotate LICENSE_SECRET and re-issue instead of accepting both lengths.
async function signPayload(payloadB64, secret) {
  const signature = await crypto.subtle.sign(
    "HMAC",
    await hmacKey(secret),
    new TextEncoder().encode(payloadB64),
  );
  return bytesToHex(new Uint8Array(signature)).slice(0, 32);
}

function timingSafeEqual(a, b) {
  const left = String(a);
  const right = String(b);
  if (left.length !== right.length) return false;
  let diff = 0;
  for (let i = 0; i < left.length; i += 1) diff |= left.charCodeAt(i) ^ right.charCodeAt(i);
  return diff === 0;
}

/**
 * Splits CL-<TIER>-<PAYLOAD>-<SIG>. The payload is base64url, so it may itself
 * contain "-"; the signature is always the 16 hex chars after the last dash.
 * Mirrors parseLicenseKey() in src/licensing.js.
 */
export function parseLicenseKey(licenseKey) {
  const trimmed = String(licenseKey || "").trim();
  if (!trimmed.startsWith("CL-")) return null;
  const rest = trimmed.slice(3);
  const firstDash = rest.indexOf("-");
  if (firstDash <= 0) return null;
  const tier = rest.slice(0, firstDash);
  const remainder = rest.slice(firstDash + 1);
  // 128-bit MAC (32 hex). Shorter tails are rejected outright: accepting the
  // former 64-bit signature would keep the weakness alive for old keys.
  if (remainder.length < 34) return null;
  const expectedSig = remainder.slice(-32);
  if (remainder.charAt(remainder.length - 33) !== "-") return null;
  const payloadB64 = remainder.slice(0, remainder.length - 33);
  if (!payloadB64) return null;
  return { tier: tier.toLowerCase(), payloadB64, expectedSig };
}

export async function verifyClLicense(licenseKey, secret) {
  if (!secret) return { valid: false, error: "Der Lizenzserver hat kein Signatur-Secret." };
  const parsedKey = parseLicenseKey(licenseKey);
  if (!parsedKey) {
    return { valid: false, error: "Ungültiges Lizenzschlüssel-Format (erwartet CL-<TIER>-<DATA>-<SIG>)." };
  }
  const { payloadB64, expectedSig } = parsedKey;
  const actualSig = await signPayload(payloadB64, secret);
  if (!timingSafeEqual(actualSig, expectedSig)) {
    return { valid: false, error: "Lizenzsignatur ungültig oder manipuliert." };
  }
  let parsed;
  try {
    parsed = JSON.parse(base64UrlToText(payloadB64));
  } catch {
    return { valid: false, error: "Lizenz konnte nicht gelesen werden." };
  }
  const expiresAt = parsed.expiresAt || null;
  if (expiresAt && new Date(expiresAt) < new Date()) {
    return { valid: false, expiresAt, error: `Lizenz ist am ${expiresAt} abgelaufen.` };
  }
  const tier = ["community", "pro", "team", "enterprise"].includes(parsed.tier)
    ? parsed.tier
    : "community";
  return { valid: true, tier, licensee: parsed.licensee || "Kunde", expiresAt };
}

export async function generateLicense({ tier, licensee, expiresAt, secret }) {
  if (!secret) throw new Error("LICENSE_SECRET ist nicht konfiguriert.");
  const payload = JSON.stringify({ tier, licensee, expiresAt });
  const payloadB64 = bytesToBase64Url(new TextEncoder().encode(payload));
  const signature = await signPayload(payloadB64, secret);
  return `CL-${String(tier).toUpperCase()}-${payloadB64}-${signature}`;
}

// Mirrors verifyLicenseToken() in src/licensing.js, which checks this signature offline.
export async function issueLicenseToken(claims, signingKey) {
  if (!signingKey) throw new Error("LICENSE_SIGNING_KEY ist nicht konfiguriert.");
  const payload = { ...claims, exp: Math.floor(Date.now() / 1000) + TOKEN_TTL_SECONDS };
  const body = bytesToBase64Url(new TextEncoder().encode(JSON.stringify(payload)));
  const key = await crypto.subtle.importKey(
    "pkcs8",
    base64ToBytes(signingKey),
    { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const signature = await crypto.subtle.sign("RSASSA-PKCS1-v1_5", key, new TextEncoder().encode(body));
  return `${body}.${bytesToBase64Url(new Uint8Array(signature))}`;
}

async function polarFetch(path, body) {
  try {
    const response = await fetch(POLAR_API_BASE + path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    const data = await response.json().catch(() => null);
    return { ok: response.ok, status: response.status, data };
  } catch {
    return { ok: false, status: 0, data: null };
  }
}

// Mirrors validateLicenseKey() + activateLicenseSeat() in src/polar.js.
export async function verifyPolarSeat(licenseKey, machineId) {
  const key = String(licenseKey).trim();
  const validation = await polarFetch("/validate", { key, organization_id: POLAR_ORGANIZATION_ID });
  if (validation.status === 0) {
    return { valid: false, error: "Polar ist nicht erreichbar. Prüfen Sie die Internetverbindung." };
  }
  if (validation.status === 404) {
    return { valid: false, error: "Dieser Lizenzschlüssel ist nicht bekannt." };
  }
  if (!validation.ok || !validation.data) {
    return { valid: false, error: `Polar konnte den Schlüssel nicht prüfen (HTTP ${validation.status}).` };
  }
  const data = validation.data;
  const status = String(data.status || "").toLowerCase();
  const expired = data.expires_at ? Date.parse(data.expires_at) <= Date.now() : false;
  if (status !== "granted" || expired) {
    return { valid: false, error: expired ? "Dieser Lizenzschlüssel ist abgelaufen." : "Dieser Lizenzschlüssel ist nicht gültig." };
  }
  if (!POLAR_BENEFIT_IDS.includes(data.benefit_id)) {
    return { valid: false, error: "Dieser Lizenzschlüssel gehört zu einem anderen Produkt." };
  }
  const tier = POLAR_BENEFIT_IDS.indexOf(data.benefit_id) === 1 ? "team" : "pro";
  let activationId = null;
  if (Number.isInteger(data.limit_activations)) {
    const activation = await polarFetch("/activate", {
      key,
      organization_id: POLAR_ORGANIZATION_ID,
      label: String(machineId || "unknown").slice(0, 32),
    });
    // Some benefits reject activations outright; validation alone still unlocks.
    if (activation.status === 422 || activation.status === 409) {
      const detail = activation.data && activation.data.detail;
      const message = Array.isArray(detail) && detail[0] && detail[0].msg ? detail[0].msg : null;
      return { valid: false, error: message || "Alle Seats dieses Schlüssels sind belegt." };
    }
    if (activation.ok && activation.data) activationId = activation.data.id || null;
  }
  return { valid: true, tier, activationId, expiresAt: data.expires_at || null };
}

async function sha256Short(value) {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(String(value || "")));
  return bytesToHex(new Uint8Array(digest)).slice(0, 8);
}

// --- Seat ledger -----------------------------------------------------------
//
// An issued CL- key used to be valid forever on any number of machines: the
// signature only proves we minted it. The ledger is a KV namespace (env.SEATS)
// that records which machines hold a seat for a key, how many seats that key may
// have, and whether the key was revoked by a refund or cancellation.
//
// KV layout:
//   key:<keyId>                  -> { tier, seatLimit, status, revokedAt, ... }
//   seat:<keyId>:<machineId>     -> { seatId, email, tier, activatedAt, lastSeenAt }
//   order:<polarOrderId>         -> keyId
//
// keyId is sha256(licenseKey) truncated: stable across calls, and it never
// stores the key itself in the namespace.

const SEAT_LIMITS = { community: 1, pro: 1, team: 5, enterprise: null }; // null = unlimited
const KEY_PREFIX = "key:";
const SEAT_PREFIX = "seat:";
const ORDER_PREFIX = "order:";
const REVOCATION_EVENTS = new Set([
  "order.refunded",
  "order.canceled",
  "subscription.canceled",
  "subscription.revoked",
]);

export function seatLimitForTier(tier) {
  const key = String(tier || "").toLowerCase();
  return Object.prototype.hasOwnProperty.call(SEAT_LIMITS, key) ? SEAT_LIMITS[key] : 1;
}

async function sha256Hex(value) {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(String(value || "")));
  return bytesToHex(new Uint8Array(digest));
}

export async function keyIdOf(licenseKey) {
  return (await sha256Hex(licenseKey)).slice(0, 32);
}

function seatStore(env) {
  const kv = env && env.SEATS;
  return kv && typeof kv.get === "function" && typeof kv.put === "function" ? kv : null;
}

async function kvJson(kv, name) {
  const raw = await kv.get(name, "json");
  if (raw === null || raw === undefined) return null;
  if (typeof raw === "string") {
    try {
      return JSON.parse(raw);
    } catch {
      return null;
    }
  }
  return raw;
}

async function kvNames(kv, prefix) {
  const names = [];
  let cursor;
  do {
    const page = await kv.list({ prefix, ...(cursor ? { cursor } : {}) });
    for (const entry of (page && page.keys) || []) names.push(entry.name);
    cursor = page && page.list_complete === false ? page.cursor : undefined;
  } while (cursor);
  return names;
}

function seatKey(keyId, machineId) {
  return `${SEAT_PREFIX}${keyId}:${encodeURIComponent(String(machineId))}`;
}

async function listSeats(kv, keyId) {
  const seats = [];
  for (const name of await kvNames(kv, `${SEAT_PREFIX}${keyId}:`)) {
    const seat = await kvJson(kv, name);
    if (!seat) continue;
    seats.push({
      ...seat,
      machineId: seat.machineId || decodeURIComponent(name.slice((SEAT_PREFIX + keyId + ":").length)),
    });
  }
  return seats;
}

/**
 * Registers a key on first use and returns its record. An existing record wins,
 * so a seat limit raised by hand (or a revocation) is never overwritten here.
 */
async function ensureKeyRecord(kv, keyId, { tier, seatLimit }) {
  const existing = await kvJson(kv, KEY_PREFIX + keyId);
  if (existing) return existing;
  const record = {
    tier,
    seatLimit: seatLimit === undefined ? seatLimitForTier(tier) : seatLimit,
    status: "active",
    createdAt: new Date().toISOString(),
    revokedAt: null,
    revokedReason: null,
  };
  await kv.put(KEY_PREFIX + keyId, JSON.stringify(record));
  return record;
}

async function revokeKey(kv, keyId, reason) {
  const record = (await kvJson(kv, KEY_PREFIX + keyId)) || {
    tier: "pro",
    seatLimit: 1,
    createdAt: new Date().toISOString(),
  };
  await kv.put(
    KEY_PREFIX + keyId,
    JSON.stringify({
      ...record,
      status: "revoked",
      revokedAt: new Date().toISOString(),
      revokedReason: reason || "revoked",
    }),
  );
  const seats = await listSeats(kv, keyId);
  for (const seat of seats) await kv.delete(seatKey(keyId, seat.machineId));
  return seats.length;
}

// Standard Webhooks (Svix) verification, the format Polar sends.
export async function verifyWebhookSignature(headers, rawBody, secret) {
  const id = headers.get("webhook-id");
  const timestamp = headers.get("webhook-timestamp");
  const signatureHeader = headers.get("webhook-signature");
  if (!id || !timestamp || !signatureHeader) return false;
  const age = Math.abs(Date.now() / 1000 - Number(timestamp));
  if (!Number.isFinite(age) || age > WEBHOOK_TOLERANCE_SECONDS) return false;
  const raw = String(secret).startsWith("whsec_") ? String(secret).slice(6) : String(secret);
  let keyBytes;
  try {
    keyBytes = base64ToBytes(raw);
  } catch {
    return false;
  }
  const key = await crypto.subtle.importKey("raw", keyBytes, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const signedContent = `${id}.${timestamp}.${rawBody}`;
  const signature = bytesToBase64(
    new Uint8Array(await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(signedContent))),
  );
  return String(signatureHeader)
    .split(" ")
    .map((entry) => entry.trim())
    .some((entry) => {
      const [version, value] = entry.split(",");
      return version === "v1" && timingSafeEqual(value, signature);
    });
}

function tierFromOrder(order) {
  const product = String((order && order.product && order.product.name) || "").toLowerCase();
  if (product.includes("enterprise")) return "enterprise";
  if (product.includes("team") || product.includes("kanzlei")) return "team";
  return "pro";
}

function expiresInOneYear() {
  const date = new Date();
  date.setFullYear(date.getFullYear() + 1);
  return date.toISOString().slice(0, 10);
}

function escapeHtml(value) {
  return String(value).replace(/[&<>"]/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[char]);
}

function licenseEmail({ licensee, tier, licenseKey, expiresAt }) {
  const label = TIER_LABELS[tier] || TIER_LABELS.pro;
  const subject = `Ihr ${label} Lizenzschlüssel`;
  const text = [
    `Hallo ${licensee},`,
    "",
    "vielen Dank für Ihren Kauf. Ihr Lizenzschlüssel:",
    "",
    licenseKey,
    "",
    `Tarif: ${label}`,
    `Gültig bis: ${expiresAt}`,
    "",
    `Aktivierung im Browser: ${SITE_ORIGIN} → "Lizenz aktivieren"`,
    `Aktivierung in der CLI: clauselens login --email ${"<Ihre E-Mail>"} --key ${licenseKey}`,
    "",
    "Bewahren Sie den Schlüssel auf. Bei Fragen: info@kellersystems.dev",
  ].join("\n");
  const html = [
    `<p>Hallo ${escapeHtml(licensee)},</p>`,
    "<p>vielen Dank für Ihren Kauf. Ihr Lizenzschlüssel:</p>",
    `<p><strong style="font-family:ui-monospace,monospace">${escapeHtml(licenseKey)}</strong></p>`,
    `<p>Tarif: ${escapeHtml(label)}<br>Gültig bis: ${escapeHtml(expiresAt)}</p>`,
    `<p>Im Browser: <a href="${SITE_ORIGIN}">${SITE_ORIGIN}</a> → "Lizenz aktivieren"<br>`,
    `In der CLI: <code>clauselens login --email &lt;Ihre E-Mail&gt; --key ${escapeHtml(licenseKey)}</code></p>`,
    "<p>Bewahren Sie den Schlüssel auf. Bei Fragen: info@kellersystems.dev</p>",
  ].join("\n");
  return { subject, text, html };
}

async function sendLicenseEmail({ email, licensee, tier, licenseKey, expiresAt }, env) {
  const apiKey = secretOf(env && env.RESEND_API_KEY);
  if (!apiKey) return { sent: false, permanent: true, error: "RESEND_API_KEY ist nicht konfiguriert." };
  const mail = licenseEmail({ licensee, tier, licenseKey, expiresAt });
  let resp;
  try {
    resp = await fetch(RESEND_ENDPOINT, {
      method: "POST",
      headers: { Authorization: `Bearer ${apiKey}`, "Content-Type": "application/json" },
      body: JSON.stringify({
        from: (env && env.LICENSE_FROM_EMAIL) || "ClauseLens <lizenz@kellersystems.dev>",
        to: [email],
        subject: mail.subject,
        text: mail.text,
        html: mail.html,
      }),
    });
  } catch (err) {
    return { sent: false, error: String(err && err.message) };
  }
  if (!resp.ok) {
    const detail = await resp.text().catch(() => "");
    return { sent: false, error: `Resend HTTP ${resp.status}${detail ? ": " + detail.slice(0, 200) : ""}` };
  }
  const data = await resp.json().catch(() => ({}));
  return { sent: true, id: data.id || null };
}

async function handleSeatVerify(request, env) {
  let body;
  try {
    body = await request.json();
  } catch {
    return json(400, { error: "JSON-Body erforderlich." });
  }
  const email = String(body.email || "").trim();
  const licenseKey = String(body.licenseKey || "").trim();
  const machineId = String(body.machineId || "").trim();
  // The browser has no e-mail to send; the CLI passes one for the session label.
  if (!licenseKey) {
    return json(400, { error: "Lizenzschlüssel ist erforderlich." });
  }
  if (!machineId) {
    return json(400, { error: "Geräte-ID ist erforderlich." });
  }
  const signingKey = secretOf(env && env.LICENSE_SIGNING_KEY);
  if (!signingKey) {
    return json(503, { error: "LICENSE_SIGNING_KEY ist nicht konfiguriert." });
  }

  // Polar issues CLA-/LENS- style keys; only CL- keys carry our own signature.
  if (!licenseKey.startsWith("CL-")) {
    const polar = await verifyPolarSeat(licenseKey, machineId);
    if (!polar.valid) return json(401, { error: polar.error });
    const seatId = polar.activationId || `seat_polar_${machineId.slice(0, 8)}`;
    const token = await issueLicenseToken(
      { tier: polar.tier, seatId, machineId, email: email || null },
      signingKey,
    );
    return json(200, {
      valid: true,
      tier: polar.tier,
      seatId,
      activatedAt: new Date().toISOString(),
      expiresAt: polar.expiresAt,
      token,
    });
  }

  const license = await verifyClLicense(licenseKey, secretOf(env && env.LICENSE_SECRET));
  if (!license.valid) return json(401, { error: `Ungültiger Lizenzschlüssel: ${license.error}` });

  const keyId = await keyIdOf(licenseKey);
  const kv = seatStore(env);
  // Fail closed: without the ledger one key could run on an unlimited number of
  // machines. Production must bind SEATS; unit tests opt into the stateless
  // path explicitly instead of this being the silent default (MASTER_PLAN § 5).
  if (!kv && String((env && env.ALLOW_STATELESS_TEST) || "") !== "1") {
    return json(503, {
      error:
        "Seat-Ledger ist nicht konfiguriert (SEATS-Binding fehlt). Ohne Ledger lässt sich kein Seat verbindlich zählen; die Aktivierung wird abgelehnt.",
    });
  }
  let seatId = `seat_${await sha256Short(machineId)}`;
  let activatedAt = new Date().toISOString();
  let seatsUsed = null;
  let seatLimit = seatLimitForTier(license.tier);

  if (kv) {
    const record = await ensureKeyRecord(kv, keyId, { tier: license.tier });
    if (record.status === "revoked") {
      return json(403, {
        error:
          "Dieser Lizenzschlüssel wurde widerrufen (z. B. nach Rückerstattung oder Kündigung) und kann nicht mehr aktiviert werden.",
        revokedAt: record.revokedAt || null,
      });
    }
    seatLimit = record.seatLimit === undefined ? seatLimitForTier(license.tier) : record.seatLimit;

    const seats = await listSeats(kv, keyId);
    const existing = seats.find((seat) => seat.machineId === machineId);
    if (!existing && seatLimit !== null && seats.length >= seatLimit) {
      return json(409, {
        error: `Alle ${seatLimit} Seats dieses Lizenzschlüssels sind belegt. Geben Sie ein Gerät frei (clauselens logout) oder erweitern Sie die Lizenz.`,
        seatsUsed: seats.length,
        seatLimit,
      });
    }

    seatId = (existing && existing.seatId) || seatId;
    activatedAt = (existing && existing.activatedAt) || activatedAt;
    await kv.put(
      seatKey(keyId, machineId),
      JSON.stringify({
        seatId,
        email: email || null,
        tier: license.tier,
        activatedAt,
        lastSeenAt: new Date().toISOString(),
      }),
    );

    // Compensating check: KV has no conditional write, so two simultaneous
    // activations can both pass the count above. The loser removes its own seat.
    const after = await listSeats(kv, keyId);
    if (!existing && seatLimit !== null && after.length > seatLimit) {
      await kv.delete(seatKey(keyId, machineId));
      return json(409, {
        error: `Alle ${seatLimit} Seats dieses Lizenzschlüssels sind belegt.`,
        seatsUsed: seatLimit,
        seatLimit,
      });
    }
    seatsUsed = after.length;
  }

  const token = await issueLicenseToken({ tier: license.tier, seatId, machineId, email: email || null }, signingKey);
  return json(200, {
    valid: true,
    tier: license.tier,
    seatId,
    activatedAt,
    expiresAt: license.expiresAt,
    token,
    // Only reachable with ALLOW_STATELESS_TEST=1 (unit tests). A production
    // worker without the SEATS binding fails closed above instead of handing
    // out unlimited seats.
    seatLedger: kv ? "kv" : "not-configured",
    ...(kv ? { seatsUsed, seatLimit } : {}),
  });
}

// Releases the seat held by one machine (clauselens logout, browser logout).
async function handleSeatDeactivate(request, env) {
  let body;
  try {
    body = await request.json();
  } catch {
    return json(400, { error: "JSON-Body erforderlich." });
  }
  const licenseKey = String(body.licenseKey || "").trim();
  const machineId = String(body.machineId || "").trim();
  if (!licenseKey) return json(400, { error: "Lizenzschlüssel ist erforderlich." });
  if (!machineId) return json(400, { error: "Geräte-ID ist erforderlich." });

  // Polar keeps its own activation record, so a logout has to release the
  // activation there as well — otherwise a customer who wipes a laptop keeps
  // occupying a seat until they find the customer portal.
  if (!licenseKey.startsWith("CL-")) {
    // Polar's /deactivate identifies the activation by activation_id, not by the
    // activation label (an /activate-only field). Without it Polar answers 422
    // and the seat stays booked forever, which is exactly the silent failure the
    // old label-based call produced in production.
    const activationId = String(body.seatId || body.activationId || "").trim();
    if (!activationId) {
      return json(400, {
        error:
          "Für Polar-Schlüssel ist die Aktivierungs-ID erforderlich (seatId aus der Anmeldung). Ohne sie kann der Seat nicht freigegeben werden.",
      });
    }
    const released = await polarFetch("/deactivate", {
      key: licenseKey,
      organization_id: POLAR_ORGANIZATION_ID,
      activation_id: activationId,
    });
    if (released.status === 0) {
      return json(502, {
        error:
          "Polar ist nicht erreichbar; der Seat wurde nicht freigegeben. Erneut versuchen oder im Polar-Kundenportal freigeben.",
      });
    }
    // 404/422: Polar kennt den Schlüssel nicht oder die Aktivierung ist bereits
    // beendet — der Seat ist frei, das ist kein Fehler für den Kunden.
    if (released.status === 404 || released.status === 422) {
      return json(200, {
        released: false,
        seatLedger: "polar",
        message: "Polar meldet keine offene Aktivierung für diesen Schlüssel; der Seat ist bereits frei.",
      });
    }
    if (!released.ok) {
      return json(502, { error: `Polar konnte den Seat nicht freigeben (HTTP ${released.status}).` });
    }
    return json(200, { released: true, seatLedger: "polar" });
  }

  // Holding the key is the authorisation to release one of its seats.
  const license = await verifyClLicense(licenseKey, secretOf(env && env.LICENSE_SECRET));
  if (!license.valid) return json(401, { error: `Ungültiger Lizenzschlüssel: ${license.error}` });

  const kv = seatStore(env);
  if (!kv) return json(503, { error: "Seat-Ledger ist nicht konfiguriert (SEATS-Binding fehlt)." });

  const keyId = await keyIdOf(licenseKey);
  const existing = await kvJson(kv, seatKey(keyId, machineId));
  if (!existing) {
    const seats = await listSeats(kv, keyId);
    return json(200, {
      released: false,
      seatsUsed: seats.length,
      message: "Für dieses Gerät war kein Seat aktiviert.",
    });
  }
  await kv.delete(seatKey(keyId, machineId));
  const seats = await listSeats(kv, keyId);
  return json(200, { released: true, seatId: existing.seatId || null, seatsUsed: seats.length });
}

// Refund / cancellation: revoke the key and free every seat it held.
async function handleRevocationEvent(event, env) {
  const kv = seatStore(env);
  if (!kv) return json(503, { error: "Seat-Ledger ist nicht konfiguriert (SEATS-Binding fehlt)." });

  const data = event.data || {};
  const metadata = data.metadata || {};
  const explicitKey = data.licenseKey || data.license_key || metadata.license_key || metadata.licenseKey;

  let keyId = null;
  if (explicitKey) {
    keyId = await keyIdOf(String(explicitKey));
  } else {
    const orderId = data.order_id || data.orderId || data.id;
    if (orderId) {
      const mapped = await kv.get(`${ORDER_PREFIX}${orderId}`);
      if (mapped) keyId = String(mapped);
    }
  }

  if (!keyId) {
    return json(200, {
      received: true,
      revoked: false,
      reason: "Zu diesem Ereignis ist kein Lizenzschlüssel hinterlegt.",
    });
  }

  const releasedSeats = await revokeKey(kv, keyId, event.type);
  return json(200, { received: true, revoked: true, releasedSeats });
}

async function handlePolarWebhook(request, env) {
  const secret = secretOf(env && env.POLAR_WEBHOOK_SECRET);
  if (!secret) {
    return json(503, { error: "POLAR_WEBHOOK_SECRET ist nicht konfiguriert." });
  }
  const rawBody = await request.text();
  if (!(await verifyWebhookSignature(request.headers, rawBody, secret))) {
    return json(401, { error: "Webhook-Signatur ungültig." });
  }
  let event;
  try {
    event = JSON.parse(rawBody);
  } catch {
    return json(400, { error: "Webhook-Body ist kein JSON." });
  }
  if (REVOCATION_EVENTS.has(event.type)) {
    return handleRevocationEvent(event, env);
  }
  if (event.type !== "order.created") {
    return json(200, { received: true, ignored: true });
  }
  const licenseSecret = secretOf(env && env.LICENSE_SECRET);
  if (!licenseSecret) {
    return json(503, { error: "LICENSE_SECRET ist nicht konfiguriert." });
  }
  const order = event.data || {};
  const licensee = (order.customer && (order.customer.name || order.customer.email)) || "ClauseLens Customer";
  const tier = tierFromOrder(order);
  const expiresAt = expiresInOneYear();
  const licenseKey = await generateLicense({
    tier,
    licensee: String(licensee),
    expiresAt,
    secret: licenseSecret,
  });

  // Register the key in the ledger and remember which order produced it, so a
  // later refund/cancellation event can be mapped back to this key.
  const kv = seatStore(env);
  if (kv) {
    const keyId = await keyIdOf(licenseKey);
    await ensureKeyRecord(kv, keyId, { tier });
    const orderId = order.id || order.order_id;
    if (orderId) await kv.put(`${ORDER_PREFIX}${orderId}`, keyId);
  }
  const customerEmail = String((order.customer && order.customer.email) || "").trim();
  const delivery = customerEmail
    ? await sendLicenseEmail({ email: customerEmail, licensee: String(licensee), tier, licenseKey, expiresAt }, env)
    : { sent: false, permanent: true, error: "Bestellung enthält keine Kunden-E-Mail." };
  const response = { received: true, tier, licensee, expiresAt, licenseKey, emailSent: delivery.sent };
  if (!delivery.sent) response.emailError = delivery.error;
  // A transient send failure returns 502 so Polar retries the delivery.
  if (customerEmail && !delivery.sent && !delivery.permanent) return json(502, response);
  return json(200, response);
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (request.method === "OPTIONS") return new Response(null, { status: 204, headers: CORS_HEADERS });
    if (url.pathname === "/api/v1/health" && request.method === "GET") {
      return json(200, { status: "ok", service: "clauselens-license", version: "1.0.0" });
    }
    if (url.pathname === "/api/v1/seats/verify" && request.method === "POST") {
      return handleSeatVerify(request, env);
    }
    if (url.pathname === "/api/v1/seats/deactivate" && request.method === "POST") {
      return handleSeatDeactivate(request, env);
    }
    if (
      (url.pathname === "/api/v1/webhook/polar" || url.pathname === "/api/v1/webhook/checkout") &&
      request.method === "POST"
    ) {
      return handlePolarWebhook(request, env);
    }
    return json(404, { error: "Nicht gefunden." });
  },
};
