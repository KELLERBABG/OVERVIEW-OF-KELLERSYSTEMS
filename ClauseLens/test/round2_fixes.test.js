"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import path from "node:path";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { collectFiles } from "../src/batch.js";
import { loadConfig, mergeConfig } from "../src/config.js";
import { renderMarkdownReport } from "../src/report.js";
import { createClauseLensServer, maskLicenseKey } from "../src/server.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "..");

function rawRequest(port, requestPath, headers) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      { host: "127.0.0.1", port, path: requestPath, method: "GET", headers },
      (res) => {
        let body = "";
        res.setEncoding("utf8");
        res.on("data", (chunk) => {
          body += chunk;
        });
        res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, body }));
      },
    );
    req.on("error", reject);
    req.end();
  });
}

test("batch: collectFiles walks nested folders and skips noise", () => {
  const tmp = mkdtempSync(path.join(tmpdir(), "cl-batch-"));
  try {
    writeFileSync(path.join(tmp, "top.txt"), "AGB");
    mkdirSync(path.join(tmp, "matter-2024", "spa"), { recursive: true });
    writeFileSync(path.join(tmp, "matter-2024", "spa", "draft.docx"), "x");
    mkdirSync(path.join(tmp, ".hidden"));
    writeFileSync(path.join(tmp, ".hidden", "skip.txt"), "x");
    mkdirSync(path.join(tmp, "node_modules"));
    writeFileSync(path.join(tmp, "node_modules", "skip.txt"), "x");
    writeFileSync(path.join(tmp, "notes.md"), "x");

    const files = collectFiles(tmp).map((f) => path.relative(tmp, f).split(path.sep).join("/")).sort();
    assert.deepEqual(files, ["matter-2024/spa/draft.docx", "top.txt"]);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test("config: an explicit --profile wins over the profile in the config file", () => {
  const merged = mergeConfig({ profile: "default", weights: { hoch: 1 } }, "procurement_strict");
  assert.equal(merged.profile, "procurement_strict");
  assert.equal(merged.thresholds.hoch, 55);
  assert.equal(merged.thresholds.mittel, 25);

  const tmp = mkdtempSync(path.join(tmpdir(), "cl-cfg-"));
  try {
    const configPath = path.join(tmp, "clauselens.config.json");
    writeFileSync(configPath, JSON.stringify({ profile: "default" }));
    const fromFile = loadConfig(configPath, "freelance_consulting");
    assert.equal(fromFile.profile, "freelance_consulting");
    assert.equal(fromFile.thresholds.hoch, 60);

    // A typo must not silently produce a report with default thresholds.
    assert.throws(() => loadConfig(configPath, "strict"), /Unbekanntes Prüfprofil/);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test("report: the statutory citation reaches the Markdown report", () => {
  const md = renderMarkdownReport({
    riskScore: 42,
    riskLevel: "mittel",
    summary: "Test",
    findings: [
      {
        type: "auto_renewal",
        titlePlainGerman: "Automatische Verlängerung",
        severity: "hoch",
        lineNumbers: [3, 4],
        citation: "§ 309 Nr. 9 lit. a BGB",
        why: "Bindet den Kunden.",
        excerpt: "verlängert sich um ein Jahr",
        suggestion: "Kündigungsfrist verkürzen.",
      },
    ],
  });
  assert.match(md, /\*\*Fundstelle im Gesetz:\*\* § 309 Nr\. 9 lit\. a BGB/);
});

test("server: responses carry a Content-Security-Policy", async () => {
  const server = createClauseLensServer({ rootDir: root });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    const res = await fetch(`http://127.0.0.1:${port}/api/v1/health`);
    const csp = res.headers.get("content-security-policy") || "";
    assert.match(csp, /default-src 'self'/);
    assert.match(csp, /object-src 'none'/);
    assert.match(csp, /frame-ancestors 'self'/);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test("server: a non-loopback Host header is refused (DNS rebinding)", async () => {
  const server = createClauseLensServer({ rootDir: root });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    const rebound = await rawRequest(port, "/api/v1/account/status", { Host: "evil.example:3000" });
    assert.equal(rebound.status, 421);

    const allowed = await rawRequest(port, "/api/v1/account/status", { Host: `127.0.0.1:${port}` });
    assert.equal(allowed.status, 200);
    const body = JSON.parse(allowed.body);
    assert.equal(typeof body.authenticated, "boolean");
    assert.ok(!("token" in (body.account || {})), "the seat token must never be served");
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test("server: licence keys are masked, never returned in full", () => {
  const key = "CL-PRO-abcdefghijklmnopqrstuvwxyz-0123456789";
  const masked = maskLicenseKey(key);
  assert.notEqual(masked, key);
  assert.match(masked, /^CL-PRO…/);
  assert.match(masked, /6789$/);
  assert.equal(maskLicenseKey(null), null);
  assert.equal(maskLicenseKey("short"), "…");
});
