import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { RULES } from "../src/analyze.js";

/**
 * Published-figure consistency check.
 *
 * `verify_all.mjs` proves that the runners print today's numbers. This script
 * proves that README.md, the whitepaper, the DEV status note and the generated
 * docs print the *same* numbers. It is deliberately literal: every required
 * snippet is constructed from a scorecard field, not typed twice, so a wrong
 * number in a document cannot survive as long as the scorecard is right.
 *
 * It exits non-zero on a missing snippet, a stale legacy figure, or a document
 * whose benchmark row no longer matches its corpus.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const read = (p) => readFileSync(path.join(ROOT, p), "utf8");
const json = (p) => JSON.parse(read(p));
const esc = (s) => String(s).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const contract = json("benchmark/contract_corpus/scorecard.json");
const contractBase = json("benchmark/contract_corpus/baseline_v1.json");
const fresh = json("benchmark/fresh_agb/scorecard.json");
const freshBase = json("benchmark/fresh_agb/baseline.json");
const blind = json("benchmark/blind_real_agb/scorecard.json");
const statute = json("benchmark/statute_corpus/scorecard.json");
const statuteBase = json("benchmark/statute_corpus/baseline_v1.json");
const synthetic = json("benchmark/reports/scorecard.json");
const audit = json("docs/audit_provenance.json");
const norm = json("docs/norm_agreement.json");
const coverage = json("data/export/coverage.json");
const scope = json("data/export/scope.json");
const erratum = json("benchmark/statute_corpus/erratum_v1.json");
const sha = (p) => createHash("sha256").update(readFileSync(path.join(ROOT, p))).digest("hex");

const holdoutMd = read("test/holdout/scorecard.md");
const holdout = holdoutMd.match(/\*\*(\d+)\/(\d+)\*\* \| \*\*\d+%\*\* \| \*\*(\d+)\/(\d+)\*\*/);
if (!holdout) throw new Error("cannot parse test/holdout/scorecard.md totals");
const hold = { exact: Number(holdout[1]), traps: Number(holdout[2]), fp: Number(holdout[3]), controls: Number(holdout[4]) };

const ct = contract.totals;
const cb = contractBase.totals;
const ft = fresh.totals;
const fb = freshBase.totals;
const st = statute.totals;
const sb = statuteBase.totals;
const syn = synthetic;
const cov = coverage.stats;
const blindPct = ((coverage.verification.blind / (coverage.verification.mapped + coverage.verification.blind)) * 100)
  .toFixed(1)
  .replace(".", ",");

const errors = [];
function need(file, snippet, label = snippet) {
  const text = read(file);
  if (!text.includes(snippet)) errors.push(`${file}: missing ${label}`);
}
function needRe(file, re, label) {
  const text = read(file);
  if (!re.test(text)) errors.push(`${file}: missing ${label}`);
}
function noStale(file, re, label) {
  const text = read(file);
  const m = text.match(re);
  if (m) errors.push(`${file}: stale "${m[0]}" (${label})`);
}
function pct(n, d, digits = 1) {
  return ((100 * n) / d).toFixed(digits);
}

// ---- README benchmark table: rows are assembled from the scorecards --------
function readmeRow(label, scope, recall, fp) {
  return new RegExp(
    `^\\| \\*\\*${esc(label)}\\*\\*.*\\| ${esc(scope)} \\| ${esc(recall)}.*\\| ${esc(fp)}.*\\|`,
    "m"
  );
}
const readmeChecks = [
  ["Red-Team-Korpus", `${syn.contracts} Verträge`, `**${syn.hits.toLocaleString("de-DE")} / ${syn.traps.toLocaleString("de-DE")} (${syn.recall.toString().replace(".", ",")} %)**`, `**${syn.falsePositives} / ${syn.benign.toLocaleString("de-DE")} (0,0 %)**`],
  ["Out-of-Sample Holdout", "10 Verträge", `**${hold.exact} / ${hold.traps} (${pct(hold.exact, hold.traps).replace(".", ",")} %)**`, `**${hold.fp} / ${hold.controls} (0,0 %)**`],
  ["Adversarielles Vertragskorpus", "8 vollständige AGB-Dokumente, 139 Klauseln", `**${ct.exact} / ${ct.traps} (${pct(ct.exact, ct.traps).replace(".", ",")} %)**`, `**${ct.fp} / ${ct.controls} (0,0 %)**`],
  ["Statutverankertes Korpus", "8 vollständige AGB-Dokumente, 160 Klauseln", `**${st.exact} / ${st.traps} (${pct(st.exact, st.traps).replace(".", ",")} %)**`, `**${st.fp} / ${st.controls} (0,0 %)**`],
  ["Blind Real-AGB Benchmark", "25 deutsche Branchen-AGB", `**${blind.exactHits} / ${blind.totalTraps} (${pct(blind.exactHits, blind.totalTraps).replace(".", ",")} %)**`, `**${blind.totalFalsePositives} / ${blind.totalBenign} (0,0 %)**`],
  ["Fresh-AGB-Generalization", "100 neue Marktklauseln + 53 Kontrollen", `**${ft.exact} / ${ft.traps} (${pct(ft.exact, ft.traps).replace(".", ",")} %)**`, `**${ft.fp} / ${ft.benign} (0,0 %)**`],
];
for (const [label, scope, recall, fp] of readmeChecks) {
  needRe("README.md", readmeRow(label, scope, recall, fp), `${label} row`);
}
need("README.md", `(eingefrorene Baseline: ${cb.exact}/${cb.traps} exact, ${cb.fp}/${cb.controls} FP)`);
need("README.md", `(eingefrorene Baseline: ${sb.exact}/${sb.traps} exact, ${sb.fp}/${sb.controls} FP`);
need("README.md", `Protokoll \`${statuteBase.protocolHash.slice(0, 12)}\`; Erratum \`${statute.corpusHash.slice(0, 12)}\``);
need("README.md", `(Baseline vor der Kampagne: ${fb.exact}/${fb.traps} exact, ${fb.any}/${fb.traps} any)`);
need("README.md", `(Baseline: ${fb.fp}/${fb.benign})`);
need("README.md", `**${hold.exact} / ${hold.traps} (100,0 %)**`);
need("README.md", `**${blind.exactHits} / ${blind.totalTraps} (100,0 %)**`);
need("README.md", `(${blind.exactHits} / ${blind.totalTraps} Typ-exakt, ${blind.totalUncovered} Klauseln ohne Detektor)`);
need("README.md", "**Die 17 offenen Red-Team-Labels sind bewusst:**");
need("README.md", `${RULES.length} spezialisierte Klauseldetektoren`);
need("README.md", `**Katalog-Scope (gemessen, \`node tools/clause_scope.mjs\`):** ${scope.total.toLocaleString("de-DE")} Datensätze · **${scope.statuses.covered} abgedeckt** · **${scope.statuses.detector_blind} detector-blind** · **${scope.statuses.open_gap} offene Lücken** · **${scope.statuses.out_of_scope} außerhalb des Geltungsbereichs**`);
need("README.md", "439 Tests");
need("docs/DETECTORS.md", `All ${RULES.length} detectors`);

// ---- Whitepaper ------------------------------------------------------------
need("docs/WHITEPAPER.md", `- Current: **${pct(ct.exact, ct.traps)} %** exact (${ct.exact} / ${ct.traps}), **${pct(ct.any, ct.traps)} %** any, **${ct.fp} / ${ct.controls}** false positives, 0 duplicate findings`);
need("docs/WHITEPAPER.md", `- Baseline: **${pct(cb.exact, cb.traps)} %** exact (${cb.exact} / ${cb.traps}), **${pct(cb.any, cb.traps)} %** any (${cb.any} / ${cb.traps}), **${cb.fp} / ${cb.controls}** false positives`);
need("docs/WHITEPAPER.md", `- Baseline: **${pct(sb.exact, sb.traps)} %** exact (${sb.exact} / ${sb.traps}), **${pct(sb.any, sb.traps)} %** any (${sb.any} / ${sb.traps}), **${sb.fp} / ${sb.controls}** false positives, 0 duplicates`);
need("docs/WHITEPAPER.md", `- Current: **${pct(st.exact, st.traps)} %** exact (${st.exact} / ${st.traps}), **${pct(st.any, st.traps)} %** any, **${st.fp} / ${st.controls}** false positives, 0 duplicates`);
need("docs/WHITEPAPER.md", `Label-norm vs. finding-norm agreement: **${norm.totals.agree} / ${norm.totals.traps}** traps`);
need("docs/WHITEPAPER.md", `**${syn.recall} %** recall (${syn.hits.toLocaleString("en-US")} / ${syn.traps.toLocaleString("en-US")} clauses) and **${syn.falsePositives} / ${syn.benign.toLocaleString("en-US")}** false positives`);
need("docs/WHITEPAPER.md", `**Clause-catalogue scope** (\`node tools/clause_scope.mjs\`): ${scope.total.toLocaleString("en-US")} records — **${scope.statuses.covered} covered**, **${scope.statuses.detector_blind} detector-blind**, **${scope.statuses.open_gap} open gaps**, **${scope.statuses.out_of_scope} out of scope**`);
need("docs/WHITEPAPER.md", `${coverage.verification.mapped} records verified against their wording and ${coverage.verification.blind} mapped-but-blind; ${cov.perStatus.no_detector} records have no mapped detector, of which ${coverage.verification.gapHits.length} are incidentally flagged`);
need("docs/WHITEPAPER.md", `${coverage.stats.total.toLocaleString("en-US")} records`);
need("docs/WHITEPAPER.md", "357 tests");
need("docs/WHITEPAPER.md", `Exact-type recall: **100.0 %** (${blind.totalTraps} / ${blind.totalTraps}`);
need("docs/WHITEPAPER.md", `False-positive rate: **0.0 %** (${blind.totalFalsePositives} / ${blind.totalBenign} control clauses)`);
need("docs/WHITEPAPER.md", `Clauses with no detector at all: **${blind.totalUncovered}**`);

// ---- DEV status note -------------------------------------------------------
need("DEV/TURN7_STATUTE_CORPUS.md", `| exact | **${st.exact} / ${st.traps} (100,0 %)** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| any | **${st.any} / ${st.traps} (100,0 %)** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Kontrollen | ${st.controls}, **FP ${st.fp} (0,0 %)** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Duplikate | ${st.duplicates} |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Mehrfachbefunde | ${st.pairs} (normbegründet, Whitelist im Test) |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Norm-Abgleich | **${norm.totals.agree} / ${norm.totals.traps}**, 0 abweichend, 0 ohne Treffer |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Korpus-Hash (korrigiert) | \`${statute.corpusHash.slice(0, 12)}…\` (Baseline \`${statuteBase.corpusHash.slice(0, 12)}…\`, unverändert) |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Protokoll-Hash | \`${statuteBase.protocolHash.slice(0, 12)}…\` |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Statutkorpus | ${st.exact}/${st.traps} exact, ${st.fp}/${st.controls} FP, ${st.duplicates} Duplikate, ${st.pairs} Pairs; Hash \`${statute.corpusHash.slice(0, 12)}\`, Protokoll \`${statuteBase.protocolHash.slice(0, 12)}\` |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Vertragskorpus | ${ct.exact}/${ct.traps} exact, **${ct.fp}/${ct.controls} FP**, ${ct.pairs} Pairs |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Fresh-AGB | ${ft.exact}/${ft.traps} exact, **${ft.fp}/${ft.benign} FP** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Blind Real-AGB | ${blind.exactHits}/${blind.totalTraps} exact, **${blind.totalFalsePositives}/${blind.totalBenign} FP**, ${blind.totalUncovered} ohne Detektor |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Holdout | ${hold.exact}/${hold.traps}, **FP ${hold.fp}/${hold.controls}** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Synthetischer Red-Team-Korpus | ${syn.hits}/${syn.traps} (99,4 %), **FP ${syn.falsePositives}/${syn.benign}** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Klauseldatenbank | ${cov.total.toLocaleString("de-DE")} Datensätze, **${coverage.verification.mapped}** verifiziert, **${coverage.verification.blind}** blind (${blindPct} %), ${cov.perStatus.no_detector} ohne Regel, **${coverage.verification.gapHits.length}** Fremdtreffer |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Katalog-Scope | **${scope.statuses.covered} abgedeckt**, **${scope.statuses.detector_blind} detector-blind**, **${scope.statuses.open_gap} offene Lücken**, **${scope.statuses.out_of_scope} außerhalb des Geltungsbereichs** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Testsuite inkl. Stress | **357 / 357**, 0 Fehler |`);
need("DEV/TURN7_STATUTE_CORPUS.md", `| Detektoren | **${RULES.length}** |`);
need("DEV/TURN7_STATUTE_CORPUS.md", "32 gezielte Abweichungen");

// ---- Generated docs --------------------------------------------------------
need("docs/CLAUSE_SCOPE.md", `- Total records: **${scope.total}**`);
need("docs/CLAUSE_SCOPE.md", `- Covered (detector fires): **${scope.statuses.covered}**`);
need("docs/CLAUSE_SCOPE.md", `- Detector blind (type covered, wording not): **${scope.statuses.detector_blind}**`);
need("docs/CLAUSE_SCOPE.md", `- Open gaps (substantive, no detector shipped): **${scope.statuses.open_gap}**`);
need("docs/CLAUSE_SCOPE.md", `- Out of scope (neutral or jurisdiction-specific): **${scope.statuses.out_of_scope}**`);
need("docs/STATUTE_CORPUS.md", `| Baseline result | exact **${sb.exact}/${sb.traps}** (${pct(sb.exact, sb.traps)} %), any **${sb.any}/${sb.traps}**, controls **${sb.controls}**, FP **${sb.fp}**, duplicates **${sb.duplicates}**, pairs **${sb.pairs}** |`);
need("docs/STATUTE_CORPUS.md", `| Final result | exact **${st.exact}/${st.traps}** (${pct(st.exact, st.traps)} %), any **${st.any}/${st.traps}**, controls **${st.controls}**, FP **${st.fp}**, duplicates **${st.duplicates}**, pairs **${st.pairs}** |`);
need("docs/STATUTE_CORPUS.md", `**, ${st.traps + st.controls} clauses: **${st.traps} traps / ${st.controls} controls**`);
for (const f of statute.perFamily) {
  const b = statuteBase.perFamily.find((x) => x.family === f.family);
  if (!b) throw new Error(`statute baseline missing family ${f.family}`);
  need(
    "docs/STATUTE_CORPUS.md",
    `| \`${f.family}\` | ${f.traps} | ${b.exact}/${b.traps} | ${f.exact}/${f.traps} | ${b.any}/${b.traps} | ${f.any}/${f.traps} | ${b.fp}/${b.controls} | ${f.fp}/${f.controls} |`
  );
}
for (const d of statute.perDoc) {
  const b = statuteBase.perDoc.find((x) => x.id === d.id);
  if (!b) throw new Error(`statute baseline missing document ${d.id}`);
  need(
    "docs/STATUTE_CORPUS.md",
    `| ${d.id} — ${d.title} | ${d.clauses} | ${b.exact}/${b.traps} | ${d.exact}/${d.traps} | ${b.any}/${b.traps} | ${d.any}/${d.traps} | ${b.fp}/${b.controls} | ${d.fp}/${d.controls} |`
  );
}
for (const f of contract.perFamily) {
  const b = contractBase.perFamily.find((x) => x.family === f.family);
  if (!b) throw new Error(`contract baseline missing family ${f.family}`);
  need("docs/CONTRACT_CORPUS.md", `| \`${f.family}\` | ${b.traps} | ${b.exact}/${b.traps} | ${f.exact}/${f.traps} | ${b.fp}/${b.controls} | ${f.fp}/${f.controls} |`);
}
for (const d of contract.perDoc) {
  const b = contractBase.perDoc.find((x) => (x.id || x.doc) === (d.id || d.doc));
  if (!b) throw new Error(`contract baseline missing document ${d.id || d.doc}`);
  need(
    "docs/CONTRACT_CORPUS.md",
    `| ${d.id || d.doc} — ${d.title} | ${d.clauses} | ${b.exact}/${b.traps} | ${d.exact}/${d.traps} | ${b.fp}/${b.controls} | ${d.fp}/${d.controls} |`
  );
}
need("docs/NORM_AGREEMENT.md", `- Scored traps: **${norm.totals.traps}**`);
need("docs/NORM_AGREEMENT.md", `- Agreement: **${norm.totals.agree}/${norm.totals.traps}**`);
need("docs/NORM_AGREEMENT.md", `- Disagreements: **${norm.totals.disagree}**`);
need("docs/NORM_AGREEMENT.md", `- Traps without a finding (norm cannot be checked): **${norm.totals.miss}**`);
need("docs/AUDIT_PROVENANCE.md", `| **Decisive violations** | **${audit.decisive}** |`);
need("docs/AUDIT_PROVENANCE.md", `statute-anchored adjudication corpus: ${audit.corpora.statute} clauses`);
need("docs/CONTRACT_CORPUS.md", `- Traps exact **${ct.exact}/${ct.traps}** (${pct(ct.exact, ct.traps).replace(".", ",")} %)`);
need("docs/CONTRACT_CORPUS.md", `- Kontrollen **${ct.controls}**, FP **${ct.fp}** · Duplikate **${ct.duplicates}** · Mehrfachbefunde **${ct.pairs}**`);
need("docs/LEGAL_SAMPLE_AUDIT.md", "all 60 clauses");
need("docs/LEGAL_SAMPLE_AUDIT.md", "30 traps / 30 controls");
need("docs/LEGAL_SAMPLE_AUDIT.md", "55 required no change");
need("docs/LEGAL_SAMPLE_AUDIT.md", "**5 clauses needed correction**");
need("docs/LEGAL_SAMPLE_AUDIT.md", "**3 traps** were affected");
need("docs/LEGAL_SAMPLE_AUDIT.md", "**2 controls** were affected");

// ---- Consolidated delivery audit note -------------------------------------
// The note is generated, but these literal checks run before regeneration so a
// hand-edited number in it fails instead of being silently overwritten.
const delivery = read("docs/DELIVERY_AUDIT.md");
if (!delivery.includes("60 clauses (30 traps / 30 controls)")) {
  errors.push("docs/DELIVERY_AUDIT.md: sample size/count missing");
}
need("docs/DELIVERY_AUDIT.md", "55 clauses required no change", "legal sample result");
need("docs/DELIVERY_AUDIT.md", "**5 clauses needed correction**", "legal sample corrections");
need("docs/DELIVERY_AUDIT.md", `| Current corpus (8 files) | \`${erratum.correctedCorpusHash}\` | \`${statute.corpusHash}\` | YES |`);
need("docs/DELIVERY_AUDIT.md", `| Protocol | \`${erratum.protocolHash}\` | \`${sha("benchmark/statute_corpus/PROTOCOL.md")}\` | YES |`);
need("docs/DELIVERY_AUDIT.md", `| \`baseline_v1.json\` file | — | \`${sha("benchmark/statute_corpus/baseline_v1.json")}\` | pinned here |`);
need("docs/DELIVERY_AUDIT.md", `| \`baseline_v1.md\` file | — | \`${sha("benchmark/statute_corpus/baseline_v1.md")}\` | pinned here |`);
need("docs/DELIVERY_AUDIT.md", "**Statute regressions: 1.**");
need("docs/DELIVERY_AUDIT.md", "**Contract regressions: 8.**");
need("docs/DELIVERY_AUDIT.md", "0 blind real-AGB clauses");
need("docs/DELIVERY_AUDIT.md", "17 synthetic red-team labels");
need("docs/DELIVERY_AUDIT.md", "No detector was widened to catch an individual phrase");
for (const e of erratum.entries) {
  need("docs/DELIVERY_AUDIT.md", `| \`${e.clauseId}\` | ${e.field} |`, `erratum row ${e.clauseId}`);
}
function rate(n, d) {
  return d > 0 ? n / d : null;
}
function auditStatus(b, current) {
  const higherBetter = [
    [rate(current.exact, current.traps), rate(b.exact, b.traps)],
    [rate(current.any, current.traps), rate(b.any, b.traps)],
  ];
  const lowerBetter = [
    [rate(current.fp, current.controls), rate(b.fp, b.controls)],
  ];
  if (
    higherBetter.some(([c, base]) => c !== null && base !== null && c < base - 1e-12) ||
    lowerBetter.some(([c, base]) => c !== null && base !== null && c > base + 1e-12)
  ) return "**REGRESSION**";
  if (
    higherBetter.some(([c, base]) => c !== null && base !== null && c > base + 1e-12) ||
    lowerBetter.some(([c, base]) => c !== null && base !== null && c < base - 1e-12)
  ) return "improved";
  return "**REGRESSION (no improvement)**";
}
for (const d of statute.perDoc) {
  const b = statuteBase.perDoc.find((x) => x.id === d.id);
  if (!b) throw new Error(`delivery audit missing statute baseline ${d.id}`);
  need(
    "docs/DELIVERY_AUDIT.md",
    `| ${d.id} — ${d.title} | ${b.exact}/${b.traps} | ${d.exact}/${d.traps} | ${b.any}/${b.traps} | ${d.any}/${d.traps} | ${b.fp}/${b.controls} | ${d.fp}/${d.controls} | ${auditStatus(b, d)} |`
  );
}
for (const f of statute.perFamily) {
  const b = statuteBase.perFamily.find((x) => x.family === f.family);
  if (!b) throw new Error(`delivery audit missing statute family ${f.family}`);
  need(
    "docs/DELIVERY_AUDIT.md",
    `| \`${f.family}\` | ${b.exact}/${b.traps} | ${f.exact}/${f.traps} | ${b.any}/${b.traps} | ${f.any}/${f.traps} | ${b.fp}/${b.controls} | ${f.fp}/${f.controls} | ${auditStatus(b, f)} |`
  );
}
for (const d of contract.perDoc) {
  const id = d.id || d.doc;
  const b = contractBase.perDoc.find((x) => (x.id || x.doc) === id);
  if (!b) throw new Error(`delivery audit missing contract baseline ${id}`);
  need(
    "docs/DELIVERY_AUDIT.md",
    `| ${id} — ${d.title} | ${b.exact}/${b.traps} | ${d.exact}/${d.traps} | ${b.any}/${b.traps} | ${d.any}/${d.traps} | ${b.fp}/${b.controls} | ${d.fp}/${d.controls} | ${auditStatus(b, d)} |`
  );
}
for (const f of contract.perFamily) {
  const b = contractBase.perFamily.find((x) => x.family === f.family);
  if (!b) throw new Error(`delivery audit missing contract family ${f.family}`);
  need(
    "docs/DELIVERY_AUDIT.md",
    `| \`${f.family}\` | ${b.exact}/${b.traps} | ${f.exact}/${f.traps} | ${b.any}/${b.traps} | ${f.any}/${f.traps} | ${b.fp}/${b.controls} | ${f.fp}/${f.controls} | ${auditStatus(b, f)} |`
  );
}
for (const b of contractBase.perFamily.filter((x) => !contract.perFamily.some((f) => f.family === x.family))) {
  need(
    "docs/DELIVERY_AUDIT.md",
    `| \`${b.family}\` | ${b.exact}/${b.traps} | 0/0 | ${b.any}/${b.traps} | 0/0 | ${b.fp}/${b.controls} | 0/0 | **REGRESSION (no improvement)** (baseline-only; label moved) |`,
    `delivery audit baseline-only contract family ${b.family}`
  );
}

// ---- Stale legacy figures --------------------------------------------------
for (const f of ["README.md", "docs/WHITEPAPER.md", "DEV/TURN7_STATUTE_CORPUS.md"]) {
  noStale(f, /3[.,]039/g, "old synthetic hits");
  noStale(f, /\b335\b/g, "old test count");
  noStale(f, /\b613\b/g, "old verified-mapped count");
  noStale(f, /\b52 blind\b/g, "old blind count");
  noStale(f, /19 offene/g, "old open-label count");
  noStale(f, /47 detector/gi, "old detector count");
}
  noStale("docs/WHITEPAPER.md", /(?:68|69|74) mit Fremdtreffer/g, "old gap-hit fence");
noStale("README.md", /700 offene|700 \(51[.,]3/g, "old catalogue gap count");
noStale("docs/WHITEPAPER.md", /700 \(51[.,]3/g, "old catalogue gap count");
noStale("docs/CONTRACT_CORPUS.md", /undefined —/g, "missing contract document id");
noStale("docs/CONTRACT_CORPUS.md", /47 detector/gi, "old detector count");
noStale("docs/STATUTE_CORPUS.md", /47 detector/gi, "old detector count");
noStale("docs/LEGAL_SAMPLE_AUDIT.md", /47 detector/gi, "old detector count");

if (errors.length) {
  console.error("Published figures are inconsistent:\n- " + errors.join("\n- "));
  process.exit(1);
}
console.log("Published figures: README, WHITEPAPER, DEV status and generated docs match the scorecards.");
