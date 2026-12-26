"use strict";

/**
 * Tests for the Excel due-diligence matrix (MASTER_PLAN § 7, M3 deliverable
 * `--xlsx`). The package is read back and checked against the SpreadsheetML
 * structure Excel requires: workbook with two sheets, one relationship per
 * sheet, content-type overrides, a styles part, numeric score cells and one
 * register row per finding.
 */

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from "node:fs";
import { spawnSync } from "node:child_process";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { analyzeContract } from "../src/analyze.js";
import { readZip } from "../src/ooxmlzip.js";
import { generateXlsxMatrix, writeXlsxMatrix, XlsxReportError } from "../src/xlsxreport.js";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");

const dirty = analyzeContract(
  [
    "§ 1 Haftung",
    "Die Haftung des Anbieters ist für sämtliche Schäden ausgeschlossen, auch für Vorsatz.",
    "§ 2 Laufzeit",
    "Der Vertrag verlängert sich automatisch um jeweils weitere zwölf Monate, wenn er nicht mit einer Frist von drei Monaten gekündigt wird.",
  ].join("\n")
);
const clean = analyzeContract("§ 1 Sonstiges\nErfüllungsort ist Hamburg.");

const documents = [
  { name: "agb_anbieter.docx", result: dirty },
  { name: "werkvertrag.txt", result: clean },
];

function sheetOf(entries, index) {
  return entries.get(`xl/worksheets/sheet${index}.xml`).toString("utf8");
}

function rowXml(xml, rowNumber) {
  const match = xml.match(new RegExp(`<row r="${rowNumber}">[\\s\\S]*?</row>`));
  return match ? match[0] : "";
}

test("xlsx matrix: package has both sheets, rels, styles and content-type overrides", () => {
  const entries = readZip(generateXlsxMatrix(documents));
  for (const part of [
    "[Content_Types].xml",
    "_rels/.rels",
    "xl/workbook.xml",
    "xl/_rels/workbook.xml.rels",
    "xl/styles.xml",
    "xl/worksheets/sheet1.xml",
    "xl/worksheets/sheet2.xml",
  ]) {
    assert.ok(entries.has(part), `missing package part ${part}`);
  }

  const workbook = entries.get("xl/workbook.xml").toString("utf8");
  assert.match(workbook, /<sheet name="Deal-Heatmap" sheetId="1" r:id="rId1"\/>/);
  assert.match(workbook, /<sheet name="Red-Flag-Register" sheetId="2" r:id="rId2"\/>/);

  const rels = entries.get("xl/_rels/workbook.xml.rels").toString("utf8");
  assert.match(rels, /Target="worksheets\/sheet1\.xml"/);
  assert.match(rels, /Target="worksheets\/sheet2\.xml"/);
  assert.match(rels, /Target="styles\.xml"/);

  const types = entries.get("[Content_Types].xml").toString("utf8");
  assert.match(types, /PartName="\/xl\/workbook\.xml"/);
  assert.match(types, /PartName="\/xl\/worksheets\/sheet1\.xml"/);
  assert.match(types, /PartName="\/xl\/worksheets\/sheet2\.xml"/);
});

test("xlsx matrix: heatmap lists one row per contract with numeric scores", () => {
  const entries = readZip(generateXlsxMatrix(documents));
  const sheet = sheetOf(entries, 1);

  const header = rowXml(sheet, 1);
  assert.match(header, /<t xml:space="preserve">Vertrag<\/t>/);
  assert.match(header, /Risikoscore/);
  assert.match(header, /Risikoniveau/);

  const docRows = [...sheet.matchAll(/<row r="(\d+)">/g)].map((m) => Number(m[1]));
  assert.equal(docRows.length, documents.length + 1, "header plus one row per contract");

  const firstRow = rowXml(sheet, 2);
  assert.match(firstRow, /agb_anbieter\.docx/);
  // The score is a numeric cell (<v>), not an inline string: Excel must be able
  // to sort and format the column.
  assert.match(firstRow, /<c r="[A-Z]+\d+"><v>\d+<\/v><\/c>/);
  assert.doesNotMatch(firstRow, /t="inlineStr"><is><t xml:space="preserve">\d+<\/t>/);
});

test("xlsx matrix: register carries one row per finding with citation and recommendation", () => {
  const entries = readZip(generateXlsxMatrix(documents));
  const sheet = sheetOf(entries, 2);
  const rows = [...sheet.matchAll(/<row r="(\d+)">/g)].map((m) => Number(m[1]));
  assert.equal(rows.length, 1 + dirty.findings.length, "header plus every finding");

  const header = rowXml(sheet, 1);
  for (const column of ["Vertrag", "Abschnitt", "Klauseltyp", "Schwere", "Norm", "Zitat", "Empfehlung"]) {
    assert.ok(header.includes(column), `missing register column ${column}`);
  }

  const whole = sheet;
  assert.ok(whole.includes("agb_anbieter.docx"));
  const withCitation = dirty.findings.find((f) => f.citation);
  assert.ok(withCitation, "fixture must produce a finding with a statutory citation");
  assert.ok(
    whole.includes(withCitation.citation.replace(/&/g, "&amp;")),
    "the register must print the statutory citation"
  );
  assert.match(whole, /t="inlineStr"/, "text cells are inline strings");
  // Severity ordering: the first data row belongs to a "hoch" finding.
  const firstData = rowXml(sheet, 2);
  assert.ok(firstData.includes("hoch"), "highest severity is listed first");
});

test("xlsx matrix: dimension and cell references are consistent", () => {
  const entries = readZip(generateXlsxMatrix(documents));
  for (const index of [1, 2]) {
    const sheet = sheetOf(entries, index);
    const rows = [...sheet.matchAll(/<row r="(\d+)">/g)].map((m) => Number(m[1]));
    const maxCols = Math.max(
      ...[...sheet.matchAll(/<row r="\d+">([\s\S]*?)<\/row>/g)].map((m) => (m[1].match(/<c r="/g) || []).length)
    );
    const dimension = sheet.match(/<dimension ref="A1:([A-Z]+)(\d+)"\/>/);
    assert.ok(dimension, "worksheet must declare a dimension");
    assert.equal(Number(dimension[2]), Math.max(...rows), "dimension rows must match the last row");
    const refs = [...sheet.matchAll(/<c r="([A-Z]+\d+)"/g)].map((m) => m[1]);
    assert.equal(new Set(refs).size, refs.length, "cell references must be unique");
    assert.ok(maxCols >= 2);
  }
});

test("xlsx matrix: no documents is an error, writer refuses an empty buffer", () => {
  assert.throws(() => generateXlsxMatrix([]), XlsxReportError);
  assert.throws(() => writeXlsxMatrix(Buffer.alloc(0), path.join(os.tmpdir(), "x.xlsx")), XlsxReportError);
});

test("xlsx matrix: batch writes the workbook through the CLI flag", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "cl-xlsx-"));
  try {
    const contracts = path.join(dir, "contracts");
    mkdirSync(contracts);
    writeFileSync(path.join(contracts, "a.txt"), "Die Haftung ist für sämtliche Schäden ausgeschlossen.");
    writeFileSync(path.join(contracts, "b.txt"), "Der Vertrag verlängert sich automatisch um zwölf Monate.");
    const outPath = path.join(dir, "dd-matrix.xlsx");
    const run = spawnSync(
      process.execPath,
      [path.join(HERE, "helpers", "cli_harness.mjs"), "batch", contracts, "--xlsx", outPath],
      { cwd: ROOT, encoding: "utf8" }
    );
    assert.equal(run.status, 0, run.stderr);
    assert.ok(existsSync(outPath), "the CLI must write the workbook");
    const entries = readZip(readFileSync(outPath));
    assert.ok(entries.get("xl/worksheets/sheet1.xml").toString("utf8").includes("a.txt"));
    assert.ok(entries.get("xl/worksheets/sheet2.xml").toString("utf8").includes("Haftung"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
