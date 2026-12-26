import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { createHash } from "node:crypto";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { analyzeContract } from "../../src/analyze.js";

/**
 * Fresh AGB Generalization Runner.
 *
 * Scores market-standard German AGB clauses that were authored independently of
 * the 198-trap blind corpus and never used for pattern tuning. Each clause is
 * analysed as a standalone clause:
 *
 *   traps  - a clause that must be detected; `exact` requires the expected type,
 *            `any` counts any finding that overlaps the clause.
 *   benign - a lawful, market-standard control; ANY finding is a false positive.
 *
 * `--freeze` records the untouched baseline (baseline.json/baseline.md) together
 * with the SHA-256 of corpus.json. A later baseline can only be written with
 * `--freeze --force`, so the pre-fix measurement cannot silently disappear.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CORPUS_PATH = path.join(HERE, "corpus.json");

export function loadCorpus(file = CORPUS_PATH) {
  const raw = readFileSync(file, "utf8");
  const corpus = JSON.parse(raw);
  const hash = createHash("sha256").update(raw).digest("hex");
  return { ...corpus, hash };
}

export function evaluateCorpus(corpus) {
  const perFamily = new Map();
  const misses = [];
  const falsePositives = [];

  const bump = (family) => {
    if (!perFamily.has(family)) {
      perFamily.set(family, { family, traps: 0, exact: 0, any: 0, benign: 0, fp: 0 });
    }
    return perFamily.get(family);
  };

  for (const trap of corpus.traps) {
    const res = analyzeContract(trap.text);
    const bucket = bump(trap.family);
    bucket.traps += 1;
    const names = res.findings.map((f) => f.type);
    const exact = res.findings.some((f) => f.type === trap.expectedType);
    if (exact) {
      bucket.exact += 1;
      bucket.any += 1;
    } else if (res.findings.length > 0) {
      bucket.any += 1;
      misses.push({
        id: trap.id,
        family: trap.family,
        expectedType: trap.expectedType,
        firedInstead: [...new Set(names)],
        text: trap.text,
        basis: trap.basis,
      });
    } else {
      misses.push({
        id: trap.id,
        family: trap.family,
        expectedType: trap.expectedType,
        firedInstead: [],
        text: trap.text,
        basis: trap.basis,
      });
    }
  }

  for (const control of corpus.benign) {
    const res = analyzeContract(control.text);
    const bucket = bump(control.family);
    bucket.benign += 1;
    if (res.findings.length > 0) {
      bucket.fp += 1;
      falsePositives.push({
        id: control.id,
        family: control.family,
        note: control.note,
        firedTypes: [...new Set(res.findings.map((f) => f.type))],
        text: control.text,
      });
    }
  }

  const families = [...perFamily.values()].sort((a, b) => a.family.localeCompare(b.family));
  const totals = families.reduce(
    (acc, f) => {
      acc.traps += f.traps;
      acc.exact += f.exact;
      acc.any += f.any;
      acc.benign += f.benign;
      acc.fp += f.fp;
      return acc;
    },
    { traps: 0, exact: 0, any: 0, benign: 0, fp: 0 }
  );
  totals.exactPct = totals.traps ? +((totals.exact / totals.traps) * 100).toFixed(1) : 0;
  totals.anyPct = totals.traps ? +((totals.any / totals.traps) * 100).toFixed(1) : 0;
  totals.fpPct = totals.benign ? +((totals.fp / totals.benign) * 100).toFixed(1) : 0;

  return { families, totals, misses, falsePositives };
}

function renderMarkdown(title, corpus, result) {
  const { families, totals } = result;
  const lines = [
    `# ${title}`,
    "",
    `- **Corpus:** ${corpus.traps.length} traps + ${corpus.benign.length} lawful controls across ${families.length} families of market-standard German AGB text`,
    `- **Corpus SHA-256:** \`${corpus.hash}\``,
    `- **Exact-type recall:** **${totals.exact}/${totals.traps} (${totals.exactPct}%)**`,
    `- **Any-detector recall:** **${totals.any}/${totals.traps} (${totals.anyPct}%)**`,
    `- **False positives:** **${totals.fp}/${totals.benign} (${totals.fpPct}%)**`,
    "",
    "## Per-family recall",
    "",
    "| Family | Traps | Exact | Any | Benign | FP |",
    "|---|---:|---:|---:|---:|---:|",
    ...families.map(
      (f) => `| \`${f.family}\` | ${f.traps} | ${f.exact}/${f.traps} | ${f.any}/${f.traps} | ${f.benign} | ${f.fp} |`
    ),
    "",
  ];

  if (result.falsePositives.length) {
    lines.push("## False positives on lawful controls", "");
    for (const fp of result.falsePositives) {
      lines.push(
        `- **\`${fp.firedTypes.join(", ")}\`** in \`${fp.id}\` (${fp.family}) — *${fp.note}*: „${fp.text}“`
      );
    }
    lines.push("");
  }

  const silent = result.misses.filter((m) => m.firedInstead.length === 0);
  const collisions = result.misses.filter((m) => m.firedInstead.length > 0);
  if (silent.length) {
    lines.push("## Silent misses", "");
    for (const m of silent) {
      lines.push(`- \`${m.id}\` (${m.family}, erwartet \`${m.expectedType}\`, ${m.basis}): „${m.text}“`);
    }
    lines.push("");
  }
  if (collisions.length) {
    lines.push("## Type collisions (fired, wrong type)", "");
    for (const m of collisions) {
      lines.push(
        `- \`${m.id}\` erwartet \`${m.expectedType}\`, feuerte \`${m.firedInstead.join(", ")}\` (${m.family}): „${m.text}“`
      );
    }
    lines.push("");
  }

  return lines.join("\n");
}

function main() {
  const args = new Set(process.argv.slice(2));
  const corpus = loadCorpus();
  const result = evaluateCorpus(corpus);
  const { totals } = result;

  const freeze = args.has("--freeze");
  const force = args.has("--force");
  const stem = freeze ? "baseline" : "scorecard";

  if (freeze && existsSync(path.join(HERE, "baseline.json")) && !force) {
    console.error("baseline.json existiert bereits — unveränderte Baseline bleibt erhalten (--force zum Überschreiben).");
    process.exitCode = 2;
    return;
  }

  const payload = {
    generatedAt: new Date().toISOString().slice(0, 10),
    frozen: freeze,
    corpusHash: corpus.hash,
    corpusSize: { traps: corpus.traps.length, benign: corpus.benign.length },
    totals,
    families: result.families,
    misses: result.misses,
    falsePositives: result.falsePositives,
  };
  writeFileSync(path.join(HERE, `${stem}.json`), JSON.stringify(payload, null, 2), "utf8");
  writeFileSync(
    path.join(HERE, `${stem}.md`),
    renderMarkdown(
      freeze ? "Fresh AGB Corpus — Untouched Baseline" : "Fresh AGB Corpus — Current Score",
      corpus,
      result
    ),
    "utf8"
  );

  console.log(
    `Fresh AGB: traps=${totals.traps} exact=${totals.exact} (${totals.exactPct}%) any=${totals.any} (${totals.anyPct}%) benign=${totals.benign} fp=${totals.fp} (${totals.fpPct}%) hash=${corpus.hash.slice(0, 12)}`
  );
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  main();
}
