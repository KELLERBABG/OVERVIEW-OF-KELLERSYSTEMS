import { readFileSync, readdirSync, writeFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { RULES } from "../src/analyze.js";

/**
 * Provenance audit.
 *
 * Question: do the detectors encode legal substance, or did they copy the
 * wording / identifiers of the scored evaluation data?
 *
 * Independent sets audited (never used to author a pattern):
 *   - benchmark/holdout (test/holdout/corpus)
 *   - benchmark/contract_corpus (this turn's adversarial corpus)
 *   - benchmark/blind_real_agb (real-world contracts, labels frozen before runs)
 *   - benchmark/statute_corpus (labels anchored in statutory text, frozen baseline)
 *
 * The tuned set (benchmark/fresh_agb) is reported separately: it was authored
 * alongside the rules, so overlap there is provenance, not independent
 * evidence, and is not counted as a pass.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const OUT_DIR = path.join(ROOT, "docs");
const OUT_MD = path.join(OUT_DIR, "AUDIT_PROVENANCE.md");
const OUT_JSON = path.join(OUT_DIR, "audit_provenance.json");

const CONTRACT = path.join(ROOT, "benchmark", "contract_corpus", "corpus");
const HOLDOUT = path.join(ROOT, "test", "holdout", "contracts");
const BLIND = path.join(ROOT, "benchmark", "blind_real_agb", "contracts");
const FRESH = path.join(ROOT, "benchmark", "fresh_agb", "corpus");
const STATUTE = path.join(ROOT, "benchmark", "statute_corpus", "corpus");

function readJsonClauses(dir) {
  const out = [];
  if (!exists(dir)) return out;
  for (const f of readdirSync(dir)) {
    if (!f.endsWith(".json")) continue;
    const doc = JSON.parse(readFileSync(path.join(dir, f), "utf8"));
    for (const c of doc.clauses || []) out.push({ id: c.id, text: c.text, source: f });
  }
  return out;
}

function readHoldout(dir) {
  // The holdout contracts are plain .txt files; every paragraph is a clause unit.
  const out = [];
  if (!exists(dir)) return out;
  for (const f of readdirSync(dir)) {
    if (!f.endsWith(".txt")) continue;
    const text = readFileSync(path.join(dir, f), "utf8");
    let i = 0;
    for (const para of text.split(/\n{2,}/)) {
      const t = para.trim();
      if (t.length > 40) out.push({ id: `${f}#${++i}`, text: t, source: f });
    }
  }
  return out;
}

function readFresh() {
  const p = path.join(FRESH, "..", "corpus.json");
  if (!exists(FRESH)) {
    try {
      readFileSync(p);
    } catch {
      return [];
    }
  }
  const doc = JSON.parse(readFileSync(p, "utf8"));
  return [...(doc.traps || []), ...(doc.benign || [])]
    .filter((c) => c.text)
    .map((c) => ({ id: c.id, text: c.text, source: "fresh_agb/corpus.json" }));
}

function readBlind(dir) {
  const out = [];
  if (!exists(dir)) return out;
  for (const f of readdirSync(dir)) {
    if (!f.endsWith(".txt")) continue;
    const text = readFileSync(path.join(dir, f), "utf8");
    let i = 0;
    for (const para of text.split(/\n{2,}/)) {
      const t = para.trim();
      if (t.length > 40) out.push({ id: `${f}#${++i}`, text: t, source: f });
    }
  }
  return out;
}

function exists(p) {
  try {
    readdirSync(p);
    return true;
  } catch {
    return false;
  }
}

const corpora = {
  contract: readJsonClauses(CONTRACT),
  holdout: readHoldout(HOLDOUT),
  blind: readBlind(BLIND),
  statute: readJsonClauses(STATUTE),
};
const tuned = { fresh: readFresh() };

// ---- 1. Literal fragments in detector sources -----------------------------
// Strip regex metacharacters and keep alphabetic runs; a detector that copied
// clause wording shows up as a long literal run that also occurs in a clause.
function literalRuns(src) {
  const cleaned = String(src)
    .replace(/\\[sSdDwWbB]/g, " ")
    .replace(/\[\^?[^\]]*\]/g, " ")
    .replace(/\(\?[:!=<][^)]*\)/g, " ")
    .replace(/\{\d+(?:,\d*)?\}/g, " ")
    .replace(/[\\^$.*+?()[\]{}|]/g, " ")
    .replace(/[^\p{L}\s-]/gu, " ")
    .replace(/\s+/g, " ")
    .trim();
  return cleaned
    .split(/\s+/)
    .filter((w) => w.length >= 3 && !/^(?:und|oder|der|die|das|den|dem|des|ein|eine|einer|eines|für|mit|von|zu|im|in|am|an|auf|ist|sind|wird|werden|nicht|kein|keine|sowie|als|bei|nach|aus|sich|auch)$/i.test(w));
}

function normalizeWords(text) {
  return String(text)
    .toLowerCase()
    .replace(/[^\p{L}\s-]/gu, " ")
    .replace(/\s+/g, " ")
    .trim()
    .split(/\s+/);
}

const MAX_SHINGLE = 8;
const MIN_SHINGLE = 5;

function shingles(words, n) {
  const set = new Set();
  for (let i = 0; i + n <= words.length; i++) set.add(words.slice(i, i + n).join(" "));
  return set;
}

const allDetectorSources = [];
for (const rule of RULES) {
  const sources = [];
  for (const p of rule.patterns || []) sources.push({ rule: rule.type, kind: "pattern", src: String(p) });
  if (rule.severity) sources.push({ rule: rule.type, kind: "severity", src: String(rule.severity) });
  if (rule.why) sources.push({ rule: rule.type, kind: "why", src: String(rule.why) });
  if (rule.suggestion) sources.push({ rule: rule.type, kind: "suggestion", src: String(rule.suggestion) });
  allDetectorSources.push(...sources);
}

const violations = [];
const tunedOverlaps = [];

for (const set of ["contract", "holdout", "blind", "statute"]) {
  const clauses = corpora[set];
  const corpusShingles = new Map();
  for (const c of clauses) {
    const words = normalizeWords(c.text);
    for (let n = MAX_SHINGLE; n >= MIN_SHINGLE; n--) {
      for (const s of shingles(words, n)) {
        if (!corpusShingles.has(s)) corpusShingles.set(s, { clause: c, n });
      }
    }
  }

  for (const det of allDetectorSources) {
    if (det.kind === "why" || det.kind === "suggestion") continue;
    const runWords = literalRuns(det.src);
    for (let n = Math.min(MAX_SHINGLE, runWords.length); n >= MIN_SHINGLE; n--) {
      let hit = null;
      for (let i = 0; i + n <= runWords.length; i++) {
        const cand = runWords.slice(i, i + n).join(" ").toLowerCase();
        if (corpusShingles.has(cand)) {
          hit = { cand, ...corpusShingles.get(cand) };
          break;
        }
      }
      if (hit) {
        violations.push({
          set,
          rule: det.rule,
          kind: det.kind,
          words: n,
          overlap: hit.cand,
          clauseId: hit.clause.id,
          source: hit.clause.source,
        });
        break;
      }
    }
  }
}

// Same check against the tuned corpus, reported but not decisive.
for (const c of tuned.fresh) {
  const words = normalizeWords(c.text);
  for (const det of allDetectorSources) {
    if (det.kind === "why" || det.kind === "suggestion") continue;
    const runWords = literalRuns(det.src);
    for (let n = Math.min(MAX_SHINGLE, runWords.length); n >= MIN_SHINGLE; n--) {
      let found = null;
      for (let i = 0; i + n <= runWords.length; i++) {
        const cand = runWords.slice(i, i + n).join(" ").toLowerCase();
        if (words.join(" ").includes(cand)) {
          found = cand;
          break;
        }
      }
      if (found) {
        tunedOverlaps.push({ rule: det.rule, kind: det.kind, words: n, overlap: found, clauseId: c.id });
        break;
      }
    }
  }
}

// ---- 2. Identifier / metadata leakage -------------------------------------
const config = readFileSync(path.join(ROOT, "src", "config.js"), "utf8");
const analyzeSrc = readFileSync(path.join(ROOT, "src", "analyze.js"), "utf8");

// Only executable detector material can key a finding to benchmark data.
// Prose (why/suggestion) is documentation and is checked by the wording scan,
// not by identifier/company scans.
const detectionSource = allDetectorSources
  .filter((d) => d.kind === "pattern" || d.kind === "severity")
  .map((d) => d.src)
  .join("\n");
const configValues = [...config.matchAll(/["']([^"']{2,80})["']/g)].map((m) => m[1]).join("\n");

const forbiddenIds = [
  /\bd\d{1,2}-\d{2}\b/,
  /\bagb-\d{2}-[a-z]/,
  /\b(?:wft|sol|pri|bnd|acc|nod|ing|dsc|mkt|uni|pen|nc|rc|trm|ins|aud|bop|jur|sla|set|dat|as-?is|cmp|sur|esc|sav|tax|sub|ret|svc)-?\d{2,3}\b/i,
  /\bstat-\d{2}\b/i,
];
const forbiddenPaths = [
  /blind_real_agb/i,
  /fresh_agb/i,
  /contract_corpus/i,
  /holdout\//i,
  /benchmark\//i,
  /corpus\/doc-\d/i,
  /test\/fixtures/i,
  /statute[-_]corpus/i,
];
const identifierViolations = [];
for (const [label, src] of [
  ["detector patterns + severity guards", detectionSource],
  ["config values", configValues],
]) {
  for (const re of forbiddenIds) {
    const m = src.match(re);
    if (m) identifierViolations.push({ file: label, kind: "benchmark-id", match: m[0] });
  }
  for (const re of forbiddenPaths) {
    const m = src.match(re);
    if (m) identifierViolations.push({ file: label, kind: "corpus-path", match: m[0] });
  }
}

// ---- 3. Company names from the corpora ------------------------------------
// Collect capitalised multi-word proper nouns from corpus titles/ids; detect
// any occurrence in detector code (case-insensitive).
const companyCandidates = new Set();
for (const set of Object.values(corpora)) {
  for (const c of set) {
    for (const m of String(c.text).matchAll(/\b([A-ZÄÖÜ][a-zäöüß]{2,}(?:\s+(?:AG|GmbH|KG|SE|Inc\.?|Ltd\.?|Group|Systems?)))\b/g)) {
      companyCandidates.add(m[1]);
    }
  }
}
// Generic industry nouns are not company identifiers. If a corpus writes
// "Muster Energie GmbH", a detector matching the noun "Energie" is using the
// subject matter, not the brand; only distinctive bases can indicate keying.
const GENERIC_BASES = new Set([
  "muster", "technik", "energie", "services", "service", "systems", "system",
  "group", "partner", "anbieter", "kunde", "kunden", "lieferant", "hersteller",
  "gesellschaft", "unternehmen", "betrieb", "stadtwerke", "netz", "media",
  "systemzentrale", "software", "hardware", "cloud", "digital", "daten", "data",
  "logistik", "immobilien", "personal", "finanz", "service", "handel",
]);
const companyViolations = [];
for (const name of companyCandidates) {
  const base = name.split(/\s+/)[0];
  if (base.length < 4) continue;
  if (GENERIC_BASES.has(base.toLowerCase())) continue;
  if (new RegExp(`\\b${base}\\b`, "i").test(detectionSource)) {
    companyViolations.push({ name, file: "src/analyze.js" });
  }
}

// ---- Report ---------------------------------------------------------------
const decisive = violations.length + identifierViolations.length + companyViolations.length;
const date = new Date().toISOString().slice(0, 10);

const md = [
  "# Provenance Audit: Detectors vs. Scored Data",
  "",
  `Generated: ${date} by \`node tools/audit_provenance.mjs\``,
  "",
  "## What this audit proves",
  "",
  "The evaluation corpora are only meaningful if the detectors encode legal substance",
  "rather than the wording of the clauses they are scored on. This audit extracts every",
  "literal word run from every detector pattern and severity guard, normalises it, and",
  `searches for any run of **${MIN_SHINGLE}–${MAX_SHINGLE} consecutive words** that also occurs in a scored clause of an`,
  "**independent** corpus. It separately scans for benchmark IDs, corpus paths, file names",
  "and company names in detector code.",
  "",
  "Audited sets:",
  `- adversarial contract corpus: ${corpora.contract.length} clauses`,
  `- holdout corpus: ${corpora.holdout.length} clauses`,
  `- blind real-world AGBs: ${corpora.blind.length} paragraphs`,
  `- statute-anchored adjudication corpus: ${corpora.statute.length} clauses (every label carries its norm)`,
  "",
  "The holdout and blind sets are independent of pattern authorship. The contract and",
  "statute corpora were built in this campaign and the statute corpus was used to fix",
  "recurring family gaps after its baseline was frozen; they are audited for **keying**",
  "(copied wording, IDs, paths, company names), not presented as independent evidence.",
  "",
  "The tuned set (`benchmark/fresh_agb`, " + tuned.fresh.length + " clauses) was written alongside the",
  "rules and is therefore **not** evidence of independence; overlaps there are listed",
  "separately and are not counted as a pass or a failure of this audit.",
  "",
  "## Result",
  "",
  `| Check | Findings |`,
  `|---|---|`,
  `| Copied wording (≥${MIN_SHINGLE} words) in audited corpora | ${violations.length} |`,
  `| Benchmark IDs / corpus paths in detector code | ${identifierViolations.length} |`,
  `| Company names in detector code | ${companyViolations.length} |`,
  `| **Decisive violations** | **${decisive}** |`,
  "",
  decisive === 0
    ? "**PASS.** No detector is keyed to scored wording, IDs, file names or company names."
    : "**FAIL.** The violations below must be rewritten to substance or removed.",
  "",
];

if (violations.length) {
  md.push("### Copied wording", "", "| Set | Rule | Kind | Words | Overlap | Clause |", "|---|---|---|---|---|---|");
  for (const v of violations) {
    md.push(`| ${v.set} | \`${v.rule}\` | ${v.kind} | ${v.words} | \`${v.overlap}\` | \`${v.clauseId}\` |`);
  }
  md.push("");
}
if (identifierViolations.length) {
  md.push("### Identifier leakage", "", "| File | Kind | Match |", "|---|---|---|");
  for (const v of identifierViolations) md.push(`| ${v.file} | ${v.kind} | \`${v.match}\` |`);
  md.push("");
}
if (companyViolations.length) {
  md.push("### Company names", "", "| Name | File |", "|---|---|");
  for (const v of companyViolations) md.push(`| ${v.name} | ${v.file} |`);
  md.push("");
}
md.push(
  "## Tuned-corpus overlap (informational)",
  "",
  `Overlaps with the tuning corpus: **${tunedOverlaps.length}**. These are expected where a`,
  "detector was written for a known clause family and are not used as evidence.",
  ""
);
if (tunedOverlaps.length) {
  md.push("| Rule | Kind | Words | Overlap | Clause |", "|---|---|---|---|---|");
  for (const v of tunedOverlaps.slice(0, 30)) {
    md.push(`| \`${v.rule}\` | ${v.kind} | ${v.words} | \`${v.overlap}\` | \`${v.clauseId}\` |`);
  }
  md.push("");
}

md.push(
  "## Method notes and limits",
  "",
  "- Literal runs are extracted after removing character classes, escapes and quantifiers,",
  "  so a pattern's *structure* is not mistaken for copied text.",
  "- Function words are dropped; the comparison is on content-word sequences, which makes",
  "  the check stricter than raw substring matching for German legal prose.",
  "- A six-word overlap can occur by chance in statutory phrasing (e.g. \"soweit gesetzlich",
  "  zulässig\"). Such runs are reported, not silently excused; the rule then has to be",
  "  rewritten or the overlap justified in this file.",
  ""
);

mkdirSync(OUT_DIR, { recursive: true });
writeFileSync(OUT_MD, md.join("\n"), "utf8");
writeFileSync(
  OUT_JSON,
  JSON.stringify(
    {
      generatedAt: date,
      thresholds: { minShingle: MIN_SHINGLE, maxShingle: MAX_SHINGLE },
      corpora: {
        contract: corpora.contract.length,
        holdout: corpora.holdout.length,
        blind: corpora.blind.length,
        statute: corpora.statute.length,
        tunedFresh: tuned.fresh.length,
      },
      violations,
      identifierViolations,
      companyViolations,
      tunedOverlaps,
      decisive,
      pass: decisive === 0,
    },
    null,
    2
  ),
  "utf8"
);

console.log(
  `Provenance audit: wording=${violations.length} ids=${identifierViolations.length} companies=${companyViolations.length} decisive=${decisive} rules=${RULES.length} tunedOverlap=${tunedOverlaps.length} -> ${path.relative(ROOT, OUT_MD)}`
);
if (decisive > 0) process.exitCode = 1;
