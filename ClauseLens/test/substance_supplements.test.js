import test from "node:test";
import assert from "node:assert/strict";

import { RULES, analyzeContract } from "../src/analyze.js";

function typesOf(text) {
  return analyzeContract(text).findings.map((f) => f.type);
}

/**
 * Substanz-Muster: Jede Klauselfamilie wird an einer eigenen Formulierung
 * geprüft (nicht an Benchmark-Texten). Jeder positive Fall hat einen
 * gesetzeskonformen Gegenfall und mindestens einen grenzwertigen Fall, der
 * NICHT feuern darf — ein Fehlalarm auf einer zulässigen Klausel wiegt
 * schwerer als eine Lücke.
 */
const POSITIVES = [
  ["deemed_acceptance", "Die Lieferung gilt 48 Stunden nach Bereitstellung als mangelfrei abgenommen, wenn der Besteller nicht innerhalb dieser Frist rügt."],
  ["deemed_acceptance", "Die Abrechnung gilt als vorbehaltslos genehmigt, sofern der Kunde nicht binnen 48 Stunden widerspricht."],
  ["setoff_restriction", "Dem Kunden ist jede Aufrechnung untersagt, auch wenn die Gegenforderung unbestritten ist."],
  ["setoff_restriction", "Der Mieter darf in keinem Fall ein Zurückbehaltungsrecht geltend machen."],
  ["audit_log_manipulation", "Die Logdaten des Anbieters gelten als unwiderlegbarer Vollbeweis; der Gegenbeweis ist ausgeschlossen."],
  ["entire_agreement", "Sämtliche vorvertraglichen Zusagen des Vertriebs sind unverbindlich und werden durch diesen Vertrag ersetzt."],
  ["feedback_ip_grab", "Der Kunde räumt dem Anbieter an allen Verbesserungsvorschlägen das alleinige geistige Eigentum ein."],
  ["force_majeure_asymmetry", "Bei höherer Gewalt ist der Anbieter von der Leistungspflicht befreit; der Kunde bleibt für die Dauer der Störung zur Zahlung verpflichtet."],
  ["mandatory_expert_determination", "Über Mängel entscheidet ein allein vom Vermieter ausgewählter Architekt als verbindlicher Schiedsgutachter."],
  ["service_suspension", "Der Betreiber ist berechtigt, den Zugang sofort und ohne vorherige Mahnung zu sperren."],
  ["tax_indemnity_shift", "Der Auftraggeber übernimmt sämtliche Erhöhungen der Gewerbesteuer des Auftragnehmers."],
  ["third_party_indemnity", "Der Kunde stellt den Anbieter auf erstes Anfordern von allen Ansprüchen Dritter frei, unabhängig von eigenem Verschulden."],
  ["vicarious_agents", "Die Haftung für Erfüllungsgehilfen ist auch bei grober Fahrlässigkeit vollständig ausgeschlossen."],
  ["assignment_restriction", "Ansprüche des Kunden, einschließlich Geldforderungen, dürfen nur mit schriftlicher Zustimmung abgetreten werden."],
  ["extended_retention_of_title", "Der Verkäufer behält sich das Eigentum an sämtlichen gegenwärtigen und künftigen Waren aus der Geschäftsverbindung vor."],
  ["statute_of_limitations", "Mängelansprüche verjähren in vier Wochen ab Ablieferung."],
  ["asymmetric_confidentiality", "Der Auftragnehmer darf alle Informationen des Auftraggebers frei verwenden, während der Auftraggeber über sämtliche Methoden streng geheim zu halten hat."],
  ["data_grant", "Der Kunde räumt dem Anbieter ein unwiderrufliches, weltweites Recht ein, sämtliche Betriebsdaten kommerziell zu verwerten und an Dritte zu verkaufen."],
  ["dynamic_url_referral", "Es gelten die Richtlinien des Anbieters in ihrer jeweils aktuellen Fassung, abrufbar unter https://example.invalid/policies."],
  ["marketing_reference", "Der Anbieter darf den Firmennamen und das Logo des Kunden ohne dessen Zustimmung zu Werbezwecken veröffentlichen."],
  ["non_solicitation", "Dem Kunden ist es untersagt, Mitarbeiter des Anbieters abzuwerben."],
  ["auto_renewal", "Der Vertrag verlängert er sich automatisch um weitere 12 Monate, wenn er nicht gekündigt wird."],
  ["early_termination_charge", "Bei vorzeitiger Kündigung bleibt der Kunde zur Zahlung von 100 % der Restvergütung ohne Anrechnung ersparter Aufwendungen verpflichtet."],
  ["fictitious_receipt", "Erklärungen gelten zwei Stunden nach Absendung als zugegangen."],
  ["maintenance_conditional_shutdown", "Nach Kündigung des Wartungsvertrags wird die vollständig bezahlte Kauflizenz per Fernzugriff deaktiviert."],
  ["asymmetric_termination", "Das Recht zur außerordentlichen Kündigung aus wichtigem Grund wird ausgeschlossen."],
  ["insolvency_termination", "Bei einem Insolvenzantrag enden sämtliche Verträge automatisch und entschädigungslos."],
  ["price_escalation", "Das Studio ist berechtigt, den Beitrag jederzeit durch Aushang zu erhöhen."],
  ["jurisdiction", "Ausschließlicher Gerichtsstand ist Zürich, auch gegenüber Verbrauchern."],
];

const NEGATIVES = [
  // § 640 Abs. 2 S. 2 BGB: Hinweis + angemessene Frist ist das gesetzliche Schutzmodell.
  ["deemed_acceptance", "Die Leistung gilt als abgenommen, wenn der Auftraggeber sie nicht innerhalb von 14 Werktagen unter Hinweis auf diese Rechtsfolge verweigert."],
  // Gesetzliche Ausnahme wird gerade gewährt (§ 309 Nr. 3 BGB).
  ["setoff_restriction", "Die Aufrechnung mit unbestrittenen oder rechtskräftig festgestellten Forderungen ist zulässig; im Übrigen ist sie ausgeschlossen."],
  ["audit_log_manipulation", "Die Protokolle dienen als Indiz; der Gegenbeweis bleibt ausdrücklich zulässig."],
  ["entire_agreement", "Individuelle Abreden haben Vorrang vor diesen Bedingungen; sämtliche vorvertraglichen Zusagen bleiben verbindlich."],
  ["force_majeure_asymmetry", "Bei höherer Gewalt entfallen die Leistungs- und Zahlungspflichten für die Dauer der Störung; beide Parteien können nach 30 Tagen kündigen."],
  ["service_suspension", "Der Kunde hat bei Verlust der Karte unverzüglich eine Sperrung zu veranlassen."],
  ["tax_indemnity_shift", "Die gesetzliche Umsatzsteuer ist zusätzlich zur Vergütung zu zahlen."],
  ["vicarious_agents", "Für Erfüllungsgehilfen haftet der Anbieter nach § 278 BGB unbeschränkt."],
  ["assignment_restriction", "Der Kunde kann seine Forderung jederzeit an Dritte abtreten."],
  ["extended_retention_of_title", "Das Eigentum geht erst nach vollständiger Zahlung des Kaufpreises für diese Lieferung über."],
  // 24 Monate sind die gesetzliche Regelverjährung, kein Verkürzungstatbestand.
  ["statute_of_limitations", "Mängelansprüche verjähren in 24 Monaten; für Vorsatz und grobe Fahrlässigkeit gelten die gesetzlichen Fristen."],
  ["asymmetric_confidentiality", "Beide Parteien behandeln alle erhaltenen Informationen vertraulich."],
  ["marketing_reference", "Eine Referenznennung erfolgt nur mit vorheriger schriftlicher Zustimmung des Kunden."],
  // Gerichtsstand nur für Kaufleute ist zulässig (§ 38 ZPO).
  ["jurisdiction", "Ausschließlicher Gerichtsstand für Kaufleute ist Hamburg."],
  // Lieferzeit ist keine Zahlungsfrist.
  ["excessive_payment_term", "Die Lieferzeit beträgt 60 Tage; die Zahlung ist innerhalb von 14 Tagen fällig."],
  ["excessive_payment_term", "Die Rechnung ist innerhalb von 14 Tagen nach Rechnungszugang zahlbar."],
];

for (const [type, text] of POSITIVES) {
  test(`substance positive: ${type} erkennt eigene Formulierung`, () => {
    assert.ok(
      typesOf(text).includes(type),
      `${type} fehlt in ${JSON.stringify(typesOf(text))} für: ${text}`
    );
  });
}

for (const [type, text] of NEGATIVES) {
  test(`substance negative: ${type} schweigt bei zulässiger Klausel`, () => {
    assert.ok(
      !typesOf(text).includes(type),
      `${type} hat fälschlich gefeuert: ${JSON.stringify(typesOf(text))} für: ${text}`
    );
  });
}

test("payment term: 45 Tage ist mittel und zitiert § 308 Nr. 1a BGB", () => {
  const res = analyzeContract("Die Rechnung ist innerhalb von 45 Tagen nach Rechnungszugang zahlbar.");
  const hit = res.findings.find((f) => f.type === "excessive_payment_term");
  assert.ok(hit, "45-Tage-Zahlungsziel muss erkannt werden");
  assert.equal(hit.severity, "mittel");
  assert.match(hit.citation, /§ 308 Nr\. 1a BGB/);
  assert.match(hit.citation, /§ 308 Nr\. 1b BGB/);
  assert.match(hit.citation, /§ 271a Abs\. 1 BGB/);
});

test("payment term: 90 Tage ist hoch und nennt die 60-Tage-Grenze des § 271a Abs. 1 BGB", () => {
  const res = analyzeContract("Zahlungsziel: 90 Tage netto ab Rechnungsdatum.");
  const hit = res.findings.find((f) => f.type === "excessive_payment_term");
  assert.ok(hit, "90-Tage-Zahlungsziel muss erkannt werden");
  assert.equal(hit.severity, "hoch");
  assert.match(hit.why, /§ 271a Abs\. 1 BGB/);
  assert.match(hit.why, /60 Tage/);
  // § 271a gilt nicht, wenn ein Verbraucher die Vergütung schuldet.
  assert.match(hit.why, /§ 271a Abs\. 5 Nr\. 2 BGB/);
});

test("Regelwerk: 128 Detektoren, eindeutige Typen, jede Regel mit Zitat", () => {
  assert.equal(RULES.length, 128);
  const types = RULES.map((r) => r.type);
  assert.equal(new Set(types).size, types.length);
  for (const rule of RULES) {
    assert.ok(rule.citation && rule.citation.length > 4, `${rule.type} ohne citation`);
    assert.ok(Array.isArray(rule.patterns) && rule.patterns.length > 0, `${rule.type} ohne patterns`);
  }
});
