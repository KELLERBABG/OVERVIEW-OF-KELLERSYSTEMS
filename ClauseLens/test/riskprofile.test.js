"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { analyzeContract } from "../src/analyze.js";
import { buildRiskProfile, normalizeTriage, classifyFinding } from "../src/riskprofile.js";
import { loadPlaybook } from "../src/playbook.js";

test("risk profile: four pillars are always present and classified", () => {
  const result = analyzeContract(
    "Die Haftung ist ausgeschlossen. Die Rechnung ist innerhalb von 90 Tagen zahlbar."
  );
  assert.ok(result.riskProfile);
  assert.equal(result.riskProfile.model, "adr-04/4-pillar");
  for (const id of ["invalidity", "economic", "regulatory", "playbook"]) {
    assert.ok(result.riskProfile.pillars[id], `pillar ${id} missing`);
  }
  assert.equal(result.riskScore, result.riskProfile.triageIndex);
  assert.ok(result.riskScore >= 0 && result.riskScore <= 100);
});

test("risk profile: triage index is monotonic and never hard-saturates", () => {
  assert.equal(normalizeTriage(0), 0);
  assert.equal(normalizeTriage(40), 40);
  assert.equal(normalizeTriage(70), 70);
  assert.ok(normalizeTriage(100) > normalizeTriage(90));
  assert.ok(normalizeTriage(200) > normalizeTriage(100));
  assert.ok(normalizeTriage(1000) <= 100);
  assert.ok(normalizeTriage(1000) > 95);
});

test("risk profile: deterministic taxonomy for known detectors", () => {
  assert.equal(classifyFinding("liability"), "invalidity");
  assert.equal(classifyFinding("data_grant"), "regulatory");
  assert.equal(classifyFinding("price_escalation"), "economic");
  assert.equal(classifyFinding("some_new_detector"), "economic");
});

test("risk profile: a playbook adds the fourth pillar and missing clauses", () => {
  const book = loadPlaybook("b2b_saas_buyer");
  const text = "Die Haftung des Anbieters ist ausgeschlossen.";
  const without = analyzeContract(text);
  const withBook = analyzeContract(text, { playbook: book });
  assert.ok(withBook.riskProfile.pillars.playbook.points > 0);
  assert.ok(withBook.playbook.deviations.length > 0);
  assert.ok(withBook.riskProfile.missingClauses > 0);
  assert.ok(withBook.riskScore >= without.riskScore);
  assert.equal(withBook.playbook.checklists.length, 2);
});

test("risk profile: walk-away deviations outweigh fallback deviations", () => {
  const base = {
    weights: { niedrig: 2, mittel: 7, hoch: 15 },
    detectorWeights: null,
  };
  const fallback = buildRiskProfile({
    ...base,
    findings: [],
    playbookEvaluation: { deviations: [{ clauseId: "a", tier: "fallback", detectorType: "liability" }] },
  });
  const walkAway = buildRiskProfile({
    ...base,
    findings: [],
    playbookEvaluation: { deviations: [{ clauseId: "a", tier: "walkAway", detectorType: "liability" }] },
  });
  assert.ok(walkAway.rawPoints > fallback.rawPoints);
});

test("risk profile: clean contract stays in the low band after the ADR-04 change", () => {
  const result = analyzeContract(
    "Die Parteien vereinbaren eine transparente Zusammenarbeit zu marktüblichen Bedingungen."
  );
  assert.equal(result.findings.length, 0);
  assert.equal(result.riskScore, 0);
  assert.equal(result.riskLevel, "niedrig");
  assert.equal(result.riskProfile.dominantPillar, null);
});
