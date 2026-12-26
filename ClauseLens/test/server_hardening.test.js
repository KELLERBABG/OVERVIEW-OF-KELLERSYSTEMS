"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import path from "node:path";
import { createHmac } from "node:crypto";
import { mkdtempSync, copyFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { createClauseLensServer } from "../src/server.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "..");

async function withServer(fn) {
  return withServerRoot(root, fn);
}

async function withServerRoot(rootDir, fn) {
  const server = createClauseLensServer({ rootDir });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    return await fn(`http://127.0.0.1:${port}`, port);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}

test("server hardening: repository internals are never served", async () => {
  await withServer(async (baseUrl) => {
    const privatePaths = [
      "/.env",
      "/.git/config",
      "/.secrets/license-hmac-secret.txt",
      "/src/analyze.js",
      "/data/manifest.json",
      "/package.json",
      "/README.md",
    ];
    for (const p of privatePaths) {
      const res = await fetch(`${baseUrl}${p}`);
      assert.equal(res.status, 404, `${p} must not be reachable over HTTP`);
    }
  });
});

test("server hardening: public pages and assets still resolve", async () => {
  await withServer(async (baseUrl) => {
    const asset = await fetch(`${baseUrl}/assets/icon.svg`);
    assert.equal(asset.status, 200);
    assert.match(asset.headers.get("content-type"), /svg/);

    for (const page of [
      "/klauseln/data-grant.html",
      "/branchen/saas-anbieter-agb-musterpruefung.html",
      "/bgb/307-inhaltskontrolle-treu-und-glauben.html",
      "/tools/agb-risiko-scanner-online.html",
      "/vertraege/software-saas-agb-pruefen.html",
    ]) {
      const res = await fetch(`${baseUrl}${page}`);
      assert.equal(res.status, 200, `${page} must stay reachable`);
    }
  });
});

test("server hardening: the browser licensing modules are served, nothing else from src/", async () => {
  await withServer(async (baseUrl) => {
    // index.html and studio.html import these; blocking them breaks seat activation.
    for (const mod of ["/src/polar.js", "/src/licence-token.js"]) {
      const res = await fetch(`${baseUrl}${mod}`);
      assert.equal(res.status, 200, `${mod} must be served for in-browser licensing`);
      assert.match(res.headers.get("content-type"), /javascript/);
    }
    const engine = await fetch(`${baseUrl}/src/licensing.js`);
    assert.equal(engine.status, 404);
  });
});

test("server hardening: scripts next to public pages are not downloadable", async () => {
  await withServer(async (baseUrl) => {
    // tools/ holds internal scripts next to its HTML pages; only the .html files
    // are public, never the .mjs next to them.
    for (const p of [
      "/tools/verify_all.mjs",
      "/tools/outreach.mjs",
      "/tools/sync_html_engine.mjs",
      "/tools/outreach/anything.html",
    ]) {
      const res = await fetch(`${baseUrl}${p}`);
      assert.equal(res.status, 404, `${p} must not be served`);
    }
  });
});

test("server hardening: a directory request does not kill the process", async () => {
  await withServer(async (baseUrl) => {
    for (const p of ["/src", "/bin", "/test"]) {
      const res = await fetch(`${baseUrl}${p}`);
      assert.equal(res.status, 404, `${p} should be a clean 404`);
    }
    const health = await fetch(`${baseUrl}/api/v1/health`);
    assert.equal(health.status, 200);
    assert.equal((await health.json()).status, "ok");
  });
});

test("server hardening: CORS is scoped instead of a wildcard", async () => {
  await withServer(async (baseUrl) => {
    const foreign = await fetch(`${baseUrl}/api/v1/health`, {
      headers: { Origin: "https://evil.example" },
    });
    assert.equal(foreign.headers.get("access-control-allow-origin"), null);

    const local = await fetch(`${baseUrl}/api/v1/health`, {
      headers: { Origin: "http://127.0.0.1:4321" },
    });
    assert.equal(local.headers.get("access-control-allow-origin"), "http://127.0.0.1:4321");

    const preflight = await fetch(`${baseUrl}/api/v1/analyze`, {
      method: "OPTIONS",
      headers: { Origin: "https://evil.example" },
    });
    assert.equal(preflight.status, 204);
    assert.equal(preflight.headers.get("access-control-allow-origin"), null);
  });
});

test("server hardening: security headers on API responses", async () => {
  await withServer(async (baseUrl) => {
    const res = await fetch(`${baseUrl}/api/v1/account/status`);
    assert.equal(res.headers.get("x-content-type-options"), "nosniff");
    assert.equal(res.headers.get("referrer-policy"), "no-referrer");
    // Account/licence payloads must never be cached by a proxy.
    assert.equal(res.headers.get("cache-control"), "no-store");
    // D2: images may come from this origin or the page itself, never the web.
    const csp = res.headers.get("content-security-policy") || "";
    assert.match(csp, /img-src 'self' data:(?:;|$)/);
    assert.equal(/img-src[^;]*https:/.test(csp), false, "CSP darf keine externen Bilder erlauben");
  });
});

test("server hardening: an oversized declared body is rejected before reading", async () => {
  await withServer(async (baseUrl, port) => {
    const status = await new Promise((resolve, reject) => {
      const req = http.request(
        {
          host: "127.0.0.1",
          port,
          path: "/api/v1/analyze",
          method: "POST",
          headers: {
            "Content-Type": "application/json",
            "Content-Length": String(16 * 1024 * 1024),
          },
        },
        (res) => {
          res.resume();
          resolve(res.statusCode);
        }
      );
      req.on("error", () => resolve("client-aborted"));
      req.write('{"text":"zu klein fuer die angekuendigte Laenge"}');
      setTimeout(() => resolve("timeout"), 4000).unref();
    });

    assert.ok(status === 413 || status === "client-aborted", `unexpected status: ${status}`);
  });
});

test("server hardening: a streamed body over the cap answers 413, not 500", async () => {
  await withServer(async (baseUrl, port) => {
    const status = await new Promise((resolve) => {
      // No content-length: the limit must be enforced while streaming.
      const req = http.request(
        { host: "127.0.0.1", port, path: "/api/v1/analyze", method: "POST", headers: { "Content-Type": "application/json" } },
        (res) => {
          res.resume();
          resolve(res.statusCode);
        }
      );
      req.on("error", () => resolve("client-aborted"));
      const chunk = Buffer.alloc(1024 * 1024, 0x61);
      for (let i = 0; i < 17; i++) req.write(chunk);
      req.end();
      setTimeout(() => resolve("timeout"), 8000).unref();
    });

    assert.ok(status === 413 || status === "client-aborted", `unexpected status: ${status}`);
  });
});

test("server hardening: the local webhook route mints nothing without a configured secret", async () => {
  const saved = process.env.CLAUSELENS_WEBHOOK_SECRET;
  delete process.env.CLAUSELENS_WEBHOOK_SECRET;
  try {
    await withServer(async (baseUrl) => {
      const res = await fetch(`${baseUrl}/api/v1/webhook/checkout`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ customer: "Angreifer", tier: "enterprise" }),
      });
      assert.equal(res.status, 404, "an unconfigured webhook route must not provision licences");
    });
  } finally {
    if (saved !== undefined) process.env.CLAUSELENS_WEBHOOK_SECRET = saved;
  }
});

test("server hardening: webhook signatures are verified when a secret is set", async () => {
  const secret = "whsec_test_secret";
  const saved = process.env.CLAUSELENS_WEBHOOK_SECRET;
  process.env.CLAUSELENS_WEBHOOK_SECRET = secret;
  try {
    await withServer(async (baseUrl) => {
      const payload = JSON.stringify({ customer: "Kanzlei Muster", tier: "pro" });

      const unsigned = await fetch(`${baseUrl}/api/v1/webhook/checkout`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: payload,
      });
      assert.equal(unsigned.status, 401);

      const wrong = await fetch(`${baseUrl}/api/v1/webhook/checkout`, {
        method: "POST",
        headers: { "Content-Type": "application/json", "x-signature": "deadbeef" },
        body: payload,
      });
      assert.equal(wrong.status, 401);

      const signature = createHmac("sha256", secret).update(payload).digest("hex");
      const signed = await fetch(`${baseUrl}/api/v1/webhook/checkout`, {
        method: "POST",
        headers: { "Content-Type": "application/json", "x-signature": signature },
        body: payload,
      });
      assert.equal(signed.status, 200);
      const issued = await signed.json();
      assert.ok(issued.licenseKey, "a signed webhook should issue a key");
    });
  } finally {
    if (saved === undefined) delete process.env.CLAUSELENS_WEBHOOK_SECRET;
    else process.env.CLAUSELENS_WEBHOOK_SECRET = saved;
  }
});

test("server hardening: /app fails closed when studio.html is missing", async () => {
  // MASTER_PLAN § 5: exactly one Studio. A build missing studio.html must say so
  // instead of serving a second, inline copy of the engine.
  const tmpRoot = mkdtempSync(path.join(tmpdir(), "cl-studio-"));
  copyFileSync(path.join(root, "index.html"), path.join(tmpRoot, "index.html"));
  try {
    await withServerRoot(tmpRoot, async (baseUrl) => {
      const res = await fetch(`${baseUrl}/app`);
      assert.equal(res.status, 503);
      const html = await res.text();
      assert.match(html, /studio\.html fehlt/);
      assert.ok(!html.includes("data-finding-index"), "no inline engine may be shipped as a fallback");
    });
  } finally {
    rmSync(tmpRoot, { recursive: true, force: true });
  }
});

test("server hardening: base64 extraction works for the browser upload paths", async () => {
  await withServer(async (baseUrl) => {
    const text = "Klausel 9: Der Gerichtsstand ist ausschließlich München.";
    const res = await fetch(`${baseUrl}/api/v1/extract`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        fileBase64: Buffer.from(text, "utf-8").toString("base64"),
        filename: "vertrag.txt",
      }),
    });
    assert.equal(res.status, 200);
    const data = await res.json();
    assert.equal(data.text, text);
  });
});
