/**
 * Licensing core for the BauVisier desktop application.
 *
 * The trial runs from the first start; a license is a Polar license key. The
 * entitlement decision is pure: state in, decision out, with the clock and the
 * network injected, so the same code runs in the webview, and the test suite
 * drives it without waiting or fetching.
 *
 * Contract with Polar (see docs/PAYMENTS_AND_LEGAL.md):
 *
 *   POST https://api.polar.sh/v1/customer-portal/license-keys/validate
 *   { "key": "…", "organization_id": "…" }
 *
 * The endpoint is deliberately unauthenticated — Polar documents it as safe
 * for public clients such as desktop applications, so no secret lives in this
 * repository and no backend has to be operated. A valid key answers 200 with
 * the license object; an unknown, revoked or expired key answers 404. Network
 * failure is not an answer: a previously validated license stays usable for a
 * grace window (OFFLINE_GRACE_DAYS) and the app keeps working offline, which
 * is a supported state, not an error.
 *
 * The engine itself stays unrestricted — this module only decides whether the
 * desktop *application* is unlocked. Rules exist exactly once, and no rule
 * consults a license.
 */

/** Trial length, in days, from the first start. Mirrors billing.trialDays in
    site.config.json; test/licensing.test.js pins the two together. */
export const TRIAL_DAYS = 14;

/** How long a validated license keeps working without a network. Beyond this
    window the app needs one successful re-validation to stay unlocked. */
export const OFFLINE_GRACE_DAYS = 30;

export const POLAR_VALIDATE_ENDPOINT =
  "https://api.polar.sh/v1/customer-portal/license-keys/validate";

/** Aktivierung: zählt einen Arbeitsplatz und liefert Tarif und Sitzplatzzahl. */
export const POLAR_ACTIVATE_ENDPOINT =
  "https://api.polar.sh/v1/customer-portal/license-keys/activate";

/** Fallback organization id; the staged desktop config carries the same value
    from site.config.json and takes precedence. The test suite pins them. */
export const DEFAULT_ORGANIZATION_ID = "6898f4c5-7bc8-4ec5-bc97-a16b69b0498c";

const DAY_MS = 24 * 60 * 60 * 1000;

/** The persisted state, as written by the desktop shell into the app's own
    config directory. Everything else in the file is ignored. */
export function emptyState(now = Date.now()) {
  return { version: 1, firstStartAt: now, license: null, usage: {} };
}

/**
 * Trial window for a state.
 *
 * A first-start timestamp in the future (clock rolled back after the trial
 * began) is clamped rather than punished: the elapsed time is never negative,
 * so the trial neither shortens nor restarts.
 */
export function trialState(state, now = Date.now(), trialDays = TRIAL_DAYS) {
  const firstStartAt =
    state && typeof state.firstStartAt === "number" && isFinite(state.firstStartAt)
      ? state.firstStartAt
      : now;
  const elapsed = Math.max(0, now - firstStartAt);
  const expiresAt = firstStartAt + trialDays * DAY_MS;
  /* With a rolled-back clock the raw remainder can exceed the trial length;
     never promise more days than the trial ever had. */
  const daysLeft = Math.max(0, Math.min(trialDays, Math.ceil((expiresAt - now) / DAY_MS)));
  return {
    firstStartAt,
    expiresAt,
    elapsedMs: Math.min(elapsed, expiresAt - firstStartAt),
    daysLeft,
    status: now < expiresAt ? "active" : "expired",
  };
}

/**
 * Standing of a stored license.
 *
 *   none          no license was ever validated
 *   valid         validated, within the offline grace window
 *   grace-expired validated, but longer ago than the grace window; the app
 *                 needs one successful re-validation to stay unlocked
 *   expired       the license itself carries an expiry date (Polar
 *                 `expires_at`) that has passed — the grace window cannot
 *                 outlive the license
 */
export function evaluateLicense(license, now = Date.now(), graceDays = OFFLINE_GRACE_DAYS) {
  if (!license || typeof license.validatedAt !== "number" || !isFinite(license.validatedAt)) {
    return { status: "none", ageMs: null, expiresAt: null };
  }
  const ageMs = Math.max(0, now - license.validatedAt);
  const expiresAt = typeof license.expiresAt === "number" && isFinite(license.expiresAt)
    ? license.expiresAt
    : null;

  if (expiresAt !== null && now >= expiresAt) {
    return { status: "expired", ageMs, expiresAt };
  }
  if (ageMs > graceDays * DAY_MS) {
    return { status: "grace-expired", ageMs, expiresAt };
  }
  return { status: "valid", ageMs, expiresAt };
}

/**
 * The decision the UI acts on.
 *
 * reason:
 *   license               a valid license (possibly from the offline cache)
 *   trial                 the trial is running, daysLeft says for how long
 *   trial-expired         no license, trial over — paywall
 *   license-expired       the license itself expired; trial also over — paywall
 *   revalidation-needed   validated once, offline for longer than the grace
 *                         window — paywall until one successful re-validation
 */
export function entitlement(state, now = Date.now(), options = {}) {
  const trialDays = options.trialDays || TRIAL_DAYS;
  const graceDays = options.graceDays || OFFLINE_GRACE_DAYS;
  const trial = trialState(state, now, trialDays);
  const license = evaluateLicense(state && state.license, now, graceDays);

  if (license.status === "valid") {
    return { unlocked: true, reason: "license", trial, license };
  }
  if (trial.status === "active") {
    return { unlocked: true, reason: "trial", trial, license };
  }
  if (license.status === "grace-expired") {
    return { unlocked: false, reason: "revalidation-needed", trial, license };
  }
  if (license.status === "expired") {
    return { unlocked: false, reason: "license-expired", trial, license };
  }
  return { unlocked: false, reason: "trial-expired", trial, license };
}

/**
 * Validates a key against Polar's public endpoint.
 *
 * Returns exactly one of:
 *   { valid: true,  license: { key, validatedAt, expiresAt, licenseId } }
 *   { valid: false, reason: "empty" | "invalid", detail }
 *   { valid: null,  reason: "offline", detail }   network or server failure
 *
 * `valid: null` is deliberately distinct from `false`: the caller must not
 * treat "Polar could not be reached" as "this key is bad" — a typo'd key and a
 * dead uplink deserve different messages, and only the second one may fall
 * back to a cached license.
 */
/* `limit_activations: null` means "unlimited activations", not zero seats:
   Number(null) is 0, so a bare Number.isFinite() check would turn every
   benefit sold without an activation limit into a one-seat-key with none left. */
function seatLimitFrom(value) {
  if (value === null || value === undefined || value === "") return null;
  return Number.isFinite(Number(value)) ? Number(value) : null;
}

export async function validateLicenseKey(key, options = {}) {
  const normalized = typeof key === "string" ? key.trim() : "";
  if (!normalized) {
    return { valid: false, reason: "empty", detail: "no key supplied" };
  }

  const fetchImpl = options.fetchImpl || (typeof fetch === "function" ? fetch : null);
  if (!fetchImpl) {
    return { valid: null, reason: "offline", detail: "no fetch implementation" };
  }

  const endpoint = options.endpoint || POLAR_VALIDATE_ENDPOINT;
  const organizationId = options.organizationId || DEFAULT_ORGANIZATION_ID;
  const timeoutMs = options.timeoutMs || 8000;
  const now = typeof options.now === "number" ? options.now : Date.now();

  const controller = typeof AbortController === "function" ? new AbortController() : null;
  const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;

  let response;
  try {
    response = await fetchImpl(endpoint, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ key: normalized, organization_id: organizationId }),
      signal: controller ? controller.signal : undefined,
    });
  } catch (error) {
    return { valid: null, reason: "offline", detail: String((error && error.message) || error) };
  } finally {
    if (timer) clearTimeout(timer);
  }

  if (response.status === 404) {
    return {
      valid: false,
      reason: "invalid",
      detail: "unknown, revoked or expired key",
    };
  }
  if (!response || !response.ok) {
    return {
      valid: null,
      reason: "offline",
      detail: "validate endpoint answered HTTP " + (response ? response.status : "?"),
    };
  }

  let body = null;
  try {
    body = await response.json();
  } catch (error) {
    return { valid: null, reason: "offline", detail: "unreadable validate response" };
  }

  /* Polar can answer 200 with a non-granted status; believe the status field
     over the status code when both are present. */
  const status = body && typeof body.status === "string" ? body.status : null;
  if (status === "revoked" || status === "expired") {
    return { valid: false, reason: "invalid", detail: "key is " + status };
  }

  const expiresAt =
    body && typeof body.expires_at === "string" && body.expires_at
      ? Date.parse(body.expires_at)
      : body && typeof body.expires_at === "number"
        ? body.expires_at
        : null;

  return {
    valid: true,
    license: {
      key: normalized,
      validatedAt: now,
      expiresAt: expiresAt !== null && isFinite(expiresAt) ? expiresAt : null,
      licenseId: body && typeof body.id === "string" ? body.id : null,
      benefitId: body && typeof body.benefit_id === "string" ? body.benefit_id : null,
      seatLimit: seatLimitFrom(body && body.limit_activations),
    },
  };
}

/**
 * Aktiviert einen Schlüssel bei Polar und gibt den belegten Arbeitsplatz zurück.
 *
 * `label` ist die Gerätekennung: Polar zählt damit die gleichzeitig belegten
 * Arbeitsplätze (`limit_activations`). Ohne Aktivierung gab es keine Sitzplatz-
 * zählung, obwohl die Preisseite 1 gegen 3 Arbeitsplätze verkauft.
 *
 * Same result contract as validateLicenseKey, plus `activationId`.
 */
export async function activateLicenseKey(key, options = {}) {
  const normalized = typeof key === "string" ? key.trim() : "";
  if (!normalized) {
    return { valid: false, reason: "empty", detail: "no key supplied" };
  }

  const fetchImpl = options.fetchImpl || (typeof fetch === "function" ? fetch : null);
  if (!fetchImpl) {
    return { valid: null, reason: "offline", detail: "no fetch implementation" };
  }

  const endpoint = options.endpoint || POLAR_ACTIVATE_ENDPOINT;
  const organizationId = options.organizationId || DEFAULT_ORGANIZATION_ID;
  const timeoutMs = options.timeoutMs || 8000;
  const now = typeof options.now === "number" ? options.now : Date.now();
  const label = typeof options.label === "string" && options.label.trim() ? options.label.trim() : "BauVisier Desktop";

  const controller = typeof AbortController === "function" ? new AbortController() : null;
  const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;

  let response;
  try {
    response = await fetchImpl(endpoint, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ key: normalized, organization_id: organizationId, label }),
      signal: controller ? controller.signal : undefined,
    });
  } catch (error) {
    return { valid: null, reason: "offline", detail: String((error && error.message) || error) };
  } finally {
    if (timer) clearTimeout(timer);
  }

  if (response.status === 404) {
    return { valid: false, reason: "invalid", detail: "unknown, revoked or expired key" };
  }
  if (response.status === 422) {
    /* Older API versions answered 422 when the activation limit is reached: a
       different problem from a bad key, and the user has to free a seat. */
    return { valid: false, reason: "seat-limit", detail: "all activations are in use" };
  }
  if (response.status === 403) {
    /* Polar uses this one status for three different situations: a key that is
       revoked, disabled or expired; a benefit that has no activation limit at
       all (activating such a key is refused); and a key whose activation limit
       is used up. The validate endpoint needs no activation, so it separates
       them: a key that validates is a good key, and its `limit_activations`
       says whether a limit exists that we just hit. Without this, a full seat
       list — and every benefit sold without activations — reaches the user as
       "Polar unreachable". */
    const validation = await validateLicenseKey(normalized, {
      fetchImpl,
      organizationId,
      timeoutMs,
      now,
      endpoint: options.validateEndpoint,
    });
    if (validation.valid !== true) {
      return validation.valid === false
        ? { valid: false, reason: "invalid", detail: validation.detail }
        : { valid: null, reason: "offline", detail: validation.detail };
    }
    if (validation.license && validation.license.seatLimit !== null) {
      return { valid: false, reason: "seat-limit", detail: "all activations are in use" };
    }
    /* Activations are not enabled on this benefit: the key is good, but there
       is no seat to hold, so no activation id is reported. */
    return { valid: true, license: { ...validation.license, activationId: null, label } };
  }
  if (!response || !response.ok) {
    return {
      valid: null,
      reason: "offline",
      detail: "activate endpoint answered HTTP " + (response ? response.status : "?"),
    };
  }

  let body = null;
  try {
    body = await response.json();
  } catch (error) {
    return { valid: null, reason: "offline", detail: "unreadable activate response" };
  }

  /* The license key object sits one level down on an activation response. */
  const licence = body && body.license_key && typeof body.license_key === "object" ? body.license_key : body;
  const status = licence && typeof licence.status === "string" ? licence.status : null;
  if (status === "revoked" || status === "expired" || status === "disabled") {
    return { valid: false, reason: "invalid", detail: "key is " + status };
  }

  const expiresAt =
    licence && typeof licence.expires_at === "string" && licence.expires_at
      ? Date.parse(licence.expires_at)
      : licence && typeof licence.expires_at === "number"
        ? licence.expires_at
        : null;

  return {
    valid: true,
    license: {
      key: normalized,
      validatedAt: now,
      expiresAt: expiresAt !== null && isFinite(expiresAt) ? expiresAt : null,
      licenseId: licence && typeof licence.id === "string" ? licence.id : null,
      benefitId: licence && typeof licence.benefit_id === "string" ? licence.benefit_id : null,
      seatLimit: seatLimitFrom(licence && licence.limit_activations),
      activationId: body && typeof body.id === "string" ? body.id : null,
      label,
    },
  };
}

/* --------------------------------------------------------------------------
 * Tarif, Arbeitsplätze und Verbrauch.
 *
 * Die Grenzen stehen in site.config.json (tiers[].limits) und werden hier nur
 * angewandt - dieselbe Datei, aus der die Preisseite ihre Versprechen zieht.
 * Ohne passenden benefit_id ist der Tarif unbekannt; dann wird nichts
 * durchgesetzt, statt einen Tarif zu raten.
 * ------------------------------------------------------------------------ */

/** Der Tarif zu einem geprüften Schlüssel, oder null. */
export function tierForLicense(license, tiers = []) {
  if (!license || !license.benefitId || !Array.isArray(tiers)) return null;
  return tiers.find((tier) => tier && tier.benefitId === license.benefitId) || null;
}

/** Grenzen eines Tarifs; fehlende Angabe heißt "unbegrenzt". */
export function tierLimits(tier) {
  const limits = tier && tier.limits ? tier.limits : {};
  const num = (value) => (Number.isFinite(Number(value)) && value !== null && value !== "" ? Number(value) : null);
  return {
    projects: num(limits.projects),
    reruns: num(limits.reruns),
    seats: num(limits.seats),
  };
}

/**
 * Darf für dieses Vorhaben ein weiterer Prüflauf starten?
 *
 * reason:
 *   locked          no entitlement (paywall)
 *   tier            licensed, limit known and not reached
 *   trial           no licence yet; the trial has no quota
 *   project-limit   Starter's one project is used and this is a new one
 *   rerun-limit     Starter's re-runs for this project are used up
 */
export function projectQuota(state, options = {}) {
  const now = typeof options.now === "number" ? options.now : Date.now();
  const decision = entitlement(state, now, options);
  if (!decision.unlocked) {
    return { allowed: false, reason: "locked", limits: null, used: null };
  }

  const tiers = Array.isArray(options.tiers) ? options.tiers : [];
  const tier = tierForLicense(state && state.license, tiers);
  if (!tier) {
    return { allowed: true, reason: "trial", tier: null, limits: null, used: null };
  }

  const limits = tierLimits(tier);
  const usage = (state && state.usage) || {};
  const projectId = typeof options.projectId === "string" && options.projectId ? options.projectId : null;

  if (projectId) {
    const runs = Number(usage[projectId] && usage[projectId].runs) || 0;
    if (limits.reruns !== null && runs >= limits.reruns) {
      return { allowed: false, reason: "rerun-limit", tier, limits, used: { runs } };
    }
    if (limits.projects !== null && !usage[projectId] && Object.keys(usage).length >= limits.projects) {
      return { allowed: false, reason: "project-limit", tier, limits, used: { projects: Object.keys(usage).length } };
    }
    return { allowed: true, reason: "tier", tier, limits, used: { runs } };
  }

  return { allowed: true, reason: "tier", tier, limits, used: null };
}

/** Zählt einen Prüflauf für ein Vorhaben; gibt einen neuen Zustand zurück. */
export function recordRun(state, projectId, now = Date.now()) {
  if (!state || typeof projectId !== "string" || !projectId) return state;
  const usage = { ...(state.usage || {}) };
  const previous = usage[projectId] || { runs: 0, firstRunAt: now };
  usage[projectId] = {
    runs: (Number(previous.runs) || 0) + 1,
    firstRunAt: previous.firstRunAt || now,
    lastRunAt: now,
  };
  return { ...state, usage };
}
