import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { loadCorpus, evaluateCorpus, citationCovers } from "../benchmark/statute_corpus/runner.mjs";

/**
 * Label-norm vs. finding-norm agreement.
 *
 * For every scored trap the adjudication label names a governing norm (e.g.
 * "§ 309 Nr. 7 lit. b BGB"). The engine's finding must carry that norm at the
 * same precision. A trap that fires without a matching citation is a
 * disagreement, not a pass — it is listed verbatim and fails this script.
 *
 * Output: docs/NORM_AGREEMENT.md and docs/norm_agreement.json.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const OUT_MD = path.join(ROOT, "docs", "NORM_AGREEMENT.md");
const OUT_JSON = path.join(ROOT, "docs", "norm_agreement.json");
const BASELINE = path.join(ROOT, "benchmark", "statute_corpus", "baseline_v1.json");
const ERRATUM = path.join(ROOT, "benchmark", "statute_corpus", "erratum_v1.json");

const corpus = loadCorpus();
const perturbLabel = process.argv.includes("--perturb-label");
const perturbFinding = process.argv.includes("--perturb-finding");
if (perturbLabel) {
  // Deliberate negative control for this audit: one label norm is changed in
  // memory; the finding still cites the true norm. Must be reported as a
  // disagreement and exit non-zero.
  const clause = corpus.docs.flatMap((d) => d.clauses).find((c) => c.id === "d01-setoff-t1");
  clause.norm = { ...clause.norm, cite: "§ 999 BGB" };
}
const ev = evaluateCorpus(corpus);
if (perturbFinding) {
  // Deliberate negative control: one finding loses its true citation while the
  // label remains correct. Must be reported as a disagreement.
  const row = ev.normAgreement.find((n) => n.id === "d01-setoff-t1");
  row.findingCitations = ["§ 999 BGB"];
}
const baseline = JSON.parse(readFileSync(BASELINE, "utf8"));

if (baseline.corpusHash !== corpus.hash) {
  const erratum = existsSync(ERRATUM) ? JSON.parse(readFileSync(ERRATUM, "utf8")) : null;
  const covered =
    erratum &&
    erratum.baselineCorpusHash === baseline.corpusHash &&
    erratum.correctedCorpusHash === corpus.hash &&
    erratum.protocolHash === baseline.protocolHash;
  if (!covered) {
    throw new Error(
      `Corpus hash ${corpus.hash} does not match the frozen baseline ${baseline.corpusHash} and is not covered by erratum_v1.json`
    );
  }
}
if (baseline.protocolHash !== corpus.protocolHash) {
  throw new Error("PROTOCOL.md changed after the baseline was frozen");
}

// Re-run the citation check explicitly rather than trusting the runner's status,
// so this report is an independent audit of every scored finding.
const rows = [];
for (const doc of corpus.docs) {
  for (const clause of doc.clauses) {
    if (clause.role !== "trap") continue;
    const scored = ev.normAgreement.find((n) => n.id === clause.id);
    if (!scored) throw new Error(`Trap ${clause.id} was not scored`);
    const covered = scored.findingCitations.some((cite) =>
      citationCovers(cite, clause.norm.cite)
    );
    const status = scored.findingCitations.length === 0
      ? "miss"
      : covered
        ? "agree"
        : "disagree";
    rows.push({
      doc: doc.id,
      id: clause.id,
      family: clause.family,
      expectedType: clause.expectedType,
      labelNorm: clause.norm.cite,
      normText: clause.norm.text,
      source: clause.norm.source,
      reason: clause.reason,
      findingCitations: scored.findingCitations,
      status,
    });
  }
}

const families = new Map();
for (const row of rows) {
  if (!families.has(row.family)) families.set(row.family, { family: row.family, n: 0, agree: 0, disagree: 0, miss: 0 });
  const f = families.get(row.family);
  f.n += 1;
  f[row.status] += 1;
}
const perFamily = [...families.values()].sort((a, b) => a.family.localeCompare(b.family));

const agree = rows.filter((r) => r.status === "agree").length;
const disagree = rows.filter((r) => r.status === "disagree");
const miss = rows.filter((r) => r.status === "miss");
const pass = disagree.length === 0 && miss.length === 0;

const md = [];
md.push("# Norm Agreement: Label Norm vs. Engine Citation");
md.push("");
md.push("Every trap in the statute-anchored corpus is labelled with the norm that decides it");
md.push("(paragraph, Absatz, Nummer/Buchstabe), the verbatim norm text, the official source");
md.push("and a one-line legal reason. This report asks a narrower, harder question:");
md.push("**does the finding the engine emits for that clause name the same norm at the same");
md.push("precision?** It is generated from the frozen corpus and the current engine, not");
md.push("from prose.");
md.push("");
md.push(`- Corpus SHA-256: \`${corpus.hash}\``);
md.push(`- Protocol SHA-256: \`${corpus.protocolHash}\``);
md.push(`- Scored traps: **${rows.length}**`);
md.push(`- Agreement: **${agree}/${rows.length}**`);
md.push(`- Disagreements: **${disagree.length}**`);
md.push(`- Traps without a finding (norm cannot be checked): **${miss.length}**`);
md.push("");
md.push(pass ? "**PASS.** Every scored trap's finding names the label's norm at the same precision." : "**FAIL.** The disagreements below must be fixed or the trap honestly reported.");
md.push("");
md.push("## Per family");
md.push("");
md.push("| Family | Traps | agree | disagree | miss |");
md.push("|---|---:|---:|---:|---:|");
for (const f of perFamily) {
  md.push(`| \`${f.family}\` | ${f.n} | ${f.agree} | ${f.disagree} | ${f.miss} |`);
}
md.push("");
md.push("## Every scored trap");
md.push("");
md.push("| Clause | Family | Label norm | Finding citation(s) | Status |");
md.push("|---|---|---|---|---|");
for (const r of rows) {
  const cites = r.findingCitations.length ? r.findingCitations.map((c) => `\`${c}\``).join("<br>") : "—";
  md.push(`| \`${r.id}\` | \`${r.family}\` | \`${r.labelNorm}\` | ${cites} | ${r.status} |`);
}
if (disagree.length) {
  md.push("");
  md.push("## Disagreements (explicit)");
  md.push("");
  for (const r of disagree) {
    md.push(`- \`${r.id}\` (${r.family}): label \`${r.labelNorm}\`, findings ${r.findingCitations.map((c) => `\`${c}\``).join(", ") || "none"}`);
  }
}
if (miss.length) {
  md.push("");
  md.push("## Traps without a finding");
  md.push("");
  for (const r of miss) md.push(`- \`${r.id}\` (${r.family}): expected \`${r.expectedType}\``);
}
md.push("");
md.push("## Method");
md.push("");
md.push("- Agreement is exact-string containment after whitespace/§ normalisation, not a");
md.push("  keyword or family match. `§ 309 Nr. 7 lit. a BGB` does not cover");
md.push("  `§ 309 Nr. 7 lit. b BGB`, and `§ 307 BGB` does not cover `§ 307 Abs. 1 S. 1 BGB`.");
md.push("- A finding for the right family with a different norm is a **disagreement**, not");
md.push("  an agreement. The script exits non-zero in that case.");
md.push("- The check is re-run here from the raw corpus and engine output; it does not read");
md.push("  the runner's own status field.");
md.push("");
md.push("## Reproduce");
md.push("");
md.push("```bash");
md.push("node \"benchmark/statute_corpus/runner.mjs\"");
md.push("node tools/norm_agreement.mjs");
md.push("```");
md.push("");

if (!perturbLabel && !perturbFinding) {
  writeFileSync(OUT_MD, md.join("\n"), "utf8");
  writeFileSync(
    OUT_JSON,
    `${JSON.stringify(
      {
        generatedBy: "tools/norm_agreement.mjs",
        corpusHash: corpus.hash,
        protocolHash: corpus.protocolHash,
        totals: { traps: rows.length, agree, disagree: disagree.length, miss: miss.length },
        perFamily,
        rows,
        pass,
      },
      null,
      2
    )}\n`,
    "utf8"
  );
}

console.log(
  `Norm agreement: traps=${rows.length} agree=${agree} disagree=${disagree.length} miss=${miss.length} pass=${pass} -> docs/NORM_AGREEMENT.md`
);
if (!pass) process.exitCode = 1;
