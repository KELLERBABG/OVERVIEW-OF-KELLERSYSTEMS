"use strict";

import { createServer } from "node:http";
import { createHash } from "node:crypto";
import { readFileSync, existsSync, statSync } from "node:fs";
import path from "node:path";
import { RULES } from "./analyze.js";
import { analyzeOffThread, shutdownAnalysisPool } from "./analysis_pool.js";
import { POLICY_PROFILES, mergeConfig } from "./config.js";
import { TIERS, TIER_ENTITLEMENTS } from "./licensing.js";
import { generateHtmlReport } from "./htmlreport.js";
import { generatePdfReport } from "./pdfreport.js";
import { generateSarif } from "./sarif.js";
import { extractTextFromBuffer } from "./textio.js";
import { getOpenApiSpec, renderApiDocsHtml } from "./openapi.js";
import { appendAuditEntry } from "./audit-log.js";
import { verifyOidcToken, assertAuthorized, AuthError } from "./enterprise-auth.js";
import { loadPlaybook } from "./playbook.js";
import { parseDocument } from "../packages/legal-ast/src/index.js";
import { evaluateRules } from "../packages/rules/src/index.js";
import { resolveLlmConfig, analyzeWithLlm, mergeAdditiveFindings } from "./llm.js";
import { handleCheckoutWebhook, verifyWebhookSignature } from "./webhook.js";
import {
  verifySeatOnline,
  loadStoredAccount,
  saveStoredAccount,
  clearStoredAccount,
  getMachineFingerprint,
  resolveActiveLicense,
  deactivateSeatOnline,
} from "./account.js";

const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".svg": "image/svg+xml",
  ".css": "text/css; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
  ".woff2": "font/woff2",
  ".woff": "font/woff",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".ico": "image/x-icon",
};

// Upper bound for request bodies. A contract is text; 15 MB is generous for a
// 500-page SPA and keeps an unauthenticated caller from exhausting memory.
const MAX_BODY_BYTES = 15 * 1024 * 1024;

// Files the web surface may serve from the repository root. Everything else in
// that directory (.env, .git/config, .secrets/, src/, data/, test/) is private.
const PUBLIC_FILES = new Set([
  "index.html",
  "studio.html",
  "pricing.html",
  "docs.html",
  "trust.html",
  "impressum.html",
  "privacy.html",
  "terms.html",
  "sitemap.xml",
  "robots.txt",
  "llms.txt",
  "llms-full.txt",
]);

// Directories are extension-scoped, never served wholesale. `tools/` in
// particular sits next to scraped lead data (.mjs) and a tools/outreach/ folder,
// so only its calculator HTML may be served.
const PUBLIC_DIR_EXTENSIONS = new Map([
  ["assets", new Set([".svg", ".png", ".jpg", ".jpeg", ".webp", ".css", ".woff", ".woff2"])],
  ["klauseln", new Set([".html"])],
  ["branchen", new Set([".html"])],
  ["bgb", new Set([".html"])],
  ["vertraege", new Set([".html"])],
  ["tools", new Set([".html"])],
]);

// Browser-side licensing modules that index.html and studio.html import.
// Both are deliberately free of node: imports, so they are safe to serve.
const PUBLIC_SRC_MODULES = new Set(["src/polar.js", "src/licence-token.js"]);

// Passive media that may live in nested folders below assets/.
const PUBLIC_ASSET_EXTENSIONS = new Set([
  ".css",
  ".svg",
  ".woff",
  ".woff2",
  ".png",
  ".jpg",
  ".jpeg",
  ".webp",
  ".ico",
]);

function isFile(filePath) {
  try {
    return statSync(filePath).isFile();
  } catch {
    return false;
  }
}

function isPublicStaticPath(relPath) {
  const normalized = relPath.split("\\").join("/");
  if (!normalized || normalized.includes("..") || normalized.startsWith(".")) return false;
  if (PUBLIC_SRC_MODULES.has(normalized)) return true;
  const segments = normalized.split("/");
  if (segments.length === 1) return PUBLIC_FILES.has(segments[0]);
  // assets/ may nest (assets/fonts/*.woff2 for the self-hosted webfonts). Only
  // passive media is allowed there — never .html, .js or .json.
  if (segments[0] === "assets" && segments.length >= 2) {
    return PUBLIC_ASSET_EXTENSIONS.has(path.extname(normalized).toLowerCase());
  }
  if (segments.length !== 2) return false; // no nested paths (e.g. tools/outreach/…)
  const allowed = PUBLIC_DIR_EXTENSIONS.get(segments[0]);
  if (!allowed) return false;
  return allowed.has(path.extname(segments[1]).toLowerCase());
}

/**
 * Licence origins the browser may POST to. Only seat verification talks to the
 * network; the contract analysis itself stays entirely local.
 */
function licenceConnectOrigins() {
  // Exactly one licence origin, plus an operator-configured override. There is no
  // *.workers.dev fallback any more: every extra origin is an extra host a firm
  // cannot whitelist.
  const origins = new Set(["https://license.kellersystems.dev"]);
  const configured = String(process.env.CLAUSELENS_AUTH_SERVER || "").trim();
  if (configured) {
    try {
      origins.add(new URL(configured).origin);
    } catch {
      // ignore a malformed override rather than emitting an invalid CSP
    }
  }
  return [...origins].filter(Boolean);
}

function configuredOrigins() {
  return String(process.env.CLAUSELENS_ALLOWED_ORIGINS || "")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}

function applySecurityHeaders(res) {
  res.setHeader("X-Content-Type-Options", "nosniff");
  res.setHeader("Referrer-Policy", "no-referrer");
  res.setHeader("X-Frame-Options", "SAMEORIGIN");
  // The pages are all self-contained and use inline script/style, so
  // 'unsafe-inline' is required for those two directives; everything else is
  // locked to this origin. Without a CSP, an injected <script src> anywhere in a
  // rendered finding would execute with the page's access to the local API.
  res.setHeader(
    "Content-Security-Policy",
    [
      "default-src 'self'",
      "script-src 'self' 'unsafe-inline'",
      // Fonts are self-hosted (assets/fonts.css); no third-party font CDN is
      // allowed any more, so these two directives stay on this origin.
      "style-src 'self' 'unsafe-inline'",
      "font-src 'self' data:",
      "img-src 'self' data:",
      // The audit never leaves the machine, but a browser licence activation
      // posts to the licence server. Without that origin here the CSP silently
      // blocked every activation on `npm start` and in Docker.
      `connect-src 'self' ${licenceConnectOrigins().join(" ")}`.trim(),
      "object-src 'none'",
      "base-uri 'none'",
      "form-action 'self'",
      "frame-ancestors 'self'",
    ].join("; ")
  );
}

const LOOPBACK_HOSTNAMES = new Set(["localhost", "127.0.0.1", "::1", "0.0.0.0"]);

function isLoopbackAddress(addr) {
  const a = String(addr || "");
  return a === "::1" || a === "::ffff:127.0.0.1" || a.startsWith("127.");
}

/**
 * DNS-rebinding guard. A page on evil.example that resolves to 127.0.0.1 still
 * sends `Host: evil.example`; a loopback-only listener must reject it, otherwise
 * that page can read /api/v1/account/status same-origin. A deliberately exposed
 * bind (0.0.0.0, LAN address) is not restricted here — the operator opted in.
 */
function hostHeaderAllowed(req) {
  const local = req.socket && req.socket.localAddress;
  if (!isLoopbackAddress(local)) return true;
  const hostname = String(req.headers.host || "")
    .replace(/:\d+$/, "")
    .replace(/^\[/, "")
    .replace(/\]$/, "")
    .toLowerCase();
  if (!hostname || LOOPBACK_HOSTNAMES.has(hostname)) return true;
  return String(process.env.CLAUSELENS_ALLOWED_HOSTS || "")
    .split(",")
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean)
    .includes(hostname);
}

/** Displays a licence key without exposing it: first 6 and last 4 characters. */
export function maskLicenseKey(key) {
  if (!key) return null;
  const s = String(key);
  return s.length <= 12 ? "…" : `${s.slice(0, 6)}…${s.slice(-4)}`;
}

/**
 * Only same-host and loopback origins get CORS headers, plus an explicit
 * allowlist from CLAUSELENS_ALLOWED_ORIGINS. A wildcard would let any website
 * the user visits read licence and account responses from the local server.
 */
function applyCors(req, res) {
  const origin = req.headers.origin;
  if (!origin) return;
  let allowed = false;
  try {
    const parsed = new URL(origin);
    const host = req.headers.host;
    const loopback = parsed.hostname === "localhost" || parsed.hostname === "127.0.0.1" || parsed.hostname === "::1";
    allowed = (host && parsed.host === host) || loopback || configuredOrigins().includes(origin);
  } catch {
    allowed = false;
  }
  if (!allowed) return;
  res.setHeader("Access-Control-Allow-Origin", origin);
  res.setHeader("Vary", "Origin");
  res.setHeader("Access-Control-Allow-Headers", "Content-Type, Authorization, X-License-Key");
  res.setHeader("Access-Control-Allow-Methods", "GET, POST, OPTIONS");
  res.setHeader("Access-Control-Max-Age", "600");
}

function readBody(req, limit = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    let settled = false;
    req.on("data", (chunk) => {
      if (settled) return;
      size += chunk.length;
      if (size > limit) {
        settled = true;
        const err = new Error("Anfrage zu groß (maximal 15 MB).");
        err.statusCode = 413;
        // Pause instead of destroying: a destroyed socket cannot carry the 413
        // back to the client, so the caller only ever saw a 500.
        req.pause();
        reject(err);
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => {
      if (settled) return;
      settled = true;
      resolve(Buffer.concat(chunks).toString("utf-8"));
    });
    req.on("error", (err) => {
      if (settled) return;
      settled = true;
      reject(err);
    });
  });
}

/**
 * Maps a body-read failure to the right status code. A request that exceeded
 * MAX_BODY_BYTES is 413, not the 500/400 the route used to report.
 */
function sendRouteError(res, err, fallbackStatus, prefix) {
  const tooLarge = err && err.statusCode === 413;
  if (tooLarge) res.setHeader("Connection", "close");
  const status = tooLarge
    ? 413
    : err && err.code === "AUTH_FORBIDDEN"
      ? 403
      : err && (err.name === "PlaybookError" || err.name === "LlmGroundingError")
        ? 400
        : fallbackStatus;
  const message = tooLarge
    ? "Anfrage zu groß (maximal 15 MB)."
    : `${prefix}${err && err.message ? err.message : "Unbekannter Fehler."}`;
  sendJson(res, status, { error: message });
}

function sendJson(res, statusCode, data) {
  const payload = JSON.stringify(data, null, 2);
  // CORS headers come from applyCors() per request; never a wildcard here.
  res.writeHead(statusCode, {
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
  });
  res.end(payload);
}

function loadOidcConfig(options = {}) {
  const cfg = options.oidc || {
    issuer: process.env.CLAUSELENS_OIDC_ISSUER,
    audience: process.env.CLAUSELENS_OIDC_AUDIENCE,
    jwks: process.env.CLAUSELENS_OIDC_JWKS,
  };
  if (!cfg.issuer || !cfg.audience || !cfg.jwks) return null;
  let jwks = cfg.jwks;
  if (typeof jwks === "string") {
    const raw = jwks.trim().startsWith("{") ? jwks : readFileSync(jwks.trim(), "utf8");
    jwks = JSON.parse(raw);
  }
  return { issuer: cfg.issuer, audience: cfg.audience, jwks };
}

function requiredActionForRoute(pathname, method) {
  if (pathname === "/api/v1/account/status" && method === "GET") return "audit:read";
  if ((pathname === "/api/v1/rules" || pathname === "/api/v1/license") && method === "GET") return "analysis:read";
  if (pathname.startsWith("/api/v1/")) return "analysis:run";
  return null;
}

export function createClauseLensServer(options = {}) {
  const rootDir = options.rootDir || process.cwd();
  const startTime = Date.now();
  const oidcConfig = loadOidcConfig(options);

  async function handleRequest(req, res) {
    applySecurityHeaders(res);
    applyCors(req, res);

    if (!hostHeaderAllowed(req)) {
      sendJson(res, 421, {
        error: "Unerwarteter Host-Header. Für weitere Hostnamen CLAUSELENS_ALLOWED_HOSTS setzen.",
      });
      return;
    }

    // CORS Preflight
    if (req.method === "OPTIONS") {
      res.writeHead(204);
      res.end();
      return;
    }

    // Reject oversized declarations before reading a single byte.
    if (Number(req.headers["content-length"] || 0) > MAX_BODY_BYTES) {
      sendJson(res, 413, { error: "Anfrage zu groß (maximal 15 MB)." });
      req.destroy();
      return;
    }

    const url = new URL(req.url, `http://${req.headers.host || "localhost"}`);
    const pathname = url.pathname;

    // Enterprise OIDC + RBAC gate (active only when CLAUSELENS_OIDC_* or
    // options.oidc is configured; loopback single-user mode stays open).
    let authUser = null;
    if (
      oidcConfig &&
      pathname.startsWith("/api/v1/") &&
      pathname !== "/api/v1/health" &&
      pathname !== "/api/v1/openapi.json"
    ) {
      const authHeader = String(req.headers.authorization || "");
      if (!authHeader.startsWith("Bearer ")) {
        sendJson(res, 401, { error: "Bearer-Token erforderlich (OIDC aktiv)." });
        return;
      }
      try {
        authUser = verifyOidcToken(authHeader.slice(7).trim(), oidcConfig);
        const action = requiredActionForRoute(pathname, req.method);
        if (action) assertAuthorized(authUser.role, action);
      } catch (err) {
        const status = err instanceof AuthError && err.code === "AUTH_FORBIDDEN" ? 403 : 401;
        sendJson(res, status, { error: err.message, code: err.code || "AUTH_INVALID" });
        return;
      }
    }

    // --- API ROUTES ---

    // Health
    if (pathname === "/api/v1/health" && req.method === "GET") {
      sendJson(res, 200, {
        status: "ok",
        engine: "ClauseLens",
        version: "1.0.0",
        uptimeSeconds: Math.floor((Date.now() - startTime) / 1000),
      });
      return;
    }

    // OpenAPI Spec
    if (pathname === "/api/v1/openapi.json" && req.method === "GET") {
      sendJson(res, 200, getOpenApiSpec());
      return;
    }

    // Interactive API Documentation
    if ((pathname === "/docs" || pathname === "/api/docs") && req.method === "GET") {
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
      res.end(renderApiDocsHtml());
      return;
    }

    // Rules Catalog
    if (pathname === "/api/v1/rules" && req.method === "GET") {
      const catalog = RULES.map((r) => ({
        type: r.type,
        title: r.title,
        severity: typeof r.severity === "string" ? r.severity : "dynamisch",
        why: typeof r.why === "string" ? r.why : "dynamischer Kontext",
        suggestion: r.suggestion,
        tags: r.tags || [],
      }));
      sendJson(res, 200, {
        count: catalog.length,
        profiles: Object.keys(POLICY_PROFILES),
        rules: catalog,
      });
      return;
    }

    // License Check
    if (pathname === "/api/v1/license" && req.method === "GET") {
      const licKey = req.headers["x-license-key"] || url.searchParams.get("key");
      let lic = resolveActiveLicense();
      if (licKey) {
        const stored = loadStoredAccount();
        const seat = await verifySeatOnline({
          email: (stored && stored.email) || "license-check@clauselens.local",
          licenseKey: licKey,
        });
        lic = seat.valid
          ? {
              valid: true,
              tier: seat.tier,
              licensee: seat.email,
              expiresAt: seat.expiresAt,
              error: null,
              entitlements: TIER_ENTITLEMENTS[seat.tier] || TIER_ENTITLEMENTS[TIERS.COMMUNITY],
            }
          : {
              valid: false,
              tier: TIERS.COMMUNITY,
              licensee: null,
              expiresAt: null,
              error: seat.error,
              entitlements: TIER_ENTITLEMENTS[TIERS.COMMUNITY],
            };
      }
      sendJson(res, 200, lic);
      return;
    }

    // Account & Seat Status
    if (pathname === "/api/v1/account/status" && req.method === "GET") {
      const acc = loadStoredAccount();
      // Never hand the raw licence key or the seat token to any local page:
      // this endpoint is reachable without authentication, so the account object
      // is reduced to display-safe fields (the key is masked, the token omitted).
      const account = acc
        ? {
            email: acc.email || null,
            tier: acc.tier || null,
            machineId: acc.machineId || null,
            seatId: acc.seatId || null,
            activatedAt: acc.activatedAt || null,
            expiresAt: acc.expiresAt || null,
            licenseKey: maskLicenseKey(acc.licenseKey),
            hasSessionToken: Boolean(acc.token),
          }
        : null;
      sendJson(res, 200, {
        authenticated: !!acc,
        account,
        machineFingerprint: getMachineFingerprint(),
      });
      return;
    }

    // Account & Seat Login
    if (pathname === "/api/v1/account/login" && req.method === "POST") {
      try {
        const rawBody = await readBody(req);
        const body = JSON.parse(rawBody || "{}");
        // The licence server is never taken from the request body: that made this
        // endpoint an SSRF primitive into any host the caller named.
        const resSeat = await verifySeatOnline({
          email: body.email,
          licenseKey: body.licenseKey,
        });
        if (!resSeat.valid) {
          sendJson(res, 401, { error: resSeat.error });
          return;
        }
        saveStoredAccount(resSeat);
        sendJson(res, 200, { success: true, account: resSeat });
      } catch (err) {
        sendRouteError(res, err, 500, "");
      }
      return;
    }

    // Account Logout
    if (pathname === "/api/v1/account/logout" && req.method === "POST") {
      const storedAccount = loadStoredAccount();
      let release = null;
      if (storedAccount && storedAccount.licenseKey) {
        try {
          release = await deactivateSeatOnline({
            licenseKey: storedAccount.licenseKey,
            machineId: storedAccount.machineId || getMachineFingerprint(),
            // Polar releases the seat by activation id, not by label.
            seatId: storedAccount.seatId || null,
            // Short timeout: logout must not hang behind a slow network.
            timeoutMs: 2500,
          });
        } catch (err) {
          release = { released: false, error: err.message };
        }
      }
      clearStoredAccount();
      sendJson(res, 200, {
        success: true,
        released: !!(release && release.released),
        message:
          release && release.released
            ? "Abgemeldet. Der Seat wurde serverseitig freigegeben."
            : "Abgemeldet. Lokale Sitzung gelöscht.",
      });
      return;
    }

    // Document Text Extraction (Native Zero-Dependency for PDF, DOCX, TXT)
    if (pathname === "/api/v1/extract" && req.method === "POST") {
      try {
        const rawBody = await readBody(req);
        const body = JSON.parse(rawBody || "{}");
        let buf;
        if (body.fileBase64) {
          buf = Buffer.from(body.fileBase64, "base64");
        } else if (body.text) {
          buf = Buffer.from(body.text, "utf-8");
        } else {
          sendJson(res, 400, { error: 'Feld "fileBase64" (Base64-String) oder "text" ist erforderlich.' });
          return;
        }
        const filename = body.filename || "upload.bin";
        const format = body.format || "auto";
        const extracted = extractTextFromBuffer(buf, format, filename);
        sendJson(res, 200, {
          text: extracted.text,
          format: extracted.format,
          charCount: extracted.text.length,
          lineCount: extracted.text.split("\n").length,
          annotations: extracted.annotations || [],
        });
      } catch (err) {
        sendRouteError(res, err, 400, "Extraktionsfehler: ");
      }
      return;
    }

    // Analyze Single Document
    if (pathname === "/api/v1/analyze" && req.method === "POST") {
      try {
        const rawBody = await readBody(req);
        const body = JSON.parse(rawBody || "{}");
        if (!body.text || typeof body.text !== "string") {
          sendJson(res, 400, { error: 'Feld "text" (String) ist erforderlich.' });
          return;
        }

        const profileName = body.profile || "default";
        const activePlaybook = body.playbook ? loadPlaybook(body.playbook) : null;
        const result = await analyzeOffThread(body.text, {
          profile: profileName,
          context: body.context,
          playbook: activePlaybook,
        });
        const astPack = body.astPack || body.pack || null;
        const llmUrl = body.llm?.baseUrl || process.env.CLAUSELENS_LLM_URL || null;
        const astDoc = astPack || llmUrl ? parseDocument(body.text, { id: body.filename || "api_input.txt" }) : null;
        if (astPack) {
          result.ast = evaluateRules(astDoc, { pack: astPack });
          mergeAdditiveFindings(result, result.ast.findings);
        }
        if (llmUrl) {
          const llmConfig = resolveLlmConfig({
            ...process.env,
            CLAUSELENS_LLM_URL: llmUrl,
            CLAUSELENS_LLM_MODEL: body.llm?.model || process.env.CLAUSELENS_LLM_MODEL || "local-model",
          });
          result.llm = await analyzeWithLlm({ text: body.text, document: astDoc, playbook: activePlaybook, config: llmConfig });
          mergeAdditiveFindings(result, result.llm.findings);
        }
        if (authUser && body.format === "pdf") assertAuthorized(authUser.role, "export:pdf");
        // SIEM audit is metadata-only and hash-chained. When configured it fails
        // closed: an analysis that cannot be audited is not returned.
        if (process.env.CLAUSELENS_AUDIT_LOG) {
          appendAuditEntry(process.env.CLAUSELENS_AUDIT_LOG, {
            event: "analysis.completed",
            who: authUser ? authUser.subject : (body.userId || "api-client"),
            role: authUser ? authUser.role : (body.role || null),
            matterId: body.matterId || null,
            documentHash: createHash("sha256").update(body.text, "utf8").digest("hex").slice(0, 32),
            playbookVersion: result.playbook ? result.playbook.version : null,
            findingsCount: result.findings.length,
            exportedFormat: body.format || "json",
          });
        }

        const meta = {
          source: body.filename || "api_input.txt",
          analyzedAt: new Date().toISOString(),
          profile: profileName,
          context: result.context,
        };

        if (body.format === "html") {
          const html = generateHtmlReport(result, meta);
          res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
          res.end(html);
          return;
        }

        if (body.format === "pdf") {
          const pdfBuf = generatePdfReport(result, {
            ...meta,
            sourceBytes: Buffer.from(body.text, "utf8"),
          });
          res.writeHead(200, {
            "Content-Type": "application/pdf",
            "Content-Disposition": 'attachment; filename="clauselens-audit.pdf"',
          });
          res.end(pdfBuf);
          return;
        }

        if (body.format === "sarif") {
          const sarif = generateSarif(result, meta);
          res.writeHead(200, { "Content-Type": "application/sarif+json; charset=utf-8" });
          res.end(sarif);
          return;
        }

        sendJson(res, 200, { ...result, meta });
      } catch (err) {
        sendRouteError(res, err, 500, "Analysefehler: ");
      }
      return;
    }

    // Checkout Webhook (Stripe & Polar integration)
    if (
      (pathname === "/api/v1/webhook/checkout" ||
        pathname === "/api/v1/webhook/stripe" ||
        pathname === "/api/v1/webhook/polar") &&
      req.method === "POST"
    ) {
      // Webhooks belong on the hosted edge (worker/), where the signature is
      // verified. Locally the route only exists when a secret is configured, and
      // an unsigned request is rejected instead of minting a licence.
      const webhookSecret = process.env.CLAUSELENS_WEBHOOK_SECRET;
      if (!webhookSecret) {
        sendJson(res, 404, { error: "Webhook-Endpunkt ist nicht konfiguriert." });
        return;
      }
      try {
        const rawBody = await readBody(req);
        const signature =
          req.headers["stripe-signature"] ||
          req.headers["x-polar-signature"] ||
          req.headers["x-signature"] ||
          "";
        if (!verifyWebhookSignature(rawBody, String(signature), webhookSecret)) {
          sendJson(res, 401, { error: "Webhook-Signatur ungültig." });
          return;
        }
        const provisioned = handleCheckoutWebhook(rawBody, { licenseSecret: webhookSecret });
        sendJson(res, 200, provisioned);
      } catch (err) {
        sendRouteError(res, err, 400, "Webhook-Fehler: ");
      }
      return;
    }

    // Compare Two Documents
    if (pathname === "/api/v1/compare" && req.method === "POST") {
      try {
        const rawBody = await readBody(req);
        const body = JSON.parse(rawBody || "{}");
        if (!body.text1 || !body.text2) {
          sendJson(res, 400, { error: 'Felder "text1" und "text2" sind erforderlich.' });
          return;
        }
        const [res1, res2] = await Promise.all([
          analyzeOffThread(body.text1, { profile: body.profile }),
          analyzeOffThread(body.text2, { profile: body.profile }),
        ]);
        const deltaScore = res2.riskScore - res1.riskScore;

        sendJson(res, 200, {
          v1: { riskScore: res1.riskScore, riskLevel: res1.riskLevel, counts: res1.counts },
          v2: { riskScore: res2.riskScore, riskLevel: res2.riskLevel, counts: res2.counts },
          deltaScore,
          improvement: deltaScore < 0,
        });
      } catch (err) {
        sendRouteError(res, err, 500, "Vergleichsfehler: ");
      }
      return;
    }

    // Batch Audit Endpoint
    if (pathname === "/api/v1/batch" && req.method === "POST") {
      try {
        const rawBody = await readBody(req);
        const body = JSON.parse(rawBody || "{}");
        const items = Array.isArray(body.documents) ? body.documents : [];
        if (items.length === 0) {
          sendJson(res, 400, { error: 'Array "documents" darf nicht leer sein.' });
          return;
        }

        const profileName = body.profile || "default";
        const results = await Promise.all(items.map(async (doc, idx) => {
          const resDoc = await analyzeOffThread(doc.text || "", { profile: profileName });
          return {
            filename: doc.filename || `doc_${idx + 1}.txt`,
            riskScore: resDoc.riskScore,
            riskLevel: resDoc.riskLevel,
            findingsCount: resDoc.findings.length,
            findings: resDoc.findings,
          };
        }));

        const totalScore = results.reduce((sum, r) => sum + r.riskScore, 0);
        sendJson(res, 200, {
          totalDocuments: results.length,
          averageScore: Math.round(totalScore / results.length),
          documents: results,
        });
      } catch (err) {
        sendRouteError(res, err, 500, "Batch-Fehler: ");
      }
      return;
    }

    // --- STATIC FILES & WEB STUDIO ---

    // Root serves Landingpage index.html
    if (pathname === "/" || pathname === "/index.html") {
      const indexPath = path.join(rootDir, "index.html");
      if (existsSync(indexPath)) {
        res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(readFileSync(indexPath));
        return;
      }
    }

    // /app & /studio serves ClauseLens Studio (Web UI with Drag&Drop & Redlines)
    if (pathname === "/app" || pathname === "/studio" || pathname === "/studio.html") {
      const studioPath = path.join(rootDir, "studio.html");
      if (existsSync(studioPath)) {
        res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(readFileSync(studioPath));
        return;
      }
      // Fail closed: studio.html is a shipped asset. A missing file means the
      // deployment is broken (e.g. an incomplete COPY list); serving an inline
      // copy would ship a second, unmaintained engine into the page
      // (MASTER_PLAN § 5, "keine zweite Kopie des HTML").
      res.writeHead(503, { "Content-Type": "text/html; charset=utf-8" });
      res.end(
        '<!doctype html><meta charset="utf-8"><title>Studio nicht verfügbar</title>' +
          '<p>studio.html fehlt in diesem Build. Bitte die Installation prüfen ' +
          '(<code>npm install &amp;&amp; npm start</code>).</p>'
      );
      return;
    }

    // /pricing serves Pricing & Licensing page
    if (pathname === "/pricing" || pathname === "/pricing.html") {
      const pricingPath = path.join(rootDir, "pricing.html");
      if (existsSync(pricingPath)) {
        res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(readFileSync(pricingPath));
        return;
      }
    }

    // Legal Pages (Impressum, Datenschutz, EULA & AGB)
    if (pathname === "/impressum" || pathname === "/impressum.html") {
      const p = path.join(rootDir, "impressum.html");
      if (existsSync(p)) {
        res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(readFileSync(p));
        return;
      }
    }
    if (pathname === "/privacy" || pathname === "/privacy.html" || pathname === "/datenschutz") {
      const p = path.join(rootDir, "privacy.html");
      if (existsSync(p)) {
        res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(readFileSync(p));
        return;
      }
    }
    if (pathname === "/terms" || pathname === "/terms.html" || pathname === "/agb") {
      const p = path.join(rootDir, "terms.html");
      if (existsSync(p)) {
        res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(readFileSync(p));
        return;
      }
    }

    // Static Assets — explicit allowlist only. The repository root also contains
    // .env, .git/config, .secrets/ and src/, none of which may ever be served.
    let relPath = "";
    try {
      relPath = decodeURIComponent(pathname).replace(/^\/+/, "");
    } catch {
      sendJson(res, 400, { error: "Ungültiger Pfad." });
      return;
    }
    if (relPath && isPublicStaticPath(relPath)) {
      const filePath = path.resolve(rootDir, relPath);
      const withinRoot = filePath === rootDir || filePath.startsWith(rootDir + path.sep);
      if (withinRoot && isFile(filePath)) {
        const ext = path.extname(filePath).toLowerCase();
        res.writeHead(200, {
          "Content-Type": MIME_TYPES[ext] || "application/octet-stream",
          "Cache-Control": "no-cache",
        });
        res.end(readFileSync(filePath));
        return;
      }
    }

    // 404
    sendJson(res, 404, { error: `Ressource ${pathname} nicht gefunden.` });
  }

  const server = createServer((req, res) => {
    // A failed request must never take the process down: reading a directory used
    // to throw EISDIR straight out of the handler, which kills the server.
    handleRequest(req, res).catch(() => {
      if (!res.headersSent) {
        sendJson(res, 500, { error: "Interner Serverfehler." });
      } else {
        res.end();
      }
    });
  });

  // A closed server must not leave its analysis workers behind; this matters for
  // tests, Electron shells and every `server.close()` lifecycle.
  server.on("close", () => {
    shutdownAnalysisPool().catch(() => {});
  });

  return server;
}

export function startServer(port = (parseInt(process.env.PORT, 10) || 3000), rootDir = process.cwd(), host = process.env.HOST || "127.0.0.1") {
  const srv = createClauseLensServer({ rootDir });
  srv.listen(port, host, () => {
    const displayHost = host === "0.0.0.0" ? "localhost" : host;
    console.log(`ClauseLens Server läuft unter http://${displayHost}:${port}`);
    console.log(`  - Landing Page: http://${displayHost}:${port}/`);
    console.log(`  - Web Studio:   http://${displayHost}:${port}/app`);
    console.log(`  - REST API:     http://${displayHost}:${port}/api/v1/analyze`);
    console.log(`  - API Docs:     http://${displayHost}:${port}/docs`);
  });
  return srv;
}
