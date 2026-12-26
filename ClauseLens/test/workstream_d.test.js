"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { analyzeContract } from "../src/analyze.js";
import { looksGarbled } from "../src/ocr.js";

const SHORT_NOTICE =
  "Die Bank kann den Darlehensvertrag mit einer Frist von vier Wochen kündigen, wenn die von ihr vorzunehmende Bewertung der weiteren Vermögensverhältnisse des Darlehensnehmers ungünstig ausfällt.";

test("credit deterioration: four-week lender notice is high under § 490 Abs. 2 BGB", () => {
  const result = analyzeContract(SHORT_NOTICE);
  const finding = result.findings.find((f) => f.type === "credit_deterioration_short_notice");
  assert.ok(finding, "the clause must be detected");
  assert.equal(finding.severity, "hoch");
  assert.match(finding.citation, /§ 490 Abs\. 2 S\. 2 BGB/);
  assert.match(finding.why, /dreimonatige Kündigungsfrist|drei Monate/i);
});

test("credit deterioration: the statutory three-month right stays silent", () => {
  const result = analyzeContract(
    "Die Bank kann den Darlehensvertrag bei wesentlicher Verschlechterung der Vermögensverhältnisse mit einer Frist von drei Monaten kündigen."
  );
  assert.equal(result.findings.length, 0);
});

test("credit deterioration: a four-week borrower right is not a lender risk", () => {
  const result = analyzeContract(
    "Der Darlehensnehmer kann den Darlehensvertrag mit einer Frist von vier Wochen kündigen."
  );
  assert.equal(result.findings.some((f) => f.type === "credit_deterioration_short_notice"), false);
});

test("paid release: lawful Freistellung stays silent, a real convenience termination still fires", () => {
  const release = analyzeContract(
    "Der Arbeitgeber kann den Arbeitnehmer unter Fortzahlung der Bezüge jederzeit und ohne Angabe von Gründen von der Arbeitspflicht entbinden."
  );
  assert.equal(release.findings.length, 0);

  const termination = analyzeContract(
    "Der Anbieter kann den Vertrag jederzeit ohne Angabe von Gründen kündigen."
  );
  assert.ok(
    termination.findings.some(
      (f) => f.type === "unilateral_convenience_termination" && f.severity === "hoch"
    )
  );
});

test("OCR: control-character gibberish is recognised, normal German is not", () => {
  assert.equal(looksGarbled("Die Haftung des Anbieters für Datenverlust ist ausgeschlossen."), false);
  assert.equal(looksGarbled("\uFFFD\u0001\u0002".repeat(30)), true);
});
