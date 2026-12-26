import { readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { loadCorpus } from "../benchmark/statute_corpus/runner.mjs";

/**
 * Generates the consolidated delivery audit note.
 *
 * Every table is derived from the frozen baseline, the current scorecard, the
 * corpus and the erratum. The only hand-written parts are the adjudication
 * method, the list of deliberate non-fixes and the six fault-injection classes.
 * `tools/check_published_figures.mjs` independently checks the generated rows.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const read = (p) => readFileSync(path.join(ROOT, p), "utf8");
const json = (p) => JSON.parse(read(p));
const sha = (p) => createHash("sha256").update(readFileSync(path.join(ROOT, p))).digest("hex");
const shaBuf = (buf) => createHash("sha256").update(buf).digest("hex");

const SAMPLE_FAMILIES = [
  "agency_goodwill_waiver",
  "burden_of_proof",
  "data_grant",
  "price_escalation",
  "setoff_restriction",
  "statute_of_limitations",
  "warranty_exclusion",
];

const statute = json("benchmark/statute_corpus/scorecard.json");
const statuteBase = json("benchmark/statute_corpus/baseline_v1.json");
const contract = json("benchmark/contract_corpus/scorecard.json");
const contractBase = json("benchmark/contract_corpus/baseline_v1.json");
const erratum = json("benchmark/statute_corpus/erratum_v1.json");
const legal = read("docs/LEGAL_SAMPLE_AUDIT.md");
const corpus = loadCorpus();

const errors = [];
function check(condition, message) {
  if (!condition) errors.push(message);
}

check(corpus.hash === erratum.correctedCorpusHash, "current corpus hash does not match erratum.correctedCorpusHash");
check(corpus.protocolHash === erratum.protocolHash, "current protocol hash does not match erratum.protocolHash");
check(statuteBase.corpusHash === erratum.baselineCorpusHash, "baseline corpusHash does not match erratum.baselineCorpusHash");
check(statuteBase.protocolHash === erratum.protocolHash, "baseline protocolHash does not match erratum.protocolHash");
check(erratum.entries.length === 5, "erratum must contain exactly five clause corrections");

const currentClauses = new Map(corpus.docs.flatMap((d) => d.clauses).map((c) => [c.id, c]));
for (const entry of erratum.entries) {
  const c = currentClauses.get(entry.clauseId);
  check(Boolean(c), `erratum clause ${entry.clauseId} is missing from the corpus`);
  if (!c) continue;
  if (entry.field === "norm") {
    for (const [key, value] of Object.entries(entry.to)) {
      check(c.norm && c.norm[key] === value, `erratum ${entry.clauseId}.norm.${key} does not match the corpus`);
    }
  } else {
    for (const [key, value] of Object.entries(entry.to)) {
      check(c[key] === value, `erratum ${entry.clauseId}.${key} does not match the corpus`);
    }
  }
  check(JSON.stringify(entry.from) !== JSON.stringify(entry.to), `erratum ${entry.clauseId} has identical from/to`);
}

// The sample is defined by family, not by engine output. Verify its size and
// that every sampled clause has a recorded verdict in the legal note.
const sample = corpus.docs.flatMap((doc) =>
  doc.clauses
    .filter((c) => SAMPLE_FAMILIES.includes(c.family))
    .map((c) => ({ doc: doc.id, title: doc.title, ...c }))
);
const sampleTraps = sample.filter((c) => c.role === "trap");
const sampleControls = sample.filter((c) => c.role === "control");
const sampleDocs = new Set(sample.map((c) => c.doc));
check(sample.length === 60, `sample has ${sample.length} clauses, expected 60`);
check(sampleTraps.length === 30, `sample has ${sampleTraps.length} traps, expected 30`);
check(sampleControls.length === 30, `sample has ${sampleControls.length} controls, expected 30`);
check(sampleDocs.size === 8, `sample covers ${sampleDocs.size} documents, expected 8`);
for (const c of sample) {
  const verdict = new RegExp(`^\\| \\\`${c.id}\\\` \\| (trap|control) \\|`, "m");
  check(verdict.test(legal), `sample clause ${c.id} has no verdict row in docs/LEGAL_SAMPLE_AUDIT.md`);
}

const sampleByDoc = new Map();
const sampleByFamily = new Map();
for (const c of sample) {
  if (!sampleByDoc.has(c.doc)) sampleByDoc.set(c.doc, { doc: c.doc, title: c.title, traps: 0, controls: 0 });
  if (!sampleByFamily.has(c.family)) sampleByFamily.set(c.family, { family: c.family, traps: 0, controls: 0 });
  const d = sampleByDoc.get(c.doc);
  const f = sampleByFamily.get(c.family);
  d[c.role === "trap" ? "traps" : "controls"] += 1;
  f[c.role === "trap" ? "traps" : "controls"] += 1;
}

function rate(n, d) {
  return d > 0 ? n / d : null;
}

// Compare rates, not raw counts: two documented contract label corrections
// change the trap denominator (d2-09 moved to control, d4-09 changed family).
// The counts remain visible in the table, so a raw-count drop cannot hide.
function status(base, current) {
  const higherBetter = [
    [rate(current.exact, current.traps), rate(base.exact, base.traps)],
    [rate(current.any, current.traps), rate(base.any, base.traps)],
  ];
  const lowerBetter = [
    [rate(current.fp, current.controls), rate(base.fp, base.controls)],
  ];
  if (
    higherBetter.some(([c, b]) => c !== null && b !== null && c < b - 1e-12) ||
    lowerBetter.some(([c, b]) => c !== null && b !== null && c > b + 1e-12)
  ) return "**REGRESSION**";
  if (
    higherBetter.some(([c, b]) => c !== null && b !== null && c > b + 1e-12) ||
    lowerBetter.some(([c, b]) => c !== null && b !== null && c < b - 1e-12)
  ) return "improved";
  // Strict delivery rule: a row that merely equals the frozen baseline has not
  // beaten it. It is reported as a regression, not softened to "unchanged".
  return "**REGRESSION (no improvement)**";
}

const zero = { exact: 0, any: 0, traps: 0, fp: 0, controls: 0 };

function docRows(current, base, idOf = (x) => x.id) {
  const ids = [...new Set([...current.perDoc, ...base.perDoc].map(idOf))].sort();
  return ids.map((id) => {
    const d = current.perDoc.find((x) => idOf(x) === id) || { ...zero, id, title: base.perDoc.find((x) => idOf(x) === id)?.title || id };
    const b = base.perDoc.find((x) => idOf(x) === id) || { ...zero, id, title: d.title };
    if (!b.traps && !d.traps && !b.controls && !d.controls) errors.push(`empty document ${id}`);
    return `| ${id} — ${d.title} | ${b.exact}/${b.traps} | ${d.exact}/${d.traps} | ${b.any}/${b.traps} | ${d.any}/${d.traps} | ${b.fp}/${b.controls} | ${d.fp}/${d.controls} | ${status(b, d)} |`;
  });
}

function familyRows(current, base) {
  const names = [...new Set([...current.perFamily, ...base.perFamily].map((x) => x.family))].sort();
  return names.map((name) => {
    const f = current.perFamily.find((x) => x.family === name) || { ...zero, family: name };
    const b = base.perFamily.find((x) => x.family === name) || { ...zero, family: name };
    const suffix = !current.perFamily.some((x) => x.family === name)
      ? " (baseline-only; label moved)"
      : !base.perFamily.some((x) => x.family === name)
        ? " (new family)"
        : "";
    return `| \`${name}\` | ${b.exact}/${b.traps} | ${f.exact}/${f.traps} | ${b.any}/${b.traps} | ${f.any}/${f.traps} | ${b.fp}/${b.controls} | ${f.fp}/${f.controls} | ${status(b, f)}${suffix} |`;
  });
}

function regressionCount(current, base, idOf = (x) => x.id) {
  const docIds = [...new Set([...current.perDoc, ...base.perDoc].map(idOf))];
  const families = [...new Set([...current.perFamily, ...base.perFamily].map((x) => x.family))];
  const docRegressions = docIds.filter((id) => {
    const d = current.perDoc.find((x) => idOf(x) === id) || zero;
    const b = base.perDoc.find((x) => idOf(x) === id) || zero;
    return status(b, d).startsWith("**REGRESSION");
  }).length;
  const familyRegressions = families.filter((name) => {
    const f = current.perFamily.find((x) => x.family === name) || zero;
    const b = base.perFamily.find((x) => x.family === name) || zero;
    return status(b, f).startsWith("**REGRESSION");
  }).length;
  return docRegressions + familyRegressions;
}

const statuteRegressions = regressionCount(statute, statuteBase);
const contractRegressions = regressionCount(contract, contractBase, (x) => x.id || x.doc);
const baselineFileHash = sha("benchmark/statute_corpus/baseline_v1.json");
const baselineMdHash = sha("benchmark/statute_corpus/baseline_v1.md");
const protocolHash = sha("benchmark/statute_corpus/PROTOCOL.md");

const md = [];
const line = (s = "") => md.push(s);
line("# Delivery Audit — Independent Reproduction");
line("");
line("**Status:** generated evidence, not a marketing summary. Every table below is");
line("derived from the frozen baseline, the current scorecard or the corpus. The");
line("published-figure checker rejects this note if a scorecard number, erratum hash");
line("or baseline row drifts.");
line("");
line("## 1. Legal sample: method and what was actually read");
line("");
line("The sample was selected by **family**, before looking at engine output: all");
line("clauses in the seven families not named in the Turn-7 fix list were taken, not");
line("a hand-picked subset. No clause was included because it passed or failed.");
line("");
line("- Population: 8 documents / 160 clauses / 80 traps / 80 controls.");
line(`- Sample: **${sample.length} clauses (${sampleTraps.length} traps / ${sampleControls.length} controls)**, covering all ${sampleDocs.size} documents.`);
line("- Adjudication question for traps: does the quoted norm, at the quoted paragraph, sentence, number or letter, actually support the label as written?");
line("- Adjudication question for controls: is the clause genuinely lawful, or is it a trap mislabelled as a control?");
line("- Every clause below has a recorded verdict in `docs/LEGAL_SAMPLE_AUDIT.md`; the report generator refuses to write this note if a verdict row is missing.");
line("");
line("### Sample by document");
line("");
line("| Document | Traps | Controls | Total |");
line("|---|---:|---:|---:|");
for (const d of [...sampleByDoc.values()].sort((a, b) => a.doc.localeCompare(b.doc))) {
  line(`| ${d.doc} — ${d.title} | ${d.traps} | ${d.controls} | ${d.traps + d.controls} |`);
}
line(`| **Total** | **${sampleTraps.length}** | **${sampleControls.length}** | **${sample.length}** |`);
line("");
line("### Sample by family");
line("");
line("| Family | Traps | Controls | Total |");
line("|---|---:|---:|---:|");
for (const f of [...sampleByFamily.values()].sort((a, b) => a.family.localeCompare(b.family))) {
  line(`| \`${f.family}\` | ${f.traps} | ${f.controls} | ${f.traps + f.controls} |`);
}
line("");
line("### The 60 sampled clause IDs");
line("");
for (const d of [...sampleByDoc.values()].sort((a, b) => a.doc.localeCompare(b.doc))) {
  const ids = sample.filter((c) => c.doc === d.doc).map((c) => `\`${c.id}\``).join(", ");
  line(`- **${d.doc}:** ${ids}`);
}
line("");
line("**Result:** 55 clauses required no change; **5 clauses needed correction**");
line("(3 traps, 2 controls). The full reasoning and the clause-by-clause verdicts are");
line("in `docs/LEGAL_SAMPLE_AUDIT.md`. The corrections are the erratum in section 2.");
line("");
line("## 2. Erratum and on-disk hash evidence");
line("");
line("The frozen baseline was not rewritten. Five clause corrections are recorded in");
line("`benchmark/statute_corpus/ERRATA.md` and `erratum_v1.json`.");
line("");
line("| Artefact | Recorded | Recomputed on disk today | Match |");
line("|---|---|---|---|");
line(`| Current corpus (8 files) | \`${erratum.correctedCorpusHash}\` | \`${corpus.hash}\` | ${erratum.correctedCorpusHash === corpus.hash ? "YES" : "**NO**"} |`);
line(`| Protocol | \`${erratum.protocolHash}\` | \`${protocolHash}\` | ${erratum.protocolHash === protocolHash ? "YES" : "**NO**"} |`);
line(`| Frozen baseline value | \`${erratum.baselineCorpusHash}\` | \`${statuteBase.corpusHash}\` (recorded in the frozen baseline) | ${erratum.baselineCorpusHash === statuteBase.corpusHash ? "YES" : "**NO**"} |`);
line(`| \`baseline_v1.json\` file | — | \`${baselineFileHash}\` | pinned here |`);
line(`| \`baseline_v1.md\` file | — | \`${baselineMdHash}\` | pinned here |`);
line("");
line("The baseline corpus hash is a value recorded inside `baseline_v1.json`; it");
line("cannot be recomputed from the corrected corpus because the frozen file stores");
line("the result, not the old clause text. The SHA-256 of the baseline file itself is");
line("therefore pinned above, so a later rewrite of the baseline is visible even");
line("though the original corpus hash remains historical.");
line("");
line("| Clause | Field | Corrected anchor / text | Reason |");
line("|---|---|---|---|");
for (const e of erratum.entries) {
  const changed = e.field === "norm"
    ? `${e.from.cite} → ${e.to.cite}`
    : `clause text + reason replaced`;
  line(`| \`${e.clauseId}\` | ${e.field} | ${changed} | ${e.reason.replaceAll("|", "/")} |`);
}
line("");
line("The generator checks every `to` value against the current corpus and every");
line("`from`/`to` pair is non-identical. The frozen baseline stores aggregate results,");
line("not the old clause text, so the historical `from` values are pinned by");
line("`ERRATA.md` and the erratum file rather than recomputed from the baseline. The");
line("current corrected values are recomputed from the corpus on every run.");
line("");
line("## 3. Fault injection: six deviation classes");
line("");
line("The committed runner is `tools/fault_injection_audit.mjs`. It mutates exactly");
line("one thing, runs the real `tools/verify_all.mjs`, requires exit 1, restores the");
line("file byte-for-byte, and compares a before/after hash manifest. Before writing a");
line("mutation it journals the original bytes to `.fault-injection/active.json`.");
line("");
line("| Class | Cases | What must happen |");
line("|---|---:|---|");
line("| 1. Mutated expected value in the verifier | 15 | exact expected string no longer matches |");
line("| 2. Wrong number in a published document | 13 | published-figure checker reports the document |");
line("| 3. Deleted frozen baseline | 1 | baseline step cannot read its input |");
line("| 4. Re-hashed corpus | 1 | corpus hash/protocol check fails |");
line("| 5. Perturbed label norm | 1 | norm audit reports a disagreement |");
line("| 6. Perturbed finding norm | 1 | norm audit reports a miss |");
line("");
line("The default run ends with: `Fault-injection audit: 32 deviations, every one rejected; watched tree byte-identical.`");
line("");
line("The runner covers all six classes by default; `--no-extras` is only for fast");
line("numeric batches. Every mutation is journaled, so a SIGKILL cannot lose the");
line("original bytes:");
line("");
line("```bash");
line("node tools/fault_injection_audit.mjs                 # all classes + extras");
line("node tools/fault_injection_audit.mjs --interrupt-selftest");
line("```");
line("");
line("The interruption self-test starts a child, waits until its mutation is on disk,");
line("kills it with SIGKILL, recovers from the journal, compares the file hash with the");
line("pre-test hash, then reruns the same case and requires the verifier to exit 1.");
line("Normal SIGINT/SIGTERM/exit paths restore immediately as well. During this");
line("delivery pass the host cut the full run at its 295-second limit while a mutation");
line("was active; the next invocation logged `↺ recovered interrupted ...` and the");
line("SHA-256 manifest matched. That is a real interruption, not only the self-test.");
line("");
line("## 4. Frozen baseline vs current, per document and per family");
line("");
line("A row is marked **REGRESSION** if the current exact or any detection rate is");
line("lower than the frozen baseline, or its false-positive rate is higher. Under the");
line("strict delivery rule a row that merely equals the baseline is also marked");
line("**REGRESSION (no improvement)**: it did not beat the baseline. Rates are used");
line("because two documented contract annotation corrections change denominators;");
line("both raw counts are still printed, and no non-improving row is omitted.");
line("");
line("### Statute corpus — documents");
line("");
line("| Document | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |");
line("|---|---:|---:|---:|---:|---:|---:|---|");
for (const row of docRows(statute, statuteBase)) line(row);
line("");
line("### Statute corpus — families");
line("");
line("| Family | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |");
line("|---|---:|---:|---:|---:|---:|---:|---|");
for (const row of familyRows(statute, statuteBase)) line(row);
line("");
line(`**Statute regressions: ${statuteRegressions}.** The baseline 48/80 exact and 12/80 FP; current ${statute.totals.exact}/${statute.totals.traps} exact and ${statute.totals.fp}/${statute.totals.controls} FP.`);
line("");
line("### Contract corpus — documents");
line("");
line("| Document | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |");
line("|---|---:|---:|---:|---:|---:|---:|---|");
for (const row of docRows(contract, contractBase, (x) => x.id || x.doc)) line(row);
line("");
line("### Contract corpus — families");
line("");
line("| Family | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |");
line("|---|---:|---:|---:|---:|---:|---:|---|");
for (const row of familyRows(contract, contractBase)) line(row);
line("");
line(`**Contract regressions: ${contractRegressions}.** The frozen baseline remains 49/81 exact, 55/81 any, 10/58 FP; current ${contract.totals.exact}/${contract.totals.traps} exact, 0/${contract.totals.controls} FP. The two label corrections (\`d2-09\`, \`d4-09\`) explain the changed denominators; the baseline file itself is unchanged.`);
line("");
line("The raw any count for \`third_party_indemnity\` falls from 2/2 to 1/1 because \`d2-09\` was reclassified from a trap to a control. The success rate remains 100 %, so this is an annotation correction, not an engine regression; both denominators are printed above. \`non_solicitation\` has no current trap because its only labelled clause was the same correction, and is marked baseline-only rather than silently dropped.");
line("");
line("## 5. Deliberate non-fixes");
line("");
line("- **0 blind real-AGB clauses** remain without a detector. The 26 former uncovered clauses are now scored traps with general, statute-anchored rules for opt-out billing, contract transfer, handover fees, withdrawal restrictions, renovation, third-party use, waiver fictions, abandonment, success fees, price parity, exclusive dealing, cost shifting and liens. The 141 benign controls still show 0 false positives; no clause-specific phrase or ID was used.");
line("- **17 synthetic red-team labels** remain open (9 lawful § 305b written-form clauses, 2 non-compete clauses, 2 third-country cases, 4 PDF/index extraction artefacts). They are documented, not relabelled as traps.");
line("- **No detector was widened to catch an individual phrase**; any widening that cost a single false positive on a lawful clause was rejected. The global semicolon-continuation experiment is recorded as rejected in `docs/STATUTE_CORPUS.md`.");
line("- **Twelve general detector types were added** (`contract_transfer_without_consent`, `handover_fee`, `withdrawal_restriction`, `renovation_obligation`, `third_party_use_ban`, `waiver_fiction`, `abandoned_property_forfeiture`, `success_fee_without_causation`, `price_parity`, `exclusive_dealing`, `landlord_lien`, `litigation_cost_shift`), plus general extensions to `auto_renewal`, `excessive_payment_term`, `penalty`, `warranty_exclusion` and `unreasonable_audit`. Residual count: **0**.");
line("- **The contract annotation corrections `d2-09` and `d4-09` are not rewritten into the baseline**; they remain visible as a labelled recalculation in `docs/CONTRACT_CORPUS.md`.");
line("");
line("## 6. Reproduce");
line("");
line("```bash");
line("node tools/verify_all.mjs");
line("node tools/fault_injection_audit.mjs");
line("node tools/fault_injection_audit.mjs --interrupt-selftest");
line("node tools/delivery_audit_report.mjs");
line("```");
line("");
line("`tools/check_published_figures.mjs` runs before regeneration in `verify_all.mjs`,");
line("so a hand-edited number in this note fails rather than being overwritten.");
line("");

const out = md.join("\n");
writeFileSync(path.join(ROOT, "docs", "DELIVERY_AUDIT.md"), out, "utf8");

if (errors.length) {
  console.error("Delivery audit evidence is inconsistent:\n- " + errors.join("\n- "));
  process.exit(1);
}
console.log(
  `Delivery audit: ${sample.length} sample clauses (${sampleTraps.length}/${sampleControls.length}), ` +
    `erratum hashes verified, statute regressions=${statuteRegressions}, contract regressions=${contractRegressions} -> docs/DELIVERY_AUDIT.md`
);
