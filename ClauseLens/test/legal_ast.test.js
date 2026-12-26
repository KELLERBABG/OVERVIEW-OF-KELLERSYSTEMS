"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { parseDocument, findSection, findAnnex, chapeauParagraphs, segmentSentenceText } from "../packages/legal-ast/src/index.js";
import { evaluateRules, rulesForPack, listRules, PACKS } from "../packages/rules/src/index.js";
import { kbStats, assertKnownNorm, isKnownCitation, NORMS } from "../packages/knowledge-base/src/index.js";

const CONTRACT = `
§ 1 Begriffe
„Anbieter“ bezeichnet die ClauseLens Demo GmbH.
„Kunde“ bezeichnet das jeweils beauftragende Unternehmen.

§ 4 Haftung
(1) Die Haftung des Anbieters ist für sämtliche Schäden ausgeschlossen.
(2) Die Haftung für Vorsatz, grobe Fahrlässigkeit und Personenschäden bleibt unbeschränkt.
Im Übrigen gilt die Regelung nach § 4 Abs. 2.

§ 5 Daten und Listen
Die Verarbeitung ist ausgeschlossen für:
a) Vorsatz und grobe Fahrlässigkeit;
b) Schäden aus der Verletzung von Leben, Körper oder Gesundheit.

§ 6 Verweis
Es gilt die Anlage 2 sowie Ziffer 7.3.

Anlage 2 — Technische und organisatorische Maßnahmen
Die Maßnahmen nach Art. 32 DSGVO werden eingehalten.
`;

test("legal AST: sections, headings and paragraph addresses are stable", () => {
  const doc = parseDocument(CONTRACT, { id: "demo", title: "Demo" });
  assert.equal(doc.meta.sections, 5);
  assert.ok(doc.meta.paragraphs >= 6);
  const section4 = findSection(doc, "§ 4");
  assert.ok(section4);
  assert.equal(section4.heading, "Haftung");
  assert.ok(section4.paragraphs.length >= 2);
  assert.match(section4.paragraphs[0].id, /^s\d+-/);
  assert.equal(doc.sections[0].paragraphs[0].sentences[0].text.includes("Anbieter"), true);
});

test("legal AST: chapeau list items carry the full legal proposition", () => {
  const doc = parseDocument(CONTRACT);
  const [{ paragraph }] = chapeauParagraphs(doc);
  assert.ok(paragraph);
  assert.match(paragraph.chapeau, /ausgeschlossen für:/);
  assert.equal(paragraph.listItems.length, 2);
  assert.match(paragraph.listItems[0].textWithChapeau, /ausgeschlossen für: Vorsatz/);
  assert.match(paragraph.listItems[1].textWithChapeau, /Leben, Körper oder Gesundheit/);
});

test("legal AST: definitions map and cross-reference resolver", () => {
  const doc = parseDocument(CONTRACT);
  const terms = doc.definitions.map((d) => d.term);
  assert.ok(terms.includes("Anbieter"));
  assert.ok(terms.includes("Kunde"));
  const internal = doc.references.filter((r) => r.kind === "paragraph" && r.section === "4");
  assert.ok(internal.some((r) => r.resolved && r.scope === "internal"));
  assert.ok(doc.references.some((r) => r.kind === "annex" && r.annex === "2"));
  assert.ok(findAnnex(doc, 2));
  assert.ok(!findSection(doc, "§ 99"));
});

test("legal AST: sentence segmentation protects abbreviations and dockets", () => {
  const sentences = segmentSentenceText(
    "Das gilt gemäß § 305 Abs. 1 BGB. Der BGH (Az. IX ZR 169/11) entschied dies. Die Frist beträgt 2 Jahre."
  );
  assert.equal(sentences.length, 3);
  assert.match(sentences[1].text, /IX ZR 169\/11/);
});

test("AST rules: paragraph subtree prevents a carve-out false positive", () => {
  const doc = parseDocument(CONTRACT);
  const result = evaluateRules(doc, { pack: "base" });
  const blanket = result.findings.filter((f) => f.type === "ast_liability_blanket_exclusion");
  // § 4(1) has no carve-out in its own paragraph; § 4(2) must not be flagged.
  assert.equal(blanket.length, 1);
  assert.match(blanket[0].excerpt, /sämtliche Schäden/);
  assert.equal(blanket[0].sectionNumber, "§ 4");
  assert.ok(blanket[0].citation.includes("§ 309 Nr. 7 BGB"));
});

test("AST rules: practice packs select domain rule files", () => {
  assert.ok(PACKS.dora.includes("dora"));
  assert.ok(rulesForPack("ma_spa").some((r) => r.id.startsWith("ast_spa")));
  assert.ok(rulesForPack("employment").some((r) => r.id.startsWith("ast_employment")));
  const all = listRules();
  assert.ok(all.length >= 16);
  for (const rule of all) {
    assert.ok(rule.knowledgeBaseId, `${rule.id} must reference the KB`);
    assert.doesNotThrow(() => assertKnownNorm(rule.knowledgeBaseId));
  }
});

test("knowledge base: all rule references resolve and nothing claims sign-off", () => {
  const stats = kbStats();
  assert.ok(stats.norms >= 25);
  assert.equal(stats.signedOff, 0);
  assert.equal(stats.pendingReview, stats.norms + stats.dockets);
  assert.ok(isKnownCitation("§ 307 BGB"));
  assert.ok(isKnownCitation("Art. 30 VO (EU) 2022/2554"));
  assert.ok(!isKnownCitation("§ 999 BGB"));
  assert.ok(NORMS.every((n) => n.reviewStatus === "pending_volljurist"));
  assert.throws(() => assertKnownNorm("does_not_exist"), /Unbekannte Knowledge-Base-ID/);
});
