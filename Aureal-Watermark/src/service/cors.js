// src/service/cors.js — explicit origin allow-list.
//
// There is no wildcard. A request that carries an Origin outside AUREAL_CORS_ORIGINS is
// rejected before auth, so a browser cannot use a logged-in operator's token from
// another site (a token in JS is not a cookie, but the CSRF class of mistake is the same
// and the allow-list costs nothing). Requests without an Origin — curl, servers, the
// CLI — are not cross-origin browser requests and proceed.
//
// Configure with AUREAL_CORS_ORIGINS="https://studio.example.com,https://ops.example.com".

/** Parses a comma-separated origin list. Empty means "no browser origins allowed". */
export function parseOrigins(raw) {
  return new Set(
    String(raw ?? "")
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean)
  );
}

/** True when the request's Origin is absent or explicitly allowed. */
export function originAllowed(origin, allowed) {
  if (!origin) return true;
  return allowed.has(origin);
}

/** Sets CORS response headers for an allowed browser origin. Never emits "*". */
export function applyCorsHeaders(res, origin, allowed) {
  if (!origin || !allowed.has(origin)) return;
  res.setHeader("Access-Control-Allow-Origin", origin);
  res.setHeader("Vary", "Origin");
  res.setHeader("Access-Control-Allow-Methods", "GET, POST, DELETE, OPTIONS");
  res.setHeader(
    "Access-Control-Allow-Headers",
    "Authorization, Content-Type, X-Aureal-Payload-Id, X-Aureal-Key, X-Aureal-Strength, X-Aureal-Band, X-Aureal-Format, X-Aureal-Report, X-Request-Id"
  );
  res.setHeader("Access-Control-Max-Age", "600");
}
