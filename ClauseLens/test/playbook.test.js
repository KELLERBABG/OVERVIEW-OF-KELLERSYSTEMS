"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { loadPlaybook, listPlaybooks, validatePlaybook, evaluatePlaybook } from "../src/playbook.js";
import { evaluateChecklist, CHECKLISTS, listChecklists } from "../src/checklists.js";

test("playbook: all shipped playbooks validate and declare their review status", () => {
  const files = readdirSync("playbooks").filter((f) => f.endsWith(".json"));
  assert.ok(files.length >= 4, "at least four flagship playbooks");
  for (const file of files) {
    const book = loadPlaybook(`playbooks/${file}`);
    assert.equal(book.reviewStatus, "draft_pending_volljurist");
    for (const clause of book.clauses) {
      assert.ok(clause.preferred.length > 20);
      assert.ok(clause.fallback.length > 20);
      assert.ok(clause.walkAway.length > 20);
    }
  }
  const ids = listPlaybooks().map((p) => p.id).sort();
  assert.deepEqual(ids, [
    "avv_dsgvo",
    "b2b_saas_buyer",
    "b2b_saas_vendor",
    "it_werkvertrag",
    "procurement_b2b",
  ]);
});

test("playbook: invalid schemas fail loudly instead of silently degrading", () => {
  assert.throws(() => validatePlaybook({ id: "X", version: "1.0.0", title: "t", clauses: [] }), /id/);
  assert.throws(
    () =>
      validatePlaybook({
        id: "abc",
        version: "1.0.0",
        title: "Test",
        clauses: [
          {
            id: "aa",
            title: "Testklausel",
            detectorTypes: ["liability"],
            preferred: "1234567890",
            fallback: "1234567890",
            walkAway: "1234567890",
            escalateIf: [{ when: { excerptMatches: "(" }, to: "Partner", reason: "Grund" }],
          },
        ],
      }),
    /regul/
  );
});

test("playbook: maps a finding to fallback tier with three-tier wording", () => {
  const book = loadPlaybook("b2b_saas_buyer");
  const result = {
    findings: [
      {
        id: "f1",
        type: "liability",
        severity: "hoch",
        excerpt: "Die Haftung des Anbieters ist auf 10 % der Jahresgebühr begrenzt.",
        why: "Unangemessen niedriger Deckel.",
        citation: "§ 307 BGB",
      },
    ],
  };
  const evaluation = evaluatePlaybook({ text: "", result, playbook: book });
  assert.equal(evaluation.deviations.length, 1);
  assert.equal(evaluation.deviations[0].clauseId, "liability_cap");
  assert.equal(evaluation.deviations[0].tier, "fallback");
  assert.match(evaluation.deviations[0].fallback, /12 Monatsentgelte/);
  assert.match(evaluation.deviations[0].preferred, /100 %/);
  assert.ok(evaluation.deviations[0].reviewStatus.includes("draft"));
});

test("playbook: accepted carve-outs do not count as deviations", () => {
  const book = loadPlaybook("b2b_saas_buyer");
  const result = {
    findings: [
      {
        id: "f1",
        type: "liability",
        severity: "mittel",
        excerpt: "Die Haftung für Vorsatz und grobe Fahrlässigkeit bleibt unbeschränkt.",
      },
    ],
  };
  const evaluation = evaluatePlaybook({ text: "", result, playbook: book });
  assert.equal(evaluation.deviations.length, 0);
  assert.equal(evaluation.accepted.length, 1);
  assert.equal(evaluation.summary.accepted, 1);
});

test("playbook: walk-away condition escalates to Partner", () => {
  const book = loadPlaybook("b2b_saas_buyer");
  const result = {
    findings: [
      {
        id: "f1",
        type: "liability",
        severity: "hoch",
        excerpt: "Der Anbieter haftet nicht für sämtliche Schäden aus diesem Vertrag.",
      },
    ],
  };
  const evaluation = evaluatePlaybook({ text: "", result, playbook: book });
  assert.equal(evaluation.deviations[0].tier, "walkAway");
  assert.ok(evaluation.escalations.some((e) => e.to === "Partner"));
  assert.equal(evaluation.summary.walkAway, 1);
});

test("checklists: DSGVO Art. 28 marks present and missing items deterministically", () => {
  const text = `
    Gegenstand und Dauer der Verarbeitung richten sich nach Anlage 1.
    Der Auftragsverarbeiter ist weisungsgebunden und verpflichtet sich zur Vertraulichkeit.
    Technische und organisatorische Maßnahmen nach Art. 32 DSGVO werden eingehalten.
    Der Einsatz von Unterauftragnehmern bedarf der Genehmigung.
    Die Löschung erfolgt nach Vertragsende.
  `;
  const result = evaluateChecklist(text, "dsgvo_art28_avv");
  const present = result.present.map((p) => p.id);
  const missing = result.missing.map((m) => m.id);
  assert.ok(present.includes("gegenstand_dauer_art_zweck"));
  assert.ok(present.includes("weisungsbindung"));
  assert.ok(present.includes("unterauftragnehmer"), "inflected 'Unterauftragnehmern' must count as present");
  assert.ok(present.includes("tom_art32"));
  assert.ok(missing.includes("audit"));
  assert.ok(missing.includes("meldepflicht"));
  assert.equal(result.complete, false);
  assert.equal(result.total, CHECKLISTS.dsgvo_art28_avv.items.length);
});

test("checklists: all three regulatory checklists are published and non-empty", () => {
  const ids = listChecklists().map((c) => c.id);
  assert.deepEqual(ids.sort(), ["dora_art30_ict", "dsgvo_art28_avv", "eu_data_act_art25_switching"]);
  for (const checklist of listChecklists()) {
    assert.ok(checklist.items >= 6, `${checklist.id} must cover the mandatory items`);
  }
  const dora = evaluateChecklist("", "dora_art30_ict");
  assert.equal(dora.missing.length, dora.total);
  assert.equal(dora.complete, false);
});
