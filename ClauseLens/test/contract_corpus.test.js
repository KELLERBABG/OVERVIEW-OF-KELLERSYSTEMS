import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync, mkdtempSync, mkdirSync, copyFileSync, rmSync } from "node:fs";
import { spawnSync } from "node:child_process";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { loadCorpus, evaluateCorpus } from "../benchmark/contract_corpus/runner.mjs";
import { RULES } from "../src/analyze.js";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DIR = path.join(HERE, "..", "benchmark", "contract_corpus");

const corpus = loadCorpus();
const ev = evaluateCorpus(corpus);

test("contract corpus: Dokumente sind vollständig und im geforderten Umfang", () => {
  assert.equal(corpus.docs.length, 8);
  const clauses = corpus.docs.reduce((n, d) => n + d.clauses.length, 0);
  assert.equal(clauses, 139);
  for (const doc of corpus.docs) {
    assert.ok(doc.clauses.length >= 10 && doc.clauses.length <= 25, `${doc.id} hat ${doc.clauses.length} Klauseln`);
  }
  assert.ok(ev.totals.traps >= 80, "mindestens 80 Fallen");
  assert.ok(ev.totals.controls >= 40, "mindestens 40 Kontrollen");
});

test("contract corpus: jede Falle und jede Kontrolle ist annotiert und typisiert", () => {
  for (const doc of corpus.docs) {
    const families = new Set(doc.clauses.map((c) => c.family));
    assert.ok(families.size >= 5, `${doc.id} deckt zu wenige Familien ab`);
    for (const c of doc.clauses) {
      assert.ok(c.id && c.text && c.family, `${doc.id}: unvollständige Klausel`);
      if (c.role === "trap") {
        assert.ok(c.expectedType, `${c.id}: Falle ohne expectedType`);
        assert.ok(
          RULES.some((r) => r.type === c.expectedType),
          `${c.id}: expectedType ${c.expectedType} existiert nicht`
        );
      } else {
        assert.equal(c.role, "control", `${c.id}: unbekannte Rolle`);
        assert.equal(c.expectedType, undefined, `${c.id}: Kontrolle darf keinen Typ erwarten`);
      }
    }
  }
});

test("contract corpus: jede Falle trifft typ-exakt, jede Kontrolle bleibt still", () => {
  assert.equal(ev.totals.exact, ev.totals.traps);
  assert.equal(ev.totals.fp, 0);
  assert.equal(ev.totals.duplicates, 0);
});

test("contract corpus: Mehrfachbefunde sind abschließend whitelisted", () => {
  const allowed = new Set([
    "d1-10:written_form_trap+entire_agreement",
    "d2-02:liability+warranty_exclusion",
    "d3-02:liability+warranty_exclusion",
    "d4-04:arbitration_access_barrier+jurisdiction",
    "d4-05:data_grant+data_processing_deficit",
    "d5-01:unilateral_change+unilateral_instruction",
    "d5-05:excessive_survival+asymmetric_confidentiality",
    "d6-02:as_is_software_disclaimer+warranty_exclusion",
    "d6-06:service_suspension+insolvency_termination",
    "d7-04:setoff_restriction+asymmetric_termination",
    "d7-08:burden_of_proof+audit_log_manipulation",
    "d8-02:asymmetric_termination+price_escalation",
  ]);
  const actual = new Set(ev.pairs.map((p) => `${p.clause}:${p.types.join("+")}`));
  assert.deepEqual([...actual].sort(), [...allowed].sort());
});

test("blind suite runner scores an external suite in place and refuses an empty one", () => {
  // MASTER_PLAN M6 arms the enterprise pitch with an independently annotated
  // 100-contract blind suite. The runner must score that suite where the
  // annotator keeps it, write reports outside this checkout, and treat an empty
  // or misconfigured suite as an error instead of a vacuous 0/0 pass.
  const tmp = mkdtempSync(path.join(os.tmpdir(), "cl-blind-"));
  const contracts = path.join(tmp, "contracts");
  const labels = path.join(tmp, "labels");
  const out = path.join(tmp, "out");
  const empty = path.join(tmp, "empty");
  for (const dir of [contracts, labels, out, empty]) mkdirSync(dir);

  const suite = path.join(HERE, "..", "benchmark", "blind_real_agb");
  const [first] = readdirSync(path.join(suite, "contracts"))
    .filter((f) => f.endsWith(".txt"))
    .sort();
  const slug = first.replace(/\.txt$/, "");
  copyFileSync(path.join(suite, "contracts", first), path.join(contracts, first));
  copyFileSync(path.join(suite, "labels", slug + ".json"), path.join(labels, slug + ".json"));

  try {
    const run = spawnSync(process.execPath, [path.join(suite, "runner.mjs")], {
      cwd: path.join(HERE, ".."),
      encoding: "utf8",
      env: {
        ...process.env,
        CLAUSELENS_BLIND_CONTRACTS: contracts,
        CLAUSELENS_BLIND_LABELS: labels,
        CLAUSELENS_BLIND_OUT: out,
      },
    });
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stdout, /contracts=1\b/, `expected the external suite to be scored:\n${run.stdout}`);
    assert.ok(existsSync(path.join(out, "scorecard.json")), "scorecard.json must land in CLAUSELENS_BLIND_OUT");
    assert.ok(existsSync(path.join(out, "scorecard.md")), "scorecard.md must land in CLAUSELENS_BLIND_OUT");

    const emptyRun = spawnSync(process.execPath, [path.join(suite, "runner.mjs")], {
      cwd: path.join(HERE, ".."),
      encoding: "utf8",
      env: {
        ...process.env,
        CLAUSELENS_BLIND_CONTRACTS: empty,
        CLAUSELENS_BLIND_LABELS: labels,
        CLAUSELENS_BLIND_OUT: out,
      },
    });
    assert.notEqual(emptyRun.status, 0, "an empty suite must fail, not score 0/0");
    assert.match(emptyRun.stderr, /Blind suite is empty or missing/);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test("contract corpus: Baseline und Bericht sind vorhanden und einfrierbar", () => {
  for (const f of ["baseline_v1.json", "baseline_v1.md", "baseline.json", "scorecard.json"]) {
    assert.ok(existsSync(path.join(DIR, f)), `${f} fehlt`);
  }
  const frozen = JSON.parse(readFileSync(path.join(DIR, "baseline_v1.json"), "utf8"));
  assert.equal(frozen.totals.traps, 81);
  assert.equal(frozen.totals.fp, 10);
  assert.ok(frozen.corpusHash.startsWith("9538c9173e2c"), "eingefrorene Baseline wurde verändert");
});

test("contract corpus: Audit der Detektor-Herkunft ist grün", () => {
  const auditPath = path.join(HERE, "..", "docs", "audit_provenance.json");
  assert.ok(existsSync(auditPath), "Audit-Ausgabe fehlt — node tools/audit_provenance.mjs");
  const audit = JSON.parse(readFileSync(auditPath, "utf8"));
  assert.equal(audit.pass, true);
  assert.equal(audit.decisive, 0);
});
