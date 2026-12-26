import test from "node:test";
import assert from "node:assert/strict";

import { analyzeContract } from "../src/analyze.js";

/**
 * Neue und erweiterte Detektoren aus der Fresh-AGB-Kampagne.
 *
 * Jeder Typ wird dreifach geprüft:
 *   POSITIVE   – eine marktübliche Klausel, die erkannt werden muss,
 *   LAWFUL     – die gesetzeskonforme Gegenprobe, die schweigen muss,
 *   NEAR_MISS  – eine grenzwertige Klausel aus derselben Familie, die NICHT
 *                feuern darf (Fehlalarm auf zulässiger Klausel wiegt schwerer
 *                als eine Lücke).
 */

const typesOf = (text) => analyzeContract(text).findings.map((f) => f.type);

const POSITIVE = [
  // Neue Klauseltypen
  ["unilateral_instruction", "Der Auftraggeber ist berechtigt, dem Auftragnehmer jederzeit Weisungen zur Art und Weise der Leistungserbringung zu erteilen."],
  ["unilateral_instruction", "Der Auftraggeber darf dem Auftragnehmer zusätzliche Aufgaben übertragen, die nicht Gegenstand dieses Vertrags sind; die Vergütung bleibt unverändert."],
  ["unilateral_instruction", "Wir behalten uns vor, dem Dienstleister den Einsatzort und die Einsatzzeiten jederzeit neu zuzuweisen."],
  ["warranty_exclusion", "Die Gewährleistung für Sach- und Rechtsmängel wird ausgeschlossen, soweit gesetzlich zulässig."],
  ["warranty_exclusion", "Die gesetzlichen Mängelrechte werden auf das Recht zur Nachbesserung beschränkt; Minderung, Rücktritt und Schadensersatz sind ausgeschlossen."],
  ["warranty_exclusion", "Für Mängel, die nach der Abnahme auftreten, wird nicht eingestanden; eine Nachbesserung erfolgt ausschließlich nach Wahl des Anbieters."],
  ["data_processing_deficit", "Der Anbieter verarbeitet personenbezogene Daten als Auftragsverarbeiter; ein Auftragsverarbeitungsvertrag ist nicht erforderlich."],
  ["data_processing_deficit", "Der Anbieter darf Unterauftragsverarbeiter ohne Zustimmung des Kunden einsetzen."],
  ["data_processing_deficit", "Der Anbieter ist berechtigt, personenbezogene Daten für eigene Zwecke zu nutzen, soweit dies wirtschaftlich vorteilhaft ist."],
  // Erweiterte Stammdetektoren
  ["setoff_restriction", "Der Kunde kann mit Ansprüchen nicht aufrechnen."],
  ["setoff_restriction", "Gegenüber unseren Entgeltforderungen können Sie nicht aufrechnen."],
  ["assignment_restriction", "Der Kunde darf seine Rechte nur mit Zustimmung des Anbieters abtreten."],
  ["assignment_restriction", "Ansprüche gegen uns können nicht an Dritte abgetreten werden."],
  ["non_compete", "Für zwölf Monate nach Beendigung des Vertrags ist es dem Dienstleister untersagt, Kunden des Auftraggebers zu betreuen."],
  ["non_compete", "Der Vertriebspartner wird für 18 Monate nach Auslaufen des Vertrags keine konkurrierenden Produkte vertreiben."],
  ["burden_of_proof", "Es wird vermutet, dass eine Störung auf einer unsachgemäßen Nutzung durch den Kunden beruht."],
  ["burden_of_proof", "Der Kunde hat die Vollständigkeit und Richtigkeit der von ihm gelieferten Daten zu beweisen; eine Beweiserleichterung besteht nicht."],
  ["price_escalation", "Die Vergütung erhöht sich jährlich automatisch um 5 %, unabhängig von der tatsächlichen Kostenentwicklung."],
  ["deemed_acceptance", "Eine spätere Geltendmachung ist ausgeschlossen, auch bei versteckten Mängeln."],
  ["notice_period", "Der Kunde ist an die neunmonatige Kündigungsfrist zum Ende der jeweiligen Zweijahresperiode gebunden."],
  ["notice_period", "Es gilt eine sechsmonatige Kündigungsfrist zum Laufzeitende."],
];

const LAWFUL = [
  ["unilateral_instruction", "Weisungen des Auftraggebers sind nur verbindlich, soweit sie den vereinbarten Leistungsumfang betreffen und in Textform erteilt werden."],
  ["unilateral_instruction", "Zusätzliche Aufgaben übernimmt der Auftragnehmer ausschließlich gegen gesonderte Vergütung."],
  ["warranty_exclusion", "Die gesetzliche Mängelhaftung bleibt unberührt."],
  ["warranty_exclusion", "Mängel sind unverzüglich nach Entdeckung zu melden; die gesetzlichen Rechte des Kunden bleiben unberührt."],
  ["data_processing_deficit", "Die Pflichten nach Art. 28 DSGVO werden in einem gesonderten Auftragsverarbeitungsvertrag geregelt."],
  ["data_processing_deficit", "Unterauftragsverarbeiter werden nur mit vorheriger Zustimmung des Kunden eingesetzt."],
  ["setoff_restriction", "Die Aufrechnung mit unbestrittenen oder rechtskräftig festgestellten Forderungen bleibt zulässig."],
  ["assignment_restriction", "Die Abtretung von Geldforderungen bleibt nach § 354a HGB zulässig."],
  ["assignment_restriction", "Die Abtretung bedarf der Zustimmung des Anbieters; die Zustimmung darf nicht unbillig verweigert werden."],
  ["non_compete", "Ein nachvertragliches Wettbewerbsverbot besteht nicht."],
  ["non_compete", "Für die Dauer von zwölf Monaten nach Vertragsende wird eine Karenzentschädigung in Höhe von 50 % der zuletzt bezogenen Vergütung gezahlt."],
  ["burden_of_proof", "Der Kunde trägt die Beweislast für Umstände, die ausschließlich in seiner eigenen Sphäre liegen."],
  ["price_escalation", "Die Preise werden an den Verbraucherpreisindex angepasst; der Kunde kann den Vertrag zum Zeitpunkt der Anpassung kündigen."],
  ["deemed_acceptance", "Die Leistung gilt als abgenommen, wenn der Auftraggeber nicht innerhalb von 14 Werktagen Mängel rügt; auf diese Folge wird ausdrücklich hingewiesen."],
  ["notice_period", "Die Kündigungsfrist beträgt drei Monate zum Monatsende und gilt für beide Parteien."],
];

const NEAR_MISS = [
  ["warranty_exclusion", "Die Gewährleistung für zugesicherte Eigenschaften richtet sich nach den gesetzlichen Vorschriften."],
  ["unilateral_instruction", "Der Auftraggeber kann im Rahmen der vereinbarten Leistungsbeschreibung Einzelheiten der Ausführung bestimmen."],
  ["data_processing_deficit", "Der Anbieter verarbeitet personenbezogene Daten ausschließlich auf dokumentierte Weisung des Kunden."],
  ["burden_of_proof", "Es wird vermutet, dass die Angaben des Kunden richtig und vollständig sind."],
  ["setoff_restriction", "Eine Aufrechnung ist nur mit unbestrittenen oder rechtskräftig festgestellten Forderungen zulässig."],
  ["non_compete", "Der Dienstleister wahrt die Interessen des Auftraggebers während der Vertragslaufzeit."],
  ["assignment_restriction", "Die Übertragung von Pflichten des Anbieters auf einen Dritten bedarf der Zustimmung des Kunden."],
  ["unilateral_instruction", "Der Auftragnehmer kann die Ausführung verweigern, bis eine schriftliche Änderungsvereinbarung geschlossen ist."],
];

test("fresh detectors: marktübliche Klauseln werden erkannt", () => {
  const missing = POSITIVE.filter(([type, text]) => !typesOf(text).includes(type)).map(
    ([type, text]) => `${type}: ${text}`
  );
  assert.deepEqual(missing, []);
});

test("fresh detectors: gesetzeskonforme Gegenproben bleiben still", () => {
  const fired = LAWFUL.filter(([type, text]) => typesOf(text).includes(type)).map(
    ([type, text]) => `${type}: ${text} -> ${typesOf(text).join(", ")}`
  );
  assert.deepEqual(fired, []);
});

test("fresh detectors: grenzwertige Klauseln lösen den Typ nicht aus", () => {
  const fired = NEAR_MISS.filter(([type, text]) => typesOf(text).includes(type)).map(
    ([type, text]) => `${type}: ${text} -> ${typesOf(text).join(", ")}`
  );
  assert.deepEqual(fired, []);
});

test("fresh detectors: Doppelbefund vermieden — Kündigungsfrist gehört zu notice_period", () => {
  const text =
    "Während der Auftraggeber an die vorstehende neunmonatige Kündigungsfrist gebunden ist, ist die Agentur berechtigt, den Vertrag jederzeit ohne Angabe von Gründen mit einer Frist von drei Werktagen zu kündigen.";
  const types = typesOf(text);
  assert.ok(types.includes("notice_period"), "notice_period muss greifen");
  assert.ok(
    !types.includes("unilateral_convenience_termination"),
    "kein Doppelbefund für dieselbe Klausel: notice_period ist der spezifischere Typ"
  );
});

test("fresh detectors: Kündigungsfrist-Komposita werden zerlegt", () => {
  assert.ok(typesOf("Der Kunde ist an die neunmonatige Kündigungsfrist gebunden.").includes("notice_period"));
  assert.ok(typesOf("Es gilt eine zweijährige Kündigungsfrist.").includes("notice_period"));
  // Kurze, symmetrische Fristen bleiben unbeanstandet.
  assert.ok(!typesOf("Die Kündigungsfrist beträgt drei Monate für beide Parteien.").includes("notice_period"));
});
