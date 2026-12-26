import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { loadCorpus, evaluateCorpus, citationCovers } from "../benchmark/statute_corpus/runner.mjs";
import { analyzeContract, RULES } from "../src/analyze.js";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const DIR = path.join(ROOT, "benchmark", "statute_corpus");

const corpus = loadCorpus();
const ev = evaluateCorpus(corpus);
const baseline = JSON.parse(readFileSync(path.join(DIR, "baseline_v1.json"), "utf8"));
const scorecard = JSON.parse(readFileSync(path.join(DIR, "scorecard.json"), "utf8"));
const erratum = JSON.parse(readFileSync(path.join(DIR, "erratum_v1.json"), "utf8"));

const norm = (text) =>
  String(text)
    .toLowerCase()
    .replace(/[^a-zäöüß0-9]+/g, " ")
    .trim();

test("statute corpus: 8 complete documents, 160 clauses, 80 traps / 80 controls, 20 families", () => {
  assert.equal(corpus.docs.length, 8);
  const clauses = corpus.docs.reduce((n, d) => n + d.clauses.length, 0);
  assert.equal(clauses, 160);
  assert.equal(ev.totals.traps, 80);
  assert.equal(ev.totals.controls, 80);
  assert.equal(ev.perFamily.length, 20);
  for (const doc of corpus.docs) {
    assert.equal(doc.clauses.length, 20, `${doc.id} must be a complete 20-clause document`);
    const families = new Set(doc.clauses.map((c) => c.family));
    assert.equal(families.size, 5, `${doc.id} must cover five families`);
    for (const family of families) {
      const roles = new Set(doc.clauses.filter((c) => c.family === family).map((c) => c.role));
      assert.ok(roles.has("trap") && roles.has("control"), `${doc.id}/${family}: trap and lawful twin required`);
    }
  }
});

test("statute corpus: every clause is anchored in a norm with verbatim text, source and reason", () => {
  const citeRe = /§\s*\d+|Art\.\s*\d+/;
  for (const doc of corpus.docs) {
    for (const c of doc.clauses) {
      assert.ok(c.norm, `${c.id}: missing norm`);
      assert.match(c.norm.cite, citeRe, `${c.id}: citation lacks paragraph/article`);

      assert.ok(c.norm.text && c.norm.text.length >= 40, `${c.id}: verbatim norm text missing`);
      assert.ok(/^https?:\/\//.test(c.norm.source), `${c.id}: official source URL missing`);
      assert.ok(c.reason && c.reason.length >= 20, `${c.id}: one-line legal reason missing`);
      if (c.role === "trap") {
        assert.ok(c.expectedType, `${c.id}: trap without expectedType`);
        assert.ok(RULES.some((r) => r.type === c.expectedType), `${c.id}: unknown detector type`);
      } else {
        assert.equal(c.role, "control");
        // Controls may name the family's type for orientation; they must never be
        // scored as traps and any finding on them is counted as a false positive.
        if (c.expectedType) assert.equal(c.expectedType, c.family, `${c.id}: control type must match its family`);
      }
    }
  }
});

test("statute corpus: frozen baseline is untouched and the erratum is the only post-freeze change", () => {
  assert.equal(baseline.protocolHash, corpus.protocolHash);
  assert.ok(baseline.corpusHash.startsWith("276da90564e9"), "frozen baseline hash was rewritten");
  assert.ok(baseline.protocolHash.startsWith("bea410fb2c64"), "protocol changed after freeze");
  assert.equal(baseline.totals.traps, 80);
  assert.equal(baseline.totals.exact, 48);
  assert.equal(baseline.totals.fp, 12);
  assert.equal(baseline.totals.controls, 80);
  assert.equal(baseline.totals.duplicates, 0);
  assert.equal(baseline.misses.length, 32);
  assert.notEqual(baseline.corpusHash, corpus.hash, "corrected corpus must be a post-freeze change");
  assert.equal(erratum.baselineCorpusHash, baseline.corpusHash);
  assert.equal(erratum.correctedCorpusHash, corpus.hash);
  assert.equal(erratum.protocolHash, baseline.protocolHash);
  assert.equal(scorecard.corpusHash, corpus.hash);
  const ids = new Set(erratum.entries.map((e) => e.clauseId));
  for (const id of ["d05-price-t1", "d05-price-t2", "d05-price-c1", "d05-price-c2", "d04-burden-t1"]) {
    assert.ok(ids.has(id), `${id}: erratum entry missing`);
  }
});

test("statute corpus: all traps exact, zero false positives, no duplicates, no regression", () => {
  assert.equal(ev.totals.exact, 80);
  assert.equal(ev.totals.any, 80);
  assert.equal(ev.totals.fp, 0);
  assert.equal(ev.totals.duplicates, 0);
  for (const f of ev.perFamily) {
    const b = baseline.perFamily.find((x) => x.family === f.family);
    assert.ok(f.exact >= b.exact, `${f.family}: exact regressed`);
    assert.ok(f.fp <= b.fp, `${f.family}: FP regressed`);
  }
});

test("statute corpus: every scored trap's finding names the label norm at the same precision", () => {
  const report = JSON.parse(readFileSync(path.join(ROOT, "docs", "norm_agreement.json"), "utf8"));
  assert.equal(report.pass, true);
  assert.equal(report.totals.traps, 80);
  assert.equal(report.totals.agree, 80);
  assert.equal(report.totals.disagree, 0);
  assert.equal(report.totals.miss, 0);
  assert.equal(report.corpusHash, corpus.hash);
  assert.equal(report.protocolHash, corpus.protocolHash);

  for (const doc of corpus.docs) {
    for (const c of doc.clauses.filter((x) => x.role === "trap")) {
      const row = report.rows.find((r) => r.id === c.id);
      assert.ok(row, `${c.id}: not in norm agreement report`);
      assert.equal(row.status, "agree", `${c.id}: ${row.status}`);
      assert.ok(
        row.findingCitations.some((cite) => citationCovers(cite, c.norm.cite)),
        `${c.id}: no finding cites ${c.norm.cite}`
      );
    }
  }
});

test("statute corpus: multi-findings are a closed, justified whitelist", () => {
  const allowed = new Set([
    "d01-warranty-t2:liability+warranty_exclusion",
    "d02-limitation-t2:statute_of_limitations+service_credit_forfeiture",
    "d04-warranty-t2:liability+warranty_exclusion",
    "d04-deemed-t1:deemed_acceptance+unilateral_change",
    "d04-form-t1:written_form_trap+entire_agreement",
    "d05-renewal-t1:auto_renewal+notice_period",
    "d05-change-t1:unilateral_change+unilateral_convenience_termination",
    "d05-change-t2:asymmetric_termination+price_escalation+unilateral_change",
    "d06-limitation-t2:statute_of_limitations+service_credit_forfeiture",
    "d07-warranty-t2:liability+warranty_exclusion",
    "d07-change-t1:unilateral_change+unilateral_convenience_termination",
    "d07-change-t2:asymmetric_termination+price_escalation+unilateral_change",
    "d08-renewal-t1:auto_renewal+notice_period",
  ]);
  const actual = new Set(ev.pairs.map((p) => `${p.clause}:${p.types.join("+")}`));
  assert.deepEqual([...actual].sort(), [...allowed].sort());
});

test("statute corpus: no clause duplicates an earlier corpus", () => {
  const earlier = new Set();
  const add = (text) => {
    const n = norm(text);
    if (n.length >= 30) earlier.add(n);
  };
  for (const f of readdirSync(path.join(ROOT, "benchmark", "contract_corpus", "corpus"))) {
    if (!f.endsWith(".json")) continue;
    const doc = JSON.parse(readFileSync(path.join(ROOT, "benchmark", "contract_corpus", "corpus", f), "utf8"));
    for (const c of doc.clauses) add(c.text);
  }
  const fresh = JSON.parse(readFileSync(path.join(ROOT, "benchmark", "fresh_agb", "corpus.json"), "utf8"));
  for (const c of [...(fresh.traps || []), ...(fresh.benign || [])]) add(c.text);
  for (const dir of ["contracts", "corpus"]) {
    const p = path.join(ROOT, "test", "holdout", dir);
    if (!existsSync(p)) continue;
    for (const f of readdirSync(p)) {
      if (!f.endsWith(".txt")) continue;
      const text = readFileSync(path.join(p, f), "utf8");
      for (const para of text.split(/\n{2,}/)) add(para);
    }
  }
  for (const f of readdirSync(path.join(ROOT, "benchmark", "blind_real_agb", "contracts"))) {
    if (!f.endsWith(".txt")) continue;
    const text = readFileSync(path.join(ROOT, "benchmark", "blind_real_agb", "contracts", f), "utf8");
    for (const para of text.split(/\n{2,}/)) add(para);
  }
  for (const doc of corpus.docs) {
    for (const c of doc.clauses) {
      assert.ok(!earlier.has(norm(c.text)), `${c.id}: verbatim duplicate of an earlier corpus clause`);
    }
  }
});

test("new family guards: positive, lawful negative and tricky near-miss", () => {
  const has = (text, type) => analyzeContract(text).findings.some((f) => f.type === type);
  const silent = (text, type) => !has(text, type);

  // penalty: contractual penalty for a confidentiality breach, no counter-evidence
  assert.ok(has("Für jeden Verstoß gegen die Vertraulichkeitspflicht wird eine Vertragsbuße von 10.000 EUR je Verstoß verwirkt; ein Gegenbeweis ist ausgeschlossen.", "penalty"));
  assert.ok(silent("Gibt der Besteller Baupläne unbefugt an Dritte weiter, schuldet er eine Vertragsstrafe von höchstens 2.000 Euro; der Nachweis eines geringeren Schadens bleibt zulässig.", "penalty"));

  // international transfer: no adequacy, no guarantees vs. SCC; near-miss is EU-only
  assert.ok(has("Für Übermittlungen in die USA genügt die Zustimmung des Kunden im Vertrag; Angemessenheitsbeschluss oder Standardvertragsklauseln sind nicht erforderlich.", "international_data_processing"));
  assert.ok(silent("Die Übermittlung in die USA erfolgt auf Grundlage der Standardvertragsklauseln nach Art. 46 DSGVO.", "international_data_processing"));
  assert.ok(silent("Die Daten werden ausschließlich in Rechenzentren innerhalb der Europäischen Union verarbeitet.", "international_data_processing"));

  // marketing: consent with excluded revocation vs. revocable single-case consent
  assert.ok(has("Der Kunde stimmt der Nutzung seiner Daten für Werbung und Marktforschung zu; ein Widerruf ist ausgeschlossen.", "marketing_reference"));
  assert.ok(silent("Der Anbieter darf den Kunden nur nach vorheriger schriftlicher Einwilligung als Referenz nennen; die Einwilligung ist jederzeit widerruflich.", "marketing_reference"));
  assert.ok(silent("Der Anbieter nennt den Kunden ohne dessen schriftliche Zustimmung nicht als Referenz.", "marketing_reference"));

  // notice: mutual 3 months and a deposit repayment are not notice periods
  assert.ok(silent("Der Bewachungsvertrag kann von beiden Vertragsparteien mit einer Frist von drei Monaten zum Ende eines Kalendervierteljahres ordentlich gekündigt werden.", "notice_period"));
  assert.ok(has("Der Kunde kann das Abo nur mit einer Frist von drei Monaten zum Quartalsende kündigen.", "notice_period"));
  assert.ok(silent("Vor Einzug hinterlegt das Mitglied eine Kaution, die nach Vertragsbeendigung innerhalb von vier Wochen zurückgezahlt wird.", "notice_period"));

  // entire agreement: mutual written confirmation vs. one-sided confirmation
  assert.ok(silent("Mündliche Nebenabreden sind nur wirksam, wenn beide Parteien sie schriftlich bestätigen.", "entire_agreement"));
  assert.ok(has("Mündliche Nebenabreden sind nur wirksam, wenn der Anbieter sie schriftlich bestätigt.", "entire_agreement"));

  // deemed acceptance: § 640(2) notice model vs. fiction without notice
  assert.ok(silent("Der Besteller gilt nach Ablauf von 14 Tagen nach Zugang der Aufforderung als abgenommen, wenn der Unternehmer ihn bei Beginn der Frist ausdrücklich auf diese Folge hinweist.", "deemed_acceptance"));
  assert.ok(has("Erfolgt innerhalb von 14 Tagen nach Abnahme kein Widerspruch, gilt das Werk als genehmigt.", "deemed_acceptance"));

  // payment term: ordinary 30 days vs. withheld commission for 90 days
  assert.ok(silent("Die Rechnung ist innerhalb von 30 Tagen nach Zugang ohne Abzug zahlbar.", "excessive_payment_term"));
  assert.ok(has("Die Provision wird innerhalb von 90 Tagen nach Ende des Abrechnungsquartals abgerechnet und ausgezahlt.", "excessive_payment_term"));

  // subcontractor: prior consent vs. blanket consent without information
  assert.ok(silent("Der Auftragnehmer setzt Unterauftragnehmer nur mit vorheriger Zustimmung des Kunden ein.", "subcontractor_uncontrolled"));
  assert.ok(has("Der Kunde erteilt pauschal die Zustimmung zum Einsatz beliebiger Unterauftragnehmer; über Wechsel wird er nicht informiert.", "subcontractor_uncontrolled"));

  // DPA: deletion at the controller's instruction vs. discretion plus no return
  assert.ok(silent("Nach Vertragsende löscht der Auftragnehmer alle Daten nach Weisung des Verantwortlichen und bestätigt die Löschung.", "data_processing_deficit"));
  assert.ok(has("Die Löschung von Daten nach Vertragsende richtet sich nach dem Ermessen des Auftragnehmers; eine Rückgabe ist ausgeschlossen.", "data_processing_deficit"));

  // written form: portal-only vs. text form expressly allowed
  assert.ok(has("Erklärungen des Kunden sind ausschließlich über das Kundenportal hochzuladen; andere Wege sind unbeachtlich.", "written_form_trap"));
  assert.ok(silent("Erklärungen können in Textform, insbesondere per E-Mail, abgegeben werden.", "written_form_trap"));

  // unilateral change: "nach billigem Ermessen an" without termination right
  assert.ok(has("Der Anbieter passt Leistungsumfang und Preise nach billigem Ermessen an; ein Kündigungsrecht des Kunden besteht nicht.", "unilateral_change"));

  // limitation: extended six-month landlord claim vs. statutory three years from knowledge
  assert.ok(has("Ersatzansprüche des Vermieters verjähren nicht innerhalb von sechs Monaten nach der Rückgabe, sondern erst drei Jahre nach dem Ende des Mietverhältnisses.", "statute_of_limitations"));
  assert.ok(silent("Ansprüche verjähren in drei Jahren ab Kenntnis; bei Vorsatz gilt die gesetzliche Frist.", "statute_of_limitations"));

  // setoff: voucher "Verrechnung" is not setoff; a tenant's withheld credit is
  assert.ok(silent("Gutscheine verlieren ihre Gültigkeit vier Wochen nach Ausstellung; eine Barauszahlung, Verrechnung oder Verlängerung ist ausgeschlossen.", "setoff_restriction"));
  assert.ok(has("Der Kunde ist nicht berechtigt, mit einem Guthaben aus einer Abrechnung gegen Forderungen des Lieferanten aufzurechnen.", "setoff_restriction"));

  // agency goodwill: bonus "Ausgleich in Geld" is not § 89b HGB
  assert.ok(silent("Gesammelte Bonuspunkte verfallen ersatzlos; ein Ausgleich in Geld ist ausgeschlossen.", "agency_goodwill_waiver"));
  assert.ok(has("Bei Beendigung des Vertragsverhältnisses besteht kein Anspruch auf Abfindung, Ausgleich oder Erstattung, unabhängig von der Entwicklung des Kundenstamms.", "agency_goodwill_waiver"));

  // data grant: exclusive distribution territory is not a data/copyright grant
  assert.ok(silent("Der Anbieter gewährt dem Händler das ausschließliche Recht, die Vertragsprodukte im Vertragsgebiet zu vertreiben.", "data_grant"));
});

test("statute corpus: reports and provenance audit are present and green", () => {
  for (const f of [
    "PROTOCOL.md",
    "baseline_v1.json",
    "baseline_v1.md",
    "scorecard.json",
    "scorecard.md",
    path.join("..", "..", "docs", "STATUTE_CORPUS.md"),
    path.join("..", "..", "docs", "NORM_AGREEMENT.md"),
    path.join("..", "..", "docs", "audit_provenance.json"),
  ]) {
    assert.ok(existsSync(path.join(DIR, f)), `${f} missing`);
  }
  const audit = JSON.parse(readFileSync(path.join(ROOT, "docs", "audit_provenance.json"), "utf8"));
  assert.equal(audit.pass, true);
  assert.equal(audit.decisive, 0);
  assert.equal(audit.corpora.statute, 160);
});
