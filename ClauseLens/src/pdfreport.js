"use strict";

/**
 * PDF/A-2b white-label dossier (MASTER_PLAN § 7.3, M3).
 *
 * Changes from the v1 report:
 *  - all text uses embedded Unicode TrueType fonts (FontFile2, Type0/CIDFontType2,
 *    Identity-H, generated ToUnicode CMap) instead of unembedded Type1 fonts;
 *  - the catalog carries XMP metadata (`pdfaid:part=2`, `conformance=B`) and an
 *    sRGB OutputIntent (`GTS_PDFA1`);
 *  - the integrity seal hashes the *input document bytes*, not only the result
 *    JSON;
 *  - firm branding (name, letterhead, footer, accent colour, optional logo) is
 *    configurable.
 *
 * veraPDF is not installed in this repository, so PDF/A conformance is asserted
 * structurally (fonts embedded, XMP, OutputIntent) and is NOT claimed as
 * externally validated.
 */

import { createHash } from "node:crypto";
import { writeFileSync, mkdirSync, readFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";
import { loadTrueType } from "./ttf.js";

const HERE = dirname(fileURLToPath(import.meta.url));
const FONT_DIR = join(HERE, "..", "assets", "fonts", "pdfa");
const ICC_PATH = join(FONT_DIR, "sRGB-v4.icc");

const FONT_SPECS = Object.freeze({
  F1: { file: "Inter-Variable.ttf", label: "Inter" },
  F2: { file: "SourceSerif4-Variable.ttf", label: "Source Serif 4" },
  F3: { file: "IBMPlexMono-Regular.ttf", label: "IBM Plex Mono" },
});

const fontCache = new Map();

function fontFor(key) {
  if (!fontCache.has(key)) {
    const spec = FONT_SPECS[key];
    const file = join(FONT_DIR, spec.file);
    if (!existsSync(file)) {
      throw new Error(
        `PDF/A-Schrift fehlt: ${spec.file}. Ohne eingebettete Schrift ist PDF/A-2b nicht möglich.`
      );
    }
    fontCache.set(key, loadTrueType(file));
  }
  return fontCache.get(key);
}

function wrapText(text, maxChars = 85) {
  if (!text) return [];
  const words = String(text).replace(/§\s+/g, "§\u0000").split(/\s+/);
  const lines = [];
  let cur = "";
  for (const w of words) {
    if (!cur) cur = w;
    else if (cur.length + 1 + w.length <= maxChars) cur += " " + w;
    else {
      lines.push(cur);
      cur = w;
    }
  }
  if (cur) lines.push(cur);
  return lines.map((line) => line.replace(/\u0000/g, " "));
}

const CARD_H = 140;
const CARD_GAP = 12;
const MAX_EXCERPT_LINES = 3;
const MAX_WHY_LINES = 3;
const MAX_SUGG_LINES = 3;

function clampLines(lines, max) {
  if (lines.length <= max) return lines;
  const kept = lines.slice(0, max);
  const last = kept[max - 1];
  let cut = last.replace(/\s+\S*$/, "");
  if (cut === last) cut = last.slice(0, Math.max(0, last.length - 4));
  kept[max - 1] = `${cut} ...`;
  return kept;
}

function hexToRgb(hex) {
  const match = /^#([0-9a-f]{6})$/i.exec(String(hex || "#b8442c"));
  if (!match) return [0.72, 0.27, 0.17];
  const value = parseInt(match[1], 16);
  return [((value >> 16) & 255) / 255, ((value >> 8) & 255) / 255, (value & 255) / 255];
}

function rgbOp(rgb) {
  return `${rgb.map((v) => v.toFixed(3)).join(" ")} rg`;
}

class PdfWriter {
  constructor() {
    this.objects = [];
  }
  reserve() {
    this.objects.push(null);
    return this.objects.length;
  }
  set(num, body) {
    this.objects[num - 1] = body;
    return num;
  }
  add(body) {
    return this.set(this.reserve(), body);
  }
  addStream(dict, data) {
    const buffer = Buffer.isBuffer(data) ? data : Buffer.from(data);
    return this.add({ dict: dict || "", data: buffer });
  }
  build(rootRef, infoRef) {
    const chunks = [];
    let offset = 0;
    const push = (buf) => {
      chunks.push(buf);
      offset += buf.length;
    };
    push(Buffer.from("%PDF-1.7\n%\xE2\xE3\xCF\xD3\n", "latin1"));
    const offsets = [0];
    for (let i = 0; i < this.objects.length; i++) {
      const object = this.objects[i];
      offsets.push(offset);
      push(Buffer.from(`${i + 1} 0 obj\n`, "latin1"));
      if (object && object.dict !== undefined) {
        push(Buffer.from(`<< ${object.dict} /Length ${object.data.length} >>\nstream\n`, "latin1"));
        push(object.data);
        push(Buffer.from("\nendstream\nendobj\n", "latin1"));
      } else {
        push(Buffer.from(`${object}\nendobj\n`, "latin1"));
      }
    }
    const xrefStart = offset;
    let xref = `xref\n0 ${this.objects.length + 1}\n0000000000 65535 f \n`;
    for (let i = 1; i < offsets.length; i++) {
      xref += `${String(offsets[i]).padStart(10, "0")} 00000 n \n`;
    }
    xref += `trailer\n<< /Size ${this.objects.length + 1} /Root ${rootRef} 0 R /Info ${infoRef} 0 R /ID [<${infoId()}> <${infoId()}>] >>\nstartxref\n${xrefStart}\n%%EOF\n`;
    push(Buffer.from(xref, "latin1"));
    return Buffer.concat(chunks);
  }
}

let idSeed = 0;
function infoId() {
  idSeed += 1;
  return createHash("md5").update(`clauselens-${Date.now()}-${idSeed}`).digest("hex");
}

function pdfTextString(value) {
  const text = String(value || "");
  let hex = "FEFF";
  for (const ch of text) hex += ch.codePointAt(0).toString(16).padStart(4, "0");
  return `<${hex}>`;
}

function escapePdfString(value) {
  return String(value || "").replace(/\\/g, "\\\\").replace(/\(/g, "\\(").replace(/\)/g, "\\)");
}

function toUnicodeCMap(font) {
  const entries = [];
  for (let gid = 1; gid < font.numGlyphs; gid++) {
    const codePoint = font.unicodeFor(gid);
    if (!codePoint || codePoint < 0x20) continue;
    let target;
    if (codePoint <= 0xffff) {
      target = codePoint.toString(16).padStart(4, "0");
    } else {
      const v = codePoint - 0x10000;
      const high = 0xd800 + (v >> 10);
      const low = 0xdc00 + (v & 0x3ff);
      target = high.toString(16).padStart(4, "0") + low.toString(16).padStart(4, "0");
    }
    entries.push(`<${gid.toString(16).padStart(4, "0")}> <${target}>`);
  }
  let body = "";
  for (let i = 0; i < entries.length; i += 100) {
    const chunk = entries.slice(i, i + 100);
    body += `${chunk.length} beginbfchar\n${chunk.join("\n")}\nendbfchar\n`;
  }
  return [
    "/CIDInit /ProcSet findresource begin",
    "12 dict begin",
    "begincmap",
    "/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def",
    "/CMapName /Adobe-Identity-UCS def",
    "/CMapType 2 def",
    "1 begincodespacerange",
    "<0000> <FFFF>",
    "endcodespacerange",
    body.trimEnd(),
    "endcmap",
    "CMapName currentdict /CMap defineresource pop",
    "end",
    "end",
    "",
  ].join("\n");
}

function addImage(writer, filePath) {
  const data = readFileSync(filePath);
  if (data.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]))) {
    let width = 0;
    let height = 0;
    let colorType = 0;
    let bitDepth = 0;
    let interlace = 0;
    const idat = [];
    let offset = 8;
    while (offset + 8 <= data.length) {
      const length = data.readUInt32BE(offset);
      const type = data.toString("latin1", offset + 4, offset + 8);
      const chunk = data.subarray(offset + 8, offset + 8 + length);
      if (type === "IHDR") {
        width = chunk.readUInt32BE(0);
        height = chunk.readUInt32BE(4);
        bitDepth = chunk[8];
        colorType = chunk[9];
        interlace = chunk[12];
      } else if (type === "IDAT") {
        idat.push(chunk);
      } else if (type === "IEND") {
        break;
      }
      offset += 12 + length;
    }
    if (!width || !height) throw new Error("Branding-Logo: PNG ohne IHDR.");
    if (bitDepth !== 8 || interlace !== 0) {
      throw new Error("Branding-Logo: nur 8-Bit-PNG ohne Interlace werden unterstützt.");
    }
    if (![0, 2].includes(colorType)) {
      throw new Error("Branding-Logo: PNG mit Alpha/Palette ist nicht PDF/A-tauglich; bitte JPEG oder RGB-PNG verwenden.");
    }
    const colors = colorType === 2 ? 3 : 1;
    const colorSpace = colorType === 2 ? "/DeviceRGB" : "/DeviceGray";
    const ref = writer.addStream(
      `/Type /XObject /Subtype /Image /Width ${width} /Height ${height} /ColorSpace ${colorSpace} ` +
        `/BitsPerComponent 8 /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors ${colors} ` +
        `/BitsPerComponent 8 /Columns ${width} >>`,
      Buffer.concat(idat)
    );
    return { ref, width, height, name: "Im1" };
  }

  if (data[0] === 0xff && data[1] === 0xd8) {
    let offset = 2;
    while (offset + 9 < data.length) {
      if (data[offset] !== 0xff) {
        offset += 1;
        continue;
      }
      const marker = data[offset + 1];
      if ([0xc0, 0xc1, 0xc2].includes(marker)) {
        const height = data.readUInt16BE(offset + 5);
        const width = data.readUInt16BE(offset + 7);
        const components = data[offset + 9];
        const colorSpace = components === 1 ? "/DeviceGray" : "/DeviceRGB";
        const ref = writer.addStream(
          `/Type /XObject /Subtype /Image /Width ${width} /Height ${height} /ColorSpace ${colorSpace} ` +
            `/BitsPerComponent 8 /Filter /DCTDecode`,
          data
        );
        return { ref, width, height, name: "Im1" };
      }
      const length = data.readUInt16BE(offset + 2);
      offset += 2 + length;
    }
    throw new Error("Branding-Logo: JPEG ohne SOF-Marker.");
  }

  throw new Error("Branding-Logo: nur PNG oder JPEG werden unterstützt.");
}

function embedFont(writer, key) {
  const font = fontFor(key);
  const compressed = deflateSync(font.buffer, { level: 9 });
  const fileRef = writer.addStream(`/Filter /FlateDecode /Length1 ${font.buffer.length}`, compressed);
  const descriptorRef = writer.add(
    `<< /Type /FontDescriptor /FontName /${font.postScriptName} /Flags 32 ` +
      `/FontBBox [${font.bbox.map((n) => Math.round((n * 1000) / font.unitsPerEm)).join(" ")}] ` +
      `/ItalicAngle 0 /Ascent ${font.ascent} /Descent ${font.descent} /CapHeight ${font.capHeight} ` +
      `/StemV 80 /FontFile2 ${fileRef} 0 R >>`
  );
  const widths = [];
  for (let gid = 0; gid < font.numGlyphs; gid++) widths.push(font.widthFor(gid));
  const cidRef = writer.add(
    `<< /Type /Font /Subtype /CIDFontType2 /BaseFont /${font.postScriptName} ` +
      `/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> ` +
      `/FontDescriptor ${descriptorRef} 0 R /DW 1000 /W [0 [${widths.join(" ")}]] /CIDToGIDMap /Identity >>`
  );
  const toUnicodeRef = writer.addStream(
    "/Filter /FlateDecode",
    deflateSync(Buffer.from(toUnicodeCMap(font), "latin1"), { level: 9 })
  );
  const ref = writer.add(
    `<< /Type /Font /Subtype /Type0 /BaseFont /${font.postScriptName} /Encoding /Identity-H ` +
      `/DescendantFonts [${cidRef} 0 R] /ToUnicode ${toUnicodeRef} 0 R >>`
  );
  return { font, ref };
}

function drawText(ops, fonts, { font = "F1", size, rgb, x, y, leading, lines }) {
  if (!lines || lines.length === 0) return;
  const embedded = fonts[font];
  ops.push("BT");
  ops.push(`/${font} ${size} Tf`);
  ops.push(rgb);
  for (let i = 0; i < lines.length; i++) {
    ops.push(`1 0 0 1 ${x} ${y - i * leading} Tm`);
    ops.push(`<${embedded.font.encode(lines[i])}> Tj`);
  }
  ops.push("ET");
}

function renderFindingCard(ops, fonts, f, idx, yTop) {
  const isHoch = f.severity === "hoch";
  const isMittel = f.severity === "mittel";
  const cardY = yTop - CARD_H;

  ops.push("0.98 0.98 0.97 rg");
  ops.push(`40 ${cardY} 515 ${CARD_H} re f`);
  ops.push("0.85 0.82 0.76 RG");
  ops.push("0.75 w");
  ops.push(`40 ${cardY} 515 ${CARD_H} re S`);

  if (isHoch) ops.push("0.72 0.27 0.17 rg");
  else if (isMittel) ops.push("0.75 0.52 0.15 rg");
  else ops.push("0.25 0.50 0.30 rg");
  ops.push(`40 ${cardY} 4 ${CARD_H} re f`);

  const loc = Array.isArray(f.lineNumbers) && f.lineNumbers.length
    ? `(Zeilen ${f.lineNumbers.join("-")})`
    : "";
  const cite = f.citation ? `[${f.citation}] ` : "";
  const titleText = `${idx + 1}. [${(f.severity || "INFO").toUpperCase()}] ${cite}${f.titlePlainGerman || f.title || f.type} ${loc}`;
  drawText(ops, fonts, {
    font: "F2", size: 9.5, rgb: "0.1 0.1 0.1 rg", x: 52, y: yTop - 18, leading: 11,
    lines: clampLines(wrapText(titleText, 78), 1),
  });

  const excerptText = f.excerpt ? `Fundstelle: "${f.excerpt}"` : "Fundstelle: (Klauselkontext)";
  drawText(ops, fonts, {
    font: "F1", size: 8.5, rgb: "0.35 0.35 0.35 rg", x: 52, y: yTop - 36, leading: 10,
    lines: clampLines(wrapText(excerptText, 95), MAX_EXCERPT_LINES),
  });

  const whyText = f.why ? `Risiko: ${f.why}` : "";
  drawText(ops, fonts, {
    font: "F1", size: 8.5, rgb: "0.2 0.2 0.2 rg", x: 52, y: yTop - 70, leading: 10,
    lines: clampLines(wrapText(whyText, 95), MAX_WHY_LINES),
  });

  const suggText = f.suggestion ? `Gegenvorschlag: ${f.suggestion}` : "";
  drawText(ops, fonts, {
    font: "F1", size: 8.5, rgb: "0.15 0.45 0.2 rg", x: 52, y: yTop - 104, leading: 10,
    lines: clampLines(wrapText(suggText, 92), MAX_SUGG_LINES),
  });
}

function renderFooter(ops, fonts, pageNum, totalPages, auditId, branding) {
  ops.push("0.85 0.82 0.76 RG");
  ops.push("0.5 w");
  ops.push("40 60 515 0.5 re S");

  drawText(ops, fonts, {
    font: "F1", size: 8, rgb: "0.45 0.45 0.45 rg", x: 40, y: 45, leading: 12,
    lines: wrapText(
      branding?.footer ||
        "Hinweis: Automatisierte Vorprüfung nach §§ 305-310 BGB. Keine Rechtsberatung im Sinne des RDG.",
      105
    ),
  });
  drawText(ops, fonts, {
    font: "F3", size: 7.5, rgb: "0.5 0.5 0.5 rg", x: 40, y: 33, leading: 9,
    lines: [`ClauseLens PDF/A-2b  |  ${branding?.firmName || "ClauseLens"}  |  Audit-ID ${auditId.slice(0, 12)}`],
  });
  drawText(ops, fonts, {
    font: "F1", size: 8, rgb: "0.35 0.35 0.35 rg", x: 475, y: 45, leading: 9,
    lines: [`Seite ${pageNum} von ${totalPages}`],
  });
}

/**
 * Generates a PDF/A-2b dossier.
 * @param {object} result analyzeContract() output
 * @param {object} meta  { sourceName, analyzedAt, sourceBytes, inputHash, branding }
 */
export function generatePdfReport(result, meta = {}) {
  const sourceName = meta.sourceName || meta.source || "Unbekannter Vertrag";
  const analyzedAt = meta.analyzedAt || new Date().toISOString().slice(0, 19).replace("T", " ");
  const score = Math.max(0, Math.min(100, Number(result.riskScore) || 0));
  const level = (result.riskLevel || "niedrig").toUpperCase();
  const counts = result.counts || { hoch: 0, mittel: 0, niedrig: 0 };
  const findings = Array.isArray(result.findings) ? result.findings : [];
  const branding = meta.branding || null;
  const accent = hexToRgb(branding?.accentColor);

  const inputHash = meta.inputHash
    ? String(meta.inputHash)
    : meta.sourceBytes
    ? createHash("sha256").update(meta.sourceBytes).digest("hex")
    : null;
  const auditId = createHash("sha256")
    .update(JSON.stringify(result) + sourceName)
    .digest("hex")
    .slice(0, 24)
    .toUpperCase();

  const FINDINGS_PAGE_1 = 3;
  const FINDINGS_PER_CONT_PAGE = 4;
  let totalPages = 1;
  if (findings.length > FINDINGS_PAGE_1) {
    totalPages = 1 + Math.ceil((findings.length - FINDINGS_PAGE_1) / FINDINGS_PER_CONT_PAGE);
  }

  const writer = new PdfWriter();
  const fonts = {
    F1: embedFont(writer, "F1"),
    F2: embedFont(writer, "F2"),
    F3: embedFont(writer, "F3"),
  };
  const logo = branding?.logoPath ? addImage(writer, branding.logoPath) : null;
  const pagesOps = [];

  const page1 = [];
  page1.push("0.07 0.07 0.06 rg");
  page1.push("0 740 595.28 102 re f");
  page1.push(rgbOp(accent));
  page1.push("0 736 595.28 4 re f");

  drawText(page1, fonts, {
    font: "F2", size: 19, rgb: "1 1 1 rg", x: 40, y: 790, leading: 22,
    lines: [branding?.firmName ? `${branding.firmName} - VERTRAGSRISIKO-AUDIT` : "CLAUSELENS - VERTRAGSRISIKO-AUDIT"],
  });
  if (logo) {
    const height = 34;
    const width = Math.min(120, (height * logo.width) / logo.height);
    page1.push("q");
    page1.push(`${width.toFixed(2)} 0 0 ${height} ${(505 - width).toFixed(2)} 782 cm`);
    page1.push(`/${logo.name} Do`);
    page1.push("Q");
  }
  drawText(page1, fonts, {
    font: "F1", size: 10, rgb: "0.8 0.78 0.75 rg", x: 40, y: 762, leading: 12,
    lines: wrapText(
      `${branding?.letterhead ? `${branding.letterhead}  |  ` : ""}Dokument: ${sourceName}  |  Datum: ${analyzedAt}  |  §§ 305-310 BGB`,
      105
    ).slice(0, 1),
  });

  page1.push("0.97 0.96 0.94 rg");
  page1.push("40 635 240 85 re f");
  page1.push("0.85 0.82 0.76 RG");
  page1.push("1 w");
  page1.push("40 635 240 85 re S");

  page1.push("BT");
  page1.push("/F2 28 Tf");
  if (score >= 70) page1.push("0.72 0.27 0.17 rg");
  else if (score >= 35) page1.push("0.72 0.53 0.17 rg");
  else page1.push("0.25 0.48 0.29 rg");
  page1.push("56 678 Td");
  page1.push(`<${fonts.F2.font.encode(String(score))}> Tj`);
  page1.push("ET");

  drawText(page1, fonts, {
    font: "F1", size: 11, rgb: "0.3 0.3 0.3 rg", x: 105, y: 688, leading: 12,
    lines: ["/ 100 RISIKO-PUNKTE (Triage-Index)"],
  });
  drawText(page1, fonts, {
    font: "F1", size: 10, rgb: "0.25 0.25 0.25 rg", x: 56, y: 652, leading: 11,
    lines: wrapText(`Einstufung: ${level}  (${counts.hoch}x Hoch, ${counts.mittel}x Mittel)`, 42),
  });

  page1.push("0.97 0.96 0.94 rg");
  page1.push("300 635 255 85 re f");
  page1.push("0.85 0.82 0.76 RG");
  page1.push("300 635 255 85 re S");

  drawText(page1, fonts, {
    font: "F2", size: 9.5, rgb: "0.2 0.2 0.2 rg", x: 314, y: 695, leading: 11,
    lines: ["OFFIZIELLER PRÜFSTEMPEL & INTEGRITÄT"],
  });
  drawText(page1, fonts, {
    font: "F3", size: 7.5, rgb: "0.4 0.4 0.4 rg", x: 314, y: 675, leading: 11,
    lines: [
      `SHA256(Dokument): ${inputHash || "nicht übergeben"}`,
      `AUDIT-ID: ${auditId}`,
      "PDF/A-2b · sRGB OutputIntent · embedded fonts",
    ],
  });

  drawText(page1, fonts, {
    font: "F2", size: 13, rgb: "0.1 0.1 0.1 rg", x: 40, y: 602, leading: 15,
    lines: [`RISIKOBEFUNDE (${findings.length} Gesamtbefunde)`],
  });

  if (findings.length > FINDINGS_PAGE_1) {
    drawText(page1, fonts, {
      font: "F1", size: 8.5, rgb: "0.45 0.45 0.45 rg", x: 40, y: 588, leading: 10,
      lines: ["Zeige die ersten 3 Kernbefunde; Fortsetzung der Details ab Seite 2."],
    });
  }

  if (findings.length === 0) {
    page1.push("0.95 0.98 0.95 rg");
    page1.push("40 480 515 90 re f");
    page1.push("0.3 0.6 0.35 RG");
    page1.push("1 w");
    page1.push("40 480 515 90 re S");
    page1.push("0.25 0.50 0.30 rg");
    page1.push("40 480 4 90 re f");

    drawText(page1, fonts, {
      font: "F2", size: 12, rgb: "0.15 0.45 0.2 rg", x: 56, y: 540, leading: 14,
      lines: ["KEINE TREFFER IM GEPRÜFTEN PRÜFUMFANG"],
    });
    drawText(page1, fonts, {
      font: "F1", size: 9.5, rgb: "0.25 0.25 0.25 rg", x: 56, y: 518, leading: 12,
      lines: wrapText(
        "Die Prüfung nach §§ 305-310 BGB ergab keinen Treffer unter den aktiven Klauselmustern.",
        86
      ),
    });
    drawText(page1, fonts, {
      font: "F1", size: 9.5, rgb: "0.25 0.25 0.25 rg", x: 56, y: 482, leading: 12,
      lines: wrapText(
        "Das ist keine Freigabe: nicht abgedeckte Klauseltypen bleiben ungeprüft und eine anwaltliche Vollprüfung wird nicht ersetzt.",
        86
      ),
    });
  } else {
    const p1Findings = findings.slice(0, FINDINGS_PAGE_1);
    let y = findings.length > FINDINGS_PAGE_1 ? 575 : 580;
    for (let i = 0; i < p1Findings.length; i++) {
      renderFindingCard(page1, fonts, p1Findings[i], i, y);
      y -= CARD_H + CARD_GAP;
    }
  }

  renderFooter(page1, fonts, 1, totalPages, auditId, branding);
  pagesOps.push(page1);

  for (let p = 2; p <= totalPages; p++) {
    const pageN = [];
    pageN.push("0.07 0.07 0.06 rg");
    pageN.push("0 802 595.28 40 re f");
    pageN.push(rgbOp(accent));
    pageN.push("0 798 595.28 4 re f");

    drawText(pageN, fonts, {
      font: "F2", size: 11, rgb: "1 1 1 rg", x: 40, y: 820, leading: 12,
      lines: ["CLAUSELENS - RISIKOBERICHT (BEFUND-DETAILS)"],
    });
    drawText(pageN, fonts, {
      font: "F1", size: 8.5, rgb: "0.8 0.78 0.75 rg", x: 40, y: 808, leading: 10,
      lines: [`Dokument: ${sourceName}  |  Audit-ID: ${auditId.slice(0, 16)}`],
    });

    const startIdx = FINDINGS_PAGE_1 + (p - 2) * FINDINGS_PER_CONT_PAGE;
    const endIdx = Math.min(findings.length, startIdx + FINDINGS_PER_CONT_PAGE);
    const contBatch = findings.slice(startIdx, endIdx);
    let y = 780;
    for (let i = 0; i < contBatch.length; i++) {
      renderFindingCard(pageN, fonts, contBatch[i], startIdx + i, y);
      y -= CARD_H + CARD_GAP;
    }
    renderFooter(pageN, fonts, p, totalPages, auditId, branding);
    pagesOps.push(pageN);
  }

  // ---- page objects -------------------------------------------------------
  const pageRefs = [];
  for (const ops of pagesOps) {
    const stream = writer.addStream("", Buffer.from(ops.join("\n"), "latin1"));
    const content = stream;
    const pageRef = writer.add(
      `<< /Type /Page /Parent PAGES_REF /MediaBox [0 0 595.28 841.89] ` +
        `/Resources << /Font << /F1 ${fonts.F1.ref} 0 R /F2 ${fonts.F2.ref} 0 R /F3 ${fonts.F3.ref} 0 R >>` +
        (logo ? ` /XObject << /${logo.name} ${logo.ref} 0 R >>` : "") +
        " >> " +
        `/Contents ${content} 0 R >>`
    );
    pageRefs.push(pageRef);
  }
  const pagesRef = writer.add(
    `<< /Type /Pages /Kids [${pageRefs.map((n) => `${n} 0 R`).join(" ")}] /Count ${pageRefs.length} >>`
  );
  for (const ref of pageRefs) {
    const body = writer.objects[ref - 1].replace("PAGES_REF", `${pagesRef} 0 R`);
    writer.objects[ref - 1] = body;
  }

  // ---- metadata, output intent, catalog ----------------------------------
  if (!existsSync(ICC_PATH)) {
    throw new Error("PDF/A OutputIntent fehlt: assets/fonts/pdfa/sRGB-v4.icc ist nicht vorhanden.");
  }
  const icc = readFileSync(ICC_PATH);
  const iccRef = writer.addStream("/N 3", icc);
  const outputIntentRef = writer.add(
    `<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB IEC61966-2.1) ` +
      `/Info (sRGB IEC61966-2.1) /DestOutputProfile ${iccRef} 0 R >>`
  );

  const now = new Date();
  const isoDate = now.toISOString().replace(/\.\d{3}Z$/, "Z");
  const pdfDate = `D:${isoDate.slice(0, 4)}${isoDate.slice(5, 7)}${isoDate.slice(8, 10)}` +
    `${isoDate.slice(11, 13)}${isoDate.slice(14, 16)}${isoDate.slice(17, 19)}+00'00'`;
  const xmp = [
    '<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>',
    '<x:xmpmeta xmlns:x="adobe:ns:meta/">',
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">',
    '<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" pdfaid:part="2" pdfaid:conformance="B"/>',
    `<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:pdf="http://ns.adobe.com/pdf/1.3/">`,
    `<dc:title><rdf:Alt><rdf:li xml:lang="x-default">${sourceName} - Vertragsrisiko-Audit</rdf:li></rdf:Alt></dc:title>`,
    `<dc:creator><rdf:Seq><rdf:li>${branding?.firmName || "ClauseLens"}</rdf:li></rdf:Seq></dc:creator>`,
    `<xmp:CreateDate>${isoDate}</xmp:CreateDate>`,
    `<xmp:ModifyDate>${isoDate}</xmp:ModifyDate>`,
    '<pdf:Producer>ClauseLens PDF/A-2b Generator</pdf:Producer>',
    "</rdf:Description>",
    "</rdf:RDF>",
    "</x:xmpmeta>",
    '<?xpacket end="w"?>',
    "",
  ].join("\n");
  const metadataRef = writer.addStream(
    "/Type /Metadata /Subtype /XML",
    Buffer.from(xmp, "utf8")
  );

  const infoRef = writer.add(
    `<< /Title ${pdfTextString(`${sourceName} - Vertragsrisiko-Audit`)} ` +
      `/Author ${pdfTextString(branding?.firmName || "ClauseLens")} ` +
      `/Producer ${pdfTextString("ClauseLens PDF/A-2b Generator")} ` +
      `/Creator ${pdfTextString("ClauseLens")} /CreationDate (${escapePdfString(pdfDate)}) >>`
  );

  const catalogRef = writer.add(
    `<< /Type /Catalog /Pages ${pagesRef} 0 R /Metadata ${metadataRef} 0 R ` +
      (outputIntentRef ? `/OutputIntents [${outputIntentRef} 0 R] ` : "") +
      "/Lang (de-DE) /ViewerPreferences << /DisplayDocTitle true >> >>"
  );

  return writer.build(catalogRef, infoRef);
}

export function writePdfReport(pdfBuffer, outPath) {
  mkdirSync(dirname(outPath), { recursive: true });
  writeFileSync(outPath, pdfBuffer);
}

export const PDFA_FONT_FILES = Object.freeze(
  Object.fromEntries(Object.entries(FONT_SPECS).map(([key, spec]) => [key, spec.file]))
);
