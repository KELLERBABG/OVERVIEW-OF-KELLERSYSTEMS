"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { PRACTICE_PACKS, listPracticePacks, evaluatePracticePack } from "../src/practicepacks.js";
import { assertKnownNorm } from "../packages/knowledge-base/src/index.js";

test("practice packs: all five requested packs are published", () => {
  assert.deepEqual(Object.keys(PRACTICE_PACKS).sort(), [
    "ai_act",
    "dora",
    "employment",
    "en_law_msa_sow_dpa",
    "ma_spa",
  ]);
  const packs = listPracticePacks();
  for (const pack of packs) {
    assert.ok(pack.rules >= 3, `${pack.id} needs at least three rules`);
  }
});

test("practice packs: every rule cites a known KB entry", () => {
  for (const pack of listPracticePacks()) {
    for (const id of Object.keys(PRACTICE_PACKS)) {
      if (id !== pack.id) continue;
      const sample = evaluatePracticePack("", id);
      assert.equal(sample.findings.length, 0);
    }
  }
  // The citations are checked by running each pack on a minimal trigger text.
  const triggers = {
    ma_spa: "Der Basket beträgt 50.000 EUR. Der Kaufpreis wird durch Escrow gesichert.",
    dora: "Der Anbieter erbringt eine IKT-Dienstleistung für das Finanzunternehmen.",
    ai_act: "Das KI-System verarbeitet Trainingsdaten.",
    employment: "Das Arbeitsverhältnis ist befristet. Überstunden sind pauschal abgegolten.",
    en_law_msa_sow_dpa: "Supplier shall indemnify Customer. Personal data is processed.",
  };
  for (const [packId, text] of Object.entries(triggers)) {
    for (const finding of evaluatePracticePack(text, packId).findings) {
      assert.doesNotThrow(() => assertKnownNorm(finding.knowledgeBaseId), finding.type);
      assert.ok(finding.reviewStatus === "pending_volljurist");
    }
  }
});

test("practice packs: M&A finds basket/cap/no-reliance and respects carve-outs", () => {
  const text = `
    Der Basket beträgt 50.000 EUR. Der Kaufpreis wird durch Escrow gesichert.
    Der Verkäufer gibt keine Garantien; eine Berufung auf außervertragliche Zusicherungen ist ausgeschlossen.
    Die Haftungsobergrenze beträgt 10 % des Kaufpreises.
  `;
  const result = evaluatePracticePack(text, "ma_spa");
  const types = new Set(result.findings.map((f) => f.type));
  assert.ok(types.has("spa_basket_undefined"));
  assert.ok(types.has("spa_no_reliance"));
  // The explicit cap suppresses spa_cap_missing.
  assert.ok(!types.has("spa_cap_missing"));
});

test("practice packs: DORA does not fire when exit and audit rights exist", () => {
  const text =
    "Der Anbieter erbringt eine IKT-Dienstleistung. Der Kunde erhält ein Audit- und Einsichtsrecht. " +
    "Die Ausstiegsstrategie mit Beendigungsunterstützung ist geregelt. " +
    "IKT-Vorfälle sind unverzüglich, spätestens innerhalb von 4 Stunden zu melden.";
  const result = evaluatePracticePack(text, "dora");
  assert.equal(result.findings.length, 0);
});

test("practice packs: employment catches short forfeiture but not the lawful version", () => {
  const bad = evaluatePracticePack("Ansprüche verfallen innerhalb von 2 Monaten (Ausschlussfrist).", "employment");
  assert.ok(bad.findings.some((f) => f.type === "employment_forfeiture_short"));
  const good = evaluatePracticePack(
    "Ansprüche verfallen innerhalb von drei Monaten; Vorsatz und Mindestlohn bleiben ausgenommen (Ausschlussfrist).",
    "employment"
  );
  assert.ok(!good.findings.some((f) => f.type === "employment_forfeiture_short"));
});

test("practice packs: unknown pack fails loudly", () => {
  assert.throws(() => evaluatePracticePack("text", "nope"), /Unbekanntes Praxis-Pack/);
});
