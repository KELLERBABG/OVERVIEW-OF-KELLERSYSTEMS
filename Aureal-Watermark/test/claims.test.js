// test/claims.test.js — M1 exit criteria 1 and 2.
//
// Criterion 1: a written claim inventory exists, mapping every numeric or capability
// claim on the site, README and docs to the test or measurement that proves it.
// Criterion 2: every claim in that inventory has a passing check, or has been removed.
//
// So this test does two things no prose review can do reliably:
//   1. it re-extracts every numeric token from the published surfaces and fails on any
//      token the inventory does not classify, and
//   2. it fails if a claim row cites a proof file that does not exist.
//
// The proofs themselves run in the rest of the suite; this file keeps the mapping honest.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const INVENTORY = "docs/CLAIMS.md";

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    return entry.isDirectory() ? walk(path) : [path];
  });
}

/** The surfaces the inventory covers, as published paths relative to the repository root. */
function surfaces() {
  const files = ["README.md", "index.html", "llms.txt", "llms-full.txt", "legal/COMMERCIAL_EULA.md"];
  for (const dir of ["site", "lexicon"]) {
    for (const file of walk(join(ROOT, dir))) {
      if (file.endsWith(".html")) files.push(relative(ROOT, file).split("\\").join("/"));
    }
  }
  for (const file of readdirSync(join(ROOT, "docs"))) {
    if (file.endsWith(".md") && `docs/${file}` !== INVENTORY) files.push(`docs/${file}`);
  }
  return files.sort();
}

/** Strip markup and code fences so only published prose is scanned. */
function prose(path) {
  let text = readFileSync(join(ROOT, path), "utf8");
  if (path.endsWith(".html")) {
    text = text
      .replace(/<script[\s\S]*?<\/script>/gi, " ")
      .replace(/<style[\s\S]*?<\/style>/gi, " ")
      .replace(/<svg[\s\S]*?<\/svg>/gi, " ")
      .replace(/<[^>]+>/g, " ")
      .replace(/&#\d+;/g, " ")
      .replace(/&[a-z]+;/gi, " ");
  } else {
    text = text.replace(/```[\s\S]*?```/g, " ");
  }
  return text;
}

function numericTokens(text) {
  const tokens = new Set();
  for (const match of text.matchAll(/(?<![\w.-])(\d[\d,]*(?:\.\d+)?)(?![\w-])/g)) {
    tokens.add(match[1].replace(/,$/, ""));
  }
  return tokens;
}

/** Rows of the inventory's tables, with the section they live under. */
function inventoryRows() {
  const rows = [];
  let section = "";
  for (const line of readFileSync(join(ROOT, INVENTORY), "utf8").split(/\r?\n/)) {
    const heading = /^##\s+(.*)$/.exec(line);
    if (heading) section = heading[1].trim();
    if (!line.startsWith("|")) continue;
    const cells = line.split("|").slice(1, -1).map((cell) => cell.trim());
    if (cells.length < 2) continue;
    if (cells.every((cell) => /^:?-{2,}:?$/.test(cell))) continue;
    if (/^(?:claim|term|what it is)$/i.test(cells[0])) continue;
    rows.push({ section, cells, numbers: cells[cells.length - 1] });
  }
  return rows;
}

const rows = inventoryRows();
const classified = new Set();
for (const row of rows) {
  for (const token of row.numbers.split(/\s+/)) {
    const clean = token.replace(/,$/, "");
    if (clean) classified.add(clean);
  }
}

test("every published number is classified in the claim inventory (M1 criterion 1)", () => {
  const published = new Map();
  for (const surface of surfaces()) {
    for (const token of numericTokens(prose(surface))) {
      if (!published.has(token)) published.set(token, []);
      published.get(token).push(surface);
    }
  }

  assert.ok(published.size > 100, `expected the scan to find the published numbers, found ${published.size}`);

  const missing = [...published.entries()]
    .filter(([token]) => !classified.has(token))
    .map(([token, files]) => `${token} (${[...new Set(files)].slice(0, 3).join(", ")})`);

  assert.deepEqual(missing, [], `unclassified published numbers:\n${missing.join("\n")}`);
});

test("every claim row cites an executable proof that exists (M1 criterion 2)", () => {
  const claimRows = rows.filter((row) => /^[12]\.|measured|capability/i.test(row.section));
  assert.ok(claimRows.length >= 30, `expected the inventory to carry claims, found ${claimRows.length}`);

  // A proof has to be something that runs. A test, an evidence generator or a committed raw
  // result; a document that merely repeats the claim does not count as its own check.
  const EXECUTABLE = /^(?:test\/|scripts\/|docs\/evidence\/)/;

  const broken = [];
  for (const row of claimRows) {
    const spans = [...row.cells[2].matchAll(/`([^`]+)`/g)].map((match) => match[1]);
    const paths = spans
      .flatMap((span) => span.split(/\s+/))
      .filter((piece) => /^(?:[\w.-]+\/)*[\w.-]+\.(?:js|mjs|cjs|md|json|yml|yaml|html|css|txt)$/.test(piece));
    if (paths.length === 0) broken.push(`${row.cells[0].slice(0, 60)} — no proof path`);
    if (paths.length > 0 && !paths.some((path) => EXECUTABLE.test(path))) {
      broken.push(`${row.cells[0].slice(0, 60)} — no executable proof (${paths.join(", ")})`);
    }
    for (const path of paths) {
      if (!existsSync(join(ROOT, path))) broken.push(`${row.cells[0].slice(0, 60)} — missing ${path}`);
    }
  }

  assert.deepEqual(broken, [], `claim rows with unusable proofs:\n${broken.join("\n")}`);
});
