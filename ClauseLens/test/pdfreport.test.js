"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { generatePdfReport, writePdfReport, PDFA_FONT_FILES } from "../src/pdfreport.js";
import { analyzeContract } from "../src/analyze.js";
import { pdfToText } from "../src/pdfextract.js";
import { mkdtempSync, readFileSync, rmSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { deflateSync } from "node:zlib";
import path from "node:path";

const SAMPLE = `
  Der Vertrag verlängert sich automatisch um weitere 24 Monate.
  Die Haftung des Anbieters ist für sämtliche Schäden ausgeschlossen.
`;

test("pdfreport: PDF/A-2b structure with embedded Unicode fonts, XMP and OutputIntent", () => {
  const result = analyzeContract(SAMPLE);
  const pdf = generatePdfReport(result, {
    sourceName: "muster_vertrag.docx",
    sourceBytes: Buffer.from("original-document-bytes"),
  });
  const raw = pdf.toString("latin1");

  assert.ok(raw.startsWith("%PDF-1.7"));
  // Every font is embedded via FontFile2 and no unembedded Type1 base font remains.
  assert.equal((raw.match(/\/FontFile2/g) || []).length, 3);
  assert.ok(raw.includes("/Subtype /CIDFontType2"));
  assert.ok(raw.includes("/Encoding /Identity-H"));
  assert.ok(raw.includes("/ToUnicode"));
  assert.ok(!/\/BaseFont \/Helvetica/.test(raw));
  assert.ok(!/\/Subtype \/Type1/.test(raw));

  // XMP + sRGB OutputIntent are mandatory for PDF/A-2b.
  assert.ok(raw.includes('pdfaid:part="2"'));
  assert.ok(raw.includes('pdfaid:conformance="B"'));
  assert.ok(raw.includes("/GTS_PDFA1"));
  assert.ok(raw.includes("/Type /Metadata"));
  assert.ok(raw.includes("/DestOutputProfile"));

  for (const file of Object.values(PDFA_FONT_FILES)) {
    assert.ok(existsSync(path.join("assets", "fonts", "pdfa", file)), `${file} missing`);
  }
});

test("pdfreport: input document bytes are hashed, not just the result JSON", () => {
  const result = analyzeContract(SAMPLE);
  const sourceBytes = Buffer.from("exact input document bytes");
  const expected = createHash("sha256").update(sourceBytes).digest("hex");
  const pdf = generatePdfReport(result, { sourceName: "vertrag.docx", sourceBytes });
  const text = pdfToText(pdf);
  assert.ok(text.includes("SHA256(Dokument):"));
  assert.ok(text.includes(expected.slice(0, 32)), "input hash must appear in the seal");

  const withoutBytes = pdfToText(generatePdfReport(result, { sourceName: "vertrag.docx" }));
  assert.ok(withoutBytes.includes("nicht übergeben"), "a missing input hash must be stated, not invented");
});

test("pdfreport: branded dossier renders firm name, letterhead and footer", () => {
  const result = analyzeContract(SAMPLE);
  const pdf = generatePdfReport(result, {
    sourceName: "vertrag.docx",
    sourceBytes: Buffer.from("x"),
    branding: {
      firmName: "Kanzlei Muster & Partner",
      letterhead: "IT-Recht · Datenschutz",
      footer: "Vertraulich — Kanzlei Muster & Partner",
      accentColor: "#1f6feb",
    },
  });
  const text = pdfToText(pdf);
  assert.match(text, /Kanzlei Muster & Partner/);
  assert.match(text, /IT-Recht/);
  assert.match(text, /Vertraulich/);
});

test("pdfreport: clean report keeps the honest zero-hit wording", () => {
  const result = analyzeContract("Die Parteien vereinbaren eine transparente Zusammenarbeit.");
  assert.equal(result.findings.length, 0);
  const text = pdfToText(generatePdfReport(result, { sourceName: "clean_contract.txt" }));
  assert.ok(text.includes("KEINE TREFFER IM GEPRÜFTEN PRÜFUMFANG"));
  assert.ok(text.includes("keine Freigabe"));
  assert.ok(!text.includes("KEINE RECHTLICHEN RISIKEN IDENTIFIZIERT"));
  assert.ok(text.includes("Seite 1 von 1"));
});

test("pdfreport: multi-page dossier keeps every finding and the page count", () => {
  const findings = [];
  for (let i = 1; i <= 9; i++) {
    findings.push({
      type: `test_trap_${i}`,
      titlePlainGerman: `Test-Risikoklausel Nr. ${i}`,
      severity: i % 2 === 0 ? "hoch" : "mittel",
      lineNumbers: [i * 10, i * 10 + 2],
      excerpt: `Auszug fuer verdaechtige Klausel ${i}`,
      why: `Erklaerung weshalb Klausel ${i} das AGB-Recht verletzt.`,
      suggestion: `Empfohlene Ersatzformulierung fuer Klausel ${i}.`,
    });
  }
  const result = {
    riskScore: 85,
    riskLevel: "hoch",
    counts: { hoch: 4, mittel: 5, niedrig: 0 },
    findings,
    summary: "Gesamtbewertung ueber 9 identifizierte Risiken.",
  };
  const pdf = generatePdfReport(result, { sourceName: "grosser_enterprise_vertrag.pdf" });
  const raw = pdf.toString("latin1");
  assert.ok(raw.includes("/Count 3"));
  const text = pdfToText(pdf);
  assert.ok(text.includes("CLAUSELENS - VERTRAGSRISIKO-AUDIT"));
  assert.ok(text.includes("Seite 1 von 3"));
  assert.ok(text.includes("Seite 3 von 3"));
  for (let i = 1; i <= 9; i++) {
    assert.ok(text.includes(`Test-Risikoklausel Nr. ${i}`), `finding ${i} missing`);
  }
});

function crc32(buffer) {
  let crc = 0xffffffff;
  for (const byte of buffer) {
    crc ^= byte;
    for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([length, body, crc]);
}

function tinyPng(colorType = 2) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(2, 0);
  ihdr.writeUInt32BE(2, 4);
  ihdr[8] = 8;
  ihdr[9] = colorType;
  const pixel = colorType === 2 ? Buffer.from([255, 0, 0, 0, 0, 255]) : Buffer.from([0, 255]);
  const raw = Buffer.concat([Buffer.from([0]), pixel, Buffer.from([0]), pixel]);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", deflateSync(raw)),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

test("pdfreport: branding logo is embedded as an image XObject", () => {
  const tmp = mkdtempSync(path.join(tmpdir(), "cl-logo-"));
  try {
    const logoPath = path.join(tmp, "logo.png");
    writeFileSync(logoPath, tinyPng());
    const pdf = generatePdfReport(analyzeContract(SAMPLE), {
      sourceName: "vertrag.docx",
      sourceBytes: Buffer.from("x"),
      branding: { firmName: "Kanzlei Muster", logoPath, accentColor: "#1f6feb" },
    });
    const raw = pdf.toString("latin1");
    assert.ok(raw.includes("/Subtype /Image"));
    assert.ok(raw.includes("/XObject << /Im1"));
    assert.ok(raw.includes("/Im1 Do"));
    assert.ok(raw.includes("/Predictor 15"));
    assert.match(pdfToText(pdf), /Kanzlei Muster/);

    const alphaPath = path.join(tmp, "alpha.png");
    writeFileSync(alphaPath, tinyPng(6));
    assert.throws(
      () => generatePdfReport(analyzeContract(SAMPLE), { branding: { logoPath: alphaPath } }),
      /Alpha\/Palette/
    );
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test("pdfreport: writePdfReport writes the exact buffer to disk", () => {
  const tmp = mkdtempSync(path.join(tmpdir(), "cl-pdf-"));
  try {
    const outPath = path.join(tmp, "report.pdf");
    const result = analyzeContract("Die Haftung ist ausgeschlossen.");
    const buf = generatePdfReport(result);
    writePdfReport(buf, outPath);
    assert.ok(existsSync(outPath));
    assert.equal(readFileSync(outPath).length, buf.length);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});
