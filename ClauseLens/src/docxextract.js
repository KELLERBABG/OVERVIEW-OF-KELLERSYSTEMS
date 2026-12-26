"use strict";

import { inflateRawSync } from "node:zlib";

export class DocxError extends Error {}

function findEocd(buf) {
  for (let i = buf.length - 22; i >= Math.max(0, buf.length - 65558); i--) {
    if (buf.readUInt32LE(i) === 0x06054b50) return i;
  }
  return -1;
}

function readCentralDirectory(buf, eocdOffset) {
  const count = buf.readUInt16LE(eocdOffset + 10);
  let offset = buf.readUInt32LE(eocdOffset + 16);
  const entries = [];
  for (let n = 0; n < count; n++) {
    if (buf.readUInt32LE(offset) !== 0x02014b50) break;
    const method = buf.readUInt16LE(offset + 10);
    const compressedSize = buf.readUInt32LE(offset + 20);
    const nameLen = buf.readUInt16LE(offset + 28);
    const extraLen = buf.readUInt16LE(offset + 30);
    const commentLen = buf.readUInt16LE(offset + 32);
    const localOffset = buf.readUInt32LE(offset + 42);
    const name = buf.slice(offset + 46, offset + 46 + nameLen).toString("utf8");
    entries.push({ name, method, compressedSize, localOffset });
    offset += 46 + nameLen + extraLen + commentLen;
  }
  return entries;
}

const MAX_INFLATED_BYTES = 64 * 1024 * 1024;

function readEntry(buf, entry) {
  const lo = entry.localOffset;
  if (buf.readUInt32LE(lo) !== 0x04034b50) throw new DocxError("Ung\u00fcltiges ZIP (lokaler Header fehlt).");
  const nameLen = buf.readUInt16LE(lo + 26);
  const extraLen = buf.readUInt16LE(lo + 28);
  const dataStart = lo + 30 + nameLen + extraLen;
  const data = buf.slice(dataStart, dataStart + entry.compressedSize);
  if (entry.method === 0) return Buffer.from(data);
  if (entry.method === 8) {
    try {
      // ZIP bomb guard: a 1 KB entry can otherwise inflate to gigabytes.
      return inflateRawSync(data, { maxOutputLength: MAX_INFLATED_BYTES });
    } catch (err) {
      if (err && (err.code === "ERR_BUFFER_TOO_LARGE" || err instanceof RangeError)) {
        throw new DocxError("DOCX-Teil überschreitet das Dekompressionslimit von 64 MB.");
      }
      throw new DocxError("DOCX-Teil konnte nicht dekomprimiert werden.");
    }
  }
  throw new DocxError(`Nicht unterst\u00fctzte ZIP-Kompression (Methode ${entry.method}).`);
}

export function extractDocxXml(buf, memberName) {
  if (!(buf instanceof Buffer)) buf = Buffer.from(buf);
  if (buf.readUInt32LE(0) !== 0x04034b50 && buf.subarray(0, 2).toString() !== "PK") {
    throw new DocxError("Datei ist kein DOCX/ZIP (fehlende PK-Signatur).");
  }
  const eocd = findEocd(buf);
  if (eocd === -1) throw new DocxError("Kein g\u00fcltiger ZIP-Abschluss gefunden.");
  const entries = readCentralDirectory(buf, eocd);
  const entry = entries.find((e) => e.name === memberName);
  if (!entry) throw new DocxError(`${memberName} nicht im Dokument gefunden.`);
  return readEntry(buf, entry);
}

const ENTITY_MAP = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };

function decodeEntities(s) {
  return s.replace(/&(#x?[0-9a-fA-F]+|\w+);/g, (m, body) => {
    if (body.startsWith("#x") || body.startsWith("#X")) {
      return String.fromCodePoint(parseInt(body.slice(2), 16));
    }
    if (body.startsWith("#")) {
      return String.fromCodePoint(parseInt(body.slice(1), 10));
    }
    return ENTITY_MAP[body.toLowerCase()] ?? m;
  });
}

function stripNonContent(xml) {
  return String(xml)
    // Tracked deletions and moved-away text are not part of the final document.
    .replace(/<w:del\b[^>]*>[\s\S]*?<\/w:del>/gi, "")
    .replace(/<w:delText\b[^>]*>[\s\S]*?<\/w:delText>/gi, "")
    .replace(/<w:moveFrom\b[^>]*>[\s\S]*?<\/w:moveFrom>/gi, "")
    .replace(/<w:moveFromRangeStart\b[^>]*\/?>/gi, "")
    .replace(/<w:moveFromRangeEnd\b[^>]*\/?>/gi, "")
    // Field codes are instructions, not visible contract text.
    .replace(/<w:instrText\b[^>]*>[\s\S]*?<\/w:instrText>/gi, "")
    // Tables: keep cell and row structure instead of gluing cells together.
    .replace(/<\/w:tc>/gi, "\t")
    .replace(/<\/w:tr>/gi, "\n")
    .replace(/<w:tab\b[^>]*\/?>/gi, "\t")
    .replace(/<w:br\b[^>]*\/?>/gi, "\n");
}

function inlineText(xml) {
  let text = stripNonContent(xml);
  text = text.replace(/<[^>]+>/g, "");
  text = decodeEntities(text);
  return text
    .replace(/[ \t]+\n/g, "\n")
    .replace(/[ \t]{2,}/g, " ")
    .replace(/\t{2,}/g, "\t")
    .trim();
}

function parseNumbering(xml) {
  if (!xml) return new Map();
  const abstract = new Map();
  const absRe = /<w:abstractNum\b[^>]*w:abstractNumId="([^"]+)"[^>]*>([\s\S]*?)<\/w:abstractNum>/gi;
  let m;
  while ((m = absRe.exec(xml))) {
    const levels = [];
    const lvlRe = /<w:lvl\b[^>]*w:ilvl="(\d+)"[^>]*>([\s\S]*?)<\/w:lvl>/gi;
    let l;
    while ((l = lvlRe.exec(m[2]))) {
      const fmt = l[2].match(/<w:numFmt\b[^>]*w:val="([^"]+)"/i)?.[1] || "decimal";
      const text = l[2].match(/<w:lvlText\b[^>]*w:val="([^"]*)"/i)?.[1] || "";
      levels[Number(l[1])] = { fmt, text };
    }
    abstract.set(m[1], levels);
  }
  const numbers = new Map();
  const numRe = /<w:num\b[^>]*w:numId="([^"]+)"[^>]*>([\s\S]*?)<\/w:num>/gi;
  while ((m = numRe.exec(xml))) {
    const absId = m[2].match(/<w:abstractNumId\b[^>]*w:val="([^"]+)"/i)?.[1];
    if (absId && abstract.has(absId)) numbers.set(m[1], abstract.get(absId));
  }
  return numbers;
}

function numberingLabel(paragraphXml, numbering, counters) {
  const numId = paragraphXml.match(/<w:numId\b[^>]*w:val="([^"]+)"/i)?.[1];
  if (!numId || !numbering.has(numId)) return "";
  const ilvl = Number(paragraphXml.match(/<w:ilvl\b[^>]*w:val="(\d+)"/i)?.[1] || 0);
  const levels = numbering.get(numId);
  const level = levels[ilvl] || levels[0] || { fmt: "decimal", text: "%1." };
  const state = counters.get(numId) || [];
  state[ilvl] = (state[ilvl] || 0) + 1;
  for (let i = ilvl + 1; i < state.length; i++) state[i] = 0;
  counters.set(numId, state);
  if (level.fmt === "bullet" || level.fmt === "none") return level.fmt === "none" ? "" : "•";
  return String(level.text || "%1.").replace(/%(\d+)/g, (_, n) => String(state[Number(n) - 1] || 1));
}

/**
 * Converts WordprocessingML to plain contract text.
 *
 * `numbering` is optional; when supplied it reconstructs §/1./a) prefixes from
 * word/numbering.xml. Comments are deliberately not part of the text: they are
 * returned separately as annotations so opposing-counsel margin comments do not
 * become false contract clauses.
 */
export function docxXmlToText(xml, options = {}) {
  const source = String(xml);
  const numbering = options.numbering || new Map();
  const counters = new Map();
  const paragraphs = [];
  // Replace paragraphs with markers first: table cell/row tags sit outside the
  // paragraph and must survive long enough to become tab/newline structure.
  const marked = source.replace(/<w:p\b[\s\S]*?<\/w:p>/gi, (paragraph) => {
    paragraphs.push(paragraph);
    return `\u0001${paragraphs.length - 1}\u0001`;
  });
  if (paragraphs.length === 0) return inlineText(source);

  let text = stripNonContent(marked).replace(/<[^>]+>/g, "");
  text = decodeEntities(text);
  text = text.replace(/\u0001(\d+)\u0001/g, (_, index) => {
    const paragraph = paragraphs[Number(index)] || "";
    const body = inlineText(paragraph);
    const label = numberingLabel(paragraph, numbering, counters);
    const rendered = `${label ? `${label} ` : ""}${body}`.trim();
    return rendered ? `${rendered}\n` : "";
  });
  return text
    .replace(/\n\t/g, "\t")
    .replace(/\t\n/g, "\t")
    .replace(/\n{2,}/g, "\n")
    .replace(/[ \t]+\n/g, "\n")
    .trim();
}

function parseComments(xml) {
  if (!xml) return [];
  const comments = [];
  const re = /<w:comment\b([^>]*)>([\s\S]*?)<\/w:comment>/gi;
  let m;
  while ((m = re.exec(xml))) {
    const attrs = m[1];
    const id = attrs.match(/w:id="([^"]+)"/i)?.[1] || null;
    const author = attrs.match(/w:author="([^"]*)"/i)?.[1] || null;
    const date = attrs.match(/w:date="([^"]*)"/i)?.[1] || null;
    const text = inlineText(m[2]).replace(/\s+/g, " ").trim();
    if (text) comments.push({ id, author, date, text });
  }
  return comments;
}

export function docxToDocument(buf) {
  if (!(buf instanceof Buffer)) buf = Buffer.from(buf);
  if (buf.readUInt32LE(0) !== 0x04034b50 && buf.subarray(0, 2).toString() !== "PK") {
    throw new DocxError("Datei ist kein DOCX/ZIP (fehlende PK-Signatur).");
  }
  const eocd = findEocd(buf);
  if (eocd === -1) throw new DocxError("Kein gültiger ZIP-Abschluss gefunden.");
  const entries = readCentralDirectory(buf, eocd);
  const docEntry = entries.find((e) => e.name === "word/document.xml");
  if (!docEntry) throw new DocxError("word/document.xml nicht im Dokument gefunden.");

  const numberingEntry = entries.find((e) => e.name === "word/numbering.xml");
  const numbering = numberingEntry
    ? parseNumbering(readEntry(buf, numberingEntry).toString("utf8"))
    : new Map();

  const parts = [];
  const mainText = docxXmlToText(readEntry(buf, docEntry).toString("utf8"), { numbering });
  if (mainText) parts.push(mainText);

  // Auxiliaries: footnotes, endnotes, headers, footers. Comments are not
  // appended to the contract body; they are returned as annotations.
  const auxNames = ["word/footnotes.xml", "word/endnotes.xml"];
  for (const entry of entries) {
    if (/^word\/(?:header|footer)\d*\.xml$/i.test(entry.name)) auxNames.push(entry.name);
  }
  for (const name of auxNames) {
    const entry = entries.find((e) => e.name === name);
    if (!entry) continue;
    try {
      const auxText = docxXmlToText(readEntry(buf, entry).toString("utf8"));
      if (auxText && auxText.trim().length > 0) parts.push(auxText.trim());
    } catch {
      // Broken auxiliary parts do not invalidate the main document.
    }
  }

  const commentsEntry = entries.find((e) => e.name === "word/comments.xml");
  const comments = commentsEntry
    ? parseComments(readEntry(buf, commentsEntry).toString("utf8"))
    : [];

  return { text: parts.join("\n\n"), comments };
}

export function docxToText(buf) {
  return docxToDocument(buf).text;
}
