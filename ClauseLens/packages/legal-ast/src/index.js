/**
 * Legal Document AST (ADR-05).
 *
 * Document → Section → Paragraph → Chapeau+List → Sentence
 * plus a definitions map and an intra-/cross-document reference resolver.
 *
 * The parser is deliberately structural: it does not guess legal meaning. It
 * gives rules a paragraph subtree and a stable address so a carve-out in the
 * same paragraph is visible to the rule that evaluates the trigger.
 */

const SECTION_PATTERNS = [
  /^\s*(§+\s*\d+[a-z]?)\s*(.*)$/i,
  /^\s*((?:Artikel|Art\.)\s*\d+[a-z]?)\s*(.*)$/i,
  /^\s*(Ziffer\s+\d+(?:\.\d+)*)\s*[.:]?\s*(.*)$/i,
  /^\s*(Anlage\s+\d+[a-z]?)\s*[.:]?\s*(.*)$/i,
  /^\s*([IVXLC]+\.)\s+(\S.*)$/,
  /^\s*(\d+\.)\s+([A-ZÄÖÜ][^.]{2,80})$/,
];

const LIST_MARKER = /^\s*(?:\(?\d{1,2}[.)]|[a-z]{1,2}\)|aa\)|\([a-z]{1,2}\)|[-–•*])\s+/i;

const ABBREVIATIONS = new Set([
  "abs", "art", "bzgl", "bzw", "ca", "dr", "etc", "ev", "ggf", "hgb", "bspw",
  "insb", "insO", "i.h.v", "i.s.d", "i.s.v", "m.w.n", "mio", "mrd", "nr", "o.g",
  "sog", "stgb", "u.a", "u.u", "usw", "v.a", "vgl", "z.b", "zpo", "bgb", "bgh",
  "olg", "bag", "eugh", "gmbhg", "aktg", "uwg", "tztbfg", "aüg", "prkg",
]);

function normalize(text) {
  return String(text || "")
    .replace(/\r\n?/g, "\n")
    .replace(/\u00a0/g, " ")
    .replace(/[ \t]+\n/g, "\n")
    .trim();
}

function lineOffsets(lines) {
  const offsets = [];
  let offset = 0;
  for (const line of lines) {
    offsets.push(offset);
    offset += line.length + 1;
  }
  return offsets;
}

function isSectionHeading(line) {
  const trimmed = line.trim();
  if (!trimmed || trimmed.length > 120) return null;
  for (const pattern of SECTION_PATTERNS) {
    const match = trimmed.match(pattern);
    if (match) {
      return { number: match[1].replace(/\s+/g, " ").trim(), heading: (match[2] || "").trim() };
    }
  }
  return null;
}

/** Sentence segmentation with a German legal abbreviation guard. */
export function segmentSentenceText(text) {
  const source = String(text || "").replace(/\s+/g, " ").trim();
  if (!source) return [];
  const out = [];
  let start = 0;
  for (let i = 0; i < source.length; i++) {
    const ch = source[i];
    if (!/[.!?]/.test(ch)) continue;
    if (ch === "." && /\d/.test(source[i - 1] || "") && /\d/.test(source[i + 1] || "")) continue;
    const before = source.slice(start, i).trim();
    const lastWord = (before.match(/([A-Za-zÄÖÜäöüß.]+)$/) || [])[1] || "";
    if (ABBREVIATIONS.has(lastWord.toLowerCase().replace(/\.$/, ""))) continue;
    let j = i + 1;
    while (j < source.length && /\s/.test(source[j])) j++;
    if (j < source.length && !/[A-ZÄÖÜ"„(\[]/.test(source[j])) continue;
    out.push({ text: source.slice(start, i + 1).trim(), start, end: i + 1 });
    start = j;
    i = j - 1;
  }
  const rest = source.slice(start).trim();
  if (rest) out.push({ text: rest, start, end: source.length });
  return out.filter((s) => s.text.length > 0);
}

function parseChapeau(lines) {
  // Chapeau + list: a block whose first line ends in ":" and whose following
  // lines start with a list marker. The chapeau is repeated on every item so a
  // rule evaluating an item still sees the legal proposition it belongs to.
  if (lines.length < 2) return null;
  if (!/:\s*$/.test(lines[0])) return null;
  const items = [];
  for (let i = 1; i < lines.length; i++) {
    const line = lines[i];
    if (!LIST_MARKER.test(line)) {
      if (items.length === 0) return null;
      // A wrapped continuation belongs to the previous item.
      items[items.length - 1].text += ` ${line.trim()}`;
      continue;
    }
    items.push({ marker: (line.match(LIST_MARKER) || [""])[0].trim(), text: line.replace(LIST_MARKER, "").trim() });
  }
  if (items.length === 0) return null;
  return { chapeau: lines[0].replace(/:\s*$/, ":").trim(), items };
}

function splitParagraphBlocks(sectionText) {
  const rawBlocks = sectionText.split(/\n[ \t]*\n/);
  const blocks = [];
  // Numbered subparagraphs `(1)`, `(2)` are separate legal propositions even
  // without a blank line between them. A `(n)` after a chapeau colon is a list
  // marker, not a new paragraph.
  for (const rawBlock of rawBlocks) {
    const lines = rawBlock.split("\n").filter((line) => line.trim().length > 0);
    let chunk = [];
    for (const line of lines) {
      const previous = chunk[chunk.length - 1] || "";
      if (/^\s*\(\d+\)\s+/.test(line) && chunk.length > 0 && !/:\s*$/.test(previous)) {
        blocks.push(chunk);
        chunk = [line];
      } else {
        chunk.push(line);
      }
    }
    if (chunk.length) blocks.push(chunk);
  }

  const paragraphs = [];
  for (const lines of blocks) {
    if (lines.length === 0) continue;
    const chapeau = parseChapeau(lines);
    if (chapeau) {
      const text = `${chapeau.chapeau} ${chapeau.items.map((item) => `${item.marker} ${item.text}`).join(" ")}`;
      paragraphs.push({
        text,
        chapeau: chapeau.chapeau,
        listItems: chapeau.items.map((item, i) => ({ ...item, index: i, textWithChapeau: `${chapeau.chapeau} ${item.text}` })),
      });
    } else {
      paragraphs.push({ text: lines.join(" ").replace(/\s+/g, " ").trim(), chapeau: null, listItems: [] });
    }
  }
  return paragraphs;
}

const DEFINITION_PATTERNS = [
  /[„"]([^„“"]{2,48})[“"]\s+(?:bezeichnet|meint|ist|sind)\b/gi,
  /([A-ZÄÖÜ][\wÄÖÜäöüß-]{2,42})\s+(?:bezeichnet|meint)\s+/g,
  /im\s+Folgenden\s+[„"]?([^„“",;]{2,42})[“"]?\s+genannt/gi,
  /([A-ZÄÖÜ][\wÄÖÜäöüß-]{2,42})\s*:\s*(?:im\s+Sinne|bezeichnet)/gi,
];

function extractDefinitions(text, sectionId, paragraphId) {
  const found = [];
  for (const pattern of DEFINITION_PATTERNS) {
    pattern.lastIndex = 0;
    let match;
    while ((match = pattern.exec(text)) !== null) {
      const term = match[1].trim().replace(/[.,;:]$/, "");
      if (term.length < 2) continue;
      found.push({
        term,
        definition: text.slice(Math.max(0, match.index), Math.min(text.length, match.index + 240)).trim(),
        sectionId,
        paragraphId,
      });
    }
  }
  return found;
}

function extractReferences(text, doc) {
  const refs = [];
  for (const match of text.matchAll(/§+\s*(\d+[a-z]?)(?:\s*Abs\.?\s*(\d+))?(?:\s*(?:S\.|Satz)\s*(\d+))?/gi)) {
    refs.push({
      raw: match[0],
      kind: "paragraph",
      section: match[1],
      abs: match[2] ? Number(match[2]) : null,
      satz: match[3] ? Number(match[3]) : null,
    });
  }
  for (const match of text.matchAll(/\bAnlage\s+(\d+[a-z]?)/gi)) {
    refs.push({ raw: match[0], kind: "annex", annex: match[1] });
  }
  for (const match of text.matchAll(/\bZiffer\s+(\d+(?:\.\d+)*)/gi)) {
    refs.push({ raw: match[0], kind: "clause", clause: match[1] });
  }
  return refs;
}

export function parseDocument(input, options = {}) {
  const rawText = normalize(input);
  const lines = rawText.split("\n");
  const offsets = lineOffsets(lines);
  const sections = [];
  let current = null;

  const pushCurrent = (endOffset) => {
    if (!current) return;
    current.end = endOffset;
    const body = rawText.slice(current.start, endOffset);
    const blocks = splitParagraphBlocks(body.replace(/^[^\n]*\n?/, ""));
    current.paragraphs = blocks.map((block, index) => {
      const paragraphId = `${current.id}-p${index + 1}`;
      const sentences = segmentSentenceText(block.text).map((sentence, i) => ({
        ...sentence,
        id: `${paragraphId}-s${i + 1}`,
      }));
      return {
        id: paragraphId,
        index,
        text: block.text,
        chapeau: block.chapeau,
        listItems: block.listItems,
        sentences,
      };
    });
    sections.push(current);
    current = null;
  };

  for (let i = 0; i < lines.length; i++) {
    const heading = isSectionHeading(lines[i]);
    if (heading) {
      pushCurrent(offsets[i]);
      current = {
        id: `s${sections.length + 1}-${heading.number.replace(/[^\w]+/g, "-").toLowerCase()}`,
        number: heading.number,
        heading: heading.heading,
        level: /^(§|Art|Artikel)/i.test(heading.number) ? 1 : 2,
        start: offsets[i],
        end: rawText.length,
        paragraphs: [],
      };
    }
  }
  pushCurrent(rawText.length);

  // A document without headings still needs one addressable section.
  if (sections.length === 0) {
    current = {
      id: "s1-body",
      number: null,
      heading: options.title || "Vertragstext",
      level: 1,
      start: 0,
      end: rawText.length,
      paragraphs: [],
    };
    const blocks = splitParagraphBlocks(rawText);
    current.paragraphs = blocks.map((block, index) => {
      const paragraphId = `s1-body-p${index + 1}`;
      return {
        id: paragraphId,
        index,
        text: block.text,
        chapeau: block.chapeau,
        listItems: block.listItems,
        sentences: segmentSentenceText(block.text).map((sentence, i) => ({
          ...sentence,
          id: `${paragraphId}-s${i + 1}`,
        })),
      };
    });
    sections.push(current);
  }

  const doc = {
    id: options.id || "document",
    title: options.title || null,
    rawText,
    sections,
    definitions: [],
    references: [],
  };

  for (const section of sections) {
    for (const paragraph of section.paragraphs) {
      doc.definitions.push(...extractDefinitions(paragraph.text, section.id, paragraph.id));
      for (const ref of extractReferences(paragraph.text, doc)) {
        doc.references.push({ ...ref, sectionId: section.id, paragraphId: paragraph.id });
      }
    }
  }

  doc.definitions = dedupeDefinitions(doc.definitions);
  doc.references = resolveReferences(doc);
  doc.meta = {
    sections: sections.length,
    paragraphs: sections.reduce((sum, s) => sum + s.paragraphs.length, 0),
    sentences: sections.reduce(
      (sum, s) => sum + s.paragraphs.reduce((n, p) => n + p.sentences.length, 0),
      0
    ),
    definitions: doc.definitions.length,
    references: doc.references.length,
  };
  return doc;
}

function dedupeDefinitions(definitions) {
  const seen = new Set();
  const out = [];
  for (const def of definitions) {
    const key = def.term.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(def);
  }
  return out;
}

function sectionByNumber(doc, number) {
  const needle = String(number).replace(/\s+/g, "").toLowerCase();
  return doc.sections.find(
    (section) => section.number && section.number.replace(/\s+/g, "").toLowerCase() === needle
  ) || null;
}

/**
 * Resolves internal references (§ 4, Anlage 2, Ziffer 7.3) to AST sections.
 * A § that has no matching section stays `external` and is a statutory norm,
 * not a broken link.
 */
export function resolveReferences(doc) {
  return doc.references.map((ref) => {
    let target = null;
    if (ref.kind === "annex") {
      target = doc.sections.find((s) => /anlage/i.test(`${s.number || ""} ${s.heading || ""}`) && s.number?.includes(ref.annex)) || null;
    } else if (ref.kind === "clause") {
      target = doc.sections.find((s) => s.number === `Ziffer ${ref.clause}`) || null;
    } else {
      target = sectionByNumber(doc, `§ ${ref.section}`);
    }
    return {
      ...ref,
      resolvedSectionId: target ? target.id : null,
      resolved: Boolean(target),
      scope: target ? "internal" : "external",
    };
  });
}

export function findSection(doc, number) {
  return sectionByNumber(doc, number);
}

export function findAnnex(doc, number) {
  return doc.sections.find(
    (s) => /anlage/i.test(`${s.number || ""} ${s.heading || ""}`) && String(s.number || "").includes(String(number))
  ) || null;
}

/** Flattens a section subtree back to text (rules operate on this). */
export function sectionText(section) {
  if (!section) return "";
  return section.paragraphs.map((p) => p.text).join("\n\n");
}

/** All paragraphs that carry a chapeau list, with the chapeau attached. */
export function chapeauParagraphs(doc) {
  const out = [];
  for (const section of doc.sections) {
    for (const paragraph of section.paragraphs) {
      if (paragraph.chapeau && paragraph.listItems.length) out.push({ section, paragraph });
    }
  }
  return out;
}
