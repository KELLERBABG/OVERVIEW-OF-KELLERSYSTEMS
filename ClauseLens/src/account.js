"use strict";

import os from "node:os";
import path from "node:path";
import { readFileSync, writeFileSync, mkdirSync, unlinkSync, existsSync } from "node:fs";
import { createHash } from "node:crypto";
import { verifyLicenseToken, TIER_ENTITLEMENTS, TIERS } from "./licensing.js";
import { parseLicenceFile, verifyLicence } from "./ed25519-licence.js";

export const DEFAULT_LICENSE_SERVER =
  process.env.CLAUSELENS_AUTH_SERVER || "https://license.kellersystems.dev";


/**
 * Generates a unique, deterministic hardware/device fingerprint for per-seat binding.
 */
export function getMachineFingerprint() {
  const parts = [
    os.platform(),
    os.arch(),
    os.hostname(),
    os.cpus()?.[0]?.model || "cpu",
    String(os.totalmem() || 0),
    os.userInfo()?.username || "user",
  ];
  return createHash("sha256").update(parts.join("|")).digest("hex").slice(0, 32);
}

/**
 * Returns the path to the local credentials store (~/.clauselens/account.json).
 */
export function getCredentialsPath() {
  const home = os.homedir() || process.env.USERPROFILE || process.cwd();
  return path.join(home, ".clauselens", "account.json");
}

export function loadStoredAccount() {
  const credPath = getCredentialsPath();
  if (!existsSync(credPath)) return null;
  try {
    const raw = readFileSync(credPath, "utf-8");
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

export function saveStoredAccount(accountData) {
  const credPath = getCredentialsPath();
  mkdirSync(path.dirname(credPath), { recursive: true });
  writeFileSync(credPath, JSON.stringify(accountData, null, 2), "utf-8");
}

export function clearStoredAccount() {
  const credPath = getCredentialsPath();
  if (existsSync(credPath)) {
    try {
      unlinkSync(credPath);
    } catch {
      // Ignore
    }
  }
}

function testAccount(override = {}) {
  return {
    email: override.licensee || "harness@clauselens.local",
    licenseKey: "HARNESS",
    tier: override.tier || "pro",
    seatId: "seat_harness",
    machineId: getMachineFingerprint(),
    activatedAt: new Date(0).toISOString(),
    expiresAt: override.expiresAt || null,
    token: null,
  };
}

async function requestSeat(base, payload) {
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 6000);
  try {
    const resp = await fetch(`${base}/api/v1/seats/verify`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
      signal: controller.signal,
    });
    const data = await resp.json().catch(() => null);
    return { ok: resp.ok, status: resp.status, data };
  } finally {
    clearTimeout(timeout);
  }
}

/**
 * Releases this machine's seat on the licence server so another device can take
 * it immediately. Best effort: logging out locally must never fail because the
 * network is unreachable.
 */
export async function deactivateSeatOnline({
  licenseKey,
  machineId = getMachineFingerprint(),
  // Polar identifies the activation by this id; it is issued at login
  // (activationId) and stored as seatId. CL- keys do not need it.
  seatId = null,
  authServer = DEFAULT_LICENSE_SERVER,
  timeoutMs = 6000,
} = {}) {
  if (!licenseKey || !machineId) {
    return { released: false, error: "Lizenzschlüssel und Geräte-ID erforderlich." };
  }
  const payload = JSON.stringify({
    licenseKey: String(licenseKey).trim(),
    machineId,
    ...(seatId ? { seatId: String(seatId) } : {}),
  });
  const attempt = async (base) => {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
      const resp = await fetch(`${base}/api/v1/seats/deactivate`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: payload,
        signal: controller.signal,
      });
      const data = await resp.json().catch(() => null);
      return { ok: resp.ok, status: resp.status, data };
    } catch (err) {
      return { ok: false, status: 0, data: null, error: String(err && err.message) };
    } finally {
      clearTimeout(timer);
    }
  };

  const resp = await attempt(authServer);
  // A 403 is Cloudflare's bot filter, not a licence decision. There is no second
  // hostname to retry against: a personal *.workers.dev domain is not something a
  // law firm can whitelist, so the block is surfaced together with its remedy.
  if (resp.status === 403) {
    return {
      released: false,
      error:
        `Der Lizenzserver hat den Aufruf mit HTTP 403 abgewiesen (Bot-Schutz der Zone ${authServer}). ` +
        "Fuer CLI-Clients ist dort eine WAF-Ausnahme fuer POST /api/v1/seats/* erforderlich.",
    };
  }
  if (!resp.ok) {
    return { released: false, error: (resp.data && resp.data.error) || resp.error || `HTTP ${resp.status}` };
  }
  return resp.data || { released: false };
}

function reusableSeat(stored, licenseKey, machineId, publicKey) {
  if (!stored || stored.licenseKey !== licenseKey || stored.machineId !== machineId) return null;
  const session = verifyLicenseToken(stored.token, { machineId, publicKey });
  return session.valid ? { ...stored, valid: true, offline: true } : null;
}

/**
 * Activates a seat online. The worker checks the key (CL- or Polar) and returns a
 * seven-day token, so later runs need no network.
 */
export async function verifySeatOnline({
  email,
  licenseKey,
  machineId = getMachineFingerprint(),
  authServer = DEFAULT_LICENSE_SERVER,
  publicKey,
}) {
  if (!email || !email.includes("@")) {
    return {
      valid: false,
      error: "Gültige E-Mail-Adresse für den Benutzeraccount erforderlich.",
    };
  }
  if (!licenseKey) {
    return {
      valid: false,
      error: "Lizenzschlüssel für Seat-Aktivierung erforderlich.",
    };
  }

  const cleanKey = String(licenseKey).trim();
  const payload = {
    email: email.trim().toLowerCase(),
    licenseKey: cleanKey,
    machineId,
    platform: os.platform(),
    timestamp: new Date().toISOString(),
  };

  try {
    const resp = await requestSeat(authServer, payload);
    if (resp.status === 403) {
      // Deliberately no fallback host: retrying on a personal *.workers.dev
      // domain would add a second egress endpoint that no CISO can whitelist.
      // Fail loudly and name the configuration fix instead.
      return {
        valid: false,
        error:
          `Der Lizenzserver hat den Aufruf mit HTTP 403 blockiert (Bot-Schutz der Zone ${authServer}). ` +
          "Auf der Zone muss eine WAF-Ausnahme fuer POST /api/v1/seats/* eingerichtet werden.",
      };
    }

    if (resp.ok) {
      const data = resp.data || {};
      if (!data.token) {
        return { valid: false, error: "Der Lizenzserver hat keine Lizenzsitzung ausgestellt." };
      }
      return {
        valid: true,
        email: payload.email,
        licenseKey: cleanKey,
        tier: data.tier,
        seatId: data.seatId || `seat_${machineId.slice(0, 8)}`,
        machineId,
        activatedAt: data.activatedAt || new Date().toISOString(),
        expiresAt: data.expiresAt || null,
        token: data.token,
      };
    }

    // Outage or quota: keep a still valid session instead of blocking the user.
    if (resp.status === 429 || resp.status >= 500) {
      const kept = reusableSeat(loadStoredAccount(), cleanKey, machineId, publicKey);
      if (kept) return kept;
    }
    const message = resp.data && resp.data.error;
    return {
      valid: false,
      error: message || `Online-Lizenzprüfung fehlgeschlagen (HTTP ${resp.status}).`,
    };
  } catch (err) {
    const unreachable = /fetch failed|ENOTFOUND|EAI_AGAIN|ECONNREFUSED|aborted|timed out/i.test(
      String(err && err.message),
    );
    if (unreachable || process.env.CLAUSELENS_ALLOW_OFFLINE_SEAT === "1" || authServer.includes("localhost")) {
      const kept = reusableSeat(loadStoredAccount(), cleanKey, machineId, publicKey);
      if (kept) return kept;
    }
    return {
      valid: false,
      error: `Online-Verbindung zum ClauseLens-Lizenzserver (${authServer}) fehlgeschlagen: ${err.message}.`,
    };
  }
}

// In-repo harness hook. Deliberately a function reference, never an environment
// variable: `CLAUSELENS_TEST_ACCOUNT=1` used to unlock every desktop install
// where NODE_ENV was unset. A shipped binary cannot be unlocked this way — only
// code already running inside this process (test/helpers/cli_harness.mjs) can.
let licenseOverride = null;

/**
 * Registers a licence provider for the in-repo CLI harness. Pass null to clear.
 */
export function setLicenseOverride(provider) {
  licenseOverride = typeof provider === "function" ? provider : null;
}

function readFileOrInline(value) {
  const raw = String(value || "").trim();
  if (!raw) return null;
  if (raw.startsWith("{") || raw.startsWith("-----BEGIN ")) return raw;
  return existsSync(raw) ? readFileSync(raw, "utf-8") : null;
}

/**
 * Checks an air-gapped Ed25519 enterprise licence when
 * CLAUSELENS_ENTERPRISE_LICENCE is configured. Fails closed if configured
 * without a valid licence or public key.
 */
export function resolveEnterpriseLicence({ machineId = getMachineFingerprint() } = {}) {
  const licSource = process.env.CLAUSELENS_ENTERPRISE_LICENCE;
  if (!licSource || !String(licSource).trim()) return null;

  const pubRaw = readFileOrInline(process.env.CLAUSELENS_ENTERPRISE_PUBLIC_KEY);
  if (!pubRaw) {
    return {
      valid: false,
      tier: TIERS.COMMUNITY,
      licensee: null,
      expiresAt: null,
      error: "CLAUSELENS_ENTERPRISE_LICENCE gesetzt, aber CLAUSELENS_ENTERPRISE_PUBLIC_KEY fehlt oder ist nicht lesbar.",
      entitlements: TIER_ENTITLEMENTS[TIERS.COMMUNITY],
      offlineEnterprise: true,
    };
  }
  const licRaw = readFileOrInline(licSource);
  if (!licRaw) {
    return {
      valid: false,
      tier: TIERS.COMMUNITY,
      licensee: null,
      expiresAt: null,
      error: `Enterprise-Lizenzdatei nicht lesbar: ${licSource}`,
      entitlements: TIER_ENTITLEMENTS[TIERS.COMMUNITY],
      offlineEnterprise: true,
    };
  }
  try {
    const parsed = parseLicenceFile(licRaw);
    const check = verifyLicence(parsed, pubRaw, { machineId });
    if (!check.valid) {
      return {
        valid: false,
        tier: TIERS.COMMUNITY,
        licensee: null,
        expiresAt: null,
        error: check.error || "Enterprise-Lizenz ungültig.",
        code: check.code || "LICENCE_INVALID",
        entitlements: TIER_ENTITLEMENTS[TIERS.COMMUNITY],
        offlineEnterprise: true,
      };
    }
    return {
      valid: true,
      tier: TIERS.ENTERPRISE,
      licensee: check.claims.licensee || check.claims.licenceId || "Enterprise",
      expiresAt: check.claims.expiresAt || null,
      error: null,
      entitlements: TIER_ENTITLEMENTS[TIERS.ENTERPRISE],
      offlineEnterprise: true,
      claims: check.claims,
      fingerprint: check.fingerprint,
    };
  } catch (err) {
    return {
      valid: false,
      tier: TIERS.COMMUNITY,
      licensee: null,
      expiresAt: null,
      error: err.message,
      entitlements: TIER_ENTITLEMENTS[TIERS.COMMUNITY],
      offlineEnterprise: true,
    };
  }
}

/**
 * Licences the local device from the stored session token or an air-gapped
 * Ed25519 enterprise licence.
 */
export function resolveActiveLicense({ machineId = getMachineFingerprint(), publicKey } = {}) {
  if (licenseOverride) {
    const override = licenseOverride({ machineId });
    if (override && typeof override === "object") return override;
  }
  const enterprise = resolveEnterpriseLicence({ machineId });
  if (enterprise) return enterprise;
  const stored = loadStoredAccount();
  if (!stored) {
    return {
      valid: false,
      tier: TIERS.COMMUNITY,
      licensee: null,
      expiresAt: null,
      error: "Keine Lizenzsitzung auf diesem Gerät. Bitte anmelden: clauselens login --email <email> --key <lizenzschlüssel>",
      entitlements: TIER_ENTITLEMENTS[TIERS.COMMUNITY],
    };
  }
  return verifyLicenseToken(stored.token, { machineId, publicKey });
}

/**
 * Enforces that an active account and valid seat (or air-gapped Ed25519
 * enterprise licence) are present.
 */
export function requireActiveAccount({ publicKey } = {}) {
  // Harness override (in-repo tests only; not reachable from an env variable).
  if (licenseOverride) {
    const override = licenseOverride({ machineId: getMachineFingerprint() });
    if (!override || !override.valid) {
      throw new Error((override && override.error) || "Lizenz ungültig.");
    }
    return testAccount(override);
  }

  const enterprise = resolveEnterpriseLicence();
  if (enterprise) {
    if (!enterprise.valid) throw new Error(enterprise.error || "Enterprise-Lizenz ungültig.");
    return {
      email: enterprise.claims?.contactEmail || "enterprise-offline@clauselens.local",
      licenseKey: enterprise.claims?.licenceId || "ED25519-ENTERPRISE",
      tier: TIERS.ENTERPRISE,
      seatId: `offline_${enterprise.fingerprint}`,
      machineId: getMachineFingerprint(),
      activatedAt: enterprise.claims?.notBefore || new Date(0).toISOString(),
      expiresAt: enterprise.expiresAt,
      token: null,
      offlineEnterprise: true,
    };
  }

  const stored = loadStoredAccount();
  if (!stored || !stored.email) {
    throw new Error(
      "Account erforderlich! Diese Software erfordert einen aktivierten Benutzeraccount mit Lizenz-Seat.\n" +
      "Bitte führen Sie folgenden Befehl aus:\n" +
      "  clauselens login --email <ihre-email> --key <lizenzschluessel>\n" +
      "Ihren Lizenzschlüssel erhalten Sie nach dem Kauf per E-Mail."
    );
  }

  const currentMachineId = getMachineFingerprint();
  if (stored.machineId && stored.machineId !== currentMachineId) {
    throw new Error(
      "Geräte-Fehlbindung: Dieser Account-Seat ist an ein anderes Gerät gebunden.\n" +
      "Bitte reaktivieren Sie den Seat mit: clauselens login --email " + stored.email + " --key " + stored.licenseKey
    );
  }

  const session = verifyLicenseToken(stored.token, { machineId: currentMachineId, publicKey });
  if (!session.valid) throw new Error(session.error);

  return stored;
}
