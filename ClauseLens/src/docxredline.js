"use strict";

/**
 * Native OOXML redline export (MASTER_PLAN § 7, M3 deliverable).
 *
 * Takes the original .docx, keeps every other package part byte-identical, and
 * edits `word/document.xml` the way Word itself records a review:
 *
 *  - the flagged clause becomes a real deletion (`<w:del>` / `<w:delText>`),
 *  - the counter-draft from the finding becomes a real insertion (`<w:ins>`),
 *  - a margin comment (`word/comments.xml`) carries the statutory citation, the
 *    risk explanation and the suggested wording.
 *
 * Nothing is regenerated from scratch: paragraph style (`w:pPr`), run properties
 * and all untouched parts (styles, numbering, headers, images) stay as they were,
 * which is what keeps Word from offering a repair dialog.
 */

import { readFileSync, writeFileSync } from "node:fs";
import { readZip, writeZip } from "./ooxmlzip.js";

export class DocxRedlineError extends Error {}

const DOC_PART = "word/document.xml";
const COMMENTS_PART = "word/comments.xml";
const DOC_RELS = "word/_rels/document.xml.rels";
const CONTENT_TYPES = "[Content_Types].xml";
const COMMENTS_REL_TYPE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
const COMMENTS_CONTENT_TYPE = "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";

const ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };

function decodeXml(value) {
  return String(value || "")
    .replace(/&(amp|lt|gt|quot|apos);/g, (_, name) => ENTITIES[name])
    .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)));
}

function escapeXml(value) {
  return String(value || "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function normalize(value) {
  return decodeXml(value).replace(/\s+/g, " ").trim().toLowerCase();
}

function paragraphText(paragraphXml) {
  let text = "";
  for (const match of paragraphXml.matchAll(/<w:t(?:\s[^>]*)?>([\s\S]*?)<\/w:t>/g)) text += decodeXml(match[1]);
  return text;
}

function maxNumericAttribute(xml, pattern) {
  let max = 0;
  for (const match of xml.matchAll(pattern)) max = Math.max(max, Number(match[1]) || 0);
  return max;
}

function styleForSuggestion(finding) {
  return String(finding.suggestion || "").trim() || "Klausel streichen oder nachverhandeln.";
}

function commentParagraphs(finding) {
  const lines = [];
  lines.push(`${finding.titlePlainGerman || finding.title || finding.type}${finding.severity ? ` (${finding.severity})` : ""}`);
  if (finding.why) lines.push(finding.why);
  if (finding.citation) lines.push(`Norm: ${finding.citation}`);
  if (finding.suggestion) lines.push(`Gegenentwurf: ${finding.suggestion}`);
  return lines;
}

function commentXml(id, finding, author, date) {
  const paragraphs = commentParagraphs(finding)
    .map((line) => `<w:p><w:r><w:t xml:space="preserve">${escapeXml(line)}</w:t></w:r></w:p>`)
    .join("");
  return `<w:comment w:id="${id}" w:author="${escapeXml(author)}" w:date="${date}">${paragraphs}</w:comment>`;
}

/**
 * Finds the first still-unclaimed paragraph whose text contains the finding's
 * excerpt (full excerpt first, then progressively shorter prefixes: excerpts often
 * span the clause plus the following sentence).
 */
function locateParagraph(paragraphs, usedIndexes, finding) {
  const excerpt = normalize(finding.excerpt || "");
  if (!excerpt) return -1;
  // Excerpts usually contain the heading and the clause and can span several
  // sentences, while the document splits them over paragraphs. Probe with the
  // whole excerpt first, then with its sentences/fragments, longest first.
  const words = excerpt.split(/\s+/);
  const fragments = excerpt
    .split(/(?:\n|(?<=[.;:!?])\s+)/)
    .map((part) => part.trim())
    .filter((part) => part.length >= 40);
  // The excerpt is one flattened string that starts with the heading, while the
  // document keeps heading and clause in separate paragraphs. Skip the leading
  // words and try the trailing part, longest first.
  const tails = [];
  for (const drop of [2, 3, 4, 5, 6]) {
    if (words.length > drop + 3) tails.push(words.slice(drop).join(" ").slice(0, 240));
  }
  for (const keep of [40, 25, 15]) {
    if (words.length > keep) tails.push(words.slice(-keep).join(" ").slice(0, 240));
  }
  const probes = [excerpt, ...fragments, ...tails].filter(Boolean);
  for (const probe of probes) {
    for (const candidate of probe.length > 240 ? [probe.slice(0, 240), probe.slice(-240)] : [probe]) {
      const index = paragraphs.findIndex((p, i) => !usedIndexes.has(i) && p.text && p.text.includes(candidate));
      if (index !== -1) return index;
    }
  }
  return -1;
}

function replaceParagraphBody(paragraphXml, replacementInner) {
  const open = paragraphXml.match(/^<w:p\b[^>]*>/);
  if (!open) return paragraphXml;
  return `${open[0]}${replacementInner}</w:p>`;
}

/**
 * @param {Buffer} input original .docx bytes
 * @param {{findings?: Array<object>}} result ClauseLens analysis result
 * @param {{author?: string, analyzedAt?: string}} [meta]
 * @returns {Buffer} a .docx with real Track Changes and margin comments
 */
export function generateDocxRedline(input, result, meta = {}) {
  let entries;
  try {
    entries = readZip(input);
  } catch (err) {
    throw new DocxRedlineError(`Die Eingabe ist kein gültiges OOXML-Paket (${err.message}).`);
  }
  const docPart = entries.get(DOC_PART);
  if (!docPart) throw new DocxRedlineError("Die Datei ist kein Word-Dokument (word/document.xml fehlt).");

  const xml = docPart.toString("utf8");
  const findings = Array.isArray(result && result.findings) ? result.findings : [];
  const author = meta.author || "ClauseLens";
  const date = meta.analyzedAt || new Date().toISOString();

  const paragraphs = [];
  for (const match of xml.matchAll(/<w:p\b[^>]*>[\s\S]*?<\/w:p>/g)) {
    paragraphs.push({ start: match.index, end: match.index + match[0].length, xml: match[0], text: normalize(paragraphText(match[0])) });
  }

  const existingComments = entries.get(COMMENTS_PART);
  const existingCommentsXml = existingComments ? existingComments.toString("utf8") : "";
  let nextCommentId = Math.max(
    maxNumericAttribute(xml, /w:commentReference[^>]*w:id="(\d+)"/g),
    maxNumericAttribute(existingCommentsXml, /<w:comment[^>]*w:id="(\d+)"/g)
  ) + 1;
  let nextRevisionId = maxNumericAttribute(xml, /w:(?:ins|del)[^>]*w:id="(\d+)"/g) + 1;

  const severityRank = { hoch: 0, mittel: 1, niedrig: 2 };
  const ordered = [...findings].sort(
    (a, b) => (severityRank[a.severity] ?? 3) - (severityRank[b.severity] ?? 3)
  );

  const used = new Set();
  const edits = [];
  const comments = [];

  for (const finding of ordered) {
    const index = locateParagraph(paragraphs, used, finding);
    if (index === -1) continue;
    used.add(index);
    const paragraph = paragraphs[index];

    // Keep the paragraph style/numbering; only the runs are reviewed.
    const inner = paragraph.xml.slice(paragraph.xml.match(/^<w:p\b[^>]*>/)[0].length, -"</w:p>".length);
    const pPrMatch = inner.match(/^(<w:pPr>[\s\S]*?<\/w:pPr>|<w:pPr\/>)/);
    const pPr = pPrMatch ? pPrMatch[0] : "";
    const runs = pPrMatch ? inner.slice(pPr.length) : inner;

    const commentId = nextCommentId++;
    const delId = nextRevisionId++;
    const insId = nextRevisionId++;
    // w:t -> w:delText is exactly how Word stores removed text; run properties
    // inside the deletion keep their original formatting.
    const deleted = runs
      .replace(/<w:t(\s[^>]*)?>/g, "<w:delText$1>")
      .replace(/<\/w:t>/g, "</w:delText>");
    const inserted = `<w:ins w:id="${insId}" w:author="${escapeXml(author)}" w:date="${date}"><w:r><w:t xml:space="preserve">${escapeXml(
      styleForSuggestion(finding)
    )}</w:t></w:r></w:ins>`;
    const replacement =
      `${pPr}<w:commentRangeStart w:id="${commentId}"/>` +
      `<w:del w:id="${delId}" w:author="${escapeXml(author)}" w:date="${date}">${deleted}</w:del>` +
      inserted +
      `<w:commentRangeEnd w:id="${commentId}"/>` +
      `<w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="${commentId}"/></w:r>`;

    edits.push({ start: paragraph.start, end: paragraph.end, xml: replaceParagraphBody(paragraph.xml, replacement) });
    comments.push(commentXml(commentId, finding, author, date));
  }

  let updatedXml = xml;
  for (const edit of edits.sort((a, b) => b.start - a.start)) {
    updatedXml = updatedXml.slice(0, edit.start) + edit.xml + updatedXml.slice(edit.end);
  }
  entries.set(DOC_PART, Buffer.from(updatedXml, "utf8"));

  if (comments.length) {
    if (existingComments) {
      // Append into the customer's existing comments part instead of dropping them.
      const merged = existingCommentsXml.replace(/<\/w:comments>\s*$/, `${comments.join("")}</w:comments>`);
      entries.set(COMMENTS_PART, Buffer.from(merged, "utf8"));
    } else {
      const body = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">${comments.join(
        ""
      )}</w:comments>`;
      entries.set(COMMENTS_PART, Buffer.from(body, "utf8"));

      const rels = entries.get(DOC_RELS);
      if (!rels) throw new DocxRedlineError("word/_rels/document.xml.rels fehlt; das Paket ist unvollständig.");
      let relsXml = rels.toString("utf8");
      if (!relsXml.includes(COMMENTS_REL_TYPE)) {
        const usedIds = new Set([...relsXml.matchAll(/Id="([^"]+)"/g)].map((m) => m[1]));
        let relId = "rIdComments";
        for (let n = 1; usedIds.has(relId); n++) relId = `rIdComments${n}`;
        relsXml = relsXml.replace(
          /<\/Relationships>\s*$/,
          `<Relationship Id="${relId}" Type="${COMMENTS_REL_TYPE}" Target="comments.xml"/></Relationships>`
        );
        entries.set(DOC_RELS, Buffer.from(relsXml, "utf8"));
      }

      const types = entries.get(CONTENT_TYPES);
      if (!types) throw new DocxRedlineError("[Content_Types].xml fehlt; das Paket ist unvollständig.");
      let typesXml = types.toString("utf8");
      if (!typesXml.includes("/word/comments.xml")) {
        typesXml = typesXml.replace(
          /<\/Types>\s*$/,
          `<Override PartName="/word/comments.xml" ContentType="${COMMENTS_CONTENT_TYPE}"/></Types>`
        );
        entries.set(CONTENT_TYPES, Buffer.from(typesXml, "utf8"));
      }
    }
  }

  return writeZip(entries);
}

export function writeDocxRedline(buffer, outPath) {
  if (!buffer || !buffer.length) throw new DocxRedlineError("Leerer Redline-Puffer.");
  writeFileSync(outPath, buffer);
  return outPath;
}

export function readDocx(filePath) {
  return readFileSync(filePath);
}
