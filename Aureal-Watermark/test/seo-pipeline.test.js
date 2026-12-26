// test/seo-pipeline.test.js — the generator must own every generated surface.
//
// `npm run seo:check` compares the committed pages against what scripts/build_seo.mjs emits.
// Running it inside the suite means CI enforces it on every push, so a hand edit to a generated
// page (or a stale lexicon-data entry that reverts corrected claims) fails like any other test.
// The LF assertion matters on Windows: these files are compared byte for byte and .gitattributes
// pins eol=lf, so a CR anywhere means a clean checkout would drift.

import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function generatedFiles() {
  return [
    ...readdirSync(join(ROOT, "lexicon"))
      .filter((file) => file.endsWith(".html"))
      .map((file) => `lexicon/${file}`),
    "404.html",
    "sitemap.xml",
    "robots.txt",
    "llms.txt",
    "llms-full.txt",
  ];
}

test("generated SEO surfaces are current and LF-only", () => {
  const run = spawnSync(process.execPath, ["scripts/build_seo.mjs", "--check"], {
    cwd: ROOT,
    encoding: "utf8",
  });
  assert.equal(run.status, 0, `seo:check failed:\n${run.stdout}\n${run.stderr}`);

  for (const file of generatedFiles()) {
    const text = readFileSync(join(ROOT, file), "utf8");
    assert.ok(!text.includes("\r"), `${file} contains a CR; generated surfaces must be LF-only`);
  }
});

test("generated surfaces carry the current claims, not the retired ones", () => {
  const read = (file) => readFileSync(join(ROOT, file), "utf8");
  for (const file of ["lexicon/hmac-seal-vs-signature.html", "lexicon/verify-forensic-report.html", "llms.txt", "llms-full.txt"]) {
    assert.match(read(file), /Ed25519/, `${file} must describe the Ed25519 signature`);
  }
  for (const file of ["lexicon/what-is-audio-watermarking.html", "lexicon/payload-id-and-key.html"]) {
    assert.match(read(file), /80 (?:BPSK symbols|frame bits)/, `${file} must describe the v2 80-symbol frame`);
  }
  for (const file of generatedFiles()) {
    const text = read(file);
    assert.ok(!/HMAC-SHA256 seal|48 BPSK/.test(text), `${file} still carries a retired claim`);
    assert.ok(!/scales the whole buffer|embed limiter/i.test(text), `${file} still carries the retired global limiter`);
  }
});
