import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

import { generatePublicSandboxBundle, SANDBOX_START_MARKER } from "../tools/sync_html_engine.mjs";

const bundle = generatePublicSandboxBundle();

test("public sandbox: only the scoped five-rule engine is bundled", () => {
  assert.ok(bundle.includes(SANDBOX_START_MARKER));
  assert.ok(bundle.includes("engineScope"));
  assert.ok(bundle.length < 40000, `sandbox must stay small, got ${bundle.length} chars`);
  for (const forbidden of [
    "TIER11_RULES",
    "TIER12_SUPPLEMENTS",
    "SUBSTANCE_SUPPLEMENTS",
    "const RULES = [",
    "function segmentSentences",
  ]) {
    assert.ok(!bundle.includes(forbidden), `${forbidden} must not be public`);
  }
  const ruleCount = (bundle.match(/^\s{4}type: "/gm) || []).length;
  assert.equal(ruleCount, 5, "exactly five sandbox rules");
});

test("public sandbox: runs isolated and detects the payment-term trap", () => {
  const context = vm.createContext({});
  vm.runInContext(
    `${bundle}\n;globalThis.__probe = analyzeContract("Die Rechnung ist innerhalb von 90 Tagen nach Rechnungszugang zahlbar.");`,
    context,
    { timeout: 30000 }
  );
  const result = context.__probe;
  assert.equal(result.engine, "public-sandbox");
  assert.equal(result.engineScope.rules, 5);
  assert.ok(result.findings.some((f) => f.type === "excessive_payment_term"));
  assert.match(result.disclaimer, /RDG/);
});

test("public sandbox: 60-day terms stay below the sandbox threshold", () => {
  const context = vm.createContext({});
  vm.runInContext(
    `${bundle}\n;globalThis.__probe = analyzeContract("Die Rechnung ist innerhalb von 60 Tagen nach Rechnungszugang zahlbar.");`,
    context,
    { timeout: 30000 }
  );
  assert.equal(context.__probe.findings.length, 0);
});

test("public sandbox: server is preferred and sandbox is the static fallback", async () => {
  const context = vm.createContext({
    location: { protocol: "https:" },
    fetch: async () => ({ ok: false }),
  });
  vm.runInContext(`${bundle}\n;globalThis.__probe = analyzeWithServerOrSandbox;`, context);
  const result = await context.__probe("Die Haftung ist ausgeschlossen.");
  assert.equal(result.engine, "public-sandbox");

  const serverContext = vm.createContext({
    location: { protocol: "http:" },
    fetch: async () => ({
      ok: true,
      json: async () => ({ engine: "server", findings: [], riskScore: 0, riskLevel: "niedrig" }),
    }),
  });
  vm.runInContext(`${bundle}\n;globalThis.__probe = analyzeWithServerOrSandbox;`, serverContext);
  const served = await serverContext.__probe("text");
  assert.equal(served.engine, "server");
});

test("public pages: carry the sandbox bundle and no full engine copy", () => {
  for (const file of ["index.html", "studio.html"]) {
    const html = readFileSync(file, "utf8");
    assert.ok(html.includes(SANDBOX_START_MARKER), `${file}: sandbox bundle missing`);
    assert.ok(html.includes("analyzeWithServerOrSandbox"), `${file}: server-first helper missing`);
    assert.ok(!html.includes("const TIER11_RULES"), `${file}: full engine still inlined`);
    assert.ok(!html.includes("const SUBSTANCE_SUPPLEMENTS"), `${file}: full engine still inlined`);
    assert.ok(html.length < 500000, `${file}: page unexpectedly large (${html.length})`);
  }
});
