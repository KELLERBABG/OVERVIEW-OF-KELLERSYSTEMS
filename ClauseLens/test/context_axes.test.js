"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { analyzeContract } from "../src/analyze.js";
import {
  buildAnalysisContext,
  contextForClause,
  normalizeContext,
} from "../src/context.js";
import { mergeConfig } from "../src/config.js";

const AUTO_B2B =
  "(1) Die Vertragslaufzeit beträgt zwölf Monate und verlängert sich automatisch um jeweils weitere zwölf Monate, wenn der Kunde nicht spätestens 90 Tage vor Ablauf kündigt.";

test("context: infers all five axes from document wording", () => {
  const context = buildAnalysisContext(
    "Vertrag über eine SaaS-Plattform. Der Anbieter richtet die Cloud-Dienste für den Kunden ein. Es gilt deutsches Recht."
  );
  assert.deepEqual(context, {
    regime: "b2b",
    agbStatus: "agb",
    contractType: "saas",
    partyRole: "customer",
    jurisdiction: "DE",
  });
});

test("context: consumer, employment and English-law cues are classified", () => {
  assert.equal(
    buildAnalysisContext("Diese AGB gelten gegenüber Verbrauchern. Es gilt deutsches Recht.").regime,
    "b2c"
  );
  assert.equal(
    buildAnalysisContext("Anstellungsvertrag für einen Arbeitnehmer; es gelten die gesetzlichen Kündigungsfristen.").regime,
    "employment"
  );
  assert.equal(
    buildAnalysisContext("This agreement is governed by the laws of England and Wales.").jurisdiction,
    "EN"
  );
});

test("context: clause narrowing does not mutate the document context", () => {
  const doc = buildAnalysisContext("Rahmenvertrag für Unternehmer. Es gilt deutsches Recht.");
  const consumerVenue = contextForClause(
    doc,
    "Für Streitigkeiten mit Verbrauchern ist ausschließlich der Sitz des Anbieters Gerichtsstand."
  );
  assert.equal(consumerVenue.regime, "b2c");
  assert.equal(doc.regime, "b2b");
});

test("context: invalid axes fail loudly instead of silently falling back", () => {
  assert.throws(() => normalizeContext({ regime: "consumer" }), /Ungültiger context\.regime/);
  assert.throws(() => normalizeContext({ jurisdiction: "FR" }), /Ungültiger context\.jurisdiction/);
});

test("context: B2B 12-month renewal with three-month notice is informational, not § 309 Nr. 9 high", () => {
  const result = analyzeContract(AUTO_B2B, { context: { regime: "b2b" } });
  const finding = result.findings.find((f) => f.type === "auto_renewal");
  assert.ok(finding, "the clause must still be detected");
  assert.equal(finding.severity, "niedrig");
  assert.equal(finding.context.regime, "b2b");
  assert.match(finding.why, /§ 310 Abs\. 1 BGB/);
});

test("context: inferred B2B SaaS wording is authoritative on the default path", () => {
  const text =
    "Software as a Service Vertrag zwischen der Muster GmbH als Anbieter und der Beispiel AG als Kunde. " +
    "Der Vertrag verlängert sich automatisch um zwölf Monate, wenn er nicht mit einer Frist von drei Monaten gekündigt wird. " +
    "Ausschließlicher Gerichtsstand ist der Sitz des Anbieters in Berlin.";
  const result = analyzeContract(text);
  const renewal = result.findings.find((f) => f.type === "auto_renewal");
  const venue = result.findings.find((f) => f.type === "jurisdiction");
  assert.ok(renewal && venue);
  assert.equal(renewal.context.regime, "b2b");
  // § 310 Abs. 1 BGB, § 309 Nr. 9 lit. b BGB; § 38 Abs. 1 ZPO.
  assert.equal(renewal.severity, "niedrig");
  assert.equal(venue.severity, "niedrig");
});

test("context: consumer counterpart of the same clause stays high", () => {
  const text =
    "Software as a Service Vertrag für Verbraucher. " +
    "Der Vertrag verlängert sich automatisch um zwölf Monate, wenn er nicht mit einer Frist von drei Monaten gekündigt wird. " +
    "Ausschließlicher Gerichtsstand ist der Sitz des Anbieters in Berlin.";
  const result = analyzeContract(text);
  const renewal = result.findings.find((f) => f.type === "auto_renewal");
  const venue = result.findings.find((f) => f.type === "jurisdiction");
  assert.ok(renewal && venue);
  assert.equal(renewal.context.regime, "b2c");
  assert.equal(renewal.severity, "hoch");
  assert.equal(venue.severity, "hoch");
});

test("context: a silent B2B default is not authoritative without a positive cue", () => {
  const result = analyzeContract(
    "Der Vertrag verlängert sich automatisch um zwölf Monate, wenn er nicht mit einer Frist von drei Monaten gekündigt wird."
  );
  const renewal = result.findings.find((f) => f.type === "auto_renewal");
  assert.ok(renewal);
  assert.equal(renewal.severity, "hoch");
  assert.equal(
    buildAnalysisContext("Der Vertrag verlängert sich automatisch um zwölf Monate.")._confidence.regime,
    "default"
  );
});

test("context: B2C fixed-term renewal remains high under § 309 Nr. 9 lit. b BGB", () => {
  const result = analyzeContract(
    `${AUTO_B2B} Die Klausel gilt gegenüber Verbrauchern.`
  );
  const finding = result.findings.find((f) => f.type === "auto_renewal");
  assert.ok(finding);
  assert.equal(finding.context.regime, "b2c");
  assert.equal(finding.severity, "hoch");
});

test("context: individually negotiated renewal is outside AGB control and stays silent", () => {
  const result = analyzeContract(AUTO_B2B, { context: { agbStatus: "individual" } });
  assert.equal(result.findings.some((f) => f.type === "auto_renewal"), false);
  assert.equal(result.context.agbStatus, "individual");
});

test("context: domestic B2B provider venue is commercial risk, B2C provider venue stays high", () => {
  const clause =
    "Für Streitigkeiten ist ausschließlich der Sitz des Anbieters Gerichtsstand.";
  const b2b = analyzeContract(clause, { context: { regime: "b2b" } });
  const b2bFinding = b2b.findings.find((f) => f.type === "jurisdiction");
  assert.ok(b2bFinding);
  assert.equal(b2bFinding.severity, "niedrig");
  assert.match(b2bFinding.why, /§ 38 Abs\. 1 ZPO/);

  const b2c = analyzeContract(clause, { context: { regime: "b2c" } });
  const b2cFinding = b2c.findings.find((f) => f.type === "jurisdiction");
  assert.ok(b2cFinding);
  assert.ok(["mittel", "hoch"].includes(b2cFinding.severity));
});

test("context: vendor perspective switches the explanation to invalidity and Abmahn risk", () => {
  const result = analyzeContract(
    "Für Streitigkeiten mit Verbrauchern ist ausschließlich der Sitz des Anbieters Gerichtsstand.",
    { context: { partyRole: "vendor" } }
  );
  const finding = result.findings.find((f) => f.type === "jurisdiction");
  assert.ok(finding);
  assert.match(finding.why, /Als Verwender/);
  assert.match(finding.suggestion, /Rechtssichere Maximalformulierung/);
});

test("context: policy profiles carry real default axes and detector multipliers", () => {
  const config = mergeConfig({}, "b2b_saas");
  assert.equal(config.context.contractType, "saas");
  assert.equal(config.context.regime, "b2b");
  assert.equal(config.detectorWeights.data_grant, 1.2);
  assert.equal(mergeConfig({}, "default").context, null);
  assert.equal(mergeConfig({}, "default").detectorWeights, null);
});

test("context: detector multipliers change the weighted score without changing findings", () => {
  const text = "Die Haftung ist ausgeschlossen.";
  const base = analyzeContract(text);
  const strict = analyzeContract(text, { profile: "procurement_strict" });
  assert.deepEqual(
    strict.findings.map((f) => f.type),
    base.findings.map((f) => f.type)
  );
  assert.ok(strict.riskScore > base.riskScore);
});
