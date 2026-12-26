"use strict";

/**
 * Excel M&A due-diligence matrix (MASTER_PLAN § 7, M3 deliverable: `--xlsx`).
 *
 * Writes a real SpreadsheetML package (no dependencies): Tab 1 is the deal
 * heatmap (contracts × clause categories), Tab 2 the red-flag register with one
 * row per finding (contract, section, clause type, severity, norm, verbatim
 * excerpt, impact, recommended action).
 *
 * Strings are inline strings (`t="inlineStr"`), numbers are numeric cells, so the
 * workbook needs no sharedStrings part and opens in Excel/LibreOffice without a
 * repair prompt.
 */

import { writeFileSync } from "node:fs";
import { writeZip } from "./ooxmlzip.js";

const NS_MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG_REL = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT_SHEET = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const CT_WORKBOOK = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
const CT_STYLES = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";

export class XlsxReportError extends Error {}

function escapeXml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    // Control characters are illegal in XML 1.0 and make Excel reject the file.
    .replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F]/g, "");
}

function columnName(index) {
  let name = "";
  let n = index;
  while (n >= 0) {
    name = String.fromCharCode(65 + (n % 26)) + name;
    n = Math.floor(n / 26) - 1;
  }
  return name;
}

function cellXml(rowIndex, columnIndex, value) {
  const ref = `${columnName(columnIndex)}${rowIndex}`;
  if (value === null || value === undefined || value === "") return "";
  if (typeof value === "number" && Number.isFinite(value)) {
    return `<c r="${ref}"><v>${value}</v></c>`;
  }
  return `<c r="${ref}" t="inlineStr"><is><t xml:space="preserve">${escapeXml(value)}</t></is></c>`;
}

function sheetXml(rows) {
  const body = rows
    .map((cells, rowIdx) => {
      const rowNumber = rowIdx + 1;
      const cellsXml = cells.map((value, colIdx) => cellXml(rowNumber, colIdx, value)).join("");
      return `<row r="${rowNumber}">${cellsXml}</row>`;
    })
    .join("");
  const lastRow = Math.max(rows.length, 1);
  const lastCol = Math.max(...rows.map((r) => r.length), 1);
  const dimension = `A1:${columnName(lastCol - 1)}${lastRow}`;
  return (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    `<worksheet xmlns="${NS_MAIN}">` +
    `<dimension ref="${dimension}"/>` +
    '<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>' +
    `<sheetData>${body}</sheetData>` +
    "</worksheet>"
  );
}

function normalizeDocument(entry) {
  const result = entry && entry.result ? entry.result : entry || {};
  return {
    name: String(entry.name || entry.file || result.file || "Dokument"),
    riskScore: typeof result.riskScore === "number" ? result.riskScore : null,
    riskLevel: result.riskLevel || "",
    findings: Array.isArray(result.findings) ? result.findings : [],
  };
}

const SEVERITY_ORDER = { hoch: 0, mittel: 1, niedrig: 2 };

/**
 * @param {Array<object>} documents entries with `{ name, result }` or batch documents
 * @param {{analyzedAt?: string, profile?: string}} [meta]
 * @returns {Buffer} .xlsx package
 */
export function generateXlsxMatrix(documents, meta = {}) {
  if (!Array.isArray(documents) || documents.length === 0) {
    throw new XlsxReportError("Für die DD-Matrix wird mindestens ein analysiertes Dokument benötigt.");
  }
  const docs = documents.map(normalizeDocument);

  // Clause categories are derived from the documents themselves, so an empty
  // portfolio never produces an invented column set.
  const typeCounts = new Map();
  for (const doc of docs) for (const f of doc.findings) typeCounts.set(f.type, (typeCounts.get(f.type) || 0) + 1);
  const types = [...typeCounts.entries()]
    .sort((a, b) => b[1] - a[1] || String(a[0]).localeCompare(String(b[0])))
    .map(([type]) => type)
    .slice(0, 15);

  const heatmap = [["Vertrag", ...types, "Risikoscore", "Risikoniveau"]];
  for (const doc of docs) {
    const counts = new Map();
    for (const f of doc.findings) counts.set(f.type, (counts.get(f.type) || 0) + 1);
    heatmap.push([doc.name, ...types.map((t) => counts.get(t) || 0), doc.riskScore ?? "", doc.riskLevel]);
  }

  const register = [
    ["Vertrag", "Abschnitt", "Klauseltyp", "Schwere", "Norm", "Zitat", "Begruendung", "Empfehlung"],
  ];
  for (const doc of docs) {
    const findings = [...doc.findings].sort(
      (a, b) => (SEVERITY_ORDER[a.severity] ?? 3) - (SEVERITY_ORDER[b.severity] ?? 3)
    );
    for (const f of findings) {
      const line = Array.isArray(f.lineNumbers) ? f.lineNumbers[0] : "";
      register.push([
        doc.name,
        line ? `Zeile ${line}` : "",
        f.titlePlainGerman || f.title || f.type || "",
        f.severity || "",
        f.citation || "",
        String(f.excerpt || "").replace(/\s+/g, " ").slice(0, 400),
        String(f.why || "").replace(/\s+/g, " "),
        String(f.suggestion || "").replace(/\s+/g, " "),
      ]);
    }
  }

  const contentTypes =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">' +
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
    '<Default Extension="xml" ContentType="application/xml"/>' +
    `<Override PartName="/xl/workbook.xml" ContentType="${CT_WORKBOOK}"/>` +
    `<Override PartName="/xl/worksheets/sheet1.xml" ContentType="${CT_SHEET}"/>` +
    `<Override PartName="/xl/worksheets/sheet2.xml" ContentType="${CT_SHEET}"/>` +
    `<Override PartName="/xl/styles.xml" ContentType="${CT_STYLES}"/>` +
    "</Types>";

  const rootRels =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    `<Relationships xmlns="${NS_PKG_REL}">` +
    `<Relationship Id="rId1" Type="${NS_REL}/officeDocument" Target="xl/workbook.xml"/>` +
    "</Relationships>";

  const workbook =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    `<workbook xmlns="${NS_MAIN}" xmlns:r="${NS_REL}">` +
    '<sheets><sheet name="Deal-Heatmap" sheetId="1" r:id="rId1"/><sheet name="Red-Flag-Register" sheetId="2" r:id="rId2"/></sheets>' +
    "</workbook>";

  const workbookRels =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    `<Relationships xmlns="${NS_PKG_REL}">` +
    '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>' +
    '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>' +
    '<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>' +
    "</Relationships>";

  const styles =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    `<styleSheet xmlns="${NS_MAIN}">` +
    '<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>' +
    '<fills count="1"><fill><patternFill patternType="none"/></fill></fills>' +
    '<borders count="1"><border/></borders>' +
    '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>' +
    '<cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs>' +
    "</styleSheet>";

  return writeZip([
    { name: "[Content_Types].xml", data: contentTypes },
    { name: "_rels/.rels", data: rootRels },
    { name: "xl/workbook.xml", data: workbook },
    { name: "xl/_rels/workbook.xml.rels", data: workbookRels },
    { name: "xl/styles.xml", data: styles },
    { name: "xl/worksheets/sheet1.xml", data: sheetXml(heatmap) },
    { name: "xl/worksheets/sheet2.xml", data: sheetXml(register) },
  ]);
}

export function writeXlsxMatrix(buffer, outPath) {
  if (!buffer || !buffer.length) throw new XlsxReportError("Leerer XLSX-Puffer.");
  writeFileSync(outPath, buffer);
  return outPath;
}
