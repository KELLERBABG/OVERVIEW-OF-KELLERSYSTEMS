"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  groupFindings,
  pillarForFinding,
  nextTriage,
  validateMatterId,
  buildRedline,
  buildAnalyzeRequest,
  TRIAGE_STATES,
  PILLAR_ORDER,
} from "../packages/word-addin/src/logic.js";

const findings = [
  { id: "1", type: "liability", severity: "hoch", title: "Haftung" },
  { id: "2", type: "data_grant", severity: "mittel", title: "Daten" },
  { id: "3", type: "price_escalation", severity: "niedrig", title: "Preis" },
  { id: "4", type: "liability", severity: "mittel", title: "Playbook", deviationTier: "fallback" },
];

test("word add-in: findings are grouped into the four risk pillars", () => {
  assert.equal(pillarForFinding(findings[0]), "invalidity");
  assert.equal(pillarForFinding(findings[1]), "regulatory");
  assert.equal(pillarForFinding(findings[2]), "economic");
  assert.equal(pillarForFinding(findings[3]), "playbook");
  const groups = groupFindings(findings);
  assert.deepEqual(Object.keys(groups), [...PILLAR_ORDER]);
  assert.equal(groups.invalidity.length, 1);
  assert.equal(groups.regulatory.length, 1);
  assert.equal(groups.economic.length, 1);
  assert.equal(groups.playbook.length, 1);
  assert.equal(groups.invalidity[0].triage, "open");
});

test("word add-in: triage cycles through all four states", () => {
  let state = "open";
  const seen = [];
  for (let i = 0; i < TRIAGE_STATES.length; i++) {
    seen.push(state);
    state = nextTriage(state);
  }
  assert.deepEqual(seen, [...TRIAGE_STATES]);
  assert.equal(state, "open");
});

test("word add-in: matter id and redline payload are validated", () => {
  assert.equal(validateMatterId("M-2026-42"), "M-2026-42");
  assert.throws(() => validateMatterId("x"), /Mandat-ID/);
  assert.throws(() => validateMatterId("bad id!"), /Mandat-ID/);

  const finding = {
    type: "liability",
    titlePlainGerman: "Haftungsdeckel",
    citation: "§ 307 BGB",
    preferred: "Mindestens 100 % der Jahresvergütung.",
    fallback: "Mindestens 12 Monatsentgelte.",
    walkAway: "Keine Haftungsfreizeichnung für Vorsatz.",
    why: "Deckel zu niedrig.",
    rationaleForCounterparty: "Risikogerechte Verteilung.",
  };
  const fallback = buildRedline(finding, "fallback");
  assert.equal(fallback.text, "Mindestens 12 Monatsentgelte.");
  assert.match(fallback.comment, /§ 307 BGB/);
  assert.match(fallback.comment, /Gegenseite/);
  assert.equal(buildRedline(finding, "preferred").text, finding.preferred);

  assert.deepEqual(
    buildAnalyzeRequest({ text: "t", profile: "default", matterId: "M-1" }),
    { text: "t", profile: "default", matterId: "M-1" }
  );
});

test("word add-in: manifest declares Word task pane with read/write document permission", () => {
  const manifest = readFileSync("packages/word-addin/manifest.xml", "utf8");
  assert.match(manifest, /xsi:type="TaskPaneApp"/);
  assert.match(manifest, /<Host Name="Document"\/>/);
  assert.match(manifest, /<Permissions>ReadWriteDocument<\/Permissions>/);
  assert.match(manifest, /taskpane\.html/);
  assert.match(manifest, /<Id>[0-9a-f-]{36}<\/Id>/);
});
