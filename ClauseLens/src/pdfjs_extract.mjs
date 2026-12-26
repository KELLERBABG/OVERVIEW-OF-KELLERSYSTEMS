"use strict";

/**
 * Isolated PDF.js extractor.
 *
 * PDF.js is deliberately run in a child process: its legacy build is async and
 * carries a large, browser-oriented module graph. Keeping it behind a narrow
 * JSON/stdin boundary preserves the synchronous CLI/API extraction contract and
 * makes malformed-PDF failures explicit instead of leaking parser internals into
 * the contract engine.
 */

import { getDocument } from "pdfjs-dist/legacy/build/pdf.mjs";

function readStdin() {
  return new Promise((resolve, reject) => {
    const chunks = [];
    process.stdin.on("data", (chunk) => chunks.push(Buffer.from(chunk)));
    process.stdin.on("end", () => resolve(Buffer.concat(chunks)));
    process.stdin.on("error", reject);
  });
}

function sameLine(a, b) {
  const ay = a.transform?.[5] ?? 0;
  const by = b.transform?.[5] ?? 0;
  return Math.abs(ay - by) <= 1.5;
}

function lineText(items) {
  if (!items.length) return "";
  const sorted = [...items].sort((a, b) => (a.transform?.[4] ?? 0) - (b.transform?.[4] ?? 0));
  let out = "";
  let previous = null;
  for (const item of sorted) {
    const value = String(item.str ?? "");
    if (!value) continue;
    const x = item.transform?.[4] ?? 0;
    const width = Number(item.width) || 0;
    if (previous) {
      const gap = x - (previous.x + previous.width);
      // A visual column/table gap is a tab stop; ordinary kerning is not.
      if (gap > Math.max(12, (previous.height || 10) * 1.2)) out += "\t";
      else if (gap > 1.25 && !/\s$/.test(out) && !/^\s/.test(value)) out += " ";
    }
    out += value;
    previous = { x, width, height: Number(item.height) || 10 };
  }
  return out
    .replace(/[ ]{2,}/g, " ")
    .replace(/[ ]+\t/g, "\t")
    .replace(/\t[ ]+/g, "\t")
    .trim();
}

function reconstruct(items) {
  const lines = [];
  let current = [];
  for (const item of items) {
    if (!item || typeof item.str !== "string") continue;
    if (!current.length || sameLine(current[current.length - 1], item)) {
      current.push(item);
      continue;
    }
    const text = lineText(current);
    if (text) lines.push(text);
    current = [item];
  }
  if (current.length) {
    const text = lineText(current);
    if (text) lines.push(text);
  }
  return lines.join("\n");
}

async function main() {
  const buf = await readStdin();
  try {
    const doc = await getDocument({
      data: new Uint8Array(buf),
      isEvalSupported: false,
      useSystemFonts: true,
    }).promise;

    const pages = [];
    const pageCount = doc.numPages;
    for (let pageNumber = 1; pageNumber <= pageCount; pageNumber += 1) {
      const page = await doc.getPage(pageNumber);
      const content = await page.getTextContent({ includeMarkedContent: false });
      const text = reconstruct(content.items);
      if (text) pages.push(text);
      page.cleanup();
    }
    await doc.destroy();

    const text = pages
      .join("\n\n")
      .replace(/\u00ad/g, "")
      .replace(/\u00a0/g, " ")
      .replace(/\u200b/g, "")
      .replace(/-\n(?=[a-zäöüß])/g, "")
      .replace(/\n{3,}/g, "\n\n")
      .trim();

    process.stdout.write(JSON.stringify({ ok: true, text, pages: pageCount }));
  } catch (error) {
    const name = error?.name || "PdfJsError";
    const message = error?.message || String(error);
    process.stdout.write(JSON.stringify({ ok: false, name, message }));
  }
}

main().catch((error) => {
  process.stdout.write(JSON.stringify({ ok: false, name: error?.name || "PdfJsError", message: error?.message || String(error) }));
});
