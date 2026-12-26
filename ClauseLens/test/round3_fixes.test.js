"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { createClauseLensServer } from "../src/server.js";
import { loadConfig } from "../src/config.js";
import { analyzeContract } from "../src/analyze.js";
import { compareTexts } from "../src/compare.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "..");

async function withServer(fn) {
  const server = createClauseLensServer({ rootDir: root });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    return await fn(`http://127.0.0.1:${port}`);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}

function walkHtml(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    if (["node_modules", ".git"].includes(entry)) continue;
    const full = path.join(dir, entry);
    if (statSync(full).isDirectory()) walkHtml(full, out);
    else if (entry.endsWith(".html")) out.push(full);
  }
  return out;
}

test("config: --profile procurement_strict wins over clauselens.config.json weights", () => {
  const config = loadConfig(path.join(root, "clauselens.config.json"), "procurement_strict");
  assert.equal(config.profile, "procurement_strict");
  assert.equal(config.weights.hoch, 22);
  assert.equal(config.thresholds.hoch, 55);

  const trap = "Der Vertrag verlängert sich automatisch um weitere 24 Monate, wenn er nicht gekündigt wird.";
  const result = analyzeContract(trap, { config });
  const renewal = result.findings.find((f) => f.type === "auto_renewal");
  assert.ok(renewal, "the trap must still be detected with the explicit profile");
  assert.equal(result.riskScore, 22, "one hoch finding is worth the profile's 22 points");
});

test("json result carries the mandatory RDG disclaimer", () => {
  const result = analyzeContract("Es gilt deutsches Recht.");
  assert.equal(result.schemaVersion, "1.1.0");
  assert.match(result.disclaimer, /RDG/);
  assert.match(result.disclaimer, /Rechtsberatung/);
});

test("csp: licence activation origin allowed, no third-party font CDN", async () => {
  await withServer(async (baseUrl) => {
    const res = await fetch(`${baseUrl}/`);
    assert.equal(res.status, 200);
    const csp = res.headers.get("content-security-policy");
    assert.ok(csp, "CSP header missing");
    assert.match(csp, /connect-src[^;]*https:\/\/license\.kellersystems\.dev/);
    assert.match(csp, /font-src[^;]*'self'/);
    assert.ok(!csp.includes("fonts.googleapis.com"), "CSP must not allow Google Fonts");
    assert.ok(!csp.includes("fonts.gstatic.com"), "CSP must not allow Google Fonts");
  });
});

test("self-hosted fonts are served from a nested assets path", async () => {
  await withServer(async (baseUrl) => {
    const css = await fetch(`${baseUrl}/assets/fonts.css`);
    assert.equal(css.status, 200);
    assert.match(css.headers.get("content-type"), /text\/css/);
    assert.match(await css.text(), /@font-face/);

    const font = await fetch(`${baseUrl}/assets/fonts/Inter-400.woff2`);
    assert.equal(font.status, 200);
    const bytes = Buffer.from(await font.arrayBuffer());
    assert.ok(bytes.length > 1000, "woff2 payload missing");
    assert.equal(bytes.subarray(0, 4).toString("ascii"), "wOF2");

    // Nested asset folders must not become a way to reach source code.
    const leak = await fetch(`${baseUrl}/assets/../src/analyze.js`);
    assert.equal(leak.status, 404);
  });
});

test("no shipped html page references a third-party font CDN", () => {
  const offenders = walkHtml(root).filter((file) => {
    const html = readFileSync(file, "utf8");
    return html.includes("fonts.googleapis.com") || html.includes("fonts.gstatic.com");
  });
  assert.deepEqual(offenders, [], `external font references in: ${offenders.join(", ")}`);
});

test("compare: a trap moved to another section is resolved + introduced, not unchanged", () => {
  const v1 = `§ 3 Haftung
Die Haftung des Anbieters für alle Schäden wird vollständig ausgeschlossen.

§ 9 Sonstiges
Es gilt deutsches Recht.`;
  const v2 = `§ 3 Haftung
Der Anbieter haftet unbeschränkt für Vorsatz und grobe Fahrlässigkeit.

§ 19 Haftung
Eine Haftung des Auftragnehmers für Mangelfolgeschäden ist ausgeschlossen.`;

  const diff = compareTexts(v1, v2, { label1: "V1", label2: "V2" });
  assert.ok(diff.delta.introducedCount >= 1, "new trap must be reported as introduced");
  assert.ok(diff.delta.resolvedCount >= 1, "removed trap must be reported as resolved");
  assert.equal(diff.v1.file, "V1");
  assert.equal(diff.v2.file, "V2");
});

test("html: every escape helper used by the renderers is actually defined", () => {
  // A rename of escHtml() once left the landing page's finding cards throwing
  // "escapeHtml is not defined", so no finding rendered at all.
  for (const file of ["index.html", "studio.html"]) {
    const html = readFileSync(path.join(root, file), "utf8");
    for (const name of ["escapeHtml", "escHtml"]) {
      if (html.includes(`${name}(`) && !html.includes(`function ${name}(`)) {
        assert.fail(`${file} calls ${name}() without defining it`);
      }
    }
  }
});
