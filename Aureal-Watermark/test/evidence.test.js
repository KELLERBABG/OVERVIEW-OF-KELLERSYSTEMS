// test/evidence.test.js — M2's published numbers, recomputed from the committed evidence.
//
// The perceptual and codec measurements need an external corpus to re-run, so the raw JSON
// they produced is committed under docs/evidence/. This test re-derives the published table
// and level figures from that raw data instead of trusting the prose: if a number is edited
// on one side only, the suite fails.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const read = (path) => readFileSync(path, "utf8");
const json = (path) => JSON.parse(read(path));

test("committed evidence never carries an absolute local path", () => {
  for (const file of readdirSync("docs/evidence").filter((name) => name.endsWith(".json"))) {
    const text = read(`docs/evidence/${file}`);
    assert.doesNotMatch(
      text,
      /(?:^|[\s"'(])[A-Za-z]:[\\/]|\/Users\/|\/home\//,
      `${file} leaks an absolute machine path`
    );
  }
});

test("the published codec matrix is exactly the committed codec run", () => {
  const raw = json("docs/evidence/codec-raw.json");
  const measured = raw.results.filter((row) => row.status === "measured");

  const byCodec = new Map();
  for (const row of measured) {
    const key = row.label.replace(/\s*\(.*\)\s*$/, "").trim();
    if (!byCodec.has(key)) byCodec.set(key, []);
    byCodec.get(key).push(row);
  }

  // The table in the specification document, parsed rather than copied.
  const lines = read("docs/TECHNICAL_SPECIFICATIONS.md").split(/\r?\n/);
  const header = lines.findIndex((line) => /^\|\s*codec\s*\|\s*pass\s*\|\s*mean confidence\s*\|$/i.test(line));
  assert.ok(header >= 0, "TECHNICAL_SPECIFICATIONS.md must carry the codec table");

  const published = [];
  for (const line of lines.slice(header + 2)) {
    if (!line.startsWith("|")) break;
    const cells = line.split("|").slice(1, -1).map((cell) => cell.trim());
    if (cells.length !== 3) continue;
    published.push({ codec: cells[0], pass: cells[1], mean: cells[2] });
  }

  assert.equal(published.length, byCodec.size, "every measured codec appears in the table exactly once");

  for (const row of published) {
    const rows = byCodec.get(row.codec);
    assert.ok(rows, `${row.codec} is in the table but not in the raw run`);

    const passed = rows.filter((result) => result.detected).length;
    assert.equal(
      rows.filter((result) => result.detected).length,
      rows.filter((result) => result.detected && result.crcOk).length,
      `${row.codec}: a detection without a valid CRC would make "pass" ambiguous`
    );
    assert.equal(row.pass, `${passed}/${rows.length}`, `${row.codec} pass count`);

    const mean = rows.reduce((sum, result) => sum + result.confidence, 0) / rows.length;
    assert.equal(row.mean, (Math.round(mean * 100) / 100).toFixed(2), `${row.codec} mean confidence`);
  }

  // Nothing measured is left out of the published table.
  for (const codec of byCodec.keys()) {
    assert.ok(published.some((row) => row.codec === codec), `${codec} was measured but is not published`);
  }
});

test("the published level figures are exactly the committed perceptual run", () => {
  const raw = json("docs/evidence/perceptual-raw.json");

  assert.equal(raw.files, 20, "twenty masters");
  assert.equal(raw.detected, 20, "every master must detect");
  assert.equal(raw.pass, true, "the run must have passed its own gates");
  assert.equal(raw.thresholdDb, 0.01, "integrated-loudness gate");
  assert.equal(raw.peakThresholdDb, 0.1, "sample-peak gate");
  assert.equal(raw.maxFloatLufsDelta, 0.0024, "max integrated loudness delta");
  assert.equal(raw.maxPeakDeltaDb, 0.0789, "max float sample-peak delta");
  assert.deepEqual(raw.watermarkRmsRangeDbfs, [-60.62, -53.21], "published watermark level range");

  // The published report and specification quote the numbers in the raw file.
  const report = read("docs/evidence/PERCEPTUAL-REPORT.md");
  assert.ok(report.includes("0.0024 dB"), "PERCEPTUAL-REPORT.md must quote the measured LUFS delta");
  assert.ok(report.includes("0.0789 dB"), "PERCEPTUAL-REPORT.md must quote the measured peak delta");
  assert.ok(report.includes("-60.62 to -53.21"), "PERCEPTUAL-REPORT.md must quote the watermark level range");

  const specs = read("docs/TECHNICAL_SPECIFICATIONS.md");
  assert.ok(specs.includes("−53.21 to −60.62"), "TECHNICAL_SPECIFICATIONS.md must quote the watermark level range");
});
