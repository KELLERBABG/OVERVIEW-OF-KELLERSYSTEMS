"use strict";
import fs from "node:fs";

/**
 * Public HTML must not carry the closed-source 128-detector engine.
 *
 * The demo bundle is now a strictly scoped five-rule sandbox. On the local
 * server the page calls POST /api/v1/analyze first; only static hosting (where
 * that endpoint does not exist) falls back to the sandbox.
 */

export const SANDBOX_START_MARKER =
  "    // ===== public sandbox engine: 5 Regeln, keine Closed-Source-Engine =====";
const END_FUNCTION = "function runClientAnalysis() {";

export function generatePublicSandboxBundle() {
  const runtime = fs.readFileSync("tools/public_sandbox_runtime.js", "utf8");
  if (/require\(|module\.exports/.test(runtime)) {
    throw new Error("Sandbox-Runtime muss browser-taugliches ESM/Plain-JS sein.");
  }
  const bundle = [
    SANDBOX_START_MARKER,
    "    // (automatisch generiert aus tools/public_sandbox_runtime.js; niemals die volle Engine einbetten)",
    runtime.replace(/^"use strict";\s*/, ""),
    "",
  ].join("\n");

  // Guard: the closed-source engine must not leak back into a public page.
  for (const forbidden of [
    "TIER11_RULES",
    "TIER12_SUPPLEMENTS",
    "SUBSTANCE_SUPPLEMENTS",
    "BLIND_GENERALIZATIONS",
  ]) {
    if (bundle.includes(forbidden)) {
      throw new Error(`Public-Sandbox enthält Closed-Source-Engine-Marker: ${forbidden}`);
    }
  }
  return bundle;
}

/** Backwards-compatible name for existing callers/tests. */
export function generateEngineBundle() {
  return generatePublicSandboxBundle();
}

function replaceBundle(html, bundle) {
  const start = html.indexOf(SANDBOX_START_MARKER);
  const legacyStart = html.indexOf("    // ===== client engine: synchron zu src/textio.js + src/analyze.js =====");
  const sIdx = start !== -1 ? start : legacyStart;
  const fnIdx = html.indexOf(END_FUNCTION);
  if (sIdx === -1 || fnIdx === -1 || fnIdx < sIdx) {
    throw new Error(`Bundle-Marker nicht gefunden (start=${sIdx}, function=${fnIdx})`);
  }
  // Index.html now declares `async function runClientAnalysis`, studio.html
  // keeps the synchronous wrapper; cut at the line start so indentation stays.
  const eIdx = html.lastIndexOf("\n", fnIdx) + 1;
  return html.slice(0, sIdx) + bundle + html.slice(eIdx);
}

export function syncFile(targetPath) {
  if (!fs.existsSync(targetPath)) return;
  const html = fs.readFileSync(targetPath, "utf8");
  const bundle = generatePublicSandboxBundle();
  fs.writeFileSync(targetPath, replaceBundle(html, bundle), "utf8");
  console.log(`Public sandbox synced into ${targetPath}`);
}

export function syncAll() {
  syncFile("index.html");
  syncFile("studio.html");
}

if (process.argv[1] && process.argv[1].endsWith("sync_html_engine.mjs")) {
  syncAll();
}
