// src/service/auth.js — bearer tokens and per-tenant route authorisation.
//
// The service does not keep a session: every request carries a bearer token, the token
// maps to one tenant, and the tenant's route list decides what it may call. Tokens are
// compared by SHA-256 digest with timingSafeEqual, so a wrong token cannot be probed by
// timing and the raw token is never kept in the tenant directory after construction.
//
// Configure with AUREAL_TENANTS (JSON):
//
//   [{"id":"acme","token":"<32+ random chars>","routes":["embed","detect","batch","metrics"]}]
//
// A tenant without a route gets 403, not 401: the caller is authenticated, it is just
// not allowed. Unknown or missing tokens get 401.

import { createHash, timingSafeEqual } from "node:crypto";

/** Every route a tenant can be granted. */
export const TENANT_ROUTES = Object.freeze(["embed", "detect", "batch", "metrics"]);

/** The token docker-compose starts with when AUREAL_TENANTS is not set. */
export const DEV_DEFAULT_TOKEN = "dev-token-change-me";

const MIN_TOKEN_LENGTH = 8;

function digest(token) {
  return createHash("sha256").update(String(token), "utf8").digest();
}

/**
 * Validate and compile a tenant list. Throws on anything malformed: a service that
 * starts with a half-read tenant directory is worse than one that refuses to start.
 */
export function normalizeTenants(input) {
  const list = typeof input === "string" ? JSON.parse(input) : input;
  if (!Array.isArray(list) || list.length === 0) {
    throw new Error("AUREAL_TENANTS must be a non-empty JSON array of tenants.");
  }
  const seenIds = new Set();
  const seenTokens = new Set();
  return list.map((raw, index) => {
    if (!raw || typeof raw !== "object") throw new Error(`tenant ${index} is not an object`);
    const id = String(raw.id ?? "").trim();
    if (!/^[A-Za-z0-9._-]{1,64}$/.test(id)) {
      throw new Error(`tenant ${index}: id must be 1-64 chars of [A-Za-z0-9._-]`);
    }
    if (seenIds.has(id)) throw new Error(`duplicate tenant id '${id}'`);
    seenIds.add(id);

    const token = String(raw.token ?? "");
    if (token.length < MIN_TOKEN_LENGTH) {
      throw new Error(`tenant '${id}': token must be at least ${MIN_TOKEN_LENGTH} characters`);
    }
    const tokenHash = digest(token);
    const tokenKey = tokenHash.toString("hex");
    if (seenTokens.has(tokenKey)) throw new Error(`tenant '${id}': duplicate token`);
    seenTokens.add(tokenKey);

    const routes = Array.isArray(raw.routes) ? raw.routes.map(String) : TENANT_ROUTES.slice();
    for (const route of routes) {
      if (!TENANT_ROUTES.includes(route)) {
        throw new Error(`tenant '${id}': unknown route '${route}' (allowed: ${TENANT_ROUTES.join(", ")})`);
      }
    }
    return {
      id,
      tokenHash,
      routes: new Set(routes),
      devDefault: token === DEV_DEFAULT_TOKEN,
    };
  });
}

/** Reads and compiles AUREAL_TENANTS from an environment object. */
export function loadTenantsFromEnv(env = process.env) {
  const raw = env.AUREAL_TENANTS;
  if (!raw) {
    throw new Error(
      "AUREAL_TENANTS is not set. The service refuses to start without auth. " +
        'Example: AUREAL_TENANTS=\'[{"id":"acme","token":"<32+ chars>","routes":["embed","detect","batch","metrics"]}]\''
    );
  }
  return normalizeTenants(raw);
}

/** Returns the tenant for a request's Authorization header, or null. */
export function authenticate(headers, tenants) {
  const header = headers?.authorization ?? headers?.Authorization;
  if (typeof header !== "string") return null;
  const match = /^Bearer\s+(.+)$/i.exec(header.trim());
  if (!match) return null;
  const token = match[1].trim();
  if (!token) return null;
  const candidate = digest(token);
  let found = null;
  // Compare against every tenant so a hit does not short-circuit the loop and leak,
  // through timing, how early in the directory the token sits.
  for (const tenant of tenants) {
    if (timingSafeEqual(candidate, tenant.tokenHash)) found = tenant;
  }
  return found;
}

/** Route permission for an authenticated tenant. */
export function isAuthorised(tenant, route) {
  return Boolean(tenant && tenant.routes.has(route));
}
