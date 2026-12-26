/**
 * Ingestion layer (ADR-02 / ADR-05): format detection, single-document
 * extraction and deal-bundle loading (MSA + SOW + SLA + AVV together).
 *
 * The binary decoders stay in `src/textio.js`; this package adds bundle
 * semantics and a stable, testable boundary.
 */

import { readFileSync, readdirSync, existsSync, statSync } from "node:fs";
import path from "node:path";
import { extractText } from "../../../src/textio.js";

export const DEAL_BUNDLE_ROLES = Object.freeze({
  msa: /(?:^|[_\-\s])msa(?:[_\-\s.]|$)|rahmenvertrag|master/i,
  sow: /(?:^|[_\-\s])sow(?:[_\-\s.]|$)|statement.of.work|einzelauftrag/i,
  sla: /(?:^|[_\-\s])sla(?:[_\-\s.]|$)|service.level/i,
  avv: /avv|dpa|auftragsverarbeitung|data.processing/i,
  nda: /nda|geheimhaltung|confidentiality/i,
  spa: /spa|anteilskauf|share.purchase/i,
});

export function detectFormat(name, head = "") {
  const lower = String(name || "").toLowerCase();
  if (lower.endsWith(".pdf") || String(head).startsWith("%PDF-")) return "pdf";
  if (lower.endsWith(".docx") || String(head).startsWith("PK")) return "docx";
  if (lower.endsWith(".txt") || lower.endsWith(".md")) return "txt";
  return "unknown";
}

export function ingestFile(filePath) {
  if (!existsSync(filePath)) throw new Error(`Datei nicht gefunden: ${filePath}`);
  const buffer = readFileSync(filePath);
  const format = detectFormat(filePath, buffer.subarray(0, 8).toString("latin1"));
  if (format === "unknown") throw new Error(`Nicht unterstütztes Format: ${filePath}`);
  const extracted = extractText(buffer, format);
  return {
    file: filePath,
    name: path.basename(filePath),
    format,
    text: extracted.text,
    annotations: extracted.annotations || [],
    bytes: buffer.length,
  };
}

export function roleForFilename(name) {
  for (const [role, pattern] of Object.entries(DEAL_BUNDLE_ROLES)) {
    if (pattern.test(name)) return role;
  }
  return "other";
}

/**
 * Loads a directory (or explicit file list) as one deal bundle. Files keep
 * their ingest order and role, so MSA + SOW + AVV can be evaluated together.
 */
export function loadDealBundle(target, options = {}) {
  const files = [];
  const visit = (entry) => {
    const stat = statSync(entry);
    if (stat.isDirectory()) {
      for (const name of readdirSync(entry).sort()) {
        if (name.startsWith(".")) continue;
        visit(path.join(entry, name));
      }
      return;
    }
    if (/\.(?:pdf|docx|txt|md)$/i.test(entry)) files.push(entry);
  };
  if (Array.isArray(target)) for (const entry of target) visit(entry);
  else visit(target);

  if (!files.length) throw new Error("Deal-Bundle enthält keine unterstützten Dokumente.");
  if (options.maxFiles && files.length > options.maxFiles) {
    throw new Error(`Deal-Bundle überschreitet das Limit von ${options.maxFiles} Dateien.`);
  }

  const documents = files.map((file) => {
    const doc = ingestFile(file);
    return { ...doc, role: roleForFilename(doc.name) };
  });

  return {
    root: Array.isArray(target) ? null : path.resolve(target),
    documents,
    roles: documents.reduce((acc, doc) => {
      (acc[doc.role] ||= []).push(doc.name);
      return acc;
    }, {}),
    totalBytes: documents.reduce((sum, doc) => sum + doc.bytes, 0),
    text: documents.map((doc) => `### ${doc.name}\n${doc.text}`).join("\n\n"),
  };
}
