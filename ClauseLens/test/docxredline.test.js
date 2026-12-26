"use strict";

/**
 * Tests for the native OOXML redline export (MASTER_PLAN § 7, M3 deliverable).
 *
 * The fixtures are generated in-process with the same ZIP writer the exporter
 * uses, so the test can assert on both ends: the package structure Word needs
 * (comments part, relationship, content-type override) and the actual revision
 * markup (`w:ins` / `w:del` / `w:delText` / comment anchors).
 */

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync, readFileSync, existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { analyzeContract } from "../src/analyze.js";
import { readZip, writeZip } from "../src/ooxmlzip.js";
import { generateDocxRedline, writeDocxRedline, DocxRedlineError } from "../src/docxredline.js";
import { docxToText } from "../src/docxextract.js";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");

const PARAGRAPHS = [
  "§ 1 Haftung",
  "Die Haftung des Anbieters ist für sämtliche Schäden ausgeschlossen, auch für Vorsatz und grobe Fahrlässigkeit.",
  "§ 2 Kündigung",
  "Der Vertrag hat eine Mindestlaufzeit von zwölf Monaten und verlängert sich automatisch um jeweils weitere zwölf Monate, wenn er nicht mit einer Frist von drei Monaten gekündigt wird.",
  "§ 3 Sonstiges",
  "Erfüllungsort ist Hamburg.",
];

function escapeXml(value) {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function buildDocx(paragraphs = PARAGRAPHS, { styled = false } = {}) {
  const body = paragraphs
    .map((text, index) => {
      const pPr = styled && index % 2 === 0 ? '<w:pPr><w:pStyle w:val="Heading1"/></w:pPr>' : "";
      if (!text) return `<w:p>${pPr}</w:p>`;
      return `<w:p>${pPr}<w:r><w:rPr><w:i/></w:rPr><w:t xml:space="preserve">${escapeXml(text)}</w:t></w:r></w:p>`;
    })
    .join("");
  const documentXml =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">' +
    `<w:body>${body}<w:sectPr/></w:body></w:document>`;
  const stylesXml =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    '<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>';
  return writeZip([
    {
      name: "[Content_Types].xml",
      data:
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">' +
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
        '<Default Extension="xml" ContentType="application/xml"/>' +
        '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>' +
        "</Types>",
    },
    {
      name: "_rels/.rels",
      data:
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>' +
        "</Relationships>",
    },
    { name: "word/document.xml", data: documentXml },
    { name: "word/styles.xml", data: stylesXml },
    {
      name: "word/_rels/document.xml.rels",
      data:
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>' +
        "</Relationships>",
    },
  ]);
}

const contractText = PARAGRAPHS.join("\n");
const result = analyzeContract(contractText);
const FIXED_META = { analyzedAt: "2026-11-28T10:00:00.000Z" };

test("docx redline: keeps the package intact and adds the comments part Word expects", () => {
  const input = buildDocx(PARAGRAPHS, { styled: true });
  const out = generateDocxRedline(input, result, FIXED_META);
  const entries = readZip(out);

  // Untouched parts survive byte-identically: styles, rels and the root rels.
  const before = readZip(input);
  assert.deepEqual(entries.get("word/styles.xml"), before.get("word/styles.xml"));
  assert.deepEqual(entries.get("_rels/.rels"), before.get("_rels/.rels"));

  assert.ok(entries.get("word/comments.xml"), "word/comments.xml is required for margin comments");
  const types = entries.get("[Content_Types].xml").toString("utf8");
  assert.match(types, /PartName="\/word\/comments\.xml"/);
  const rels = entries.get("word/_rels/document.xml.rels").toString("utf8");
  assert.match(rels, /relationships\/comments/);
  assert.match(rels, /Target="comments\.xml"/);
});

test("docx redline: writes real Track Changes and anchors comments on the clause", () => {
  const out = generateDocxRedline(buildDocx(PARAGRAPHS, { styled: true }), result, FIXED_META);
  const entries = readZip(out);
  const xml = entries.get("word/document.xml").toString("utf8");

  assert.match(xml, /<w:del w:id="\d+" w:author="ClauseLens" w:date="2026-11-28T10:00:00\.000Z">/);
  assert.match(xml, /<w:delText[^>]*>/, "removed text must use w:delText");
  for (const deletion of xml.matchAll(/<w:del\b[^>]*>([\s\S]*?)<\/w:del>/g)) {
    assert.doesNotMatch(deletion[1], /<w:t[ />]/, "a deletion may only contain w:delText, never live w:t");
  }
  assert.match(xml, /<w:ins w:id="\d+" w:author="ClauseLens"/);
  assert.match(xml, /<w:commentRangeStart w:id="\d+"\/>/);
  assert.match(xml, /<w:commentRangeEnd w:id="\d+"\/>/);
  assert.match(xml, /<w:commentReference w:id="\d+"\/>/);
  // Paragraph styles survive: the heading keeps its w:pStyle.
  assert.match(xml, /<w:pPr><w:pStyle w:val="Heading1"\/><\/w:pPr>/);

  const comments = entries.get("word/comments.xml").toString("utf8");
  const commentIds = [...comments.matchAll(/<w:comment w:id="(\d+)"/g)].map((m) => m[1]);
  const anchoredIds = [...xml.matchAll(/<w:commentReference w:id="(\d+)"\/>/g)].map((m) => m[1]);
  assert.deepEqual(anchoredIds.sort(), commentIds.sort(), "every comment is anchored exactly once");
  assert.ok(commentIds.length >= 2, `expected a comment per flagged clause, got ${commentIds.length}`);
  // The comment carries citation, explanation and counter-draft.
  assert.match(comments, /Norm: §/);
  assert.match(comments, /Gegenentwurf:/);

  // Revision ids are unique, so Word does not reject the file.
  const revisionIds = [...xml.matchAll(/<w:(?:ins|del) w:id="(\d+)"/g)].map((m) => m[1]);
  assert.equal(new Set(revisionIds).size, revisionIds.length);
});

test("docx redline: preserves the extracted contract text and adds the counter-draft", () => {
  const out = generateDocxRedline(buildDocx(PARAGRAPHS), result, FIXED_META);
  const text = docxToText(out);
  assert.match(text, /Erfüllungsort ist Hamburg/, "untouched clauses stay readable");
  const suggestion = result.findings.find((f) => f.suggestion);
  assert.ok(suggestion, "fixture must produce at least one suggestion");
  // The inserted wording is part of the document text (w:t inside w:ins).
  assert.ok(
    text.includes(suggestion.suggestion.slice(0, 40)),
    "the suggested clause must be readable text in the output"
  );
});

test("docx redline: findings without a matching paragraph do not create phantom comments", () => {
  const stray = {
    ...result,
    findings: [{ ...result.findings[0], excerpt: "Diese Klausel kommt im Dokument nicht vor." }],
  };
  const out = generateDocxRedline(buildDocx(PARAGRAPHS), stray, FIXED_META);
  const entries = readZip(out);
  const xml = entries.get("word/document.xml").toString("utf8");
  const original = readZip(buildDocx(PARAGRAPHS)).get("word/document.xml").toString("utf8");
  assert.equal(xml, original, "no paragraph may be rewritten when nothing matches");
  assert.equal(entries.has("word/comments.xml"), false);
});

test("docx redline: no findings leaves the document untouched", () => {
  const out = generateDocxRedline(buildDocx(PARAGRAPHS), { findings: [] }, FIXED_META);
  const a = readZip(out).get("word/document.xml");
  const b = readZip(buildDocx(PARAGRAPHS)).get("word/document.xml");
  assert.deepEqual(a, b);
});

test("docx redline: output is deterministic and non-docx input is rejected", () => {
  const first = generateDocxRedline(buildDocx(PARAGRAPHS), result, FIXED_META);
  const second = generateDocxRedline(buildDocx(PARAGRAPHS), result, FIXED_META);
  assert.deepEqual(first, second, "same input and timestamp must produce the same bytes");

  assert.throws(() => generateDocxRedline(Buffer.from("not a zip"), result, FIXED_META), DocxRedlineError);
});

test("docx redline: the CLI flag writes the file", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "cl-redline-"));
  try {
    const inputPath = path.join(dir, "vertrag.docx");
    const outPath = path.join(dir, "redline.docx");
    writeFileSync(inputPath, buildDocx(PARAGRAPHS));
    const run = spawnSync(
      process.execPath,
      [path.join(HERE, "helpers", "cli_harness.mjs"), "analyze", inputPath, "--docx-redline", outPath],
      { cwd: ROOT, encoding: "utf8" }
    );
    assert.equal(run.status, 0, run.stderr);
    assert.ok(existsSync(outPath), "the CLI must write the redline");
    const entries = readZip(readFileSync(outPath));
    assert.ok(entries.get("word/document.xml").toString("utf8").includes("<w:ins "), "real insertion present");
    assert.ok(entries.has("word/comments.xml"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
