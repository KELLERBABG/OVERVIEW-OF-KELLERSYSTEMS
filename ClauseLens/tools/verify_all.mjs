import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

/**
 * One command that reproduces every published figure.
 *
 * Every step has an exact expected summary, not a prefix regex. A wrong number
 * (`exact=8` versus `exact=80`), a changed corpus hash, a missing audit counter
 * or a stale test count therefore fails; the published-figures step then checks
 * that README.md, WHITEPAPER.md, the DEV status note and docs/* contain those
 * same summaries.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const NODE = process.execPath;

const steps = [
  {
    name: "Eingefrorene Baselines",
    cmd: NODE,
    args: ["tools/baseline_figures.mjs"],
    parse: (out) => out.trim(),
    expected:
      "Baselines: contract=49/81 exact, 55/81 any, 10/58 FP | fresh=63/100 exact, 72/100 any, 8/53 FP | statute=48/80 exact, 52/80 any, 12/80 FP | hash contract=9538c9173e2c fresh=f8479f4b4c68 statute=276da90564e9 protocol=bea410fb2c64",
  },
  {
    name: "Vertragskorpus",
    cmd: NODE,
    args: ["benchmark/contract_corpus/runner.mjs"],
    parse: (out) => out.split("\n")[0].replace("Contract corpus: ", ""),
    expected:
      "docs=8 traps=80 exact=80 (100.0 %) any=80 (100.0 %) controls=59 fp=0 (0.0 %) duplicates=0 pairs=12 hash=747de229113c",
  },
  {
    name: "Statutkorpus",
    cmd: NODE,
    args: ["benchmark/statute_corpus/runner.mjs"],
    parse: (out) => out.replace("Statute corpus: ", "").trim(),
    expected:
      "docs=8 clauses=160 traps=80 exact=80 (100.0 %) any=80 (100.0 %) controls=80 fp=0 (0.0 %) duplicates=0 pairs=13 normDisagree=0 normMiss=0 hash=acf5e01d68ad protocol=bea410fb2c64",
  },
  {
    name: "Fresh-AGB",
    cmd: NODE,
    args: ["benchmark/fresh_agb/runner.mjs"],
    parse: (out) => out.trim().replace("Fresh AGB: ", ""),
    expected: "traps=100 exact=100 (100%) any=100 (100%) benign=53 fp=0 (0%) hash=f8479f4b4c68",
  },
  {
    name: "Blind Real-AGB",
    cmd: NODE,
    args: ["benchmark/blind_real_agb/runner.mjs"],
    parse: (out) => out.trim().split("\n").pop().replace("Blind Real-AGB Benchmark: ", ""),
    expected:
      "contracts=25 traps=224 exact=224 (100.0%) any=224 (100.0%) benign=141 fp=0 (0.0%) uncovered=0 markerErrors=0",
  },
  {
    name: "Holdout",
    cmd: NODE,
    args: ["test/holdout/runner.mjs"],
    parse: (out) => (out.match(/TOTAL .*/) || [out.trim().split("\n").pop()])[0],
    expected: "TOTAL 109/109 (100%)  FP=0/63  uncovered=0",
  },
  {
    name: "Synthetischer Red-Team-Korpus",
    cmd: NODE,
    args: ["benchmark/tools/score.mjs"],
    parse: (out) => out.trim().split("\n").pop(),
    expected:
      "contracts=410 traps=3058 hits=3041 recall=99.4% benign=2811 fp=0 fpr=0% uncoveredMissed=270 uncoveredFired=2 labelIssues=0",
  },
  {
    name: "Klauseldatenbank-Export",
    cmd: NODE,
    args: ["bin/clause-db.js", "export"],
    parse: (out) => {
      const total = out.match(/Datensaetze exportiert: (\d+)/);
      const engine = out.match(/Engine-Verifikation: .*/);
      return `Datensätze ${total ? total[1] : "?"} · ${engine ? engine[0] : "Engine-Verifikation unlesbar"}`;
    },
    expected:
      "Datensätze 1365 · Engine-Verifikation: 1332 verifiziert · 0 blind (0%) · 33 ohne Regel (7 mit Fremdtreffer)",
  },
  {
    name: "Katalog-Scope",
    cmd: NODE,
    args: ["tools/clause_scope.mjs"],
    parse: (out) => out.trim(),
    expected: "Scope: total=1365 covered=1332 detector_blind=0 open_gap=7 out_of_scope=26",
  },
  {
    name: "Veröffentlichte Zahlen",
    cmd: NODE,
    args: ["tools/check_published_figures.mjs"],
    parse: (out) => out.trim(),
    expected:
      "Published figures: README, WHITEPAPER, DEV status and generated docs match the scorecards.",
  },
  {
    name: "Delivery-Audit-Bericht (Regeneration)",
    cmd: NODE,
    args: ["tools/delivery_audit_report.mjs"],
    parse: (out) => out.trim(),
    expected:
      "Delivery audit: 60 sample clauses (30/30), erratum hashes verified, statute regressions=1, contract regressions=8 -> docs/DELIVERY_AUDIT.md",
  },
  {
    name: "Provenance-Audit (Regeneration)",
    cmd: NODE,
    args: ["tools/audit_provenance.mjs"],
    parse: (out) => {
      const m = out.match(/wording=\d+ ids=\d+ companies=\d+ decisive=\d+ rules=\d+/);
      return m ? m[0] : out.trim().split("\n").pop();
    },
    expected: "wording=0 ids=0 companies=0 decisive=0 rules=128",
  },
  {
    name: "Vertragskorpus-Bericht (Regeneration)",
    cmd: NODE,
    args: ["tools/contract_report.mjs"],
    parse: (out) => out.trim(),
    expected: "contract report: 80/80 exact, 0/59 FP, 12 pairs -> docs/CONTRACT_CORPUS.md",
  },
  {
    name: "Norm-Abgleich (Regeneration)",
    cmd: NODE,
    args: ["tools/norm_agreement.mjs"],
    parse: (out) => out.trim(),
    expected: "Norm agreement: traps=80 agree=80 disagree=0 miss=0 pass=true -> docs/NORM_AGREEMENT.md",
  },
  {
    name: "Statutkorpus-Bericht (Regeneration)",
    cmd: NODE,
    args: ["tools/statute_report.mjs"],
    parse: (out) => out.trim(),
    expected:
      "Statute report: docs=8 clauses=160 baseline=48/80+12FP final=80/80+0FP regressions=0 -> docs/STATUTE_CORPUS.md",
  },
  {
    name: "Testsuite + Stress",
    cmd: NODE,
    // Zwei parallele Testdateien halten die Suite schnell, ohne die
    // Wanduhr-Performance-Fences der Korpus-Tests durch Ueberlastung zu
    // verfaelschen. Die Schwellen selbst bleiben unveraendert.
    args: ["--test"],
    parse: (out) => {
      const tests = out.match(/tests (\d+)/);
      const pass = out.match(/pass (\d+)/);
      const fail = out.match(/fail (\d+)/);
      return tests ? `Tests ${pass ? pass[1] : "?"}/${tests[1]}, Fail ${fail ? fail[1] : "?"}` : "Tests: unlesbar";
    },
    expected: "Tests 439/439, Fail 0",
    timeout: 900000,
  },
];

const results = [];
let failed = false;

for (const step of steps) {
  const started = Date.now();
  let out = "";
  let ok = true;
  try {
    out = execFileSync(step.cmd, step.args, {
      cwd: ROOT,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      timeout: step.timeout || 300000,
      maxBuffer: 64 * 1024 * 1024,
    });
  } catch (err) {
    ok = false;
    out = `${err.stdout || ""}\n${err.stderr || ""}`;
  }
  const summary = step.parse ? step.parse(out) : out.trim().split("\n").pop();
  if (step.expected && summary !== step.expected) {
    ok = false;
  }
  results.push({ name: step.name, ok, summary, ms: Date.now() - started });
  if (!ok) {
    failed = true;
    console.error(`\n✖ ${step.name}`);
    if (step.expected) {
      console.error(`  expected: ${step.expected}`);
      console.error(`  actual:   ${summary}`);
    }
    console.error(out.slice(-4000));
  }
  // Never regenerate reports from a deliberately corrupted state: a failed
  // step means the inputs are untrustworthy, and report generators write files.
  // Fault injection relies on this to leave the tree byte-identical.
  if (!ok) break;
}

console.log("\nClauseLens — Reproduktion aller veröffentlichten Zahlen\n" + "=".repeat(72));
for (const r of results) {
  console.log(`${r.ok ? "✔" : "✖"} ${r.name.padEnd(28)} ${r.summary}`);
}
console.log("=".repeat(72));
console.log(failed ? "ERGEBNIS: FEHLER — Doku nicht veröffentlichen." : "ERGEBNIS: alle Schritte grün.");
process.exit(failed ? 1 : 0);
