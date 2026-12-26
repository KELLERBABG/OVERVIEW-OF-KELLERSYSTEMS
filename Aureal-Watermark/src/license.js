// src/license.js — Aureal Polar.sh Commercial License Validator & Offline Manager
//
// The offline cache keeps the licence key so a cached licence can be re-checked:
// revocation, refund, disablement and key rotation only exist on Polar's side, and
// an activation alone cannot know about them. Audio processing never calls the
// network; only activation and the periodic licence check do.
import fs from "node:fs";
import path from "node:path";
import os from "node:os";

export const POLAR_ORGANIZATION_ID = "6898f4c5-7bc8-4ec5-bc97-a16b69b0498c";
export const POLAR_VALIDATE_URL = "https://api.polar.sh/v1/customer-portal/license-keys/validate";
export const POLAR_ACTIVATE_URL = "https://api.polar.sh/v1/customer-portal/license-keys/activate";

/** How long a cached licence is trusted before it is checked with Polar again. */
export const LICENSE_CHECK_TTL_MS = 7 * 24 * 60 * 60 * 1000;

const REQUEST_TIMEOUT_MS = 8000;
const ACTIVATE_TIMEOUT_MS = 15000;

/**
 * Returns the path to the local offline license storage file.
 * `AUREAL_LICENSE_PATH` overrides it (tests and isolated runs).
 */
export function getLicenseStoragePath() {
  if (process.env.AUREAL_LICENSE_PATH) return process.env.AUREAL_LICENSE_PATH;
  const dir = path.join(os.homedir(), ".aureal");
  return path.join(dir, "license.json");
}

/**
 * Generates a default device label for activation.
 */
export function getDeviceLabel() {
  try {
    return `${os.hostname()} (${os.platform()} ${os.arch()})`;
  } catch {
    return "Aureal Workstation";
  }
}

/**
 * Validates a Polar license key without activating a new machine seat.
 * Zero audio data is transmitted; only the key string is sent to Polar.
 *
 * @param {string} key
 * @param {{ activationId?: string | null }} [options]
 * @returns {Promise<{ valid: boolean, data?: object, error?: string, httpStatus?: number, definitive?: boolean }>}
 */
export async function validatePolarKey(key, options = {}) {
  const cleanKey = String(key || "").trim().toUpperCase();
  if (!cleanKey) {
    return { valid: false, error: "Empty license key.", httpStatus: 0, definitive: true };
  }

  const payload = {
    key: cleanKey,
    organization_id: POLAR_ORGANIZATION_ID
  };
  if (options.activationId) payload.activation_id = options.activationId;

  try {
    const res = await fetch(POLAR_VALIDATE_URL, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
      signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS)
    });

    const body = await res.json().catch(() => null);

    if (res.ok && body && (body.status === "granted" || body.status === "active")) {
      return { valid: true, data: body, httpStatus: res.status, definitive: true };
    }

    // Only Polar's documented 404 (not found, revoked, disabled or expired) or an
    // explicit revoked/disabled status clears a cached licence. 400/403/422 are
    // request/usage/permission errors and 429/5xx are transient: keep the cache.
    const revokedExplicitly = !!body && (body.status === "revoked" || body.status === "disabled");
    const detail = body && (body.detail || body.error)
      ? (body.detail || body.error)
      : revokedExplicitly
        ? `license key is ${body.status}`
        : `HTTP ${res.status}`;
    const definitive = res.status === 404 || revokedExplicitly;
    return { valid: false, error: `License invalid: ${detail}`, httpStatus: res.status, definitive };
  } catch (err) {
    return {
      valid: false,
      error: `Network error validating license: ${err.message || err}`,
      httpStatus: 0,
      definitive: false
    };
  }
}

/**
 * Activates a Polar license key and persists credentials locally.
 * A failed activation is final: validation is not a substitute, because a key at
 * its activation limit also validates successfully and that fallback would grant
 * a seat Polar refused.
 *
 * @param {string} key
 * @param {string} [label]
 * @returns {Promise<{ success: boolean, license?: object, error?: string, httpStatus?: number }>}
 */
export async function activatePolarKey(key, label) {
  const cleanKey = String(key || "").trim().toUpperCase();
  if (!cleanKey) {
    return { success: false, error: "Empty license key.", httpStatus: 0 };
  }

  const deviceLabel = label || getDeviceLabel();

  try {
    const res = await fetch(POLAR_ACTIVATE_URL, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        key: cleanKey,
        organization_id: POLAR_ORGANIZATION_ID,
        label: deviceLabel
      }),
      signal: AbortSignal.timeout(ACTIVATE_TIMEOUT_MS)
    });

    const body = await res.json().catch(() => null);
    // Current customer-portal responses nest the key under `license_key`; older
    // responses were flat. Accept both instead of silently falling through.
    const licenseKey = body && body.license_key ? body.license_key : body;

    if (res.ok && body && licenseKey && (licenseKey.status === "granted" || licenseKey.status === "active")) {
      const now = new Date().toISOString();
      const record = {
        key: cleanKey,
        displayKey: licenseKey.display_key || maskKey(cleanKey),
        status: licenseKey.status,
        customerEmail: licenseKey.customer?.email || licenseKey.user?.email || null,
        customerName: licenseKey.customer?.name || licenseKey.user?.public_name || null,
        benefitId: licenseKey.benefit_id || null,
        activationId: body.id || body.activation?.id || null,
        licenseKeyId: body.license_key_id || licenseKey.id || null,
        activatedAt: now,
        lastCheckedAt: now,
        expiresAt: licenseKey.expires_at || null,
        deviceLabel,
        organizationId: POLAR_ORGANIZATION_ID
      };

      saveLocalLicense(record);
      return { success: true, license: record, httpStatus: res.status };
    }

    const detail = body && (body.detail || body.error) ? (body.detail || body.error) : `HTTP ${res.status}`;
    const hint =
      res.status === 403
        ? ". The key is revoked, disabled, expired, or already at its activation limit. A key on a product that does not use activations can be validated in the Studio."
        : "";
    return { success: false, error: `Activation failed: ${detail}${hint}`, httpStatus: res.status };
  } catch (err) {
    return { success: false, error: `Activation error: ${err.message || err}`, httpStatus: 0 };
  }
}

/**
 * Saves a license record to local offline storage, including the key that a later
 * revalidation needs. The file is written with mode 0600 where the platform
 * supports it; Windows does not apply that mode.
 * @param {object} record
 */
export function saveLocalLicense(record) {
  try {
    const filePath = getLicenseStoragePath();
    const dir = path.dirname(filePath);
    if (!fs.existsSync(dir)) {
      fs.mkdirSync(dir, { recursive: true });
    }
    const recordToWrite = { ...record };
    fs.writeFileSync(filePath, JSON.stringify(recordToWrite, null, 2), { encoding: "utf8", mode: 0o600 });
    try {
      fs.chmodSync(filePath, 0o600);
    } catch {}
  } catch (err) {
    console.warn(`[Aureal License] Could not write offline license file: ${err.message}`);
  }
}

/**
 * Reads local license record from storage.
 * @returns {object|null}
 */
export function loadLocalLicense() {
  try {
    const filePath = getLicenseStoragePath();
    if (!fs.existsSync(filePath)) return null;
    const raw = fs.readFileSync(filePath, "utf8");
    const parsed = JSON.parse(raw);
    if (parsed && (parsed.status === "granted" || parsed.status === "active")) {
      if (parsed.expiresAt) {
        const exp = new Date(parsed.expiresAt).getTime();
        if (Date.now() > exp) return null;
      }
      return parsed;
    }
    return null;
  } catch {
    return null;
  }
}

/**
 * Re-checks a cached licence with Polar when it is older than `maxAgeMs`.
 * - `valid`       the key is still granted; the record was refreshed.
 * - `revoked`     Polar refused it (revoked/disabled/expired/not found); the cache was cleared.
 * - `unavailable` could not reach Polar; the cached record is kept.
 * - `unverifiable` the cached record has no key (written before key retention).
 * - `fresh` / `none` nothing to do.
 *
 * @param {{ maxAgeMs?: number, force?: boolean }} [options]
 * @returns {Promise<{ status: string, record?: object|null, error?: string }>}
 */
export async function refreshLocalLicense(options = {}) {
  const maxAgeMs = Number.isFinite(options.maxAgeMs) ? options.maxAgeMs : LICENSE_CHECK_TTL_MS;
  const record = loadLocalLicense();
  if (!record) return { status: "none", record: null };

  const last = record.lastCheckedAt ? Date.parse(record.lastCheckedAt) : NaN;
  if (!options.force && Number.isFinite(last) && Date.now() - last < maxAgeMs) {
    return { status: "fresh", record };
  }

  if (!record.key) {
    return { status: "unverifiable", record, error: "cached licence has no key to revalidate" };
  }

  const res = await validatePolarKey(record.key, { activationId: record.activationId });
  if (res.valid) {
    const data = res.data || {};
    const updated = {
      ...record,
      displayKey: data.display_key || record.displayKey,
      status: data.status || record.status,
      customerEmail: data.customer?.email || data.user?.email || record.customerEmail || null,
      customerName: data.customer?.name || data.user?.public_name || record.customerName || null,
      benefitId: data.benefit_id || record.benefitId || null,
      expiresAt: data.expires_at !== undefined ? data.expires_at : record.expiresAt,
      lastCheckedAt: new Date().toISOString()
    };
    saveLocalLicense(updated);
    return { status: "valid", record: updated };
  }

  if (res.definitive) {
    clearLocalLicense();
    return { status: "revoked", record: null, error: res.error };
  }

  return { status: "unavailable", record, error: res.error };
}

/**
 * Deletes local offline license file.
 */
export function clearLocalLicense() {
  try {
    const filePath = getLicenseStoragePath();
    if (fs.existsSync(filePath)) {
      fs.unlinkSync(filePath);
    }
    return true;
  } catch {
    return false;
  }
}

/**
 * Masks a license key string for safe UI / log display.
 */
export function maskKey(key) {
  const str = String(key || "").trim();
  if (str.length <= 8) return "****";
  return `****-${str.slice(-8)}`;
}

/**
 * Returns overall license status for current execution context.
 */
export function getLicenseStatus() {
  const lic = loadLocalLicense();
  if (lic) {
    return {
      isLicensed: true,
      tier: "commercial_pro",
      tierLabel: "Commercial Pro License (Active)",
      customer: lic.customerEmail || lic.customerName || "Verified Customer",
      displayKey: lic.displayKey || maskKey(lic.key),
      activatedAt: lic.activatedAt,
      expiresAt: lic.expiresAt || "Perpetual / No Expiry"
    };
  }
  return {
    isLicensed: false,
    tier: "community_noncommercial",
    tierLabel: "Community Evaluation (PolyForm Noncommercial 1.0.0)",
    customer: null,
    displayKey: null,
    activatedAt: null,
    expiresAt: null
  };
}
