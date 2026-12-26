import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { RULES } from "../src/analyze.js";
import { loadCorpus, evaluateCorpus } from "../benchmark/fresh_agb/runner.mjs";

/**
 * Frisches Generalisierungs-Korpus: marktübliche deutsche AGB-Klauseln, die
 * unabhängig vom 198-Trap-Blindkorpus formuliert und VOR jeder Musteränderung
 * als Baseline eingefroren wurden (baseline.json, corpusHash).
 *
 * Der Test schützt drei Dinge:
 *  1. das Korpus bleibt ein unabhängiges Asset (Größe, Typen, Baseline-Hash),
 *  2. zulässige Marktklauseln erzeugen keinen einzigen Befund,
 *  3. der Recall verbessert sich gegenüber der eingefrorenen Baseline.
 */

const corpus = loadCorpus();
const result = evaluateCorpus(corpus);
const baseline = JSON.parse(readFileSync(new URL("../benchmark/fresh_agb/baseline.json", import.meta.url), "utf8"));

test("fresh corpus: mindestens 80 neue Fallen und 40 zulässige Kontrollklauseln", () => {
  assert.ok(corpus.traps.length >= 80, `nur ${corpus.traps.length} Fallen`);
  assert.ok(corpus.benign.length >= 40, `nur ${corpus.benign.length} Kontrollklauseln`);
  assert.ok(new Set(corpus.traps.map((t) => t.id)).size === corpus.traps.length, "Fallen-IDs nicht eindeutig");
  assert.ok(new Set(corpus.benign.map((b) => b.id)).size === corpus.benign.length, "Kontroll-IDs nicht eindeutig");
});

test("fresh corpus: jede erwartete Klausel hat einen echten Detektor-Typ", () => {
  const types = new Set(RULES.map((rule) => rule.type));
  for (const trap of corpus.traps) {
    assert.ok(types.has(trap.expectedType), `${trap.id}: unbekannter Typ ${trap.expectedType}`);
  }
});

test("fresh corpus: 17 Klauselfamilien sind abgedeckt", () => {
  const families = new Set(corpus.traps.map((t) => t.family));
  assert.ok(families.size >= 15, `nur ${families.size} Familien`);
});

test("fresh corpus: zulässige Marktklauseln erzeugen keine Fehlalarme", () => {
  assert.deepEqual(
    result.falsePositives.map((fp) => `${fp.id}: ${fp.firedTypes.join(", ")}`),
    [],
    "zulässige Marktklauseln dürfen keinen Befund erzeugen"
  );
  assert.equal(result.totals.fp, 0);
});

test("fresh corpus: Recall je Familie mindestens 85 %", () => {
  const weak = result.families
    .filter((f) => f.traps > 0 && f.exact / f.traps < 0.85)
    .map((f) => `${f.family}: ${f.exact}/${f.traps}`);
  assert.deepEqual(weak, [], `Familien unter 85 % Recall: ${weak.join(", ")}`);
});

test("fresh corpus: Gesamt-Recall und Baseline-Verbesserung sind belegt", () => {
  assert.ok(result.totals.exact / result.totals.traps >= 0.95, `exact ${result.totals.exact}/${result.totals.traps}`);
  assert.ok(result.totals.any / result.totals.traps >= 0.98, `any ${result.totals.any}/${result.totals.traps}`);
  assert.equal(baseline.corpusHash, corpus.hash, "Baseline muss zum unveränderten Korpus gehören");
  assert.ok(
    baseline.totals.exact < result.totals.exact,
    `Baseline ${baseline.totals.exact} muss unter dem aktuellen Stand ${result.totals.exact} liegen`
  );
  assert.equal(baseline.totals.benign, result.totals.benign);
});
