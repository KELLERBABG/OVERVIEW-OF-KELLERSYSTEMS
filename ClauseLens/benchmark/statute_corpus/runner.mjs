import { readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import { createHash } from "node:crypto";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { analyzeContract } from "../../src/analyze.js";

/**
 * Statute-anchored adjudication corpus runner.
 *
 * Unlike the earlier corpora, every clause carries the norm it is judged against
 * (paragraph, Absatz, Nummer/Buchstabe, verbatim text, official source) and a
 * one-line reason. The protocol (PROTOCOL.md) was written and hashed before the
 * baseline was frozen.
 *
 *   trap    - must be detected with the labelled type; `any` counts any finding.
 *   control - lawful look-alike; any finding overlapping it is a false positive.
 *
 * Norm agreement: for every trap that fires, at least one finding's `citation`
 * must name the label's norm at the same precision. Disagreements are listed,
 * never hidden.
 *
 * `--freeze` writes baseline_v1.{json,md} once (corpus + protocol hash, per
 * family and per document exact/any/fp, missed traps). It refuses to overwrite.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CORPUS_DIR = path.join(HERE, "corpus");
const PROTOCOL = path.join(HERE, "PROTOCOL.md");

export function loadCorpus(dir = CORPUS_DIR) {
  const files = readdirSync(dir)
    .filter((f) => f.endsWith(".json"))
    .sort();
  if (files.length === 0) throw new Error(`No statute corpus files in ${dir}`);
  const docs = files.map((f) => JSON.parse(readFileSync(path.join(dir, f), "utf8")));
  const hash = createHash("sha256");
  for (const f of files) hash.update(f).update("\0").update(readFileSync(path.join(dir, f)));
  const protocolHash = createHash("sha256").update(readFileSync(PROTOCOL)).digest("hex");
  return { docs, files, hash: hash.digest("hex"), protocolHash };
}

export function buildDocument(doc) {
  let line = 1;
  const blocks = doc.clauses.map((clause) => {
    const start = line;
    const end = start + (clause.text.match(/\n/g) || []).length;
    line = end + 2;
    return { ...clause, startLine: start, endLine: end };
  });
  return { text: blocks.map((b) => b.text).join("\n\n"), blocks };
}

function hitLines(finding) {
  const nums = (finding.lineNumbers || []).filter((n) => Number.isFinite(n));
  if (nums.length === 0) return null;
  return { start: Math.min(...nums), end: Math.max(...nums) };
}

function overlaps(finding, block) {
  const span = hitLines(finding);
  if (!span) return false;
  return span.start <= block.endLine && span.end >= block.startLine;
}

/** Lower-case, remove whitespace and unify separators so citations compare structurally. */
export function normKey(cite) {
  return String(cite || "")
    .toLowerCase()
    .replace(/\u00a7/g, "§")
    .replace(/[–—]/g, "-")
    .replace(/\s+/g, "")
    .replace(/\.$/, "");
}

/** The label cite must appear inside a finding cite at the same precision. */
export function citationCovers(findingCite, labelCite) {
  const f = normKey(findingCite);
  const l = normKey(labelCite);
  if (!f || !l) return false;
  if (f.includes(l)) return true;
  // Accept a comma-list expansion on the finding side, e.g. "lit. a, b" covers "lit. a".
  const parts = String(labelCite).split(",").map((p) => normKey(p)).filter(Boolean);
  return parts.length > 1 && parts.every((p) => f.includes(p));
}

export function evaluateCorpus(corpus) {
  const perFamily = new Map();
  const perDoc = [];
  const misses = [];
  const falsePositives = [];
  const duplicates = [];
  const pairs = [];
  const normAgreement = [];

  const bump = (family) => {
    if (!perFamily.has(family)) {
      perFamily.set(family, { family, traps: 0, exact: 0, any: 0, controls: 0, fp: 0 });
    }
    return perFamily.get(family);
  };

  for (const doc of corpus.docs) {
    const { text, blocks } = buildDocument(doc);
    const result = analyzeContract(text);
    const docStats = {
      id: doc.id,
      title: doc.title,
      domain: doc.domain,
      clauses: blocks.length,
      traps: 0,
      exact: 0,
      any: 0,
      controls: 0,
      fp: 0,
      duplicates: 0,
      pairs: 0,
    };

    for (const block of blocks) {
      const hits = result.findings.filter((f) => overlaps(f, block));
      const names = hits.map((f) => f.type);
      const bucket = bump(block.family);

      const seen = new Set();
      for (const name of names) {
        if (seen.has(name)) {
          docStats.duplicates += 1;
          duplicates.push({ doc: doc.id, clause: block.id, type: name, findings: names });
        }
        seen.add(name);
      }

      if (block.role === "trap") {
        bucket.traps += 1;
        docStats.traps += 1;
        const exactHits = hits.filter((f) => f.type === block.expectedType);
        if (exactHits.length > 0) {
          bucket.exact += 1;
          bucket.any += 1;
          docStats.exact += 1;
          docStats.any += 1;
          const cites = exactHits.map((f) => f.citation).filter(Boolean);
          const agreed = cites.find((c) => citationCovers(c, block.norm.cite));
          normAgreement.push({
            doc: doc.id,
            id: block.id,
            family: block.family,
            expectedType: block.expectedType,
            labelNorm: block.norm.cite,
            findingCitations: cites,
            status: agreed ? "agree" : "disagree",
          });
        } else if (names.length > 0) {
          bucket.any += 1;
          docStats.any += 1;
          misses.push({
            doc: doc.id,
            id: block.id,
            family: block.family,
            expectedType: block.expectedType,
            firedInstead: [...new Set(names)],
            text: block.text,
          });
          normAgreement.push({
            doc: doc.id,
            id: block.id,
            family: block.family,
            expectedType: block.expectedType,
            labelNorm: block.norm.cite,
            findingCitations: hits.map((f) => f.citation).filter(Boolean),
            status: "miss",
          });
        } else {
          misses.push({
            doc: doc.id,
            id: block.id,
            family: block.family,
            expectedType: block.expectedType,
            firedInstead: [],
            text: block.text,
          });
          normAgreement.push({
            doc: doc.id,
            id: block.id,
            family: block.family,
            expectedType: block.expectedType,
            labelNorm: block.norm.cite,
            findingCitations: [],
            status: "miss",
          });
        }
      } else {
        bucket.controls += 1;
        docStats.controls += 1;
        if (names.length > 0) {
          bucket.fp += 1;
          docStats.fp += 1;
          falsePositives.push({
            doc: doc.id,
            id: block.id,
            family: block.family,
            fired: [...new Set(names)],
            text: block.text,
          });
        }
      }

      const distinct = [...new Set(names)];
      if (distinct.length > 1) {
        docStats.pairs += 1;
        pairs.push({ doc: doc.id, clause: block.id, role: block.role, types: distinct });
      }
    }

    perDoc.push(docStats);
  }

  const families = [...perFamily.values()].sort((a, b) => a.family.localeCompare(b.family));
  const totals = perDoc.reduce(
    (acc, d) => {
      acc.traps += d.traps;
      acc.exact += d.exact;
      acc.any += d.any;
      acc.controls += d.controls;
      acc.fp += d.fp;
      acc.duplicates += d.duplicates;
      acc.pairs += d.pairs;
      return acc;
    },
    { traps: 0, exact: 0, any: 0, controls: 0, fp: 0, duplicates: 0, pairs: 0 }
  );

  return { perFamily: families, perDoc, totals, misses, falsePositives, duplicates, pairs, normAgreement };
}

function pct(n, d) {
  return d === 0 ? "–" : `${((100 * n) / d).toFixed(1)} %`;
}

export function formatMarkdown(title, corpus, ev) {
  const { totals } = ev;
  const lines = [];
  lines.push(`# ${title}`);
  lines.push("");
  lines.push(
    `Korpus: ${corpus.docs.length} Dokumente · ${totals.traps + totals.controls} Klauseln · SHA-256 \`${corpus.hash.slice(0, 16)}…\` · Protokoll \`${corpus.protocolHash.slice(0, 16)}…\``
  );
  lines.push("");
  lines.push(
    `**Gesamt:** Traps exact **${totals.exact}/${totals.traps}** (${pct(totals.exact, totals.traps)}) · any **${totals.any}/${totals.traps}** (${pct(totals.any, totals.traps)}) · Kontrollen **${totals.controls}**, FP **${totals.fp}** (${pct(totals.fp, totals.controls)}) · Duplikate **${totals.duplicates}** · Mehrfachbefunde **${totals.pairs}**`
  );
  lines.push("");
  lines.push("## Pro Dokument");
  lines.push("");
  lines.push("| Dokument | Klauseln | Traps | exact | any | Kontrollen | FP | Duplikate |");
  lines.push("|---|---:|---:|---:|---:|---:|---:|---:|");
  for (const d of ev.perDoc) {
    lines.push(
      `| ${d.id} — ${d.title} | ${d.clauses} | ${d.traps} | ${d.exact} | ${d.any} | ${d.controls} | ${d.fp} | ${d.duplicates} |`
    );
  }
  lines.push("");
  lines.push("## Pro Familie");
  lines.push("");
  lines.push("| Familie | Traps | exact | any | Kontrollen | FP |");
  lines.push("|---|---:|---:|---:|---:|---:|");
  for (const f of ev.perFamily) {
    lines.push(`| \`${f.family}\` | ${f.traps} | ${f.exact} | ${f.any} | ${f.controls} | ${f.fp} |`);
  }
  if (ev.misses.length) {
    lines.push("");
    lines.push(`## Fehlende Traps (${ev.misses.length})`);
    lines.push("");
    for (const m of ev.misses) {
      const instead = m.firedInstead.length ? `fälschlich ${m.firedInstead.join(", ")}` : "kein Treffer";
      lines.push(`- \`${m.id}\` (${m.family}, erwartet \`${m.expectedType}\`): ${instead}`);
    }
  }
  if (ev.falsePositives.length) {
    lines.push("");
    lines.push(`## False Positives (${ev.falsePositives.length})`);
    lines.push("");
    for (const fp of ev.falsePositives) {
      lines.push(`- \`${fp.id}\` (${fp.family}): ${fp.fired.join(", ")}`);
    }
  }
  if (ev.duplicates.length) {
    lines.push("");
    lines.push(`## Duplikate (${ev.duplicates.length})`);
    lines.push("");
    for (const d of ev.duplicates) {
      lines.push(`- \`${d.clause}\` (${d.doc}): \`${d.type}\` doppelt (${d.findings.join(", ")})`);
    }
  }
  const disagreements = ev.normAgreement.filter((n) => n.status === "disagree");
  lines.push("");
  lines.push(`Norm-Abgleich: **${ev.normAgreement.filter((n) => n.status === "agree").length}/${totals.exact}** übereinstimmend, **${disagreements.length}** abweichend, **${ev.normAgreement.filter((n) => n.status === "miss").length}** ohne Treffer (siehe docs/NORM_AGREEMENT.md).`);
  lines.push("");
  return lines.join("\n");
}

function writeOutputs(corpus, ev, prefix, title) {
  writeFileSync(
    path.join(HERE, `${prefix}.json`),
    `${JSON.stringify(
      {
        generatedBy: "benchmark/statute_corpus/runner.mjs",
        corpusHash: corpus.hash,
        protocolHash: corpus.protocolHash,
        documents: corpus.files,
        ...ev,
      },
      null,
      2
    )}\n`,
    "utf8"
  );
  writeFileSync(path.join(HERE, `${prefix}.md`), formatMarkdown(title, corpus, ev), "utf8");
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const freeze = process.argv.includes("--freeze");
  const force = process.argv.includes("--force");
  const corpus = loadCorpus();
  const ev = evaluateCorpus(corpus);
  writeOutputs(corpus, ev, "scorecard", "Statute-Anchored Scorecard (aktuell)");
  const { totals } = ev;
  console.log(
    `Statute corpus: docs=${corpus.docs.length} clauses=${totals.traps + totals.controls} traps=${totals.traps} exact=${totals.exact} (${pct(totals.exact, totals.traps)}) any=${totals.any} (${pct(totals.any, totals.traps)}) controls=${totals.controls} fp=${totals.fp} (${pct(totals.fp, totals.controls)}) duplicates=${totals.duplicates} pairs=${totals.pairs} normDisagree=${ev.normAgreement.filter((n) => n.status === "disagree").length} normMiss=${ev.normAgreement.filter((n) => n.status === "miss").length} hash=${corpus.hash.slice(0, 12)} protocol=${corpus.protocolHash.slice(0, 12)}`
  );
  if (freeze) {
    const baselinePath = path.join(HERE, "baseline_v1.json");
    if (existsSync(baselinePath) && !force) {
      console.error("baseline_v1.json exists — refusing to overwrite without --freeze --force");
      process.exit(1);
    }
    writeOutputs(corpus, ev, "baseline_v1", "Statute-Anchored Baseline v1 (eingefroren vor Fixes)");
    console.log(`Frozen baseline -> baseline_v1.json/md (hash ${corpus.hash.slice(0, 12)})`);
  }
}
