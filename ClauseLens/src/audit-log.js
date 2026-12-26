"use strict";

/**
 * Immutable JSONL / CEF audit log for SIEM ingestion (MASTER_PLAN § 9.3).
 *
 * Hash-chained and metadata-only: raw contract text, excerpts and prompts are
 * rejected at the boundary, because a SIEM is not a document store.
 */

import { appendFileSync, readFileSync, existsSync, mkdirSync } from "node:fs";
import { createHash } from "node:crypto";
import { dirname } from "node:path";

const FORBIDDEN_FIELDS = /^(?:text|raw|content|contractText|excerpt|prompt|completion|quote|documentText)$/i;
const ALLOWED_EVENT_FIELDS = new Set([
  "event",
  "who",
  "matterId",
  "documentHash",
  "playbookVersion",
  "findingsCount",
  "exportedFormat",
  "role",
  "ip",
  "userAgent",
  "detail",
]);

function canonical(value) {
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(canonical).join(",")}]`;
  const keys = Object.keys(value).sort();
  return `{${keys.map((k) => `${JSON.stringify(k)}:${canonical(value[k])}`).join(",")}}`;
}

function sanitize(event) {
  const clean = {};
  for (const [key, value] of Object.entries(event || {})) {
    if (FORBIDDEN_FIELDS.test(key)) {
      throw new Error(`Audit-Log darf keine Vertragsinhalte speichern (Feld "${key}").`);
    }
    if (!ALLOWED_EVENT_FIELDS.has(key)) continue;
    clean[key] = value;
  }
  if (!clean.event) throw new Error("Audit-Event benötigt ein event-Feld.");
  return clean;
}

export function entryHash(entry) {
  const { hash, ...rest } = entry;
  return createHash("sha256").update(canonical(rest)).digest("hex");
}

export function appendAuditEntry(filePath, event, options = {}) {
  const previous = options.previousHash || (existsSync(filePath) ? lastHash(filePath) : "genesis");
  const base = {
    seq: options.seq || (existsSync(filePath) ? countLines(filePath) + 1 : 1),
    ts: options.now || new Date().toISOString(),
    prev: previous,
    ...sanitize(event),
  };
  const entry = { ...base, hash: entryHash(base) };
  mkdirSync(dirname(filePath), { recursive: true });
  appendFileSync(filePath, JSON.stringify(entry) + "\n", "utf8");
  return entry;
}

function countLines(filePath) {
  return readFileSync(filePath, "utf8").split("\n").filter(Boolean).length;
}

function lastHash(filePath) {
  const lines = readFileSync(filePath, "utf8").split("\n").filter(Boolean);
  if (!lines.length) return "genesis";
  try {
    return JSON.parse(lines[lines.length - 1]).hash || "genesis";
  } catch {
    return "genesis";
  }
}

export function verifyAuditLog(filePath) {
  if (!existsSync(filePath)) return { valid: true, entries: 0, reason: "leer" };
  const lines = readFileSync(filePath, "utf8").split("\n").filter(Boolean);
  let previous = "genesis";
  for (let i = 0; i < lines.length; i++) {
    let entry;
    try {
      entry = JSON.parse(lines[i]);
    } catch {
      return { valid: false, entries: i, reason: `Zeile ${i + 1} ist kein JSON` };
    }
    if (entry.prev !== previous) {
      return { valid: false, entries: i, reason: `Kette bei Eintrag ${i + 1} gebrochen` };
    }
    const expected = entryHash(entry);
    if (expected !== entry.hash) {
      return { valid: false, entries: i, reason: `Hash bei Eintrag ${i + 1} verändert` };
    }
    previous = entry.hash;
  }
  return { valid: true, entries: lines.length, lastHash: previous };
}

export function toCef(entry, options = {}) {
  const device = options.device || "ClauseLens";
  const version = options.version || "3.0";
  const severity = options.severity ?? 5;
  const escape = (value) => String(value ?? "").replace(/\\/g, "\\\\").replace(/\|/g, "\\|").replace(/\n/g, " ");
  const extensions = [
    `rt=${escape(entry.ts)}`,
    `suser=${escape(entry.who)}`,
    `cs1=${escape(entry.matterId)}`,
    `cs1Label=MatterId`,
    `cs2=${escape(entry.documentHash)}`,
    `cs2Label=DocumentHash`,
    `cs3=${escape(entry.playbookVersion)}`,
    `cs3Label=PlaybookVersion`,
    `cn1=${Number(entry.findingsCount) || 0}`,
    `cn1Label=FindingsCount`,
    `cs4=${escape(entry.exportedFormat)}`,
    `cs4Label=ExportedFormat`,
    `cs5=${escape(entry.role)}`,
    `cs5Label=Role`,
    `externalId=${escape(entry.hash)}`,
  ].join(" ");
  return `CEF:0|ClauseLens|ClauseLens|${version}|${escape(entry.event)}|${escape(entry.event)}|${severity}|${extensions}`;
}
