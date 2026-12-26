import {
  existsSync,
  mkdirSync,
  readFileSync,
  renameSync,
  rmSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { loadDatabase } from "../src/clausedb.js";

/**
 * Negative-control audit for tools/verify_all.mjs.
 *
 * Each case mutates exactly one published value, one expected value, one
 * document figure, the frozen baseline, or one norm label/finding, runs the real
 * verifier, requires a non-zero exit, and restores the file byte-for-byte.
 *
 * A mutation is journaled before it is written. If the process is killed with
 * SIGKILL while a mutation is active (where no `finally` block can run), the
 * next invocation restores the journaled bytes and fails if they do not match.
 * Normal SIGINT/SIGTERM and process exit also restore immediately.
 *
 * All six deviation classes run by default:
 *   1. expected value in the verifier
 *   2. wrong number in a published document
 *   3. deleted frozen baseline
 *   4. re-hashed corpus
 *   5. perturbed label norm
 *   6. perturbed finding norm
 * Use `--no-extras` for a faster numeric-only batch.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const NODE = process.execPath;
const JOURNAL_DIR = path.join(ROOT, ".fault-injection");
const JOURNAL = path.join(JOURNAL_DIR, "active.json");
const JOURNAL_TMP = path.join(JOURNAL_DIR, "active.json.tmp");

const cases = [
  // Expected-value mutations inside the verifier itself.
  ["statute exact", "tools/verify_all.mjs", "traps=80 exact=80 (100.0 %) any=80 (100.0 %) controls=80", "traps=80 exact=81 (100.0 %) any=80 (100.0 %) controls=80"],
  ["contract FP", "tools/verify_all.mjs", "controls=59 fp=0 (0.0 %) duplicates=0 pairs=12", "controls=59 fp=1 (0.0 %) duplicates=0 pairs=12"],
  ["fresh exact", "tools/verify_all.mjs", "traps=100 exact=100 (100%) any=100 (100%) benign=53", "traps=100 exact=99 (100%) any=100 (100%) benign=53"],
  ["blind FP", "tools/verify_all.mjs", "benign=141 fp=0 (0.0%) uncovered=0", "benign=141 fp=1 (0.0%) uncovered=0"],
  ["holdout exact", "tools/verify_all.mjs", "TOTAL 109/109 (100%)  FP=0/63", "TOTAL 108/109 (100%)  FP=0/63"],
  ["synthetic hits", "tools/verify_all.mjs", "traps=3058 hits=3041 recall=99.4%", "traps=3058 hits=3040 recall=99.4%"],
  ["clause DB count", "tools/verify_all.mjs", "Datensätze 1365 · Engine-Verifikation: 1175", "Datensätze 1364 · Engine-Verifikation: 1174"],
  ["test count", "tools/verify_all.mjs", "expected: \"Tests 357/357, Fail 0\"", "expected: \"Tests 356/357, Fail 0\""],
  ["audit counter", "tools/verify_all.mjs", "wording=0 ids=0 companies=0 decisive=0 rules=111", "wording=0 ids=0 companies=0 decisive=1 rules=111"],
  ["norm agreement", "tools/verify_all.mjs", "traps=80 agree=80 disagree=0 miss=0 pass=true", "traps=80 agree=79 disagree=0 miss=0 pass=true"],
  ["baseline contract", "tools/verify_all.mjs", "contract=49/81 exact, 55/81 any, 10/58 FP", "contract=48/81 exact, 55/81 any, 10/58 FP"],

  // Published figures in documents.
  ["README contract FP", "README.md", "0 / 59 (0,0 %)", "0 / 58 (0,0 %)"],
  ["README baseline", "README.md", "49/81 exact, 10/58 FP", "48/81 exact, 10/58 FP"],
  ["WHITEPAPER statute FP", "docs/WHITEPAPER.md", "**0 / 80** false positives", "**0 / 79** false positives"],
  ["WHITEPAPER synthetic", "docs/WHITEPAPER.md", "3,041 / 3,058", "3,040 / 3,058"],
  ["DEV test count", "DEV/TURN7_STATUTE_CORPUS.md", "**357 / 357**, 0 Fehler", "**356 / 357**, 0 Fehler"],
  ["statute report final", "docs/STATUTE_CORPUS.md", "| Final result | exact **80/80**", "| Final result | exact **79/80**"],
  ["norm report count", "docs/NORM_AGREEMENT.md", "- Agreement: **80/80**", "- Agreement: **79/80**"],
  ["audit report counter", "docs/AUDIT_PROVENANCE.md", "| **Decisive violations** | **0** |", "| **Decisive violations** | **1** |"],
  ["legal sample correction count", "docs/LEGAL_SAMPLE_AUDIT.md", "**5 clauses needed correction**", "**4 clauses needed correction**"],
  ["contract report final", "docs/CONTRACT_CORPUS.md", "- Traps exact **80/80**", "- Traps exact **79/80**"],
  ["statute family row", "docs/STATUTE_CORPUS.md", "| `setoff_restriction` | 8 | 8/8 | 8/8 | 8/8 | 8/8 | 0/8 | 0/8 |", "| `setoff_restriction` | 8 | 8/8 | 7/8 | 8/8 | 8/8 | 0/8 | 0/8 |"],
  ["contract family row", "docs/CONTRACT_CORPUS.md", "| `liability` | 7 | 4/7 | 7/7 | 0/6 | 0/6 |", "| `liability` | 7 | 4/7 | 6/7 | 0/6 | 0/6 |"],
  ["delivery audit sample", "docs/DELIVERY_AUDIT.md", "60 clauses (30 traps / 30 controls)", "59 clauses (30 traps / 29 controls)"],
  ["audit wording counter", "tools/verify_all.mjs", "wording=0 ids=0 companies=0 decisive=0 rules=111", "wording=1 ids=0 companies=0 decisive=0 rules=111"],
  ["norm disagreement counter", "tools/verify_all.mjs", "traps=80 agree=80 disagree=0 miss=0 pass=true", "traps=80 agree=80 disagree=1 miss=0 pass=true"],
  ["holdout FP", "tools/verify_all.mjs", "FP=0/63  uncovered=0", "FP=1/63  uncovered=0"],
  ["contract any", "tools/verify_all.mjs", "exact=80 (100.0 %) any=80 (100.0 %) controls=59", "exact=80 (100.0 %) any=79 (100.0 %) controls=59"],
];

const positional = process.argv.slice(2).filter((a) => !a.startsWith("--"));
const start = Number(positional[0] || 0);
const end = Number(positional[1] || cases.length);
const selected = cases.slice(start, end);
const runExtras = !process.argv.includes("--no-extras");
const runInterruptionSelfTest = process.argv.includes("--interrupt-selftest");

function sha(buf) {
  return createHash("sha256").update(buf).digest("hex");
}

function rel(file) {
  return path.relative(ROOT, file).replaceAll("\\", "/");
}

function writeJournal(entry) {
  mkdirSync(JOURNAL_DIR, { recursive: true });
  writeFileSync(JOURNAL_TMP, JSON.stringify(entry), "utf8");
  renameSync(JOURNAL_TMP, JOURNAL);
}

function sleepSync(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

// Windows antivirus/indexers can hold a just-read file open for a few
// milliseconds. A byte-for-byte restore must survive that, not abandon the
// journal on the first `UNKNOWN`/`EBUSY`/`EPERM` open.
function writeFileRetry(full, data) {
  let last;
  for (let i = 0; i < 20; i++) {
    try {
      writeFileSync(full, data);
      return;
    } catch (err) {
      last = err;
      if (!["UNKNOWN", "EBUSY", "EPERM", "EACCES"].includes(err.code)) throw err;
      sleepSync(100);
    }
  }
  throw last;
}

function unlinkRetry(full) {
  let last;
  for (let i = 0; i < 20; i++) {
    try {
      unlinkSync(full);
      return;
    } catch (err) {
      last = err;
      if (!["UNKNOWN", "EBUSY", "EPERM", "EACCES"].includes(err.code)) throw err;
      sleepSync(100);
    }
  }
  throw last;
}

function restoreEntry(entry) {
  const full = path.join(ROOT, entry.file);
  if (entry.kind === "rename") {
    const hidden = path.join(ROOT, entry.hidden);
    if (existsSync(hidden)) unlinkRetry(hidden);
    if (!existsSync(full)) writeFileRetry(full, Buffer.from(entry.data, "base64"));
  } else {
    writeFileRetry(full, Buffer.from(entry.data, "base64"));
  }
  const got = sha(readFileSync(full));
  if (got !== entry.sha) {
    throw new Error(
      `journal restore of ${entry.file} failed: expected ${entry.sha}, got ${got}; journal kept at ${rel(JOURNAL)}`
    );
  }
}

function recoverInterruptedMutation() {
  if (!existsSync(JOURNAL)) {
    if (existsSync(JOURNAL_TMP)) rmSync(JOURNAL_TMP, { force: true });
    return null;
  }
  const entry = JSON.parse(readFileSync(JOURNAL, "utf8"));
  restoreEntry(entry);
  rmSync(JOURNAL, { force: true });
  rmSync(JOURNAL_DIR, { recursive: true, force: true });
  console.log(
    `↺ recovered interrupted ${entry.label}: ${entry.file} restored byte-for-byte (${entry.sha.slice(0, 12)})`
  );
  return entry;
}

let active = null;

function beginMutation(label, file, { kind = "write", hidden = null } = {}) {
  const full = path.join(ROOT, file);
  const original = readFileSync(full);
  const entry = {
    label,
    file,
    kind,
    hidden,
    sha: sha(original),
    data: original.toString("base64"),
  };
  writeJournal(entry);
  active = entry;
  return original;
}

function finishMutation(entry, original) {
  restoreEntry(entry);
  rmSync(JOURNAL_DIR, { recursive: true, force: true });
  active = null;
  return sha(readFileSync(path.join(ROOT, entry.file))) === sha(original);
}

function emergencyRestore(signal) {
  if (!active) return;
  try {
    restoreEntry(active);
    rmSync(JOURNAL_DIR, { recursive: true, force: true });
    active = null;
    console.error(`\n↺ ${signal}: restored interrupted mutation before exit.`);
  } catch (err) {
    console.error(`\n✖ ${signal}: could not restore mutation; journal retained: ${err.message}`);
  }
}

process.on("SIGINT", () => {
  emergencyRestore("SIGINT");
  process.exit(130);
});
process.on("SIGTERM", () => {
  emergencyRestore("SIGTERM");
  process.exit(143);
});
process.on("exit", () => emergencyRestore("exit"));

function runVerifier() {
  const r = spawnSync(NODE, ["tools/verify_all.mjs"], {
    cwd: ROOT,
    encoding: "utf8",
    timeout: 900000,
    maxBuffer: 64 * 1024 * 1024,
  });
  return { status: r.status, out: `${r.stdout || ""}\n${r.stderr || ""}` };
}

function runNormAudit(flag) {
  return spawnSync(NODE, ["tools/norm_agreement.mjs", flag], {
    cwd: ROOT,
    encoding: "utf8",
    timeout: 120000,
  });
}

function runMutationCase(name, file, find, replace) {
  const full = path.join(ROOT, file);
  const original = readFileSync(full);
  const text = original.toString("utf8");
  if (!text.includes(find)) {
    console.error(`✖ ${name}: mutation target not found in ${file}`);
    return 1;
  }
  let failures = 0;
  beginMutation(name, file);
  const entry = active;
  try {
    writeFileSync(full, text.replace(find, replace), "utf8");
    if (process.env.FAULT_INJECTION_PAUSE_AFTER_MUTATION) {
      console.log(`⏸ ${name}: mutation active; waiting for SIGKILL test`);
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 600000);
    }
    const r = runVerifier();
    if (r.status === 0) {
      console.error(`✖ ${name}: verifier still exited 0 — fence is decorative`);
      failures++;
    } else {
      console.log(`✔ ${name}: verifier exited ${r.status}`);
    }
  } finally {
    if (!finishMutation(entry, original)) {
      console.error(`✖ ${name}: ${file} was not restored byte-for-byte`);
      failures++;
    }
  }
  return failures;
}

function runStructuralCases() {
  let failures = 0;

  // 3. Missing frozen baseline.
  {
    const name = "deleted baseline";
    const file = "benchmark/statute_corpus/baseline_v1.json";
    const full = path.join(ROOT, file);
    const hidden = "benchmark/statute_corpus/.baseline_v1.json.fault-injection";
    const original = beginMutation(name, file, { kind: "rename", hidden });
    try {
      renameSync(full, path.join(ROOT, hidden));
      const r = runVerifier();
      if (r.status === 0) {
        console.error(`✖ ${name}: verifier still exited 0`);
        failures++;
      } else {
        console.log(`✔ ${name}: verifier exited ${r.status}`);
      }
    } finally {
      if (!finishMutation({ ...active, kind: "rename", hidden }, original)) {
        console.error(`✖ ${name}: baseline was not restored byte-for-byte`);
        failures++;
      }
    }
  }

  // 4. Re-hashed corpus (append one space; restore exactly).
  {
    const name = "re-hashed corpus";
    const file = "benchmark/statute_corpus/corpus/doc-05.json";
    const full = path.join(ROOT, file);
    const original = beginMutation(name, file);
    try {
      writeFileSync(full, `${original.toString("utf8")} `, "utf8");
      const r = runVerifier();
      if (r.status === 0) {
        console.error(`✖ ${name}: verifier still exited 0`);
        failures++;
      } else {
        console.log(`✔ ${name}: verifier exited ${r.status}`);
      }
    } finally {
      if (!finishMutation(active, original)) {
        console.error(`✖ ${name}: ${file} was not restored byte-for-byte`);
        failures++;
      }
    }
  }

  // 5 and 6. Label and finding perturbations of the norm audit.
  for (const [name, flag] of [
    ["label norm perturbation", "--perturb-label"],
    ["finding norm perturbation", "--perturb-finding"],
  ]) {
    const r = runNormAudit(flag);
    if (r.status === 0) {
      console.error(`✖ ${name}: norm audit still exited 0`);
      failures++;
    } else {
      console.log(`✔ ${name}: norm audit exited ${r.status}`);
    }
  }

  // 7. Mapping mutations: a newly mapped record must stop verifying when its
  // detector is replaced by an unrelated one that does not fire on this text.
  for (const id of [
    "wkg-verjaehrung-hemmung-ausgeschlossen",
    "isb-021",
    "hvf-005",
    "lsd-021",
    "hvf-003",
    "kms-014",
    "nodet-031",
    "isb-023",
    "wkg-gefahruebergang-vorverlegt",
    "b2c2-025",
    "ges-008",
    "agbb2b-070",
  ]) {
    const record = loadDatabase().records.find((item) => item.id === id);
    const file = `data/clauses/${record.slice}`;
    const full = path.join(ROOT, file);
    const original = readFileSync(full);
    const lines = original.toString("utf8").split("\n");
    const index = lines.findIndex((line) => line.includes(`"id":"${id}"`));
    lines[index] = lines[index].replace(
      `"detector":"${record.detector}"`,
      '"detector":"liability"'
    );
    beginMutation(`new mapping ${id}`, file);
    try {
      writeFileSync(full, lines.join("\n"), "utf8");
      const r = runVerifier();
      if (r.status === 0) {
        console.error(`✖ new mapping ${id}: verifier still exited 0`);
        failures++;
      } else {
        console.log(`✔ new mapping ${id}: verifier exited ${r.status}`);
      }
    } finally {
      if (!finishMutation(active, original)) {
        console.error(`✖ new mapping ${id}: ${file} was not restored byte-for-byte`);
        failures++;
      }
    }
  }

  return failures;
}

async function interruptionSelfTest() {
  console.log("Interruption test: starting a child, SIGKILL during an active mutation.");
  const before = sha(readFileSync(path.join(ROOT, cases[0][1])));
  const child = spawn(
    NODE,
    ["tools/fault_injection_audit.mjs", "--no-extras", "0", "1"],
    {
      cwd: ROOT,
      env: { ...process.env, FAULT_INJECTION_PAUSE_AFTER_MUTATION: "1" },
      stdio: ["ignore", "pipe", "pipe"],
    }
  );
  let out = "";
  child.stdout.on("data", (d) => (out += d.toString()));
  child.stderr.on("data", (d) => (out += d.toString()));

  const deadline = Date.now() + 60000;
  while (!existsSync(JOURNAL) && Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  if (!existsSync(JOURNAL)) {
    child.kill("SIGKILL");
    console.error(`✖ interruption test: child never journaled a mutation\n${out}`);
    process.exit(1);
  }
  const mutated = sha(readFileSync(path.join(ROOT, cases[0][1])));
  child.kill("SIGKILL");
  await new Promise((resolve) => child.on("exit", resolve));
  if (mutated === before) {
    console.error("✖ interruption test: file was not mutated before the kill");
    process.exit(1);
  }
  if (!existsSync(JOURNAL)) {
    console.error("✖ interruption test: SIGKILL removed the journal");
    process.exit(1);
  }
  recoverInterruptedMutation();
  const after = sha(readFileSync(path.join(ROOT, cases[0][1])));
  if (after !== before) {
    console.error("✖ interruption test: recovery was not byte-identical");
    process.exit(1);
  }
  if (existsSync(JOURNAL)) {
    console.error("✖ interruption test: journal still present after recovery");
    process.exit(1);
  }
  const rerun = spawnSync(NODE, ["tools/fault_injection_audit.mjs", "--no-extras", "0", "1"], {
    cwd: ROOT,
    encoding: "utf8",
  });
  if (rerun.status !== 0) {
    console.error(`✖ interruption test: rerun failed\n${rerun.stdout}\n${rerun.stderr}`);
    process.exit(1);
  }
  console.log("✔ interruption test: SIGKILL left a journal, next run restored the file byte-for-byte, and the case still failed the verifier.");
}

if (runInterruptionSelfTest) {
  recoverInterruptedMutation();
  await interruptionSelfTest();
  process.exit(0);
}

recoverInterruptedMutation();

// A failed verifier can still run a corpus runner before it notices the
// mutation, and that runner writes its scorecard. Snapshot every generated
// output so a rejected deviation cannot leave a stale scorecard or report.
const generated = [
  "benchmark/contract_corpus/scorecard.json",
  "benchmark/contract_corpus/scorecard.md",
  "benchmark/statute_corpus/scorecard.json",
  "benchmark/statute_corpus/scorecard.md",
  "benchmark/fresh_agb/scorecard.json",
  "benchmark/fresh_agb/scorecard.md",
  "benchmark/blind_real_agb/scorecard.json",
  "benchmark/blind_real_agb/scorecard.md",
  "benchmark/reports/scorecard.json",
  "benchmark/reports/scorecard.md",
  "test/holdout/scorecard.md",
  "test/stress/report.json",
  "test/stress/report.md",
  "docs/CONTRACT_CORPUS.md",
  "docs/STATUTE_CORPUS.md",
  "docs/NORM_AGREEMENT.md",
  "docs/norm_agreement.json",
  "docs/AUDIT_PROVENANCE.md",
  "docs/audit_provenance.json",
  "docs/DELIVERY_AUDIT.md",
  "data/export/clauses.csv",
  "data/export/clauses.json",
  "data/export/clauses.jsonl",
  "data/export/coverage.json",
  "data/export/coverage.md",
  "data/export/scope.json",
  "docs/CLAUSE_SCOPE.md",
];
const generatedBefore = new Map(
  generated.map((f) => [f, readFileSync(path.join(ROOT, f))])
);
const watched = new Set([
  ...cases.map((c) => c[1]),
  "benchmark/statute_corpus/baseline_v1.json",
  "benchmark/statute_corpus/corpus/doc-05.json",
  ...generated,
]);
const watchedBefore = new Map(
  [...watched].map((f) => [f, sha(readFileSync(path.join(ROOT, f)))])
);

let failures = 0;
for (const [name, file, find, replace] of selected) {
  failures += runMutationCase(name, file, find, replace);
}
if (runExtras) {
  failures += runStructuralCases();
}

let repairedOutputs = 0;
for (const [file, original] of generatedBefore) {
  const full = path.join(ROOT, file);
  if (!existsSync(full) || sha(readFileSync(full)) !== sha(original)) {
    writeFileSync(full, original);
    repairedOutputs++;
  }
}
if (repairedOutputs) {
  console.log(`↺ restored ${repairedOutputs} generated output(s) written during a failed run`);
}

for (const [file, hash] of watchedBefore) {
  const now = sha(readFileSync(path.join(ROOT, file)));
  if (now !== hash) {
    console.error(`✖ ${file}: changed across the audit (${hash} -> ${now})`);
    failures++;
  }
}
if (existsSync(JOURNAL) || existsSync(JOURNAL_TMP)) {
  console.error("✖ fault-injection journal left behind");
  failures++;
}

if (failures) {
  console.error(`\nFault-injection audit: ${failures} fence(s) failed.`);
  process.exit(1);
}
console.log(
  `\nFault-injection audit: ${selected.length + (runExtras ? 7 : 0)} deviations, every one rejected; watched tree byte-identical.`
);
