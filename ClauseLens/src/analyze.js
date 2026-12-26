"use strict";

import { segmentSentences, lineStartsOf, lineOf, normalizeText } from "./textio.js";
import { mergeConfig } from "./config.js";
import { buildAnalysisContext, contextAllows, contextForClause, normalizeContext, DEFAULT_CONTEXT } from "./context.js";
import { RDG_DISCLAIMER } from "./licensing.js";
import { TIER11_RULES } from "./rules_tier11.js";
import { TIER12_RULES, TIER12_SUPPLEMENTS, TIER12_FAST_TEST_EXTENSIONS } from "./rules_tier12.js";
import { TIER13_SUPPLEMENTS, TIER13_FAST_TEST_EXTENSIONS } from "./rules_tier13.js";
import { buildRiskProfile } from "./riskprofile.js";
import { evaluatePlaybook, validatePlaybook } from "./playbook-core.js";

export const SEVERITIES = Object.freeze(["niedrig", "mittel", "hoch"]);
export const SEVERITY_WEIGHT = Object.freeze({ niedrig: 2, mittel: 7, hoch: 15 });
const RANK = { niedrig: 1, mittel: 2, hoch: 3 };

const NUM_WORDS = {
  ein: 1, eine: 1, einem: 1, einen: 1, eines: 1, eins: 1,
  zwei: 2, drei: 3, vier: 4, "f\u00fcnf": 5, sechs: 6, sieben: 7,
  acht: 8, neun: 9, zehn: 10, elf: 11, "zw\u00f6lf": 12,
  dreizehn: 13, vierzehn: 14, "f\u00fcnfzehn": 15, sechzehn: 16,
  siebzehn: 17, achtzehn: 18, neunzehn: 19,
  zwanzig: 20, "drei\u00dfig": 30, dreissig: 30, vierzig: 40,
  "f\u00fcnfzig": 50, sechzig: 60, siebzig: 70, achtzig: 80, neunzig: 90,
  vierundzwanzig: 24, sechsunddrei\u00dfig: 36, sechsunddreissig: 36,
  zweiundzwanzig: 22, "f\u00fcnfundzwanzig": 25, sechsundzwanzig: 26,
  dreiundzwanzig: 23, einundzwanzig: 21, achtundvierzig: 48, zweiundsiebzig: 72,
};

const NUM_ONES = {
  ein: 1, eins: 1, zwei: 2, drei: 3, vier: 4, "f\u00fcnf": 5, sechs: 6,
  sieben: 7, acht: 8, neun: 9,
};
const NUM_TENS = {
  zwanzig: 20, "drei\u00dfig": 30, dreissig: 30, vierzig: 40,
  "f\u00fcnfzig": 50, sechzig: 60, siebzig: 70, achtzig: 80, neunzig: 90,
};
const NUM_TEENS = {
  zehn: 10, elf: 11, "zw\u00f6lf": 12, dreizehn: 13, vierzehn: 14,
  "f\u00fcnfzehn": 15, sechzehn: 16, siebzehn: 17, achtzehn: 18, neunzehn: 19,
};

/** Parst deutsche Zahlwörter (inkl. Komposita wie "sechsunddreißig"). */
export function parseGermanNumber(raw) {
  if (typeof raw !== "string") return undefined;
  const w = raw.toLowerCase();
  if (/^\d+$/.test(w)) return parseInt(w, 10);
  if (Object.prototype.hasOwnProperty.call(NUM_WORDS, w)) return NUM_WORDS[w];
  const m = w.match(/^([a-z\u00e4\u00f6\u00fc\u00df]+)und([a-z\u00e4\u00f6\u00fc\u00df]+)$/);
  if (m) {
    const one = NUM_ONES[m[1]] ?? NUM_TEENS[m[1]];
    const tens = NUM_TENS[m[2]];
    if (one && tens) return one + tens;
  }
  // Hunderter-Komposita: "einhundertachtzig", "zweihundert", "einhundert(und)zehn"
  const h = w.match(/^(ein|eins|zwei|drei|vier|f(?:ü|ue)nf|sechs|sieben|acht|neun)hundert([a-z\u00e4\u00f6\u00fc\u00df]*)$/);
  if (h) {
    const base = (NUM_ONES[h[1]] ?? 1) * 100;
    if (!h[2]) return base;
    const rest = parseGermanNumber(h[2].replace(/^und(?=.)/, ""));
    if (rest) return base + rest;
  }
  return undefined;
}

const UNIT_MONTH_FACTOR = (unit) => {
  const u = unit.toLowerCase();
  if (u.startsWith("monat")) return 1;
  if (u.startsWith("woch")) return 7 / 30.44;
  if (u.startsWith("jahr")) return 12;
  if (u.startsWith("tag")) return 1 / 30.44;
  return NaN;
};

/** Extrahiert Zeiträume ("sechs Monate", "4 Wochen") als Monatswerte. */
export function parseDurationsMonths(sentence) {
  const re =
    /(?:\b|\()(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\)?\s*(?:\([^\)]+\)\s*)?(?:kalender)?(monat(?:e|en|es|s)?|woc(?:he|hen)|jahr(?:e|es|en|s)?|tag(?:e|en|s)?)\b/gi;
  const out = [];
  let m;
  while ((m = re.exec(sentence))) {
    const n = parseGermanNumber(m[1]);
    if (!Number.isFinite(n)) continue;
    const months = n * UNIT_MONTH_FACTOR(m[2]);
    if (Number.isFinite(months)) out.push(months);
  }
  return out;
}

function fmtMonths(m) {
  return String(Math.round(m * 10) / 10).replace(".", ",");
}

// Einzelne Zeilenumbrüche (PDF-Zeilen, Seitenumbrüche) werden für das
// Muster-Matching wie Leerzeichen behandelt; Absatzgrenzen (\n\n) bleiben
// erhalten, damit Muster weiterhin nicht über Absätze hinweg greifen.
export function flattenLineBreaks(text) {
  return text
    .replace(/(?<!\n)\n(?!\n)/g, " ")
    .replace(/[ \t]+/g, " ");
}

// Muster greifen auch auf Formulierungen, die in sauberen Kontrollklauseln vorkommen
// (Zustimmungsvorbehalt, symmetrische Kuendigung, gesetzlich zwingende Haftung).
// Diese Ausschluesse verhindern den False Positive, ohne das Muster zu entfernen.
const MATCH_VETO = {
  jurisdiction: [
    /(?:sofern|wenn|ist|sind|f(?:ü|ue)r)\s+(?:der\s+)?(?:kunde|auftraggeber|besteller|mieter|leasingnehmer|partner)\s+(?:kaufmann|vollkaufmann)/i,
    // Eine Beschränkung auf Kaufleute ist zulässig. Erstreckt die Klausel den
    // Gerichtsstand aber ausdrücklich auch auf Verbraucher/Nichtkaufleute, ist
    // genau das der unzulässige Teil (§ 38 ZPO) und darf nicht vetoed werden.
    /^(?![\s\S]*(?:verbrauchern|nichtkaufleuten))[\s\S]*(?:kaufleute|vollkaufleute|kaufmann\b|vollkaufmann\b|handelsgesetzbuch|hgb)/i,
    /juristische\s+person\s+des\s+öffentlichen\s+rechts|öffentlich-rechtliche[s]?\s+sondervermögen/i,
    /§\s*38\s*(?:abs\.\s*1\s*)?zpo|§\s*29a\s*zpo/i,
    /gerichtsstand\s+der\s+belegenheit/i,
  ],
  penalty: [
    /(?:tats(?:ä|ae)chlich\s+entstandenen?\s+(?:bankgeb(?:ü|ue)hren|geb(?:ü|ue)hren|kosten|schaden)|nachweis\s+(?:eines\s+)?geringeren\s+schadens\s+bleibt)/i,
  ],
  commercial_agent_commission_territory_deficit: [
    // Beirats-, Organ- und Arbeitnehmervergütung ist keine Handelsvertreter-
    // provision; ohne diesen Veto zog die allgemeine Abgeltungsformel auch
    // Aufhebungs- und Beiratsklauseln in die Handelsvertreter-Familie.
    /(?:Beirat|Arbeitnehmer|Arbeitsverh(?:ä|ae)ltnis|Aufhebungsvertrag)/i,
  ],
  subcontractor_uncontrolled: [
    /(?:nur\s+(?:mit|nach)|erst\s+nach)\s+(?:vorheriger\s+|schriftlicher\s+)?(?:zustimmung|einwilligung|genehmigung|freigabe|information|ank(?:ü|ue)ndigung)/i,
    /wenn\s+(?:er|sie|es)\s+(?:dies|den\s+Einsatz|die\s+Beauftragung)[^.!?;:\n]{0,70}?(?:mitteilt|informiert|anzeigt)/i,
  ],
  excessive_survival: [
    /(?:preise|konditionen|verg(?:ü|ue)tung|entgelte|bedingungen)[^.!?;:\n]{0,60}?(?:gelten|bleiben)[^.!?;:\n]{0,40}?unver(?:ä|ae)ndert/i,
  ],
  marketing_reference: [
    /(?:nicht|keine|keinen)[^.!?;:\n]{0,50}?(?:als\s+referenz|in\s+(?:pressemitteilungen|angeboten|fallstudien|werbung|kundenlisten)|referenzkunde)/i,
    /ohne\s+(?:als\s+referenz|referenznennung|nennung\s+als\s+referenz)/i,
  ],
  notice_period: [
    /(?:beide\s+(?:parteien|seiten|vertragspartner)|jede\s+(?:partei|seite))[^.!?;:\n]{0,120}?(?:k(?:ü|ue)ndigen|beenden|beendigen)/i,
  ],
  liability: [
    /unbeschr(?:ä|ae)nkt[^.!?;:\n]{0,80}?(?:vorsatz|grobe\s+fahrl(?:ä|ae)ssigkeit)|(?:vorsatz|grobe\s+fahrl(?:ä|ae)ssigkeit)[^.!?;:\n]{0,80}?unbeschr(?:ä|ae)nkt/i,
    /unbeschr(?:ä|ae)nkt[^.!?;:\n]{0,80}?(?:leben|k(?:ö|oe)rper|gesundheit)|(?:leben|k(?:ö|oe)rper|gesundheit)[^.!?;:\n]{0,80}?unbeschr(?:ä|ae)nkt/i,
    /\bder\s+(?:anbieter|auftragnehmer|lizenzgeber|dienstleister|hersteller|verk(?:ä|ae)ufer|vermieter\w*|sponsor)\b[^.!?;:\n]{0,70}?(?:stellt|stellen|h(?:ä|ae)lt|halten)[^.!?;:\n]{0,70}?\bfrei\b/i,
    /(?:kardinalpflicht|wesentliche[nr]?\s+vertragspflicht)[^.!?;:\n]{0,80}?(?:vertragstypisch|vorhersehbar)(?![\s\S]{0,120}?(?:monatsverg(?:ü|ue)tung|monatsmiete|auftragssumme|\d+[\d.,]*\s*(?:eur|euro|chf)|\d+\s*(?:%|prozent)))/i,
    /(?:wiederherstellungsaufwand|typischen\s+wiederherstellungsaufwand)[^.!?;:\n]{0,80}?(?:beschr(?:ä|ae)nkt|begrenzt)/i,
    /(?:leicht|leichte|leichter|einfache|einfacher)\s+fahrl(?:ä|ae)ssig\w*[^.!?;:\n]{0,80}?nicht\s+wesentliche[nr]?\s+vertragspflicht[^.!?;:\n]{0,40}?ausgeschlossen/i,
    /(?:stellt[^.!?;:\n]{0,80}?zur\s+verf(?:ü|ue)gung|zur\s+verf(?:ü|ue)gung\s+(?:zu\s+)?stellen|vor\s+schadsoftware\s+zu\s+sch(?:ü|ue)tzen)/i,
    // Urheberbeteiligung ist kein Haftungsausschluss; die allgemeine
    // "weitergehende Ansprüche ausgeschlossen"-Formel darf sie nicht ziehen.
    /Missproportion|Beteiligung\s+(?:des\s+Urhebers|an\s+der\s+Verwertung)|Urheber[^.!?;:\n]{0,100}?Beteiligung/i,
  ],
  asymmetric_termination: [
    /Verwertung\s+(?:der|von)\s+Sicherheit|Sicherungsgeber|Mindestpreis/i,
  ],
  consumer_ordering_deficit: [
    /Innenprovision|Provision[^.!?;:\n]{0,180}?nicht\s+mitgeteilt/i,
  ],
  unilateral_change: [
    // Negierte einseitige Aenderung ist die Kontrollklausel, kein Aenderungsvorbehalt.
    /nicht\s+einseitig\w*[^.!?;:\n]{0,40}?(?:ge(?:ä|ae)ndert|ange(?:passt|glichen)|eingeschr(?:ä|ae)nkt|modifiziert)/i,
    /(?:anerkannten\s+regeln\s+der\s+technik|baustrom\s+und\s+bauwasser)/i,
  ],
  statute_of_limitations: [
    /(?:nach\s+den\s+gesetzlichen\s+vorschriften|gesetzlichen\s+vorschriften)[^.!?;:\n]{0,50}?(?:in\s+zwei\s+jahren|zwei\s+jahre|\b2\s+jahre)/i,
    /gesetzlichen?\s+(?:verj(?:ä|ae)hrungs)?frist(?:en)?/i,
    // Regelverjährung von drei Jahren ab Kenntnis ist das gesetzliche Maß,
    // keine Verkürzung; die Verlängerung ("sondern erst drei Jahre") bleibt Falle.
    /verj(?:ä|ae)hren\s+in\s+(?:drei|3)\s+jahren\s+ab\s+kenntnis/i,
  ],
};

function collectPerSentence(rule, sentences, only = null, extra = null) {
  const out = [];
  const vetoes = MATCH_VETO[rule.type];
  // Grossvertraege wiederholen Standardformulierungen hundertfach. Der Treffer
  // haengt nur am Satztext, nicht an seiner Position; identische Texte werden
  // daher je Regel einmal ausgewertet. Das aendert das Ergebnis nicht, senkt
  // aber die Laufzeit auf grossen Dokumenten deutlich.
  const memo = new Map();
  sentences.forEach((s, i) => {
    if (only && !only.has(s)) return;
    const matchText = sentenceMatchText(s, extra, SEMICOLON_FAMILIES.has(rule.type));
    let sev = memo.get(matchText);
    if (sev === undefined) {
      sev = null;
      const severityFn = typeof rule.severity === "function";
      for (const re of rule.patterns || []) {
        // Nur Regeln mit einer Severity-Funktion brauchen den Match-Array;
        // alle anderen kommen mit dem allokationsfreien test() aus.
        let m = null;
        if (severityFn) {
          m = re.exec(matchText);
          if (!m) continue;
        } else if (!re.test(matchText)) {
          continue;
        }
        if (vetoes && vetoes.some((v) => v.test(matchText))) continue;
        sev = severityFn ? rule.severity(matchText, m) : rule.severity;
        break; // max. ein Treffer pro Regel und Satz -> Dedup auf Satzebene
      }
      memo.set(matchText, sev || null);
    }
    if (sev) out.push({ i, severity: sev });
  });
  return out;
}

// Newer doctrinal families often state subject and consequence across a
// semicolon or a short second sentence. Evaluate a bounded three-sentence
// window so the detector still sees the complete legal proposition without
// matching across an entire document.
function collectWindow(rule, sentences, span = 3) {
  const out = [];
  const vetoes = MATCH_VETO[rule.type];
  for (let i = 0; i < sentences.length; i++) {
    const window = sentences
      .slice(i, i + span)
      .map((sentence) => sentence.text)
      .join(" ");
    for (const re of rule.patterns || []) {
      if (!re.test(window)) continue;
      if (vetoes && vetoes.some((v) => v.test(window))) break;
      const sev =
        typeof rule.severity === "function" ? rule.severity(window) : rule.severity;
      if (sev) out.push({ i, severity: sev });
      break;
    }
  }
  return out;
}

// Like collectWindow, but never joins across a blank-line paragraph boundary.
// This keeps a clause's own semicolon-separated parts together without letting
// the detector borrow a cue from the next unrelated clause in a document.
function collectParagraphWindow(rule, sentences, text, span = 3) {
  const out = [];
  const vetoes = MATCH_VETO[rule.type];
  for (let i = 0; i < sentences.length; i += 1) {
    // Das Semikolon ist ein Binnenzeichen der Klausel, kein Absatzende.
    // Es wird beim Zusammenziehen entfernt, damit Muster, die `;` aus
    // Sicherheitsgruenden ausschliessen, die vollstaendige Proposition sehen.
    let window = sentences[i].text.replace(/;\s*$/, "");
    for (let j = i + 1; j < Math.min(sentences.length, i + span); j += 1) {
      const between = text.slice(sentences[j - 1].end, sentences[j].start);
      if (/\r?\n[ \t]*\r?\n/.test(between)) {
        // Amtliche und kautelarjuristische Texte setzen nummerierte
        // Unterabsaetze durch eine Leerzeile. Der naechste Absatz gehoert
        // dann noch zur selben Klausel; ein unnummerierter neuer Absatz
        // beendet das Fenster weiterhin.
        const next = sentences[j].text.trimStart();
        if (!/^(?:\(\d+\)|\([a-zA-Z]\)|\d+[.)])\s/.test(next)) break;
        if (
          rule.type === "penalty" &&
          !/(?:Mahnpauschale|Mahngeb(?:ü|ue)hr|Zahlungserinnerung|Vertragsstrafe|Pauschale|Bu(?:ß|ss)e|Versto(?:ß|ss)|Verpflichtung|Vertraulichkeit)/i.test(window)
        ) break;
      }
      window += ` ${sentences[j].text.replace(/;\s*$/, "")}`;
    }
    for (const re of rule.patterns || []) {
      if (!re.test(window)) continue;
      if (vetoes && vetoes.some((v) => v.test(window))) break;
      const sev =
        typeof rule.severity === "function" ? rule.severity(window) : rule.severity;
      if (sev) out.push({ i, severity: sev });
      break;
    }
  }
  return out;
}

// Engine-Hotpath: Satztexte werden pro Regel erneut geglaettet. Die Memoisierung
// pro Satzobjekt (WeakMap) spart bei vielen Regeln x vielen Saetzen den Grossteil
// der String-Operationen, ohne das Matching-Verhalten zu veraendern.
const flattenedSentenceCache = new WeakMap();

function flattenSentence(sentence) {
  let cached = flattenedSentenceCache.get(sentence);
  if (cached === undefined) {
    cached = flattenLineBreaks(sentence.text);
    flattenedSentenceCache.set(sentence, cached);
  }
  return cached;
}

// Ein Satz kann seinen Tatbestand ueber den Absatzumbruch hinweg (continuation)
// oder ueber einen aufgeloesten Anlagenverweis (extra) tragen.
const plainMatchTextCache = new WeakMap();

function sentenceMatchText(sentence, extra = null, includeSemicolon = false) {
  if (!extra && !includeSemicolon) {
    const cached = plainMatchTextCache.get(sentence);
    if (cached !== undefined) return cached;
    let text = flattenSentence(sentence);
    if (sentence.prefix) text = sentence.prefix + " " + text;
    if (sentence.continuation) text += " " + sentence.continuation;
    plainMatchTextCache.set(sentence, text);
    return text;
  }
  let text = flattenSentence(sentence);
  if (sentence.prefix) text = sentence.prefix + " " + text;
  if (sentence.continuation) text += " " + sentence.continuation;
  if (includeSemicolon && sentence.semicolonNext) {
    // Der Semikolon-Anschluss ist derselbe Regelungszusammenhang; das
    // Trennzeichen darf den Tatbestand nicht zerreissen.
    text = text.replace(/;\s*$/, "") + " " + sentence.semicolonNext;
  }
  if (extra && extra.has(sentence)) text += " " + extra.get(sentence);
  return text;
}

// Nur fuer Regeltypen, deren Tatbestand typischerweise ueber ein Semikolon
// laeuft (Zustimmung/Widerruf, Drittlandtransfer, Loeschung/Rueckgabe).
const SEMICOLON_FAMILIES = new Set([
  "subcontractor_uncontrolled",
  "international_data_processing",
  "data_processing_deficit",
  "marketing_reference",
  "written_form_trap",
  "deemed_acceptance",
  "employment_unwaivable_right",
  "tenancy_deposit_repair",
  "consumer_ordering_deficit",
  "withdrawal_restriction",
  "warranty_exclusion",
  "arbitration_access_barrier",
  "statute_of_limitations",
  "service_suspension",
  "contract_transfer_without_consent",
  "asymmetric_confidentiality",
  "unreasonable_audit",
]);

// Layoutumbrueche reissen Klauseln an Absatzgrenzen auf ("... wird eine," /
// "pauschale Abstandszahlung ..."). Ein Satz, der mit Komma endet und am
// Absatzende steht, wird fuer das Matching an den Folgeabsatz gehaengt; die
// Fundstelle bleibt der abgebrochene Satz.
function attachContinuations(sentences, text) {
  for (let i = 0; i + 1 < sentences.length; i++) {
    const cur = sentences[i];
    const gap = text.slice(cur.end, sentences[i + 1].start);
    // Ein Semikolon trennt keine Klausel: "... Zustimmung; ein Widerruf ist
    // ausgeschlossen" ist ein Regelungszusammenhang und muss als solcher
    // gewürdigt werden. Der Befund bleibt am ersten Teilsatz verankert.
    if (/;\s*$/.test(cur.text) && !/\n[ \t]*\n/.test(gap)) {
      cur.semicolonNext = flattenLineBreaks(sentences[i + 1].text);
      continue;
    }
    if (!/,\s*$/.test(cur.text)) continue;
    if (!/\n[ \t]*\n/.test(gap)) continue;
    cur.continuation = flattenLineBreaks(sentences[i + 1].text);
  }
  // Umgekehrter Fall: ein Absatz beginnt klein ("gilt unwiderlegbar ...",
  // "sowie für einen Zeitraum ...") und ist grammatisch vom vorigen Absatz
  // abhängig. Der Kontext wird für das Matching vorangestellt, die Fundstelle
  // bleibt aber der abhängige Absatz — sonst wandert der Befund in die
  // Überschrift oder die Nachbarklausel.
  for (let i = 1; i < sentences.length; i++) {
    const cur = sentences[i];
    const first = cur.text.trimStart();
    if (!/^[a-zäöüß]|^(?:sowie|und|oder|gilt|gelten|ist|sind|bleibt|bleiben)\b/.test(first)) continue;
    const gap = text.slice(sentences[i - 1].end, cur.start);
    if (!/\n[ \t]*\n/.test(gap)) continue;
    cur.prefix = flattenLineBreaks(sentences[i - 1].text);
  }
}

// Ein Verweis auf eine Anlage liefert den Tatbestand nicht im verweisenden Absatz
// ("Die in Anlage 2 Ziffer 1 geregelte Massnahme gilt ..."). Der Verweis wird fuer
// das Matching aufgeloest, damit die Fundstelle am verweisenden Satz steht.
const ANNEX_REF_RE =
  /(?:anlage|anhang|annex|nachtrag)\s*(\d+)[^.!?;:\n]{0,40}?(?:ziffer|ziff\.?|nr\.?|abschnitt|punkt)\s*(\d+)/i;

const ANNEX_ITEM_RE = (item) =>
  new RegExp(
    "(?:^|\\n)[ \\t]*(?:\\(\\s*" + item + "\\s*\\)|" + item + "\\s*[.)]\\s|ziffer\\s*" + item + "\\b)",
    "i"
  );

// Mehrere Vorkommen von "Anlage N" sind moeglich: der verweisende Absatz selbst und
// die Ueberschrift der Anlage. Der erste Kandidat, der einen echten Anlagenpunkt
// liefert (und nicht wieder ein Verweis ist), gewinnt.
function resolveAnnexItem(text, n, item) {
  const head = new RegExp("anlage\\s*" + n + "\\b", "gi");
  const itemRe = ANNEX_ITEM_RE(item);
  const starts = [];
  let m;
  while ((m = head.exec(text))) starts.push(m.index);
  // Von hinten suchen: die Anlage selbst steht meist nach ihren Verweisen.
  for (const at of starts.reverse()) {
    const rest = text.slice(at);
    const next = rest.slice(1).search(new RegExp("\\n[^\\n]{0,40}?anlage\\s*\\d+\\b", "i"));
    const region = next < 0 ? rest : rest.slice(0, next + 1);
    for (const para of region.split(/\n\s*\n/)) {
      if (!itemRe.test(para)) continue;
      const flat = flattenLineBreaks(para);
      if (ANNEX_REF_RE.test(flat)) continue;
      return flat;
    }
  }
  return null;
}

function attachCrossRefs(sentences, text) {
  for (const s of sentences) {
    const m = ANNEX_REF_RE.exec(flattenSentence(s));
    if (!m) continue;
    const item = resolveAnnexItem(text, m[1], m[2]);
    if (item) s.crossRefText = item;
  }
}

// Context helpers for the two families whose legal assessment changes with the
// five-axis model. They are deliberately local to the rule definitions so the
// detector corpus remains independent of any one document.
function autoRenewalPeriod(text) {
  const m = String(text || "").match(
    /verl(?:ä|ae)ngert\s+sich[\s\S]{0,100}?um\s+(?:jeweils\s+)?(?:weitere\s+)?(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\s*(?:kalender)?(monat|jahr)/i
  );
  if (!m) return null;
  const n = parseGermanNumber(m[1]);
  return Number.isFinite(n) ? n * UNIT_MONTH_FACTOR(m[2]) : null;
}

function autoRenewalNotice(text) {
  const m = String(text || "").match(
    /(?:sp(?:ä|ae)testens|frist\s+von|innerhalb\s+von|vor\s+ablauf[^.!?;:\n]{0,30}?)\s*(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\s*(tag(?:e|en)?|woche(?:n)?|monat(?:e|en)?)/i
  );
  if (!m) return null;
  const amount = parseGermanNumber(m[1]);
  if (!Number.isFinite(amount)) return null;
  const factor = /^tag/i.test(m[2]) ? 1 / 30 : /^woche/i.test(m[2]) ? 1 / 4.345 : 1;
  return amount * factor;
}

function hasForeignVenueText(text) {
  return /delaware|california|new\s+york|usa|united\s+states|singapur|singapore|schweiz|switzerland|london|\buk\b|england|ausland|wilmington|malta|zypern|cyprus|luxemburg|luxembourg|irland|ireland|gibraltar|(?:ö|oe)sterreich|wien|z(?:ü|ue)rich|\bzug\b/i.test(
    String(text || "")
  );
}

function hasProviderSeatVenue(text) {
  return /(?:sitz|niederlassung|hauptsitz|gesch(?:ä|ae)ftssitz)\s+(?:des\s+|der\s+)?(?:anbieters?|anbieterin|verk(?:ä|ae)ufers?|dienstleisters?|auftragnehmers?|shop-?betreibers?|lieferanten?)/i.test(
    String(text || "")
  );
}

export const RULES = [
  {
    type: "auto_renewal",
    context: {
      agbStatus: ["agb"],
    },
    title(ctx) {
      const s = ctx?.sentence || "";
      if (/freigeschaltet|gebucht|kostenpflichtig|zusatzpaket|leistungspaket/i.test(s)) {
        return "Versteckte kostenpflichtige Zusatzleistung (Opt-out-Kostenfalle, § 312a Abs. 3 BGB)";
      }
      return "Automatische Vertragsverlängerung";
    },
    tags: ["bgb-307", "laufzeit", "kuendigung", "abo-falle"],
    patterns: [
      /verlängert\s+sich[^.!?;:\n]{0,120}/i,
      // Evasion-Swarm: Fortbestehen/Verlängerung ohne automatische Nennung ("setzt sich fort, sofern nicht beendet")
      /(?:vertrag|vertragsverhältnis|leistungsvereinbarung|leistungserbringung)[^.!?;:\n]{0,80}?(?:bleibt|besteht)[^.!?;:\n]{0,80}?(?:bis\s+zur\s+endgültigen\s+aufhebung|so\s+lange|fort|bestehen|während\s+der\s+laufzeit)[^.!?;:\n]{0,120}?(?:fortbestehen|wird\s+(?:das\s+vertragsverhältnis\s+)?fortgeführt|verlängert|setzt\s+sich\s+fort)/i,
      /(?:fortgesetzte\s+nutzung|weitere\s+inanspruchnahme)[^.!?;:\n]{0,80}?(?:gilt\s+als\s+annahme|annahme\s+der\s+weiterführung|vertragsverlängerung)/i,
      /(?:bei\s+ablauf\s+(?:der\s+vereinbarten\s+)?dauer|nach\s+ablauf\s+der\s+laufzeit)[^.!?;:\n]{0,80}?wird\s+(?:das\s+vertragsverhältnis\s+)?fortgeführt/i,
      /(?:vertrag|leistungsvereinbarung|leistungserbringung)[^.!?;:\n]{0,80}?(?:bleibt|besteht)[^.!?;:\n]{0,80}?(?:so\s+lange|fort|bestehen)[^.!?;:\n]{0,80}?(?:soweit|solange|sofern)[^.!?;:\n]{0,80}?(?:nicht|keine)[^.!?;:\n]{0,80}?(?:beend\w*|gekündigt)/i,
      /(?:eine\s+)?verlängerung\s+setzt\s+sich\s+fort[^.!?;:\n]{0,80}?(?:sofern|soweit|wenn)\s+nicht/i,
      /stillschweigend\w*\s+verlängerung/i,
      /automatisch\w*,?\s+(?:um\s+[^.!?;:\n]{0,40})?verlängerung/i,
      /verlängerung\w*\s+um\s+(?:jeweils\s+)?weitere/i,
      /(?:automatically\s+renew\w*|auto[\s-]renew\w*|renewal\s+term)[^.!?;:\n]{0,120}?(?:unless|notice|successive|\d+[\s-]month|further|period)/i,
      /(?:renew\w*\s+automatically|automatic\s+renewal)/i,
      /(?:vertrag|vereinbarung|vertragsverhältnis|laufzeit|abonnement|partnerschaft|systempartnerschaft|rahmenvertrag)[^;:\n]{0,80}?(?:setzt|setzen)\s+sich[^;:\n]{0,60}?fort/i,
      /(?:setzt|setzen)\s+sich[^;:\n]{0,80}?(?:jeweils\s+um|um\s+(?:\d+|ein|zwei|drei|sechs|zwölf|achtzehn|vierundzwanzig)|auf\s+unbestimmte\s+zeit)[^;:\n]{0,60}?fort/i,
      /(?:erneuert|erneuern)\s+sich[^;:\n]{0,80}/i,
      /verläng\w*(?:en|t)?\s+(?:sie\s+)?sich[^;:\n]{0,140}/i,
      // Negative-Option: kostenpflichtige Zusatzleistung gilt bei fehlendem
      // Widerspruch als gebucht (§ 312a Abs. 3 BGB). Die Reihenfolge von
      // "kostenpflichtig" und "aktiviert" ist beliebig.
      /(?:automatisch|ohne\s+ausdr(?:ü|ue)ckliche\s+vereinbarung)[^.!?;:\n]{0,160}?(?:kostenpflichtig|entgeltpflichtig)[^.!?;:\n]{0,160}?(?:aktiviert|freigeschaltet|gebucht)[^.!?;:\n]{0,200}?(?:sofern|wenn|falls)[^.!?;:\n]{0,120}?nicht[^.!?;:\n]{0,100}?widerspricht/i,
      /(?:aktiviert|freigeschaltet|gebucht)[^.!?;:\n]{0,180}?automatisch[^.!?;:\n]{0,120}?(?:kostenpflichtig|entgeltpflichtig)[^.!?;:\n]{0,240}?(?:sofern|wenn|falls)[^.!?;:\n]{0,140}?nicht[^.!?;:\n]{0,120}?widerspricht/i,
      // Versteckte kostenpflichtige Zusatzoptionen (Negative Option Billing / Opt-out Trap, § 312a Abs. 3 BGB)
      /(?:automatisch\s+(?:freigeschaltet|aktiviert|gebucht)[^.!?;:\n]{0,80}?(?:in\s+rechnung\s+gestellt|kostenpflichtig)|umfasst[^.!?;:\n]{0,80}?zusätzlich[^.!?;:\n]{0,80}?(?:ab\s+dem\s+\w+\s+vertragsmonat|nach\s+ablauf)[^.!?;:\n]{0,80}?(?:in\s+rechnung\s+gestellt|kostenpflichtig)|automatisch\s+freigeschaltet\s+und\s+in\s+rechnung\s+gestellt)/i,
      // Verschleierte Verlängerung: Fiktionsformulierung / Verweis auf andere Ziffer
      /keine\s+(?:beendigungs|kündigungs|widerspruchs|austritts)erklärung[^.!?;:\n]{0,160}?(?:tritt|greift|erfolgt|kommt|gilt)[^.!?;:\n]{0,80}?(?:verlängerung|verlängert)/i,
      /verlängerung\s+(?:des\s+)?(?:vertragsverh(?:ä|ae)ltnisses|vertrags|rahmenvertrags)[^.!?;:\n]{0,40}?um\s+(?:\d{1,3}|[a-zäöüß]{3,20}|ein\s+weiteres)/i,
      /(?:fortschreibung|fortbestand|verlängerung)[^.!?;:\n]{0,100}?greift[^.!?;:\n]{0,60}?(?:jeweils|um\s+ein\s+weiteres)[^.!?;:\n]{0,80}/i,
      /(?:fortschreibung|verlängerung)[^.!?;:\n]{0,140}?wenn\s+keine\s+partei[^.!?;:\n]{0,60}?widerspricht/i,
    ],
    contextSeverity(sev, s, context, note, explicit) {
      const term = autoRenewalPeriod(s);
      const notice = autoRenewalNotice(s);
      if (!term) return sev;
      // § 310 Abs. 1 BGB is a legal characterisation, not a preference. It is
      // authoritative when the document itself carries a positive B2B cue
      // (Unternehmer, GmbH, gewerblich, ...) or when the caller sets it
      // explicitly. The silent B2B default stays informational only.
      if (
        context.regime === "b2b" &&
        (context._confidence?.regime === "high" ||
          context._confidence?.regime === "explicit" ||
          explicit?.regime === "b2b")
      ) {
        // § 310 Abs. 1 BGB: Im B2B-Verkehr ist eine zwölfmonatige Verlängerung
        // mit höchstens dreimonatiger Kündigungsfrist nicht an § 309 Nr. 9
        // lit. b BGB zu messen; sie bleibt als informational markiert.
        if (term >= 11.5 && term <= 12.5 && notice !== null && notice <= 3.05) return "niedrig";
        if (term > 24.5) return "hoch";
      }
      return sev;
    },
    severity(s) {
      // Eine Verlängerung um höchstens einen Monat ist für sich genommen keine
      // Bindung; ob der Kunde jederzeit kündigen kann, regelt ggf. der Folgesatz.
      if (/verl(?:ä|ae)ngert\s+sich[^.!?;:\n]{0,40}?um\s+(?:jeweils\s+)?(?:einen|1)\s+monat/i.test(s)) return null;
      // § 309 Nr. 9 lit. b BGB: Verlängerung um höchstens einen Monat mit
      // jederzeitiger Kündigung binnen eines Monats ist die gesetzliche Ausnahme.
      if (
        /verl(?:ä|ae)ngert\s+sich[^.!?;:\n]{0,40}?um\s+(?:jeweils\s+)?(?:einen|1)\s+monat/i.test(s) &&
        /(?:jederzeit|frist\s+von\s+(?:einem|1)\s+monat)[^.!?;:\n]{0,80}?k(?:ü|ue)ndig/i.test(s)
      ) {
        return null;
      }
      // False-Positive-Schutz: ausdrücklicher Ausschluss der Automatik ("verlängert sich nicht automatisch")
      if (/(?:verläng\w*|erneuert)\s+(?:sich\s+)?nicht|nicht\s+automatisch\w*(?:\s+\w+){0,3}\s+(?:verläng\w*|erneuert)|keine\s+automatische\s+verl(?:ä|ae)ngerung/i.test(s)) {
        return null;
      }
      // Opt-in-Verlängerung: "verlängert sich nur, wenn der Kunde ausdrücklich
      // zustimmt" ist gerade das gesetzliche Schutzmodell (§ 309 Nr. 9 BGB).
      if (/verl(?:ä|ae)ngert\s+sich\s+nur[^.!?;:\n]{0,90}?(?:zustimmt|zustimmung|ausdr(?:ü|ue)cklich)/i.test(s)) {
        return null;
      }
      // False-Positive-Schutz: Fristverlaengerung fuer Liefer-/Leistungsfristen ist keine automatische Abo-Verlaengerung
      if (/(?:lieferfristen?|leistungsfristen?|bearbeitungsfristen?|fertigstellungsfristen?|reaktionszeiten?)/i.test(s) && !/(?:vertrag\w*|vereinbarung\w*|abonnement\w*|vertragsverhältnis|\b(?<!an)laufzeit\b)/i.test(s)) {
        return null;
      }
      // § 309 Nr. 9 lit. b BGB n.F.: Verlängerung auf unbestimmte Zeit mit Kündigungsfrist von max. 1 Monat ist gesetzeskonform
      if (
        /auf\s+unbestimmte\s+zeit/i.test(s) &&
        /(?:k(?:ü|ue)ndig\w*[^.!?;:\n]{0,80}?(?:frist\s+von\s+(?:einem\s+monat|vier\s+wochen|1\s+monat)|monatlich|jederzeit|zum\s+monatsende)|(?:frist\s+von\s+(?:einem\s+monat|vier\s+wochen|1\s+monat)|monatlich|jederzeit|zum\s+monatsende)[^.!?;:\n]{0,80}?k(?:ü|ue)ndig)/i.test(s)
      ) {
        return null;
      }
      if (/freigeschaltet|in\s+rechnung\s+gestellt|automatically\s+renew/i.test(s)) return "hoch";
      return /frist\s+von\s+(einem|einer)\s+(monat|woche)/i.test(s) ? "mittel" : "hoch";
    },
    why(ctx) {
      const s = ctx?.sentence || "";
      const c = ctx?.context || DEFAULT_CONTEXT;
      if (/freigeschaltet|gebucht|kostenpflichtig|zusatzpaket|leistungspaket/i.test(s)) {
        return "Versteckte Zusatzentgelte durch Opt-out (§ 312a Abs. 3 BGB, § 305c BGB): Kostenpflichtige Zusatzpakete dürfen nicht formularmäßig unterstellt und automatisch freigeschaltet werden, wenn der Kunde nicht widerspricht. Eine Vereinbarung über zusätzliche Zahlungen bedarf stets der ausdrücklichen vorherigen Zustimmung.";
      }
      const term = autoRenewalPeriod(s);
      const notice = autoRenewalNotice(s);
      if (c.regime === "b2b" && term >= 11.5 && term <= 12.5 && notice !== null && notice <= 3.05) {
        return "Im B2B-Verkehr ist eine zwölfmonatige Verlängerung mit höchstens dreimonatiger Kündigungsfrist unter § 310 Abs. 1 BGB, § 307 Abs. 1 BGB regelmäßig hinzunehmen; § 309 Nr. 9 lit. b BGB gilt nicht unmittelbar. Die Klausel ist deshalb informational, nicht automatisch unwirksam.";
      }
      if (c.partyRole === "vendor") {
        return "Als Verwender trifft Sie das Unwirksamkeits- und Abmahnrisiko: Bei einer unwirksamen Verlängerungsklausel gilt statt der Formulierung das Gesetzesrecht (§ 306 Abs. 2 BGB), und Verbände können nach UKlaG/UWG vorgehen. Für Verbraucher ist § 309 Nr. 9 lit. b BGB zwingend.";
      }
      return "Ihr Vertrag verlängert sich von selbst, wenn Sie nicht rechtzeitig kündigen. Wer die Frist verpasst, bleibt oft ein weiteres Jahr gebunden – auch ohne neues Interesse an der Leistung.";
    },
    suggestion(ctx) {
      const s = ctx?.sentence || "";
      const c = ctx?.context || DEFAULT_CONTEXT;
      if (/freigeschaltet|gebucht|kostenpflichtig|zusatzpaket|leistungspaket/i.test(s)) {
        return "Zusatzleistung ersatzlos streichen. Vereinbaren Sie, dass Zusatzoptionen ausschließlich durch aktives Opt-in (ausdrückliche Bestellung) hinzugebucht werden können.";
      }
      if (c.partyRole === "vendor") {
        return "Rechtssichere Maximalformulierung: Verlängerung nur mit ausdrücklicher Zustimmung oder jederzeitige Kündigung zum Monatsende; bei Verbrauchern höchstens ein Monat Verlängerung und höchstens ein Monat Kündigungsfrist (§ 309 Nr. 9 lit. b BGB).";
      }
      return "Fordern Sie: Verlängerung nur mit vorheriger schriftlicher Zustimmung oder Kündigung jederzeit zum Monatsende. Zusätzlich eine Erinnerungspflicht des Anbieters vor Ablauf vereinbaren.";
    },
  },
  {
    type: "notice_period",
    title: "Lange oder ungleiche Kündigungsfristen",
    tags: ["bgb-307", "kuendigungsfrist", "bindung"],
    suggestion:
      "Verhandeln Sie eine beidseitige Kündigungsfrist von höchstens vier Wochen bis drei Monaten.",
    why(ctx) {
      const note = ctx.note || {};
      if (note.activationTrap) {
        return "Verschleierter Laufzeitbeginn (§ 309 Nr. 9 lit. a BGB, BGH III ZR 8/25): Die Mindestlaufzeit wird künstlich nach hinten verschoben (z. B. auf den übernächsten Monat nach Auslieferung oder erst ab Freischaltung), was die gesetzliche Höchstbindungsdauer unzulässig verlängert.";
      }
      const s = ctx.sentence || "";
      if (note.termOnly) {
        return `Der Vertrag bindet Sie für mindestens ${note.months} Monate, ohne ein vorzeitiges Kündigungsrecht zu nennen. Eine so lange Mindestlaufzeit ist unangemessen (§ 309 Nr. 9 lit. b, § 307 BGB).`;
      }
      const renewal = s.match(/verl(?:ä|ae)ngert[^.!?;:\n]{0,20}?sich[^.!?;:\n]{0,60}?um\s+(?:weitere\s+|jeweils\s+)?(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\s*(?:kalender)?(monat|jahr|woche|tag)/i);
      if (renewal && /k(?:ü|ue)ndig/i.test(s)) {
        const n = parseGermanNumber(renewal[1]);
        const rm = Number.isFinite(n) ? n * UNIT_MONTH_FACTOR(renewal[2]) : NaN;
        return `Die Klausel koppelt eine Kündigungsfrist an eine automatische Verlängerung von ${Number.isFinite(rm) ? rm : note.months} Monaten: Ohne rechtzeitige Kündigung sind Sie jeweils erneut so lange gebunden. Diese Kopplung verlängert die Bindung faktisch immer weiter (§ 309 Nr. 9 lit. b, § 307 BGB).`;
      }
      let t = `Hier gilt eine Kündigungsfrist von etwa ${note.months} Monaten. So lange sind Sie gebunden, selbst wenn die Leistung nicht mehr passt.`;
      if (note.asymmetric) {
        t += " Zusätzlich sind die Fristen ungleich verteilt, eine Partei kann deutlich schneller raus als die andere.";
      }
      return t;
    },
    collect(sentences, _full, extra = null) {
      const flagged = [];
      const pool = [];
      const TERM_LINK =
        /(?<![a-z\u00e4\u00f6\u00fc\u00df])(?:l(?:ä|ae)uft|laufzeit|erstlaufzeit|festlaufzeit|mindestlaufzeit|vertragslaufzeit|gesamtlaufzeit|vertragsdauer|zeitraum|dauer|betr(?:ä|ae)gt|erstreckt)\s+(?:sich\s+)?(?:über\s+)?(?:eine[rsnm]?\s+|einen\s+|von\s+|f(?:ü|ue)r\s+|insgesamt\s+|zun(?:ä|ae)chst\s+|jeweils\s+|weitere[nrs]?\s+|um\s+)*$/i;
      const NOTICE_LINK =
        /(?:k(?:ü|ue)ndig|ank(?:ü|ue)ndigung|frist|beendig|vorlaufzeit|losl(?:ö|oe)sung|widerspruch)/i;
      sentences.forEach((s, i) => {
        const rawNotice = sentenceMatchText(s, extra);
        // Ein Ausgleichsanspruch wird "geltend gemacht", nicht gekündigt; die
        // Jahresfrist des § 89b Abs. 4 S. 2 HGB ist keine Kündigungsfrist.
        if (/(?:ausgleich|anspruch)[^.!?:\n]{0,100}?geltend\s+(?:gemacht|zu\s+machen|machen)/i.test(rawNotice) && !/k(?:ü|ue)ndig/i.test(rawNotice)) return;
        // Abrechnungs-/Kautionfristen sind keine Kündigungsfristen.
        if (/(?:abgerechnet|zur(?:ü|ue)ckgezahlt|ausgezahlt|kaution|r(?:ü|ue)ckzahlung|bonus|punkte|verfall)/i.test(rawNotice) && !/k(?:ü|ue)ndig/i.test(rawNotice)) return;
        let text = rawNotice;
        // Kompositadjektive sind in AGB die Regel ("neunmonatige Kündigungsfrist",
        // "zweijährige Laufzeit"). Für die Fristauswertung werden sie in eine
        // Zahl + Einheit zerlegt; die Satzstellung bleibt unverändert.
        text = text.replace(
          /(\d{1,3}|[a-zääöüß]{3,20})[-]?(monatige[nrs]?|monatig|j(?:ä|ae)hrige[nrs]?|j(?:ä|ae)hrig|w(?:ö|oe)chige[nrs]?|t(?:ä|ae)gige[nrs]?)\b/gi,
          (all, num, unit) => {
            const base = unit.toLowerCase();
            const canonical = /^monat/.test(base) ? "monate" : /^j(?:ä|ae)hr/.test(base) ? "jahre" : /^w(?:ö|oe)ch/.test(base) ? "wochen" : "tage";
            return `${num} ${canonical}`;
          }
        );
        // Bindung an eine Mindestlaufzeit ("an die zwölfmonatige Mindestlaufzeit
        // gebunden", "für die Dauer von 24 Monaten an den Vertrag gebunden") — der
        // COMPOUND-Parser hat "zwölfmonatige" bereits in "zwölf monate" zerlegt.
        const boundTerm = text.match(
          /(?:an\s+die|f(?:ü|ue)r\s+die\s+dauer\s+von|ist\s+f(?:ü|ue)r|bleibt\s+f(?:ü|ue)r)[^.!?;:\n]{0,40}?(\d{1,3}|[a-zäöüß]{3,20})\s*(monate?|jahre?)[^.!?;:\n]{0,60}?(?:gebunden|bindung)/i
        );
        const boundButTerminable = /(?:jederzeit|vorzeitig|aus\s+wichtigem\s+grund)[^.!?;:\n]{0,80}?k(?:ü|ue)ndig/i.test(text);
        if (boundTerm && !boundButTerminable) {
          const nBound = parseGermanNumber(boundTerm[1]);
          const monthsBound = Number.isFinite(nBound) ? nBound * UNIT_MONTH_FACTOR(boundTerm[2]) : NaN;
          if (Number.isFinite(monthsBound) && monthsBound > 3.05) {
            flagged.push({ i, months: monthsBound, asymmetric: true });
            return;
          }
        }
        // Symmetrische Kuendigung mit kurzer Frist ist ein sauberer Kontrollmechanismus.
        if (
          /(?:beide\s+(?:parteien|seiten|vertragspartner)|jede\s+(?:partei|seite))[^.!?;:\n]{0,140}?(?:k(?:ü|ue)ndig|beendig|beenden)/i.test(text)
        ) {
          const durations = parseDurationsMonths(text);
          if (!durations.length || Math.max(...durations) <= 3) return;
        }
        const activationTrap =
          /(?:mit\s+der\s+freischaltung|ab\s+freischaltung|ab\s+bereitstellung|abweichend\s+vom\s+zeitpunkt\s+der\s+freischaltung)[^.!?;:\n]{0,120}?(?:zu\s+laufen\s+beginnen|beginnt\s+zu\s+laufen|beginnt)/i.test(text) ||
          /(?:mindestlaufzeit)[^.!?;:\n]{0,120}?(?:abweichend\s+vom\s+zeitpunkt|übernächsten\s+kalendermonat\s+beginnt)/i.test(text);
        if (activationTrap) {
          flagged.push({ i, months: 24, activationTrap: true });
          return;
        }

        // Reine Mindestlaufzeit ohne jedes Kündigungswort: eine Bindung von
        // mehr als 24 Monaten ist für sich genommen schon unangemessen lang.
        const termOnly =
          /(?:mindest(?:vertrags)?laufzeit|festlaufzeit|feste\s+laufzeit|erstlaufzeit|mindestdauer|grundlaufzeit)/i.test(text) &&
          !/(?:k(?:ü|ue)ndig|beendig|losl(?:ö|oe)sung|vorzeitig)/i.test(text);
        if (termOnly) {
          const mTerm = text.match(
            /(?:mindest(?:vertrags)?laufzeit|festlaufzeit|feste\s+laufzeit|erstlaufzeit|mindestdauer|grundlaufzeit)[^.!?;:\n]{0,40}?(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\s*(?:kalender)?(monat|jahr|woche|tag)/i
          );
          const termN = mTerm ? parseGermanNumber(mTerm[1]) : NaN;
          const termMonths = Number.isFinite(termN) ? termN * UNIT_MONTH_FACTOR(mTerm[2]) : NaN;
          if (Number.isFinite(termMonths) && termMonths > 24) {
            flagged.push({ i, months: termMonths, termOnly: true });
            return;
          }
        }

        // Grundbezug ist die Kündigung bzw. deren synonyme Umschreibung
        // ("Vorlaufzeit", "Beendigung", "Periodenende", "Loslösung").
        const kuendigungsbezug =
          /(?:k(?:ü|ue)ndig|beendig|vorlaufzeit|periodenende|vertrags(?:ende|ablauf)|losl(?:ö|oe)sung|auslaufen)/i.test(text);
        if (!kuendigungsbezug) return;

        // Einseitig zulasten des Kunden vereinbarte lange Frist ("Der Kunde kann
        // nur mit einer Frist von drei Monaten kündigen"); eine beiderseitige
        // Frist ist von § 309 Nr. 9 lit. c BGB nicht erfasst.
        const oneSidedLong = text.match(
          /(?:der\s+kunde|kundin|auftraggeber|mieter|versicherungsnehmer)[^.!?;:\n]{0,100}?(?:nur\s+)?(?:mit\s+)?(?:einer\s+)?frist\s+von\s+(drei|sechs|neun|zw(?:ö|oe)lf)\s+monaten[^.!?;:\n]{0,60}?k(?:ü|ue)ndig/i
        );
        if (oneSidedLong) {
          const nExp = parseGermanNumber(oneSidedLong[1]);
          if (Number.isFinite(nExp) && nExp > 1.05) {
            flagged.push({ i, months: nExp });
            return;
          }
        }

        const re =
          /(?:\b|\()(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\)?\s*(?:\([^\)]+\)\s*)?(?:kalender)?(monat(?:e|en|es|s)?|woc(?:he|hen)|jahr(?:e|es|en|s)?|tag(?:e|en|s)?)\b/gi;
        let m;
        const linked = [];
        while ((m = re.exec(text))) {
          const n = parseGermanNumber(m[1]);
          if (!Number.isFinite(n)) continue;
          const months = n * UNIT_MONTH_FACTOR(m[2]);
          if (!Number.isFinite(months)) continue;
          const before = text.slice(0, m.index);
          // "Kündigungsfrist beträgt 6 Monate" ist eine Frist, keine Laufzeit.
          const fristSubject = /(?:k(?:ü|ue)ndigungs|ank(?:ü|ue)ndigungs|beendigungs)frist[^.!?;:\n]{0,80}$/i.test(before);
          const waiver =
            /(?:verzicht\w*)[^.!?;:\n]{0,140}?(?:k(?:ü|ue)ndig|beendig|losl(?:ö|oe)sung)/i.test(text);
          const isTerm = TERM_LINK.test(before) && !fristSubject;
          if (isTerm && !waiver) continue; // reine Laufzeitangabe
          if (waiver && isTerm) { linked.push(months); continue; }
          const afterShort = text.slice(m.index + m[0].length, m.index + m[0].length + 80);
          // "kündigt ... spätestens sieben Tage im Voraus an" ist eine Ankündigungs-
          // praxis, keine Kündigungsfrist.
          if (/im\s+voraus/i.test(afterShort) && !/(?:k(?:ü|ue)ndigungs|beendigungs)frist/i.test(text)) continue;
          const linkedByBefore =
            NOTICE_LINK.test(before) ||
            /(?:k(?:ü|ue)ndigungs|ank(?:ü|ue)ndigungs|beendigungs)frist[^.!?;:\n]{0,120}$/i.test(before);
          const linkedByAfter =
            /(?:k(?:ü|ue)ndigungs|ank(?:ü|ue)ndigungs|beendigungs|vertragslaufzeit|periodenende|zum\s+(?:ablauf|ende))/i.test(
              afterShort
            );
          if (!linkedByBefore && !linkedByAfter) continue;
          linked.push(months);
        }
        // Bindungstraps: Mindestlaufzeit plus Ausschluss der vorzeitigen Kündigung.
        if (
          /(?:mindest(?:vertrags)?laufzeit|festlaufzeit|feste\s+laufzeit|erstlaufzeit|mindestdauer)[\s\S]{0,60}?(?:erstmals\s+zum|fr(?:ü|ue)hestens|nicht\s+vor\s+ablauf|vorzeitige?\s+k(?:ü|ue)ndigung\s+ist\s+ausgeschlossen|k(?:ü|ue)ndigung\s+ist\s+ausgeschlossen)/i.test(
            text
          )
        ) {
          const term = text.match(
            /(?:mindest(?:vertrags)?laufzeit|festlaufzeit|feste\s+laufzeit|erstlaufzeit|mindestdauer)[^.!?;:\n]{0,40}?(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\s*(?:kalender)?(monat|jahr|woche|tag)/i
          );
          if (term) {
            const n = parseGermanNumber(term[1]);
            if (Number.isFinite(n)) linked.push(n * UNIT_MONTH_FACTOR(term[2]));
          }
        }
        // Verlängerungstraps: Verlängerung um X bei Opt-out kurz vor Ablauf.
        const renewal = text.match(
          /verl(?:ä|ae)ngert\s+sich[^.!?;:\n]{0,40}?um\s+(\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\s*(?:kalender)?(monat|jahr|woche|tag)/i
        );
        if (renewal && /vor\s+ablauf/i.test(text) && /k(?:ü|ue)ndig/i.test(text)) {
          const n = parseGermanNumber(renewal[1]);
          if (Number.isFinite(n)) linked.push(n * UNIT_MONTH_FACTOR(renewal[2]));
        }
        if (linked.length === 0) return;
        const max = Math.max(...linked);
        pool.push({ i, months: max });
        // Symmetrische Kündigungsrechte beider Parteien mit bis zu 6 Monaten
        // Frist sind B2B-üblich und gesetzeskonform.
        const symmetric = /(?:beiden\s+parteien|jede[rn]?\s+partei|beide\s+seiten|f(?:ü|ue)r\s+beide\s+parteien)/i.test(text);
        if (max > 3.05 && !(symmetric && max <= 6.05)) flagged.push({ i, months: max });
      });

      // Ungleiche Fristen: eine Partei wesentlich länger gebunden als die andere.
      const values = pool.map((p) => p.months);
      const min = values.length ? Math.min(...values) : 0;
      const max = values.length ? Math.max(...values) : 0;
      const asymmetric = pool.length >= 2 && max / Math.max(min, 0.01) >= 2.5;
      if (asymmetric) {
        const top = pool.find((p) => p.months === max);
        if (top && !flagged.some((f) => f.i === top.i)) {
          flagged.push({ i: top.i, months: top.months, asymmetric: true });
        }
      }

      return flagged.map((f) => ({
        i: f.i,
        severity: f.months >= 11.5 ? "hoch" : "mittel",
        note: { months: fmtMonths(f.months), asymmetric, activationTrap: f.activationTrap, termOnly: f.termOnly },
      }));
    },
  },
  {
    type: "liability",
    title(ctx) {
      const s = ctx?.sentence || "";
      if (/anfechtung|irrtum/i.test(s)) return "Pauschaler Verzicht auf Widerrufs- und Anfechtungsrechte (§ 307, § 119 BGB)";
      if (/widerruf/i.test(s)) return "Unwirksamer Ausschluss des Widerrufsrechts (§ 356, § 361 BGB)";
      if (/sammel-|musterfeststellung|verbandsklag/i.test(s)) return "Unwirksamer Verzicht auf Sammelklagen (§ 307 BGB, VDuG)";
      if (/bewertung|rezension/i.test(s)) return "Unzulässiges Bewertungsverbot (Gag-Klausel)";
      if (/leben,\s+körper|körper\s+und\s+gesundheit/i.test(s)) return "Unzulässiger Haftungsausschluss für Körperschäden (§ 309 Nr. 7 lit. a BGB)";
      return "Weitgehender Haftungsausschluss oder Freistellung";
    },
    tags: ["bgb-309-nr-7", "bgb-307", "haftungsausschluss", "freistellung", "sole-remedy"],
    patterns: [
      /(?:haftungshöhe|gesamthaftung|haftung)[^.!?;:\n]{0,120}?(?:auf\s+maximal\s+(?:\d+|fünfzig)\s*(?:%|prozent)|gedeckelt|begrenzt)/i,
      // Evasion-Swarm: Indirekter Ausschluss über ausschließlichen Rechtsbehelf / Freizeichnung von Folgewirkungen
      /(?:schadensersatzansprüche|folge-?\s*oder\s+schadensersatzansprüche|ersatzansprüche|verpflichtungen|leistungserbringung)[^.!?;:\n]{0,180}?(?:ausschließlicher\s+rechtsbehelf|vergütungsanpassung\s+als\s+ausschließlicher\s+rechtsbehelf|freizeichnung\s+von\s+folgewirkungen|risikoübernahme\s+durch\s+den\s+besteller)/i,
      /(?:ausschließlicher\s+rechtsbehelf|freizeichnung\s+von\s+folgewirkungen)[^.!?;:\n]{0,140}?(?:schaden|haftung|anspruch|ansprüche|besteller|risikoübernahme)/i,
      /(?:haftung|schadensersatz)[^.!?;:\n]{0,180}?(?:abbedungen|ausgeschlossen|erloschen|erlöschen)/i,
      /(?:service[\s-]level[\s-]credits?|service[\s-]credits?|gutschrift\w*)[^.!?;:\n]{0,100}?(?:ausschließlich|nur\s+auf\s+zukünftige|verfallen\s+ersatzlos)/i,
      /(?:haftung|schadensersatz|schadensersatzansprüche|ersatzansprüche)[^.!?;:\n]{0,120}?(?:abbedungen|ausgeschlossen|erloschen|erlöschen)/i,
      /(?:abbedungen|ausgeschlossen)[^.!?;:\n]{0,60}?(?:haftung|schadensersatz)/i,
      /(?:schließt|schließen)\s+[^.!?;:\n]{0,60}?haftung/i,
      /keine\s+haftung/i,
      /übernimmt\s+kein\w*\s+haftung/i,
      /haftet?\s+(?:nicht|keinesfalls|niemals|in\s+keinem\s+fall)/i,
      /freistell\w*/i,
      /stell[etn]+\s+[^.!?;:\n]{0,100}?\bfrei\b/i,
      /freizuhalten/i,
      // Red Team: Schadensersatzansprüche abbedungen / Summenbegrenzung / Invertierte Wortstellung
      /(?:schadensersatzansprüche|ersatzansprüche)[^.!?;:\n]{0,260}?(?:abbedungen|ausgeschlossen|erlöschen)/i,
      /(?:verpflichtung[^.!?;:\n]{0,80}?zum\s+ersatz\s+von\s+schäden|ersatz\s+von\s+schäden|schadensersatz|haftung)[^.!?;:\n]{0,320}?(?:der\s+höhe\s+nach\s+auf|auf\s+(?:die\s+höhe\s+des|den)|auf\s+die\s+summe)[^.!?;:\n]{0,120}?(?:beschränkt|begrenzt|gedeckelt|limitiert)/i,
      /(?:verpflichtung[^.!?;:\n]{0,80}?zum\s+ersatz\s+von\s+schäden|ersatz\s+von\s+schäden|schadensersatz|haftung)[^.!?;:\n]{0,320}?(?:auf\s+(?:die\s+höhe\s+des|den)[^.!?;:\n]{0,100}?(?:beschränkt|begrenzt|limitiert)|(?:beschränkt|begrenzt|limitiert)\s+auf)/i,
      /(?:beschränkt|begrenzt|gedeckelt)[^.!?;:\n]{0,80}?(?:auf\s+die\s+summe[^.!?;:\n]{0,80}?)?(?:in\s+den\s+letzten\s+(?:\d+|zwei|drei|sechs)\s+monaten|monatsvergütungen|monatsbeiträgen)/i,
      // Summenbegrenzung ohne die Standardformel: "Haftung ... auf ein Monatsgehalt",
      // "auf das Zweifache der Frachtvergütung", "auf die Jahresgebühr begrenzt".
      /(?<![a-zäöüß])haftung[^.!?;:\n]{0,120}?auf\s+(?:ein|eine|einen|das|die|den|\d)[^.!?;:\n]{0,80}?(?<![a-zäöüß])(?:begrenzt|beschr(?:ä|ae)nkt|gedeckelt)/i,
      /(?:gesamthaftung|haftungssumme|haftungsbetrag)[^.!?;:\n]{0,120}?(?:begrenzt|beschr(?:ä|ae)nkt|gedeckelt)/i,
      // Überspannte Mitverschuldenspflicht / Sham Data Loss Backup Trap (§ 307 BGB)
      /(?:für\s+datenverluste\s+haftet|haftung\s+für\s+datenverlust\w*)[^.!?;:\n]{0,140}?(?:nur\s+in\s+dem\s+umfang|nur\s+insoweit)[^.!?;:\n]{0,140}?(?:vollsicherung|arbeitstäglich\w*|manuell\w*)/i,
      /(?:arbeitstäglich\w*|manuell\w*)[^.!?;:\n]{0,80}?(?:extern\w*\s+)?vollsicherung/i,
      // Adversarial / Sole Remedy Trap (§ 307 Abs. 2 Nr. 1 BGB, § 314 BGB):
      // Service Credit / Gutschrift als abschließende/ausschließliche Kompensation, weitergehende Ansprüche (Minderung, Rücktritt, Schadensersatz) abgegolten
      /(?:service[\s-]credit|gutschrift)[^.!?;:\n]{0,120}?(?:abschließende|ausschließliche)\s+kompensation/i,
      /(?:abschließende|ausschließliche)\s+kompensation[^.!?;:\n]{0,160}?(?:weitergehende\s+ansprüche|abgegolten|minderung|rücktritt)/i,
      /weitergehende\s+ansprüche[^.!?;:\n]{0,120}?(?:minderungsrechte|minderung|rücktritt|schadensersatz)[^.!?;:\n]{0,80}?(?:abgegolten|ausgeschlossen)/i,
      // Haftung nur für Vorsatz (Aushebelung von grober Fahrlässigkeit und Kardinalpflichten)
      /(?:haftet?|haftung\s+besteht|haftung\s+erfolgt)\s+(?:nur|ausschließlich|lediglich)\s+(?:bei|für|im\s+falle\s+von)\s+vorsatz/i,
      /(?:haftung|schadensersatz)[^.!?;:\n]{0,60}?(?:nur\s+bei\s+vorsatz|nur\s+für\s+vorsatz)/i,
      /(?:haftung|schadensersatz)[^.!?;:\n]{0,120}?(?:auf\s+vorsatz\s+(?:und\s+grobe\s+fahrlässigkeit\s+)?beschränkt|beschränkt\s+auf\s+vorsatz)/i,
      /(?:rücktritt\s+und\s+minderung|minderung\s+und\s+rücktritt)[^.!?;:\n]{0,60}?(?:sind\s+ausgeschlossen|ausgeschlossen)/i,
      /(?:unbegrenzte\s+anzahl|beliebig\s+viele)\s+(?:von\s+)?nachbesserungsversuchen?/i,
      /(?:haftung|ersatzansprüche)[^.!?;:\n]{0,120}?(?:ausgeschlossen|beschränkt)[^.!?;:\n]{0,120}?(?:für\s+schäden\s+an\s+leben,\s+körper|leben,\s+körper\s+und\s+gesundheit)/i,
      /(?:für\s+schäden\s+an\s+leben,\s+körper\s+(?:und|oder)\s+gesundheit|dies\s+gilt\s+insbesondere\s+für\s+schäden[^.!?;:\n]{0,140}?(?:leben,\s+körper|körper\s+und\s+gesundheit))/i,
      // Verbraucher-Knebel: Widerrufsverzicht, Klageverzicht, Bewertungsverbot
      /(?:widerrufsrecht[^.!?;:\n]{0,120}?(?:vollständig\s+)?erlischt|verzicht\w*[^.!?;:\n]{0,80}?auf\s+(?:das\s+)?widerrufsrecht)/i,
      /(?:durch\s+(?:die\s+)?(?:aktivierung|anmeldung|inbetriebnahme|anschließen)[^.!?;:\n]{0,120}?verzichtet[^.!?;:\n]{0,80}?widerrufsrecht)/i,
      /(?:widerrufsbelehrung\s+verwiesen,\s+die\s+auf\s+anforderung|widerrufsbelehrung[^.!?;:\n]{0,60}?(?:nur\s+)?auf\s+anforderung)/i,
      /(?:verzicht\w*[^.!?;:\n]{0,80}?auf\s+(?:die\s+)?teilnahme\s+an\s+(?:sammel-|musterfeststellungsklagen|verbandsklagen)|ausschluss\s+von\s+(?:sammelklagen|verbandsklagen))/i,
      /(?:keine\s+öffentlichen\s+negativen\s+bewertungen|bewertungsverbot|verpflichtet\s+sich,[^.!?;:\n]{0,60}?keine\s+(?:negativen\s+)?bewertungen)/i,
      // Verzicht auf Ersatzansprüche sowie lang gestreckte Kategorie-Ausschlüsse
      // (typisch fuer Cyber-/MDR-MSAs, in denen Schadenskategorien aufgezaehlt werden):
      /verzicht\w*[^.!?;:\n]{0,60}?auf\s+(?:sämtliche\s+|alle\s+|jegliche\s+)?(?:ersatz-?\s*und\s*)?(?:ersatzansprüche|schadensersatzansprüche|schadensersatz|ansprüche)[^.!?;:\n]{0,140}?(?:betriebsunterbrechung|datenverlust|transaktionsausfall|schäden|maßnahmen|sicherheitsvorfall)/i,
      /verzicht\w*\s+(?:ausdrücklich\s+|hiermit\s+)?auf\s+(?:sämtliche\s+|alle\s+|jegliche\s+)?ersatzansprüche/i,
      /(?:sieht|sehen)[^;:\n]{0,60}?von\s+(?:sämtlichen\s+|allen\s+|jeglichen\s+)?(?:ansprüchen|ersatzansprüchen|schadensersatzansprüchen|haftungsansprüchen)\s+ab/i,
      /(?:haftung|gewähr|gewährleistung|garantie|einstandspflicht|schäden|vermögensschäden|ersatz)[^;:\n]{0,60}?(?:wird|werden)[^;:\n]{0,40}?nicht\s+(?:eingestanden|übernommen)\b/i,
      /(?:nur|lediglich)\s+bis\s+(?:zur\s+)?(?:höhe|summe)[^;:\n]{0,90}?(?:entgelt|vergütung|gebühr|honorar|wert|auftragssumme)/i,
      /(?:die\s+)?haftung\s+für(?:(?!nicht\b)[^.!?;:\n]){0,300}?(?:vollumfänglich\s+|vollständig\s+|gänzlich\s+|ausdrücklich\s+)?ausgeschlossen/i,
      // English limitation of liability
      /(?:maximum\s+liability|aggregate\s+liability|total\s+liability)[^.!?;:\n]{0,80}?(?:shall\s+be\s+limited\s+to|is\s+limited\s+to|shall\s+not\s+exceed)/i,
      /(?:in\s+no\s+event\s+shall|shall\s+not\s+be\s+liable|disclaims\s+all\s+warranties|exclusive\s+remedy|limitation\s+of\s+liability)[^.!?;:\n]{0,140}?(?:indirect|consequential|incidental|punitive|lost\s+profits|all\s+damages|any\s+damages)/i,
      // Erfüllungsgehilfen-Ausschluss (§ 278 BGB, § 309 Nr. 7 lit. b BGB)
      /(?:haftung|verschulden|einstehen)[^.!?;:\n]{0,140}?erfüllungsgehilfen[^.!?;:\n]{0,100}?(?:ausgeschlossen|ausbedungen|abbedungen|nicht\s+gehaftet|haftet\s+nicht)/i,
      /(?:erfüllungsgehilfen|unterauftragnehmer)[^.!?;:\n]{0,60}?(?:ist|sind|wird|werden)[^.!?;:\n]{0,40}?(?:ausgeschlossen|nicht\s+gehaftet)/i,
      // Euphemismen & Synonyme für Haftungsausschluss / -deckel
      /(?:ansprüche|schadensersatz|ersatz|haftung|ersatzpflicht)[^.!?;:\n]{0,160}?(?:finden\s+ihre\s+abschließende\s+erledigung|abschließende\s+erledigung|sind\s+hiermit\s+abschließend\s+abgegolten)/i,
      /(?:ansprüche|schadensersatz|ersatzansprüche|ersatz|haftung)[^.!?;:\n]{0,120}?(?:wirtschaftlich|praktisch|faktisch|rechtlich)\s+nicht\s+(?:vorgesehen|gewollt|erfasst|gewünscht|beabsichtigt)/i,
      /(?:haftung|einstandspflicht|gewährleistung|ersatzpflicht)[^.!?;:\n]{0,100}?(?:ist|wird|wurde|sind|werden)[^.!?;:\n]{0,30}?(?:ausbedungen|aufgehoben|abbedungen)/i,
      /(?:mittelbare|unmittelbare|entgangene)[^.!?;:\n]{0,120}?(?:nachteile|schäden|folgeschäden|gewinn)[^.!?;:\n]{0,80}?(?:ausbedungen|aufgehoben|abbedungen|nicht\s+zu\s+vertreten|entfällt)/i,
      // Haftungsdeckel erfasst ausdrücklich auch Kardinalpflichten
      /(?:haftungsbeschränkung|haftungsbegrenzung|haftung[^.!?;:\n]{0,40}?(?:begrenzt|beschränkt|gedeckelt))[^.!?;:\n]{0,120}?(?:auftrags|einzelauftrags|netto)?summe[^.!?;:\n]{0,140}?(?:gilt\s+auch\s+f(?:ü|ue)r|umfasst\s+auch|erfasst\s+auch)[^.!?;:\n]{0,80}?kardinalpflichten/i,
      // Monatsdeckel relativ zur anspruchsbegründenden Pflichtverletzung
      /(?:ersatz|haftung|ersatzpflicht|deckel)[^.!?;:\n]{0,140}?(?:monate\s+vor\s+der\s+anspruchsbegründenden|vor\s+der\s+anspruchsbegründenden\s+pflichtverletzung)/i,
      // Negierte Verantwortungsübernahme / Haftung nur bei Vorsatz (Split-Satz)
      /(?:keine\s+verantwortung|verantwortung)[^.!?;:\n]{0,40}?nicht\s+(?:übernommen|getragen)/i,
      /(?:haftung|verantwortung)[^.!?;:\n]{0,120}?(?:ausschließlich|nur)\s+(?:bei|für)\s+vorsätzlichem\s+handeln/i,
      // Englische Haftungsdeckel, Freizeichnung für grobe Fahrlässigkeit und
      // Ausschluss typischer Folgeschäden.
      /(?:total\s+aggregate\s+liability|aggregate\s+liability)[^.!?;:\n]{0,180}?(?:capped|limited)[^.!?;:\n]{0,180}?(?:fees|months|euro|eur)/i,
      /(?:exclusions?|cap)[^.!?;:\n]{0,180}?(?:gross\s+negligence|wilful\s+misconduct)/i,
      /(?:waives?|excludes?)[^.!?;:\n]{0,180}?(?:loss\s+of\s+profit|business\s+interruption|anticipated\s+savings|loss\s+of\s+business)/i,
      /sole\s+(?:compensation|remedy)[^.!?;:\n]{0,180}?(?:delay\s+credit|service\s+credit|capped)[^.!?;:\n]{0,180}?(?:no\s+other\s+claim|other\s+claims?[^.!?;:\n]{0,80}excluded)/i,
    ],
    severity(s) {
      if (
        /liability[^.!?;:\n]{0,340}?(?:limited|cap|capped)[^.!?;:\n]{0,240}?(?:fees|payments)[^.!?;:\n]{0,200}?six\s+months/i.test(s) &&
        !/(?:not\s+limited\s+for|except\s+for|death|personal\s+injury|fraud|intentional\s+misconduct)/i.test(s)
      ) return "hoch";
      // Haftung nur für Vorsatz ist auch dann unwirksam, wenn der Satz die
      // grobe Fahrlässigkeit im Folgehalbsatz ausdrücklich ablehnt.
      if (/(?:haftung|einstandspflicht)[^.!?;:\n]{0,120}?besteht[^.!?;:\n]{0,80}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?;:\n]{0,50}?vorsatz/i.test(s)) return "hoch";
      // Beratungs-/Auskunftshaftung auf Vorsatz oder grobe Fahrlässigkeit
      // reduzieren; die Aufklärungspflicht ist dann praktisch wertlos.
      if (/(?:ausk(?:ü|ue)nfte|empfehlungen|beratungs?|aufkl(?:ä|ae)rung)[^.!?;:\n]{0,180}?(?:auf\s+vorsatz|beschr(?:ä|ae)nkt|ausgeschlossen)/i.test(s)) return "hoch";
      // Versorgungs-/Lieferstörungen generell von der Haftung ausnehmen.
      if (/(?:st(?:ö|oe)rungen|belieferung|versorgung)[^.!?;:\n]{0,140}?haftet[^.!?;:\n]{0,100}?nicht/i.test(s)) return "hoch";
      // Eine Begrenzung der Haftung für leichte Fahrlässigkeit bei
      // nicht-kardinalen Pflichten ist BGH-konform; Vorsatz und grobe
      // Fahrlässigkeit bleiben ohnehin gesetzlich unbeschränkt.
      if (
        /(?:leicht|leichte|einfache)\s+fahrl(?:ä|ae)ssig/i.test(s) &&
        /nicht[-\s]?kardinal|nicht\s+wesentliche/i.test(s) &&
        !/(?:vorsatz|grobe\s+fahrl)[^.!?;:\n]{0,100}?(?:einbezogen|erfasst|umfasst|gilt\s+auch)/i.test(s)
      ) return null;
      // Richtungs-Guard: Freistellung/Freihaltung durch den Anbieter zugunsten des
      // Kunden ist eine Kundenbegünstigung, kein Haftungsausschluss zulasten des
      // Kunden (§ 307 BGB schützt den Vertragspartner des Klauselverwenders).
      if (
        /(?:anbieter|lieferant|auftragnehmer|dienstleister|verk(?:ä|ae)ufer|lizenzgeber)[^.!?;:\n]{0,50}?(?:stellt|halten|hält)[^.!?;:\n]{0,80}?(?:kunden|besteller|auftraggeber)[^.!?;:\n]{0,40}?(?:frei|schadlos)/i.test(
          s
        )
      ) {
        return null;
      }
      // Kundenfreistellung ist ein eigener Klauseltyp (third_party_indemnity);
      // der generische Freistellungs-Treffer darf sie nicht verdoppeln.
      if (
        /(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,60}?(?:stellt|halten|hält)[^.!?;:\n]{0,100}?(?:anbieter|auftragnehmer|dienstleister|lieferanten?)[^.!?;:\n]{0,60}?(?:frei|schadlos)/i.test(
          s
        ) &&
        !/(?:haftung|schadensersatz)[^.!?;:\n]{0,80}?(?:ausgeschlossen|abbedungen)/i.test(s)
      ) {
        return null;
      }
      // Ausdrücklich unbeschränkte Haftung (insbesondere für Vorsatz, grobe
      // Fahrlässigkeit und Personenschäden) ist das gesetzliche Normalmaß.
      // "unbeschränkt" is only the statutory baseline if the same clause does
      // not also exclude or cap liability. A visible "unbeschränkt" label next
      // to a hidden/contradictory exclusion must not silence the exclusion.
      if (
        /(?:unbeschr(?:ä|ae)nkt|nicht\s+beschr(?:ä|ae)nkt|keine\s+beschr(?:ä|ae)nkung)/i.test(s) &&
        !/(?:ausgeschlossen|abbedungen|beschr(?:ä|ae)nkt|begrenzt|gedeckelt)/i.test(s)
      ) return null;
      // Reine Gewährleistungs-/Mängelrechtsausschlüsse gehören zum eigenen Typ
      // warranty_exclusion; hier bleibt nur der Schadensersatz übrig, wenn
      // Personen- oder Vorsatzschäden betroffen sind.
      if (
        /(?:gew(?:ä|ae)hrleistung|m(?:ä|ae)ngelhaftung|m(?:ä|ae)ngelrechte|m(?:ä|ae)ngel|sach-?\s*und\s*rechtsm(?:ä|ae)ngel|nachbesserung|mietsache)/i.test(s) &&
        /(?:ausgeschlossen|beschr(?:ä|ae)nkt|nicht\s+(?:eingestanden|übernommen))/i.test(s) &&
        !/(?:leben|k(?:ö|oe)rper|gesundheit|vorsatz|grobe[nrms]?\s+fahrl)/i.test(s)
      ) {
        return null;
      }
      // Vertragstypischer, vorhersehbarer Schaden mit offenem gesetzlichen Korridor
      // ist die BGH-konforme B2B-Begrenzung (§ 307 Abs. 2 Nr. 2 BGB).
      if (
        /vertragstypisch\w*[^.!?;:\n]{0,40}?vorhersehbar\w*/i.test(s) &&
        /soweit\s+gesetzlich\s+zul(?:ä|ae)ssig/i.test(s) &&
        !/(?:grobe\s+fahrl|vorsatz)[^.!?;:\n]{0,60}?(?:ausgeschlossen|beschr(?:ä|ae)nkt)/i.test(s)
      ) {
        return null;
      }
      // Totalausschluss jeder Haftung – auch für Vorsatz und grobe Fahrlässigkeit –
      // ist in AGB nie privilegiert (§ 309 Nr. 7 lit. a, b BGB).
      if (/(?:schlie(?:ß|ss)t|schlie(?:ß|ss)en)[^.!?;:\n]{0,70}?(?:jegliche|jede|s(?:ä|ae)mtliche)\s+haftung[^.!?;:\n]{0,90}?aus/i.test(s)) return "hoch";
      if (/(?:grobe[nr]?\s+fahrl(?:ä|ae)ssigkeit|vorsatz)[^.!?;:\n]{0,140}?(?:keine\s+haftung|haftung[^.!?;:\n]{0,50}?ausgeschlossen|nicht\s+gehaftet)/i.test(s)) return "hoch";
      // Pauschaler Haftungsdeckel auf Kardinalpflichten ist nach § 307 Abs. 2 Nr. 2 BGB
      // unwirksam; die zulässige Begrenzung auf den vertragstypischen, vorhersehbaren
      // Schaden bleibt ausgenommen.
      if (
        !/(?:vertragstypisch\w*|vorhersehbar\w*)/i.test(s) &&
        /(?:kardinalpflicht|wesentliche[n]?\s+vertragspflichten)[^.!?;:\n]{0,140}?(?:h(?:ö|oe)chstbetrag|pauschal|gedeckelt|begrenzt)/i.test(s)
      ) {
        return "hoch";
      }
      // Gesetzeskonforme Klausel: einfache/leichte Fahrlässigkeit begrenzt auf vertragstypischen
      // Schaden, Kardinalpflichten ausdrücklich einbezogen, kein Ausschluss/Deckel.
      if (
        /(?:einfache|leichte|leicht)\s+fahrl(?:ä|ae)ssig/i.test(s) &&
        /(?:kardinalpflicht|wesentliche\s+vertragspflicht|wichtige\s+vertragspflicht|vertragstypische\w*[^.!?;:\n]{0,30}?vorhersehbare\w*\s+schaden)/i.test(s) &&
        !/(?:ausgeschlossen|abbedungen|keine\s+haftung|vollumf(?:ä|ae)nglich|g(?:ä|ae)nzlich|monatsverg(?:ü|ue)tung|monatsentgelt|in\s+den\s+letzten\s+(?:\d+|zwei|drei|sechs|zw(?:ö|oe)lf)\s+monaten|auftragssumme|einzelauftragssumme|\d+\s*(?:%|prozent)|haftungsbeschr(?:ä|ae)nkung|gedeckelt)/i.test(s) &&
        !/vorsatz/i.test(s)
      ) {
        return null;
      }
      // BGH-konforme Begrenzung bei Datenverlust auf den typischen Wiederherstellungsaufwand
      if (/(?:wiederherstellungsaufwand|typischen\s+wiederherstellungsaufwand)/i.test(s)) {
        return null;
      }
      // Englisches MSA mit gesetzlich zulässigen Carve-outs (Tod/Körper/Fraud/Vorsatz)
      if (
        /(?:exclusions?|cap)[^.!?;:\n]{0,260}?(?:gross\s+negligence|wilful\s+misconduct)/i.test(s) &&
        !/(?:does\s+not\s+apply|excluding|except)[^.!?;:\n]{0,100}?(?:gross\s+negligence|wilful\s+misconduct)/i.test(s)
      ) {
        return "hoch";
      }
      if (
        /(?:death|personal\s+injury|fraud|intentional\s+misconduct|wilful\s+misconduct|willful\s+misconduct)/i.test(s) &&
        /(?:except\s+for|not\s+(?:to\s+be\s+)?limited|are\s+not\s+limited|is\s+not\s+limited|remain\s+unaffected|cannot\s+be\s+waived|liability\s+is\s+limited\s+for)/i.test(s)
      ) {
        return null;
      }
      // Marktüblicher Jahresgebühren-Cap mit Verweis auf vorstehende Carve-out-Regel
      if (
        /subject\s+to\s+the\s+(?:preceding|foregoing)/i.test(s) &&
        /fees\s+(?:paid\s+or\s+payable|paid)[^.!?;:\n]{0,80}?(?:twelve|12)\s+months/i.test(s)
      ) {
        return null;
      }
      if (/(?:widerruf|musterfeststellung|sammelklag|verbandsklag|bewertung)/i.test(s)) return "hoch";
      // Haftungsdeckel/Verantwortungsverzicht (auch auf Kardinalpflichten)
      if (
        /haftungsbeschr(?:ä|ae)nkung|haftungsbegrenzung|(?:auftrags|einzelauftrags|netto)summe|anspruchsbegr(?:ü|ue)ndenden\s+pflichtverletzung|verantwortung[^.!?;:\n]{0,50}?nicht\s+(?:übernommen|getragen)|vorsätzlichem\s+handeln|abschließende\s+erledigung|ausbedungen|abbedungen|abgegolten|erfüllungsgehilfen|unterauftragnehmer[^.!?;:\n]{0,60}?(?:ausgeschlossen|nicht\s+gehaftet)/i.test(
          s
        )
      ) {
        return "hoch";
      }
      if (/(?:haftet?|haftung\s+besteht)\s+(?:nur|ausschließlich|lediglich)\s+(?:bei|für)\s+vorsatz|auf\s+vorsatz\s+beschränkt|beschränkt\s+auf\s+vorsatz|unbegrenzte\s+anzahl|rücktritt\s+und\s+minderung\s+sind\s+ausgeschlossen/i.test(s)) return "hoch";
      if (/in\s+no\s+event\s+shall|shall\s+not\s+be\s+liable|limitation\s+of\s+liability|maximum\s+liability|aggregate\s+liability|total\s+liability/i.test(s)) return "hoch";
      // Ausdrücklicher Verzicht auf Ersatzansprüche (z. B. für Abwehr-/Isolationsmaßnahmen):
      if (/verzicht\w*[^.!?;:\n]{0,60}?auf\s+(?:sämtliche\s+|alle\s+|jegliche\s+)?(?:ersatzansprüche|schadensersatzansprüche|schadensersatz)/i.test(s)) return "hoch";
      if (/von\s+(?:sämtlichen\s+|allen\s+|jeglichen\s+)?(?:ansprüchen|ersatzansprüchen|schadensersatzansprüchen)\s+ab|(?:haftung|gewähr|schäden)[^.!?;:\n]{0,60}?nicht\s+(?:eingestanden|übernommen)|bis\s+(?:zur\s+)?(?:höhe|summe)[^.!?;:\n]{0,90}?(?:entgelt|vergütung|gebühr|honorar)/i.test(s)) return "hoch";

      // Unzulässige Beschränkungen von Kardinalpflichten (z. B. auf 2 Monatsvergütungen) oder Schein-Haftung für Datenverlust:
      const lowCapOrDataLoss =
        /(?:in\s+den\s+letzten\s+(?:\d+|zwei|drei|sechs)\s+monaten|arbeitstäglich|vollsicherung)/i.test(s);
      if (lowCapOrDataLoss) return "hoch";

      // Haftungsdeckel auf eine kleine Bemessungsgrundlage (Monatsmiete, Monatspauschale,
      // Prozentsatz des Kaufpreises, Honorar) verkuerzt die Haftung fuer Kardinalpflichten
      // der Hoehe nach und ist nach § 307 Abs. 2 Nr. 2 BGB unwirksam.
      if (
        /(?:haftung|einstandspflicht|ersatzpflicht)[^.!?;:\n]{0,90}?(?:auf|bis\s+(?:zur|zu))[^.!?;:\n]{0,40}?(?:eine?[mn]?\s+monatsmiete\w*|(?:zwei|drei|vier|f(?:ü|ue)nf|sechs|zehn|zwanzig|\d{1,3})\s+monatsmieten|monatspauschale\w*|monatsverg(?:ü|ue)tung\w*|monatsentgelt\w*|jahresverg(?:ü|ue)tung\w*|h(?:ö|oe)he\s+des\s+\w*honorars?|(?:zehn|zwanzig|\d{1,3})\s*(?:%|prozent)\s+des\s+kaufpreises)[^.!?;:\n]{0,40}?(?:begrenzt|beschr(?:ä|ae)nkt|gedeckelt|limitiert)/i.test(s)
      ) {
        return "hoch";
      }

      // Wenn die Klausel den BGB-Katalog sauber enthält ("Kardinalpflichten", "Leben, Körper, Gesundheit") ohne künstlichen Cap:
      if (/leben|körper|gesundheit/i.test(s) && /kardinalpflicht|wesentliche\s+vertragspflicht/i.test(s)) {
        return null; // Saubere gesetzliche Klausel -> kein False Positive!
      }
      if (/unbeschr(?:ä|ae)nkt/i.test(s) && /(?:leben|k(?:ö|oe)rper|gesundheit|vorsatz|grobe\s+fahrl)/i.test(s) && !/(?:ausgeschlossen|abbedungen|keine\s+haftung)/i.test(s)) {
        return null;
      }
      if (
        /leben,\s+körper|körper\s+und\s+gesundheit/i.test(s) &&
        /(?:ausgeschlossen|beschr(?:ä|ae)nkt|begrenzt|gedeckelt|keine\s+haftung|haftet\s+nicht)/i.test(s) &&
        !/unber(?:ü|ue)hrt|unbeschr(?:ä|ae)nkt|bleibt|bleiben/i.test(s)
      ) {
        return "hoch";
      }
      const soleRemedy =
        /(?:abschließende|ausschließliche)\s+kompensation|ausschließlicher\s+rechtsbehelf|freizeichnung\s+von\s+folgewirkungen|weitergehende\s+ansprüche[^.!?;:\n]{0,100}?(?:minderung|rücktritt|schadensersatz).*?abgegolten/i.test(s);
      const strictIndemnity =
        /freistell\w*[^.!?;:\n]{0,60}?verschuldensunabhängig|verschuldensunabhängig[^.!?;:\n]{0,60}?freistell\w*/i.test(s);
      const exclusion =
        /ausgeschlossen|keine\s+haftung|haftet?\s+(?:nicht|keinesfalls|niemals|in\s+keinem\s+fall)|nicht\s+gehaftet|ist\s+nicht\s+er(?:ö|oe)ffnet|abbedungen|der\s+höhe\s+nach\s+auf|auf\s+(?:die\s+höhe|den|die\s+summe)[^.!?;:\n]{0,100}?(?:beschränkt|begrenzt|limitiert)|auf\s+(?:die\s+)?(?:monatspauschale|lizenzgeb(?:ü|ue)hr|jahresgeb(?:ü|ue)hr|\d[\d.,]*\s*(?:eur|euro|chf))[^.!?;:\n]{0,40}?(?:beschr(?:ä|ae)nkt|begrenzt|gedeckelt|limitiert)|(?:beschränkt|begrenzt|limitiert)\s+auf|nur\s+in\s+dem\s+umfang/i.test(
          s
        );
      const indemnity =
        /freistell|freizuhalten|\b(?:hält|halten|stellt|stellen)\b[^.!?;:\n]{0,120}?\bfrei\b/i.test(s) &&
        !/elternzeit|freistellung\s+(?:von\s+der\s+arbeit|auf\s+die\s+zeit|von\s+grundpfandrechten)/i.test(s);
      const broad =
        /sämtliche[rns]?|jegliche[rns]?|alle[rns]?|uneingeschränkt|unbegrenzt|aller\s+art|welcher\s+art|gleich\s+aus/i.test(
          s
        );
      // Summenbegrenzung der Haftung ohne gesetzlichen Korridor (§ 307 Abs. 2
      // Nr. 2 BGB): greift auch dann, wenn sie als "Gesamthaftung" bezeichnet ist.
      const capWithoutCarveout =
        /(?:gesamthaftung|haftung|haftungssumme|ersatzpflicht)[^.!?;:\n]{0,140}?(?:begrenzt|beschr(?:ä|ae)nkt|gedeckelt|limitiert)/i.test(s) &&
        !/(?:vertragstypisch|vorhersehbar|soweit\s+gesetzlich\s+zul(?:ä|ae)ssig)/i.test(s);
      if (capWithoutCarveout) return "hoch";
      if (soleRemedy || strictIndemnity) return "hoch";
      if (exclusion) return "hoch";
      if (indemnity && broad) return "hoch";
      if (indemnity) return "mittel";
      return null;
    },
    why(ctx) {
      const s = ctx?.sentence || "";
      if (/anfechtung|irrtum/i.test(s)) {
        return "Ein formularmäßiger Generalverzicht auf gesetzliche Gestaltungsrechte, hier auf Widerruf und auf die Anfechtung wegen Irrtums, nimmt dem Vertragspartner Rechte, die ihm das Gesetz ohne Ausnahme zubilligt. Ein solcher Pauschalverzicht benachteiligt ihn unangemessen (§ 307 BGB, § 119 BGB, § 123 BGB).";
      }
      if (/widerruf/i.test(s)) {
        return "Ein formularmäßiger Verzicht auf das gesetzliche Widerrufsrecht oder die Ausdehnung des Erlöschens von Dienstleistungen auf gekoppelte Hardware ist nach § 356 Abs. 4 BGB und § 361 BGB unwirksam.";
      }
      if (/sammel-|musterfeststellung|verbandsklag/i.test(s)) {
        return "Der formularmäßige Ausschluss von gesetzlichen Verbands- und Musterfeststellungsklagen (§ 307 BGB, VDuG) benachteiligt Kunden unangemessen und ist unwirksam.";
      }
      if (/bewertung|rezension/i.test(s)) {
        return "Klauseln, die sachliche oder wahrheitsgemäße Bewertungen untersagen oder an unzumutbare Vorab-Bedingungen koppeln, verstoßen gegen Art. 5 GG und § 307 BGB.";
      }
      if (/leben,\s+körper|körper\s+und\s+gesundheit/i.test(s)) {
        return "Ein Haftungsausschluss für Schäden aus der Verletzung des Lebens, des Körpers oder der Gesundheit ist nach § 309 Nr. 7 lit. a BGB absolut unzulässig.";
      }
      if (/in\s+den\s+letzten\s+(?:\d+|zwei|drei|sechs)\s+monaten/i.test(s)) {
        return "Aushöhlung von Kardinalpflichten (§ 307 Abs. 2 Nr. 2 BGB): Die Haftung für vertragswesentliche Pflichten darf der Höhe nach nicht auf Entgelte der letzten Monate gedeckelt werden. Dies untergräbt das Synallagma und führt im Schadensfall zu einer unzureichenden Absicherung.";
      }
      if (/arbeitstäglich|vollsicherung|datenverlust/i.test(s)) {
        return "Überspannte Datensicherungspflicht & faktischer Haftungsausschluss (§ 307 BGB): Die Haftung für Datenverluste wird an weltfremde Pflichten (wie arbeitstägliche manuelle externe Vollsicherung) gekoppelt. Da ein Datenverlust bei lückenloser Vollsicherung kaum eintritt, läuft dies auf einen verdeckten Haftungsausschluss hinaus.";
      }
      if (/(?:service[\s-]credit|gutschrift|abschließende|ausschließliche\s+kompensation|abgegolten)/i.test(s)) {
        return "Sole Remedy Trap (§ 307 Abs. 2 Nr. 1, § 314 BGB): Eine Klausel, die Service Credits oder Gutschriften zur ausschließlichen Kompensation erklärt und gesetzliche Minderungs-, Rücktritts- oder Kündigungsrechte abbedingt, höhlt Kardinalpflichten unzulässig aus.";
      }
      if (/verschuldensunabhängig/i.test(s)) {
        return "Gefahrverlagerung & verschuldensunabhängige Freistellung (§ 307 Abs. 1, 2 BGB): Der Kunde wird ohne eigenes Verschulden zur Freistellung und Kostenübernahme für Systemstörungen verpflichtet.";
      }
      return "Der Anbieter will Verantwortung für Fehler fast vollständig abgeben bzw. Sie umgekehrt für fast alles haftbar machen. Im Schadensfall stehen Sie dann allein da – auch bei groben Fehlern des Anbieters.";
    },
    suggestion(ctx) {
      const s = ctx?.sentence || "";
      if (/anfechtung|irrtum/i.test(s)) return "Verzicht auf Widerrufs- und Anfechtungsrechte streichen. Gesetzliche Gestaltungsrechte (§ 119, § 123 BGB) müssen uneingeschränkt offenstehen.";
      if (/widerruf/i.test(s)) return "Gesetzliches 14-tägiges Widerrufsrecht für Hardware und unvollständig erbrachte Services uneingeschränkt aufrechterhalten.";
      if (/sammel-|musterfeststellung|verbandsklag/i.test(s)) return "Ausschluss ersatzlos streichen. Gesetzliche Rechtswege und kollektiver Rechtsschutz müssen uneingeschränkt offenstehen.";
      if (/bewertung|rezension/i.test(s)) return "Bewertungsverbote ersatzlos streichen. Kunden haben das Recht auf freie, sachliche Meinungsäußerung.";
      if (/leben,\s+körper|körper\s+und\s+gesundheit/i.test(s)) return "Haftung für Verletzungen von Leben, Körper und Gesundheit unbeschränkt erhalten.";
      return "Haftung mindestens für Vorsatz, grobe Fahrlässigkeit und Verletzung wesentlicher Vertragspflichten erhalten. Freistellungen auf eigenes grobes Verschulden begrenzen und gesetzliche Minderungs-/Kündigungsrechte unberührt lassen.";
    },
  },
  {
    type: "penalty",
    title: "Vertragsstrafe oder pauschalierter Schadensersatz",
    tags: ["bgb-309-nr-6", "bgb-309-nr-5", "vertragsstrafe", "poenale"],
    patterns: [
      /(?:vorhalte-?\s*(?:und\s+)?leerlaufkosten|bereitstellungskosten)[^.!?;:\n]{0,80}?(?:nach\s+(?:den\s+)?(?:regulären\s+)?tagessätzen|vollumfänglich\s+zu\s+erstatten)/i,
      // Evasion-Swarm: Bearbeitungsgebühr für Pflichtabweichungen / Verschuldensunabhängige Sondergebühr
      /(?:bearbeitungsgebühr|sondergebühr|bearbeitungspauschale)\s+(?:für|bei|im\s+falle\s+einer?)\s+(?:pflichtabweichungen?|vertragsverletzungen?|pflichtverletzungen?)[^.!?;:\n]{0,140}?(?:euro|eur|\d+|verstoß|vertragswerts?|%)/i,
      /(?:beträgt|in\s+höhe\s+von)\s+(?:\d+[\d,.]*\s*(?:euro|eur|%)|\d+\s*%(?:[^.!?;:\n]{0,30}?vertragswerts?)?)[^.!?;:\n]{0,80}?(?:pro|je|für\s+die|bei)\s+(?:verstoß|pflichtabweichung|abweichung|bearbeitung)/i,
      /(?:pflichtabweichung|vertragsabweichung)[^.!?;:\n]{0,80}?(?:pauschale\s+bearbeitungsgebühr|mindestens\s+\d+[\d,.]*\s*(?:euro|eur))/i,
      /vertragsstrafe|vertragsbu(?:ß|ss)e|konventionalstrafe|pönale|poenale/i,
      /strafe\s+(?:in\s+höhe|höhe)\s+von/i,
      // Getarnte Vertragsstrafe: "verwirkt eine ... in Höhe von", "Aufwandspauschale"
      /verwirkt[^.!?;:\n]{0,80}?(?:bu(?:ß|ss)e|strafe|pauschale|konventionalstrafe)/i,
      /(?:überschreitung|versp(?:ä|ae)tung|verzug|zuwiderhandlung)[^.!?;:\n]{0,120}?(?:aufwands-?\s*)?pauschale[^.!?;:\n]{0,120}?(?:prozent|%|eur|euro|f(?:ä|ae)llig)/i,
      /nachweis[^.!?;:\n]{0,140}?nicht\s+(?:zugelassen|gestattet|zul(?:ä|ae)ssig|m(?:ö|oe)glich)\b/i,
      // Red Team: Pauschalierter Schadensersatz mit Ausschluss des Gegenbeweises (§ 309 Nr. 5 lit. b BGB)
      /schadenspauschale/i,
      /pauschaliert\w*\s+schadensersatz/i,
      /(?:rücklastschrift[^.!?;:\n]{0,60}?(?:bearbeitungsgebühr|gebühr|pauschale)|mahnungen\s+werden\s+mit[^.!?;:\n]{0,30}?(?:berechnet|erhoben)|mahngebühr\s+von\s+(?:\d+|zehn|fünfzehn)\s*eur)/i,
      /(?:fehlende\w*\s+originalverpackung\w*[^.!?;:\n]{0,40}?pauschale|nutzungsentschädigung\s+in\s+höhe\s+eines\s+vollen\s+monatsentgelts)/i,
      /(?:pauschale\s+von\s+\d+[\d,.]*\s*(?:eur|euro)[^;:\n]{0,30}?(?:je|pro)\s*(?:werktag|tag|kalendertag|monat)|wird\s+eine\s+pauschale\s+von)/i,
      // Getarnte Pauschalierung / Bereitstellungsvergütung (§ 309 Nr. 5 lit. b BGB):
      /(?:pauschaliert\w*\s+)?bereitstellungsvergütung/i,
      /reservierten\s+(?:entwickler-?\s*)?kapazitäten[^.!?;:\n]{0,80}?(?:abzurechnen|abrechnen|pauschal)/i,
      /(?:nachweis|der\s+nachweis)\s+(?:eines\s+)?(?:geringeren|niedrigeren|höheren|entstandenen)\s+schadens[^;:\n]{0,60}?(?:nicht\s+zulässig|ist\s+nicht\s+zulässig|ausgeschlossen|nicht\s+gestattet|entfällt)/i,
      /(?:bleibt|ist|wird|sind)[^;:\n]{0,40}?unabhängig\s+davon\s+geschuldet/i,
      /unabhängig\s+davon,\s+ob[^;:\n]{0,80}?(?:schaden|aufwand)[^;:\n]{0,40}?(?:entstanden|angefallen)/i,
      /(?:fehlbetrag|differenzbetrag|mindererlös|abstandszahlung|abstandssumme)[^;:\n]{0,80}?(?:in\s+höhe\s+von|als\s+(?:ausgleich|pauschale)|geschuldet)/i,
      /(?:kosten|aufwendungen)[^.!?;:\n]{0,80}?(?:pauschal\s+berechnen|pauschalieren|pauschal\s+in\s+rechnung\s+stellen)/i,
      /(?:pauschal\s+berechnen|pauschal\s+in\s+rechnung\s+stellen)/i,
      /(?:änderung\s+der\s+bankverbindung|rechnung\s+in\s+papierform)[^.!?;:\n]{0,60}?(?:\d+[\d,.]*\s*eur|gebühr|pauschale)/i,
      /(?:nachweis\s+eines\s+geringeren\s+aufwands\s+nicht\s+gestattet)/i,
      // Standgeld mit Ausschluss des Gegenbeweises, auch in der Form
      // "ohne dass ihm der Nachweis eines geringeren Schadens gestattet ist".
      /(?:standgeld|wartegeld|bereitstellungspauschale)[^.!?;:\n]{0,180}?ohne\s+dass[^.!?;:\n]{0,140}?nachweis[^.!?;:\n]{0,100}?(?:gestattet|zugelassen|m(?:ö|oe)glich)/i,
      /(?:standgeld|wartegeld|bereitstellungspauschale)[^.!?\n]{0,160}?(?:unwiderlegbar|nicht\s+widerlegbar|ohne\s+nachweis)/i,
    ],
    collect(sentences, _full, extra = null) {
      // Gegenbeweis-Vorbehalt und Ausschluss-Floskeln gelten je Klausel, nicht
      // dokumentweit; sonst legt eine andere Ziffer alle Strafklauseln still.
      const localText = (i) =>
        [sentences[i - 1], sentences[i], sentences[i + 1]].map((x) => (x ? x.text : "")).join(" ");
      const hits = collectPerSentence(this, sentences, null, extra);
      // Der Satz "die Höhe ist unwiderlegbar" steht oft hinter dem Semikolon in
      // einem eigenen Satz; dann gehört er zur vorangehenden Standgeld-Klausel.
      sentences.forEach((sen, i) => {
        if (!/(?:standgeld|wartegeld|bereitstellungspauschale)/i.test(sen.text)) return;
        if (hits.some((h) => h.i === i)) return;
        const next = sentences[i + 1] ? sentences[i + 1].text : "";
        if (/(?:unwiderlegbar|nicht\s+widerlegbar|ohne\s+nachweis)/i.test(next)) {
          hits.push({ i, severity: "hoch" });
        }
      });
      return hits.filter((h) => {
        const wholePara = localText(h.i);
        const isExcluded =
          (/nicht\s+(?:gestattet|möglich|zulässig|eingeräumt|erlaubt|zugelassen)|ausgeschlossen|entfällt|ohne\s+dass[^.!?;:\n]{0,140}?nachweis[^.!?;:\n]{0,100}?gestattet/i.test(wholePara)) &&
          /nachweis/i.test(wholePara);
        if (isExcluded) return true;
        const hasMitigation =
          /nachweis[^.!?;:\n]{0,80}?(?:wesentlich\s+geringer\w*|geringer\w*)[^.!?;:\n]{0,60}?(?:vorbehalten|gestattet|möglich|zul(?:ä|ae)ssig|erlaubt)/i.test(wholePara) ||
          (/nachweis[^.!?;:\n]{0,80}?(?:vorbehalten|gestattet|möglich|zul(?:ä|ae)ssig|erlaubt)/i.test(wholePara) &&
            !/überhaupt\s+kein|keinerlei/i.test(wholePara));
        return !hasMitigation;
      });
    },
    severity(s) {
      // Keine Strafe versprochen = keine Vertragsstrafe.
      if (/keine\s+(?:vertragsstrafe|p(?:ö|oe)nale|konventionalstrafe)/i.test(s)) return null;
      // Unzulässiger Ausschluss des Gegenbeweises (§ 309 Nr. 5 lit. b BGB):
      if (
        /nicht\s+(?:gestattet|möglich|zulässig|eingeräumt|erlaubt|zugelassen)|ausgeschlossen|entfällt/i.test(s) &&
        /nachweis/i.test(s)
      ) {
        return "hoch";
      }
      // Nachweis-Knebel: Verlangt unzulässigerweise Vollbeweis des völligen Nichtentstehens von Aufwand/Schaden (§ 309 Nr. 5 lit. b BGB)
      if (/überhaupt\s+kein\w*|keinerlei\s+(?:aufwand|schaden)/i.test(s)) {
        return "hoch";
      }
      // "ohne dass ... Nachweis ... gestattet" ist gerade der Ausschluss des
      // Gegenbeweises, kein gesetzmäßiger Vorbehalt.
      const proofExcluded = /ohne\s+dass[^.!?;:\n]{0,160}?nachweis[^.!?;:\n]{0,120}?(?:gestattet|zugelassen|m(?:ö|oe)glich)/i.test(s);
      // Gesetzmäßiger Vorbehalt: Ausdrücklicher Nachweis eines wesentlich geringeren Schadens/Aufwands ist gestattet
      if (!proofExcluded && /nachweis[^.!?;:\n]{0,80}?(?:wesentlich\s+geringer\w*|geringer\w*)[^.!?;:\n]{0,60}?(?:vorbehalten|gestattet|möglich|zul(?:ä|ae)ssig|erlaubt)/i.test(s)) {
        return null;
      }
      if (/bereitstellungsvergütung|reservierten\s+entwicklerkapazitäten/i.test(s)) {
        return "hoch";
      }
      if (!proofExcluded && /nachweis[^.!?;:\n]{0,80}?(?:vorbehalten|gestattet|möglich|zul(?:ä|ae)ssig|erlaubt)/i.test(s)) return null; // Gesetzeskonformer Vorbehalt!
      return "hoch";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      if (/überhaupt\s+kein|bereitstellungsvergütung/i.test(s)) {
        return "Unzulässige Pauschalierung & Nachweis-Knebel (§ 309 Nr. 5 lit. b BGB): Eine pauschalierte Vergütung/Entschädigung ist unwirksam, wenn dem Kunden nicht der Nachweis eines wesentlich geringeren Schadens/Aufwands offengehalten wird, sondern gefordert wird zu beweisen, dass 'überhaupt kein' Aufwand entstand.";
      }
      return "Bei Verstößen droht eine fest vereinbarte Geldstrafe oder ein pauschalierter Schadensersatz ohne Möglichkeit des Gegenbeweises (§ 309 Nr. 5 lit. b / Nr. 6 BGB).";
    },
    suggestion:
      "Vertragsstrafen streichen oder stark begrenzen: nur klare Ausnahmefälle, Obergrenze in Euro und ausdrückliches Recht auf Nachweis eines geringeren Schadens.",
  },
  {
    type: "jurisdiction",
    title(ctx) {
      const s = ctx?.sentence || "";
      if (/(?:es\s+gilt|anwendbar|unterliegt|governed\s+by)[^.!?;:\n]{0,80}?(?:recht|law)/i.test(s) && !/gerichtsstand|gerichte/i.test(s)) {
        return "Anwendbares Recht im Ausland (Rechtswahl)";
      }
      return "Gerichtsstand beim Anbieter oder im Ausland";
    },
    tags: ["bgb-305c", "zpo-38", "gerichtsstand", "kostenrisiko"],
    patterns: [
      /ausschließliche?r?\s+gerichtsstand/i,
      /gerichtsstand\s+ist[^.!?;:\n]{0,80}/i,
      /als\s+gerichtsstand\s+gilt/i,
      /gerichtsstand\s+[^.!?;:\n]{0,40}(vereinbart|bestimmt|gewählt)/i,
      // Red Team: Forum-Formulierungen ohne das Wort 'Gerichtsstand'
      /ausschließlich\s+vor\s+den\s+[^.!?;:\n]{0,80}?gerichten\s+am\s+sitz\s+des\s+(?:anbieters|dienstleisters)/i,
      /(?:unterliegt|anwendbar\s+ist|gilt)[^.!?;:\n]{0,80}?(?:recht\s+des\s+staates|delaware|schweizer\s+recht|englischem?\s+recht|recht\s+der\s+vereinigten\s+staaten|us-amerikanischem\s+recht|recht\s+der\s+republik|recht\s+von)/i,
      /(?:governed\s+by|construed\s+in\s+accordance\s+with)\s+(?:the\s+)?laws\s+of/i,
      /(?:exclusive\s+jurisdiction|exclusive\s+venue)\s+(?:of|in)\s+(?:the\s+courts\s+of)?/i,
      /(?:unter\s+ausschluss\s+des\s+un[\s-]kaufrechts|cisg)/i,
      /gerichte?\s+am\s+(?:geschäfts?sitz|sitz)[^;:\n]{0,60}?(?:zuständig|berufen|vereinbart|ausschließlich)/i,
      /(?:zuständigkeit|gerichtsstand)[^;:\n]{0,80}?(?:am\s+)?(?:geschäfts?sitz|sitz)\s+(?:des|der)\s+(?:anbieters?|dienstleisters?|auftragnehmers?|systemzentrale|verkäufers?)/i,
      /(?:sind\s+)?ausschließlich\s+die\s+gerichte[^;:\n]{0,60}?(?:zuständig|berufen)/i,
      // Zweiter Satzteil nach Semikolon: "gilt der gesetzliche Gerichtsstand"
      /gerichtsstand\s+(?:ist|gilt|bleibt|wird)[^.!?;:\n]{0,80}/i,
      // Forum ohne das Wort Gerichtsstand: "ausschließlich vor den staatlichen Gerichten in X"
      /ausschließ\w*[^.!?;:\n]{0,60}?\s(?:vor\s+den\s+|die\s+|den\s+)?(?:\w+\s+){0,2}?gerichten?\s+(?:in|bei|am|vor)\s+[A-ZÄÖÜ][\wäöüß-]+/i,
      // Red Team: Forumsklauseln in Euphemismus-/Synonym-/Nominal-/English-Syntax
      /streitigkeiten[^.!?;:\n]{0,80}?einheitlicher\s+ort/i,
      /(?:ort|gerichtsstand)\s+ist\s+(?:der\s+|das\s+)?(?:sitz|hauptsitz|niederlassung)\s+(?:des|der)\s+(?:anbieters?|anbieterin|dienstleisters?|verk(?:ä|ae)ufers?)/i,
      /(?:sitz|niederlassung|hauptsitz)\s+(?:des|der)\s+(?:anbieters?|anbieterin|dienstleisters?|auftragnehmers?|verk(?:ä|ae)ufers?)[^.!?;:\n]{0,80}?gerichts?stand/i,
      /gerichts?stand[^.!?;:\n]{0,140}?(?:ist|gilt)\s+(?:ausschlie(?:ß|ss)lich\s+)?(?:der\s+)?(?:sitz|niederlassung|hauptsitz)\s+(?:des|der)\s+(?:unternehmers?|anbieters?|lieferanten?|spediteurs?|lizenzgebers?|shop-?betreibers?)/i,
      // Anbietersitz plus ausschliessliche Zustaendigkeit ohne die Woerter 'Gerichtsstand'/'Sitz des Anbieters' (Welle D):
      /(?:unternehmenssitz|gesch(?:ä|ae)ftssitz|hauptsitz|sitz|niederlassung)\s+(?:des|der)\s+(?:anbieters?|anbieterin|dienstleisters?|dienstleisterin|auftragnehmers?|auftragnehmerin|verk(?:ä|ae)ufers?)[^.!?;:\n]{0,80}?(?:ausschlie(?:ß|ss)lich\s+)?zust(?:ä|ae)ndig/i,
      /ort\s+der\s+streitbeilegung[^.!?;:\n]{0,140}?(?:hauptsitz|sitz|niederlassung)/i,
      /streitigkeiten[^.!?;:\n]{0,120}?bei\s+der\s+niederlassung[^.!?;:\n]{0,80}?zur\s+entscheidung\s+gebracht/i,
      /(?:niederlassung|hauptsitz)\s+(?:der\s+|des\s+)?(?:anbieterin|anbieters)[^.!?;:\n]{0,60}?in\s+[A-ZÄÖÜ][\wäöüß-]+/i,
      /ausschlie(?:ß|ss)\w*[^.!?;:\n]{0,40}?(?:der\s+)?gerichts?stand/i,
      /venue\s+shall\s+lie/i,
      /courts?\s+of\s+the\s+provider['\u2019]?s?\s+(?:seat|principal\s+place)/i,
      /submits?\s+to\s+(?:that|the)\s+venue/i,
      /bring\s+claims?\s+before\s+any\s+other\s+court/i,
      /subject\s+to\s+the\s+laws?\s+of/i,
      /(?:convention\s+on\s+contracts\s+for\s+the\s+international\s+sale\s+of\s+goods|waive[^.!?;:\n]{0,100}?international\s+sale\s+of\s+goods)/i,
      /verhandlungs-?\s*und\s+entscheidungsort/i,
      /(?:anspr(?:ü|ue)che|klagen)[^.!?;:\n]{0,80}?bei\s+(?:jedem|jeglichem)\s+(?:beliebigen\s+)?gericht/i,
    ],
    contextSeverity(sev, s, context, note, explicit) {
      // § 38 Abs. 1 ZPO: Unter Kaufleuten ist ein ausschließlicher
      // Gerichtsstand am Sitz des Verwenders wirksam. Im B2B-Verkehr ist das
      // deshalb ein kommerzielles Prozessrisiko, keine AGB-Unwirksamkeit.
      if (
        context.regime === "b2b" &&
        (context._confidence?.regime === "high" ||
          context._confidence?.regime === "explicit" ||
          explicit?.regime === "b2b") &&
        context.jurisdiction === "DE" &&
        hasProviderSeatVenue(s) &&
        !hasForeignVenueText(s)
      ) {
        return "niedrig";
      }
      return sev;
    },
    severity(s) {
      const exclusive =
        /ausschließliche?r?\s+gerichtsstand|ausschließlich\s+vor\s+den|ausschließ\w*[^.!?;:\n]{0,60}?gerichten?|ausschlie(?:ß|ss)\w*[^.!?;:\n]{0,40}?(?:der\s+)?gerichts?stand|ausschlie(?:ß|ss)\w*[^.!?;:\n]{0,60}?zust(?:ä|ae)ndig|venue\s+shall\s+lie|einheitlicher\s+ort/i.test(
          s
        );
      const providerSeat =
        /(sitz|niederlassung|hauptsitz)\s+(?:des\s+|der\s+)?(anbieters?|anbieterin|verkäufers?|verkäuferin|dienstleisters?|dienstleisterin|auftragnehmers?|systemzentrale|lieferanten?|unternehmers?|lizenzgebers?|spediteurs?|shop-?betreibers?)|am\s+sitz\s+des\s+anbieters/i.test(
          s
        );
      const foreign =
        /delaware|california|new\s+york|usa|united\s+states|singapur|singapore|schweiz|switzerland|london|uk|england|ausland|wilmington|malta|zypern|cyprus|luxemburg|luxembourg|irland|ireland|gibraltar|(?:ö|oe)sterreich|wien|z(?:ü|ue)rich|\bzug\b/i.test(
          s
        );
      // Gerichtsstand am Sitz der schwächeren/klagenden Vertragspartei ist keine
      // Benachteiligung; nur der Gerichtsstand am Sitz des Klauselverwenders ist es.
      const customerSeat =
        /(sitz|niederlassung|hauptsitz)\s+(?:des\s+|der\s+)?(kunden|auftraggebers|bestellers|vertriebspartners|arbeitnehmers|verbrauchers|k(?:ä|ae)ufers|mieters)/i.test(
          s
        ) && !providerSeat;
      if (customerSeat && !foreign) return null;
      // Reine gesetzliche Zuständigkeit bzw. rein deutsche Rechtswahl ist unproblematisch.
      if (/gesetzliche\w*\s+gerichtsstand/i.test(s) && !foreign && !providerSeat) return null;
      if (
        /(?:ausschlie(?:ß|ss)lich\s+)?(?:deutsches\s+recht|recht\s+der\s+bundesrepublik\s+deutschland|laws?\s+of\s+(?:the\s+federal\s+republic\s+of\s+)?germany|german\s+law)/i.test(s) &&
        !foreign &&
        !providerSeat &&
        !/(?:ausschlie(?:ß|ss)lich\w*[^.!?;:\n]{0,30}?(?:gerichtsstand|zust(?:ä|ae)ndig|gerichte)|ausschlie(?:ß|ss)licher\s+gerichtsstand)/i.test(s)
      ) {
        return null;
      }
      return (exclusive && (providerSeat || foreign)) || foreign ? "hoch" : "mittel";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      const c = ctx.context || DEFAULT_CONTEXT;
      if (/(?:es\s+gilt|anwendbar|unterliegt|governed\s+by)[^.!?;:\n]{0,80}?(?:recht|law)/i.test(s) && !/gerichtsstand|gerichte/i.test(s)) {
        return "Es soll ausländisches Recht gelten. Dann richten sich Ihre Rechte nach einer Rechtsordnung, die Sie und Ihr Anwalt erst prüfen müssen, und zwingende deutsche Schutzvorschriften können verdrängt werden (§ 307 BGB, Art. 6 Rom I-VO).";
      }
      if (c.regime === "b2b" && c.jurisdiction === "DE" && hasProviderSeatVenue(s) && !hasForeignVenueText(s)) {
        return "Im B2B-Verkehr ist der ausschließliche Gerichtsstand am Sitz des Verwenders nach § 38 Abs. 1 ZPO wirksam. Es bleibt ein kommerzielles Prozessrisiko (Wege, lokale Anwälte, Vollstreckung), aber keine AGB-Unwirksamkeit nach § 307 BGB.";
      }
      if (c.partyRole === "vendor") {
        return "Als Verwender tragen Sie das Risiko, dass die Gerichtsstandsklausel gegenüber Verbrauchern oder nicht kaufmännischen Parteien unwirksam ist; dann gilt die gesetzliche Zuständigkeit (§ 306 Abs. 2 BGB), und es drohen UKlaG/UWG-Verfahren.";
      }
      return "Streitigkeiten müssen vor Gericht am Sitz des Anbieters oder im Ausland geklärt werden. Für Sie bedeutet das: weite Wege, fremde Anwälte und deutlich höhere Kosten, falls Sie Ihre Rechte durchsetzen wollen.";
    },
    suggestion(ctx) {
      const s = ctx.sentence || "";
      const c = ctx.context || DEFAULT_CONTEXT;
      if (/(?:es\s+gilt|anwendbar|unterliegt|governed\s+by)[^.!?;:\n]{0,80}?(?:recht|law)/i.test(s) && !/gerichtsstand|gerichte/i.test(s)) {
        return "Deutsches Recht und einen Gerichtsstand an Ihrem Firmensitz vereinbaren; gegenüber Verbrauchern darf die Rechtswahl den Schutz des Aufenthaltsstaats nicht entziehen.";
      }
      if (c.partyRole === "vendor") {
        return "Rechtssichere Maximalformulierung: Gerichtsstand am Sitz des Verwenders nur gegenüber Kaufleuten und juristischen Personen des öffentlichen Rechts; gegenüber Verbrauchern den gesetzlichen Gerichtsstand ausdrücklich stehen lassen.";
      }
      return "Gerichtsstand an Ihrem Firmensitz oder einen neutralen Ort aushandeln; zusätzlich außergerichtliche Mediation vorsehen.";
    },
  },
  {
    type: "non_compete",
    title: "Wettbewerbsverbot",
    tags: ["hgb-74", "bgb-138", "wettbewerbsverbot", "existenzrisiko"],
    patterns: [
      /(?:nach|bei)\s+(?:beendigung|ablauf|ende)\s+(?:des\s+|der\s+)?vertrags?\w*[^.!?;:\n]{0,150}?(?:konkurrierend|wettbewerbs?tätig|nicht\s+tätig|beratend|vermittelnd|operativ\s+tätig)/i,
      // Evasion-Swarm: Exklusivitätspartnerschaftliche Zusammenarbeit / Interessenswahrung als getarntes Wettbewerbsverbot
      /(?:exklusivitätspartnerschaft\w*|interessenswahrung\s+und\s+kundenschutz|interessenwahrung|geschäftsinteressen)[^.!?;:\n]{0,180}?(?:wettbewerbsverhältnisse\s+zu\s+wahren|wettbewerbsverhältnisse\s+zu\s+vermeiden|gegenseitig\s+zu\s+verbieten|keine\s+ähnlichen\s+geschäftsaktivitäten|nach\s+vertragsende\s+verpflichtend\s+bleibt|im\s+wettbewerb\s+zu\s+beeinträchtigen|keine\s+handlungen\s+zu\s+unternehmen)/i,
      /(?:erfolg\s+des\s+auftraggebers\s+beeinträchtigen|gegenstand\s+der\s+zusammenarbeit\s+zu\s+untergraben)[^.!?;:\n]{0,100}?(?:nach\s+beendigung|nach\s+vertragsende)/i,
      /(?:keine\s+handlungen\s+zu\s+unternehmen[^.!?;:\n]{0,80}?beeinträchtigen[^.!?;:\n]{0,80}?nach\s+beendigung)/i,
      /(?:durch\s+eigenständige\s+handlungen\s+im\s+wettbewerb\s+zu\s+beeinträchtigen|gegenstand\s+der\s+zusammenarbeit\s+zu\s+untergraben)/i,
      /(?:exklusivitätspartnerschaft\w*|interessenswahrung)[^.!?;:\n]{0,180}?(?:wettbewerbs?ähnliche\s+tätigkeiten|ausgeschlossen)/i,
      /(?:keine\s+ähnlichen\s+geschäftsaktivitäten|keine\s+konkurrierenden\s+geschäfte)[^.!?;:\n]{0,120}?(?:im\s+gleichen\s+oder\s+verwandten\s+bereich|im\s+geschäftsbereich)/i,
      /wettbewerbsverhältnisse\s+zu\s+vermeiden/i,
      /wettbewerbsverbot|konkurrenzverbot/i,
      /(?:nach|bei)\s+(?:beendigung|ablauf|ende)\s+(?:des\s+|der\s+)?(?:vertrags|vertragsverhältnisses)[^.!?;:\n]{0,150}?(?:konkurrierend|wettbewerbs?tätig|nicht\s+tätig|beratend|vermittelnd|operativ\s+tätig)/i,
      /(?:konkurrierend\w*|wettbewerbliche\w*)\s+tätigkeit\w*[^.!?;:\n]{0,60}?(?:nach|bei)\s+(?:beendigung|vertragsende|ablauf)/i,
      // Red Team: Fortwirkende Treuepflicht / Untersagung der Tätigkeit
      /verbot\s+jedweder\s+tätigkeit[^.!?;:\n]{0,80}?gilt\s+über\s+die\s+beendigung/i,
      /(?:karenzentschädigung|ausgleichszahlung)[^.!?;:\n]{0,60}?(?:nicht|ausgeschlossen|abbedungen|entfällt)/i,
      /(?:betreibt|betreiben|unterhält|unterhalten)[^;:\n]{0,140}?(?:kein|keine|nicht)[^;:\n]{0,60}?(?:system|geschäft|konkurrenz|wettbewerb|niederlassung)/i,
      /(?:enthält|enthalten)\s+sich[^;:\n]{0,60}?(?:jeder\s+)?(?:wettbewerbs?tätigkeit|konkurrenztätigkeit|konkurrenz)/i,
      // Getarnte nachvertragliche Tätigkeitsverbote (Synonym-/Euphemismus-Evasion)
      /(?:für|während|innerhalb)\s+(?:die\s+dauer\s+von\s+)?(?:\d{1,3}|[a-z\u00e4\u00f6\u00fc\u00df]{3,20})\s+monate[n]?\s+(?:nach|ab)\s+(?:auslaufen|ende|beendigung|ablauf)[^.!?;:\n]{0,160}?(?:keine\s+t(?:ä|ae)tigkeit|keine\s+besch(?:ä|ae)ftigung|unt(?:ä|ae)tig|nicht\s+t(?:ä|ae)tig)/i,
      /(?:keine\s+besch(?:ä|ae)ftigung\s+oder\s+gelegenheit|nicht\s+durch\s+gleichartige\s+angebote\s+dritter)/i,
      /(?:t(?:ä|ae)tigkeit|besch(?:ä|ae)ftigung)[^.!?;:\n]{0,80}?(?:im\s+gesch(?:ä|ae)ftsbereich|im\s+wirtschaftsraum)[^.!?;:\n]{0,60}?(?:aus(?:ü|ue)ben|untersagt|verboten|keine)/i,
      /keine\s+t(?:ä|ae)tigkeit\s+im\s+gesch(?:ä|ae)ftsbereich[^.!?;:\n]{0,60}?aus/i,
      /unt(?:ä|ae)tig\s+(?:zu\s+bleiben|bleibt)/i,
      /erwerbsersatzleistung[^.!?;:\n]{0,60}?nicht\s+(?:zugesagt|vorgesehen|gezahlt)/i,
      /(?:artikel\s*418|karenzentsch(?:ä|ae)digung|ausgleichszahlung)[^.!?;:\n]{0,60}?(?:nicht\s+(?:zugesprochen|zugesagt|geschuldet|vorgesehen)|ausdr(?:ü|ue)cklich\s+ausgeschlossen)/i,
      /(?:nachwirkung|bindungswirkungen)[^.!?;:\n]{0,140}?(?:weitergelten|fortgelten|weitergelten)/i,
      // Nachvertragliche Verbote in der üblichen Zeitangabe ("für zwölf Monate nach
      // Beendigung untersagt", "für 12 Monate danach keine ähnlichen Aktivitäten").
      /(?:für|(?:ü|ue)ber)\s+(?:\d{1,3}|[a-zääöüß]{3,20})\s*(?:monate[n]?|jahre[n]?)\s+(?:nach|ab|danach)\s*(?:beendigung|vertragsende|auslaufen|ablauf|des\s+vertrags|dem\s+vertragsende)?[^.!?;:\n]{0,160}?(?:untersagt|verboten|keine\s+(?:(?:ä|ae)hnlichen|konkurrierenden|wettbewerblichen)|nicht\s+t(?:ä|ae)tig|zu\s+betreuen)/i,
      /(?:untersagt|verboten)[^.!?;:\n]{0,100}?kunden[^.!?;:\n]{0,60}?(?:zu\s+betreuen|zu\s+werben|abzuwerben)/i,
      // Nachvertragliches Kundenabwerbeverbot ("für die Dauer von drei Jahren
      // nach Vertragsende nicht abwerben") bindet den Kundenstamm.
      /kunden[^.!?;:\n]{0,120}?(?:nach|f(?:ü|ue)r\s+die\s+dauer\s+von)[^.!?;:\n]{0,90}?(?:\d{1,3}|drei|zwei|vier)[^.!?;:\n]{0,80}?(?:nicht\s+abwerben|abzuwerben|nicht\s+zu\s+betreuen)/i,
      // Ausgeschriebene Dauer + konkurrierende Tätigkeit ("für die Dauer von zwei
      // Jahren ... jede konkurrierende Tätigkeit").
      /(?:f(?:ü|ue)r\s+die\s+dauer\s+von|f(?:ü|ue)r|w(?:ä|ae)hrend)\s+(?:\d{1,3}|[a-zäöüß]{3,20})\s*(?:jahre?n?|monate?n?)[^.!?;:\n]{0,120}?(?:konkurrierend|wettbewerb\w*|nicht\s+f(?:ü|ue)r\s+wettbewerber)/i,
    ],
    collect(sentences, _full, extra = null) {
      // Der Karenz-/Verbots-Kontext wird je Klausel geprüft, nicht dokumentweit:
      // Ein gesetzeskonformes Verbot in einer anderen Ziffer darf ein unwirksames
      // Verbot nicht stilllegen (und umgekehrt).
      const contextAt = (i) =>
        [sentences[i - 1], sentences[i], sentences[i + 1]].map((x) => (x ? flattenSentence(x) : "")).join(" ");
      const paidKarenz = (txt) => {
        const hasKarenz = /karenzentsch(?:ä|ae)digung/i.test(txt);
        const paidPercent = txt.match(
          /(?:^|[^\d])(\d{1,3})\s*(?:%|prozent)[^.!?;:\n]{0,80}?(?:leistungen|bez(?:ü|ue)ge|gehalt|honorar|verg(?:ü|ue)tung|provision|umsatz|entgelt)/i
        );
        const karenzPaid =
          (paidPercent !== null && Number(paidPercent[1]) >= 50) || /§\s*74\s*(?:abs\.?\s*2)?\s*hgb/i.test(txt);
        const karenzDenied =
          /(?:keine|ohne)\s+karenzentsch(?:ä|ae)digung|karenzentsch(?:ä|ae)digung[^.!?;:\n]{0,80}?nicht\s+(?:zugesagt|gezahlt|vorgesehen|geschuldet)|(?:karenzentsch(?:ä|ae)digung|ausgleich)[^.!?;:\n]{0,60}?(?:ausgeschlossen|abbedungen|entf(?:ä|ae)llt)/i.test(
            txt
          );
        return hasKarenz && karenzPaid && !karenzDenied;
      };
      return collectPerSentence(this, sentences, null, extra).filter((h) => {
        const ctx = contextAt(h.i);
        if (paidKarenz(ctx)) return false;
        const own = flattenLineBreaks(sentences[h.i]?.text || "");
        // Überschriften und reine Betreffzeilen tragen keinen Klauselinhalt.
        const words = own.split(/\s+/).filter((w) => w.length > 2);
        const hasVerb = /\b(?:darf|d(?:ü|ue)rfen|ist|sind|wird|werden|hat|haben|bleibt|bleiben|untersagt|verpflichtet|gilt|gelten|kann|k(?:ö|oe)nnen)\b/i.test(own);
        if (words.length < 8 && !hasVerb) return false;
        // Dokumentweite, aber substanzgebundene Prüfung: Karenzentschädigung
        // (§ 74 Abs. 2 HGB) plus höchstens 24 Monate und begrenzter räumlicher
        // Geltungsbereich ergeben ein zulässiges Verbot.
        const full = flattenLineBreaks(_full || "");
        const shortTerm = /(?:zw(?:ö|oe)lf|sechs|achtzehn|neun|drei|zwei|ein(?:e)?)\s*(?:monaten?|jahre?n?)|(?:1[0-9]|2[0-4]|6|9|12)\s*monate?/i.test(own);
        const boundedScope = /(?:europ(?:ä|ae)ische\s+union|\bEU\b|bundesgebiet|deutschland|gesch(?:ä|ae)ftsfeld)/i.test(own);
        if (
          full !== own &&
          /karenzentsch(?:ä|ae)digung/i.test(full) &&
          !/(?:keine|ohne)\s+karenzentsch(?:ä|ae)digung|karenzentsch(?:ä|ae)digung[^.!?;:\n]{0,80}?nicht\s+(?:vorgesehen|gezahlt|geschuldet|zugesagt)/i.test(full) &&
          shortTerm &&
          boundedScope
        ) {
          return false;
        }
        // Reine Rechtsfolgen-Referenz: „Wettbewerbsverbote unterliegen den
        // gesetzlichen Grenzen der §§ 74 ff. HGB“ sagt, dass das Gesetz gilt —
        // das ist keine Klausel, die etwas verbietet (MASTER_PLAN § 6,
        // non_compete-Ausnahme; M2-Exit-Gate verlangt 0 Befunde im clean fixture).
        if (/(?:unterliegen|richten\s+sich\s+nach)\s+(?:den\s+gesetzlichen\s+Grenzen|§§?\s*74\s*ff)/i.test(own)) {
          return false;
        }
        return !/(?:kein|nicht|ohne)\s+(?:nachvertragliches\s+)?(?:wettbewerbsverbot|konkurrenzverbot)|(?:wettbewerbsverbot|konkurrenzverbot)[^.!?;:\n]{0,40}?(?:besteht|ist)\s+nicht/i.test(
          own
        );
      });
    },
    severity(s) {
      const flat = s.replace(/\s+/g, " ");
      const postContractual =
        /(?:nach|bei)\s+(?:der\s+|dem\s+|des\s+)?(?:beendigung|ablauf|ende)\b|vertrags(?:ende|ablauf)|\über\s+(?:das\s+)?vertragsende|über\s+die\s+beendigung|nach\s+auslaufen|sodann|nachvollzugsphase/i.test(
          flat
        );
      return postContractual ? "hoch" : "mittel";
    },
    why(ctx) {
      if (ctx.severity === "hoch") {
        return "Sie dürfen auch nach Vertragsende nicht für Konkurrenten arbeiten. Ohne Ausgleichszahlung ist das ein Existenzrisiko – besonders für Gründer und Freelancer.";
      }
      return "Im Vertrag wird ein Wettbewerbsverbot thematisiert. Prüfen Sie genau, wann es greift und ob es über das Vertragsende hinauswirkt.";
    },
    suggestion:
      "Nachvertragliche Verbote streichen oder deutlich entschärfen: maximal ein Jahr, sachlich eng begrenzt und nur mit Karenzentschädigung.",
  },
  {
    type: "data_grant",
    title: "Sehr weitreichende Nutzungsrechte an Ihren Daten",
    tags: ["urhg-31", "dsgvo", "geschgehg", "nutzungsrechte", "ip-transfer", "ai-scraping"],
    patterns: [
      /(?:nutzungsrecht[^.!?;:\n]{0,120}?(?:zwecke\s+des\s+trainings|finetuning|machine[\s-]learning|trainieren\s+von|algorithmen|vorhersagemodelle))/i,
      /(?:räumt|gewährt)[^.!?;:\n]{0,100}?(?:weltweites|unwiderrufliches|übertragbares)[^.!?;:\n]{0,60}?nutzungsrecht/i,
      /(?:training|finetuning|weiterentwicklung)[^.!?;:\n]{0,60}?(?:interner\s+algorithmen|machine[\s-]learning|modelle\w*)/i,
      /überträg\w*[^.!?;:\n]{0,100}?\balle\s+(?:ggf\.?\s+)?(?:urheberrechtlichen\s+)?rechte/i,
      /(?:räumt|einräumt|gewährt)[^.!?;:\n]{0,80}?(?:ausschließlich\w*|exklusiv\w*|uneingeschränkt\w*|unbegrenzt\w*)/i,
      /nutzungsrecht\w*[^.!?;:\n]{0,80}?(?:uneingeschränkt|unbegrenzt|ausschließlich|exklusiv|ohne\s+grenzen)/i,
      /(?:zeitlich|räumlich|inhaltlich)\s*,?\s*(?:(?:und\s+)?(?:zeitlich|räumlich|inhaltlich)\s*,?\s*)*uneingeschränkt\w*/i,
      // Red Team: Skript-/Vorlagen-Enteignung & Telemetrie-Drittverwertung
      /(?:gehen|fällt|fallen)[^.!?;:\n]{0,120}?(?:in\s+das\s+)?(?:unbeschränkte\s+)?(?:geistige\s+eigentum|alleineigentum)\s+des\s+(?:anbieters|betreibers)/i,
      /(?:berechtigt|befugt)[^.!?;:\n]{0,80}?(?:telemetriedaten|feedback|workflows?)[^.!?;:\n]{0,120}?(?:kommerziell|dritten|veräußern|lizenzieren|verwerten)/i,
      /(?:telemetriedaten|diagnoseprotokoll\w*|kennzahlen)[^.!?;:\n]{0,140}?(?:weltweit|unbegrenzt|kommerziell)[^.!?;:\n]{0,100}?(?:verwerten|verwertet|nutzen|veräußern)/i,
      /(?:nutzungsdaten|nutzungsstatistiken|telemetrie|diagnosedaten|nutzungsverhalten)[^.!?;:\n]{0,120}?f(?:ü|ue)r\s+(?:produktentwicklung|marketing|werbung|produktverbesserung|weiterentwicklung)[^.!?;:\n]{0,80}?(?:verwenden|nutzen|verwerten|auswerten)/i,
      // IP-Abschöpfung / KI-Modelltraining / Verdeckte Datenverwertung:
      /(?:mathematische\s+gewichtungen|strukturelle\s+muster|systemparameter|semantische\s+analyse)[^.!?;:\n]{0,160}?(?:dauerhaft|unentgeltlich|über\s+das\s+vertragsende\s+hinaus|modellierungszwecke|entwicklungszwecke)/i,
      /(?:entwicklungs-|modellierungszwecke|trainieren|modelltraining)[^.!?;:\n]{0,120}?(?:dauerhaft|unentgeltlich|über\s+das\s+vertragsende\s+hinaus)/i,
      // Konzern- & Kontokorrentvorbehalt bei IP & Nutzungsrechten (§ 307 BGB):
      /(?:urheber-?\s*(?:und\s+)?nutzungsrechte|nutzungsrechte|arbeitsergebniss\w*|eigentum)[^.!?;:\n]{0,140}?(?:gesamten\s+bestehenden\s+geschäftsbeziehung|allen\s+forderungen\s+aus\s+der\s+geschäftsverbindung)/i,
      /(?:ausgleich|erfüllung)[^.!?;:\n]{0,80}?(?:aller|sämtlicher)[^.!?;:\n]{0,80}?(?:forderungen|ansprüche)[^.!?;:\n]{0,80}?aus\s+der\s+gesamten\s+(?:bestehenden\s+)?geschäftsbeziehung/i,
      /aus\s+der\s+gesamten\s+bestehenden\s+geschäftsbeziehung/i,
      /(?:auswertungen|nutzungsdaten|erkenntnisse|betriebsdaten)[^.!?;:\n]{0,80}?(?:in\s+eigener\s+verantwortung\s+verwerten|eigenständig\s+verwerten|für\s+eigene\s+zwecke\s+verwerten)/i,
      /(?:verfahrenskenntnisse|strukturmodelle|erkenntnisse)[^.!?;:\n]{0,80}?(?:zeitlich\s+unbeschränkt|ohne\s+vergütung|für\s+eigene\s+zwecke\s+nutzen)/i,
      // DSGVO-Verstöße: Gekoppelte Einwilligung, Profilbildung für Werbung, Sanktionierung des Widerrufs (Art. 7 Abs. 3, 4 DSGVO)
      /(?:einwilligung\s+ist\s+voraussetzung\s+für\s+die\s+erbringung\s+der\s+leistungen|widerruf\s+der\s+einwilligung\s+gilt\s+als[^.!?;:\n]{0,60}?kündigung)/i,
      /(?:zu\s+zwecken\s+der\s+werbung,\s+marktforschung\s+und\s+profilbildung\s+verarbeitet)/i,
      // Red Team: Euphemismus-, Nominal-, Listen- und English-Syntax der Datengrätsche
      /merkmalsprofile[^.!?;:\n]{0,100}?(?:verwenden|nutzen|verwerten)/i,
      /verg(?:ü|ue)tung\s+oder\s+beteiligung\s+des\s+kunden[^.!?;:\n]{0,60}?nicht\s+vorgesehen/i,
      /(?:qualit(?:ä|ae)tssicherung|anomalieerkennung)[^.!?;:\n]{0,120}?datenstr(?:ö|oe)me[^.!?;:\n]{0,60}?ausgewertet/i,
      /grants?[^.!?;:\n]{0,140}?(?:perpetual|irrevocable|worldwide|royalty-free)[^.!?;:\n]{0,80}?licen[cs]e/i,
      /licen[cs]e[^.!?;:\n]{0,180}?(?:right\s+to\s+train|train\s+machine\s+learning|machine\s+learning\s+models)/i,
      /erfolgt\s+eine\s+(?:ü|ue)bertragung\s+s(?:ä|ae)mtlicher[^.!?;:\n]{0,100}?befugnisse/i,
      /beschr(?:ä|ae)nkung\s+der\s+verwertung[^.!?;:\n]{0,60}?nicht\s+vorgesehen/i,
      /(?:auswertungen|erkenntnisse)[^.!?;:\n]{0,100}?(?:unentgeltlich|zeitlich\s+unbegrenzt)[^.!?;:\n]{0,100}?(?:eigene[rn]?\s+zwecken?\s+)?(?:nutzen|verwenden|verwerten)/i,
      /(?:beteiligung\s+des\s+(?:kunden|auftraggebers|bestellers)\s+an\s+(?:den\s+)?erl(?:ö|oe)sen|erl(?:ö|oe)se[^.!?;:\n]{0,60}?(?:beteiligung|verg(?:ü|ue)tung)\s+des\s+(?:kunden|auftraggebers|bestellers))[^.!?;:\n]{0,80}?nicht\s+vorgesehen/i,
      /(?:auswertungen|erkenntnisse)[^.!?;:\n]{0,140}?auch\s+f(?:ü|ue)r\s+eigene\s+zwecke\s+nutzen/i,
      /(?:kundendaten|ergebnisse|fotos|bewertungen|reisedaten)[^.!?;:\n]{0,140}?(?:für\s+eigene\s+(?:produkte|werbung|zwecke)|zu\s+werbezwecken)[^.!?;:\n]{0,80}?(?:verwenden|nutzen|verwerten)/i,
      /(?:für\s+eigene\s+(?:produkte|werbung|zwecke))[^.!?;:\n]{0,100}?(?:kundendaten|ergebnisse|fotos|bewertungen|reisedaten)[^.!?;:\n]{0,80}?(?:verwenden|nutzen|verwerten)/i,
      // Werbliche Zweitverwertung von Profil-, Standort- und Nutzungsdaten.
      /(?:daten|profildaten|nutzungsdaten|interessen|standortdaten)[^.!?;:\n]{0,200}?(?:zielgruppen|werbenden\s+unternehmen|kooperationspartner|verbundene\s+unternehmen)[^.!?;:\n]{0,180}?(?:an(?:zu)?bieten|übermitteln|nutzen|verwenden|vermarkten)/i,
      /(?:mit\s+der\s+nutzung|mit\s+abschluss)[^.!?;:\n]{0,140}?(?:einwilligung|einverstanden)[^.!?;:\n]{0,180}?(?:werbung|datenverarbeitung|weitergabe)/i,
      // Englische Daten-/IP-Grätsche: Telemetrie, KI-Training, Feedback.
      /(?:collect|store|analyse|analyze|use)[^.!?;:\n]{0,220}?(?:technical|usage)\s+data[^.!?;:\n]{0,200}?(?:product\s+development|benchmarking|improvement)/i,
      /(?:use\s+customer\s+data|customer\s+data)[^.!?;:\n]{0,200}?(?:train|fine-tune|validate)[^.!?;:\n]{0,140}?(?:machine\s+learning|models)/i,
      /(?:feedback|suggestions|enhancement\s+requests)[^.!?;:\n]{0,200}?(?:exclusive\s+property|assigns?\s+all\s+intellectual\s+property|without\s+compensation)/i,
    ],
    severity(s) {
      // Ein ausschliessliches Vertriebs-/Gebietsrecht ist kein Nutzungsrecht
      // an Daten oder Werken (UrhG/DSGVO); es gehoert nicht zu diesem Typ.
      if (
        /vertragsgebiet|vertriebsgebiet|h(?:ä|ae)ndler|beliefer/i.test(s) &&
        !/(?:daten|nutzungsrecht|urheberrecht|inhalte|werke)/i.test(s)
      ) return null;
      if (
        /einwilligung\s+ist\s+voraussetzung|widerruf\s+der\s+einwilligung|profilbildung|merkmalsprofile|(?:ü|ue)bertragung\s+s(?:ä|ae)mtlicher|beschr(?:ä|ae)nkung\s+der\s+verwertung|unentgeltlich[^.!?;:\n]{0,80}?nutzen|verg(?:ü|ue)tung\s+oder\s+beteiligung[^.!?;:\n]{0,60}?nicht\s+vorgesehen|beteiligung\s+des\s+(?:kunden|auftraggebers|bestellers)\s+an|perpetual|irrevocable|worldwide|royalty-free|machine\s+learning|zeitlich\s+unbegrenzt|eigene\s+zwecke/i.test(
          s
        )
      )
        return "hoch";
      if (/gesamten\s+bestehenden\s+geschäftsbeziehung|geschäftsverbindung/i.test(s)) {
        return "hoch";
      }
      // Zweckänderung bei personenbezogenen Daten ist data_processing_deficit.
      if (
        /(?:f(?:ü|ue)r\s+eigene\s+zwecke|eigenst(?:ä|ae)ndig)/i.test(s) &&
        /(?:kunden|personenbezogene|nutzungs|bestands)daten/i.test(s) &&
        /(?:weisung|auftragsverarbeitung|avv)/i.test(s)
      ) {
        return null;
      }
      // Red Team Schutz vor False Positives: "nicht ausschließlich" ist Standard und sauber!
      if (/nicht\s+ausschließl\w*|kein\s+ausschließl\w*/i.test(s)) {
        return null;
      }
      // Einfaches Nutzungsrecht des Kunden an Arbeitsergebnissen ist Standard und kein Data-Grab.
      if (
        /(?:der\s+kunde|der\s+auftraggeber|der\s+besteller)\s+erh(?:ä|ae)lt/i.test(s) &&
        /\beinfache[ns]?\b/i.test(s) &&
        !/(?:ausschlie(?:ß|ss)lich|exklusiv|unwiderruflich|(?:ü|ue)bertragbar|unterlizenzierbar|weltweit|machine\s+learning|modelltraining|ki-|werb|telemetrie)/i.test(s)
      ) {
        return null;
      }
      // Personenbezogene Daten für eigene Zwecke sind ein Datenschutzdefekt
      // (data_processing_deficit), keine Nutzungsrechts-Einräumung an Inhalten.
      if (/personenbezogen/i.test(s) && !/(?:nutzungsrecht|nutzungsdaten|telemetrie|urheber|inhalte|arbeitsergebnis)/i.test(s)) {
        return null;
      }
      return /alle\s+rechte|uneingeschränkt|unbegrenzt|ausschließlich|exklusiv|geistige\s+eigentum|kommerziell|mathematische\s+gewichtungen|modellierungszwecke|über\s+das\s+vertragsende\s+hinaus|in\s+eigener\s+verantwortung|zeitlich\s+unbeschränkt/i.test(s)
        ? "hoch"
        : "mittel";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      if (/gesamten\s+bestehenden\s+geschäftsbeziehung/i.test(s)) {
        return "Konzern- & Kontokorrentvorbehalt bei Nutzungsrechten (§ 307 BGB): Die Übertragung von Nutzungsrechten an Arbeitsergebnissen wird vom Ausgleich sämtlicher Forderungen aus der gesamten Geschäftsbeziehung abhängig gemacht. Dieser Vorbehalt weicht das synallagmatische Austauschverhältnis unzulässig auf.";
      }
      if (/mathematische\s+gewichtungen|strukturelle\s+muster|modellierungszwecke|semantische\s+analyse/i.test(s)) {
        return "IP-Abschöpfung & verdecktes KI-Training (GeschGehG, DSGVO, § 307 BGB): Der Anbieter sichert sich dauerhafte, unentgeltliche Nutzungsrechte an Mustern und Gewichten aus Ihren Geschäftsdaten auch über das Vertragsende hinaus.";
      }
      return "Sie geben praktisch alle Rechte an Ihren Inhalten oder Daten ab – zeitlich, räumlich und inhaltlich unbegrenzt. Der Anbieter könnte sie danach beliebig verwerten, sogar weiterverkaufen.";
    },
    suggestion:
      "Nutzungsrechte nur im Umfang des konkreten Betriebsauftrags einräumen. Jede dauerhafte Ableitung von Parametern, KI-Modelltraining oder Weiterverwendung nach Vertragsende strikt untersagen.",
  },
  {
    type: "default_interest",
    title: "Überhöhte Verzugszinsen",
    tags: ["bgb-288", "verzugszinsen", "finanzrisiko"],
    patterns: [
      /verzugszins\w*/i,
      // Red Team: Zinsmarge / Basispunkte / Leitzins
      /(?:basispunkten|zinsmarge)/i,
      /(?:verzugsfall|zahlungsverzug)[^.!?;:\n]{0,80}?(?:leitzins|zins)/i,
      // OCR-/Tabellenform: "Zinssatz zwölf Prozent pro Jahr"
      /(?:zinssatz|zinsen|sollzins|verzinsung)[^.!?;:\n]{0,60}?(?:\d{1,2}(?:[.,]\d+)?|zehn|elf|zw(?:ö|oe)lf|dreizehn|vierzehn|f(?:ü|ue)nfzehn|sechzehn|siebzehn|achtzehn|neunzehn|zwanzig)\s*(?:prozentpunkten?|prozent|%)/i,
      /overdue\s+amounts?[^.!?;:\n]{0,160}?interest[^.!?;:\n]{0,140}?(?:percent\s+per\s+month|late\s+payment\s+(?:administration\s+)?fee)/i,
    ],
    severity(s) {
      if (/one\s+and\s+a\s+half\s+percent[^.!?;:\n]{0,80}?(?:per\s+month|monthly)/i.test(s)) return "hoch";
      // Ein vollständiger Ausschluss der gesetzlichen Verzugszinsen ist kein
      // "hoher Zinssatz", sondern die Beseitigung des gesetzlichen Anspruchs.
      if (/(?:verzugszinsen|verzugszins)[^.!?;:\n]{0,160}?(?:nicht\s+gezahlt|ausgeschlossen|nicht\s+geschuldet|entf(?:ä|ae)llt)/i.test(s)) return "mittel";
      // Red Team: 1200 Basispunkte = 12%, 850 Basispunkte = 8,5%
      const bpMatch = s.match(/(\d{3,4})\s*basispunkten/i);
      let bpValue = null;
      if (bpMatch) {
        const bp = parseInt(bpMatch[1], 10);
        if (bp >= 900) return "hoch";
        bpValue = bp / 100;
      }

      const PCT_WORDS = { acht: 8, neun: 9, zehn: 10, elf: 11, "zwölf": 12, dreizehn: 13, vierzehn: 14, "fünfzehn": 15, sechzehn: 16, siebzehn: 17, achtzehn: 18, neunzehn: 19, zwanzig: 20 };
      let value = bpValue;
      const pm = s.match(/(\d{1,2}(?:[.,]\d+)?)\s*(?:prozentpunkt\w*|prozent|%|punkten?(?=\s*(?:über|ueber)))/i);
      if (pm) value = parseFloat(pm[1].replace(",", "."));
      if (value === null) {
        const wm = s.match(/(zehn|elf|zw(?:ö|oe)lf|dreizehn|vierzehn|f(?:ü|ue)nfzehn|sechzehn|siebzehn|achtzehn|neunzehn|zwanzig|acht|neun)\s*(?:prozentpunkt\w*|prozent|%)/i);
        if (wm) {
          const key = wm[1].toLowerCase().replace("oe", "ö").replace("ue", "ü");
          value = PCT_WORDS[key] ?? null;
        }
      }
      if (value === null) {
        const zug = s.match(/(\d{1,2})\s*punkten?\s*(?:über|ueber)\s+dem\s+basiszinssatz/i);
        if (zug) value = parseInt(zug[1], 10);
      }
      if (value === null) return null; // nur gesetzliche Verweise sind unkritisch
      // Red Team: "je monat", "je angefangenem monat", "monatlich" (auch nachgestellt
      // oder als Adjektiv: "monatliche Bearbeitungspauschale", "1,75 % monatlich")
      const perShortPeriod = /(?:pro|je)\s+(?:angefangenem\s+)?(?:monat|woche|tag)|monatlich|w(?:ö|oe)chentlich|t(?:ä|ae)glich/i.test(s);
      if (perShortPeriod || value > 9) return "hoch";
      if (value > 5.05) return "mittel";
      return "niedrig";
    },
    why(ctx) {
      const pm = ctx.sentence.match(/(\d{1,2}(?:[.,]\d+)?)\s*(?:prozentpunkt\w*|prozent|%)/i);
      const value = pm ? pm[1].replace(".", ",") : null;
      if (value) {
        return `Verzugszinsen von ${value} Punkten über dem Basiszinssatz: Gesetzlich geschuldet sind im B2B-Geschäft 9 Prozentpunkte (§ 288 Abs. 2 BGB), gegenüber Verbrauchern 5 Prozentpunkte (§ 288 Abs. 1 BGB). Werte darüber sind AGB-rechtlich angreifbar (§ 307 BGB) und bei kurzem Zahlungsverzug wirtschaftlich unverhältnismäßig.`;
      }
      return "Unüblich hohe Verzugszinsen: Bei kurzem Zahlungsverzug summieren sich die Kosten unverhältnismäßig schnell; gesetzlich sind 9 Prozentpunkte im B2B (§ 288 Abs. 2 BGB) bzw. 5 Prozentpunkte im B2C (§ 288 Abs. 1 BGB) geschuldet.";
    },
    suggestion:
      "Auf die gesetzlichen Verzugszinsen beschränken (§ 288 Abs. 2 BGB: 9 Prozentpunkte über dem Basiszinssatz im B2B; § 288 Abs. 1 BGB: 5 Prozentpunkte im B2C) und keine zusätzlichen Mahn- oder Pauschalgebühren akzeptieren.",
  },
  {
    type: "excessive_payment_term",
    title: "Überlange Zahlungs- oder Prüfungsfrist",
    tags: ["bgb-308-nr-1", "bgb-271a", "zahlungsziel", "liquiditaet", "verzug"],
    patterns: [
      /(?:zahlbar|zahlung|zahlungsziel|zahlungsfrist|entgelt|verg(?:ü|ue)tung|rechnung|honorar|netto)[^.!?;:\n]{0,80}?(?:innerhalb|binnen|nach|erst\s+nach|sp(?:ä|ae)testens)[^.!?;:\n]{0,40}?(?:\d{1,3}|drei(?:ß|ss)ig|f(?:ü|ue)nfunddrei(?:ß|ss)ig|vierzig|f(?:ü|ue)nfundvierzig|f(?:ü|ue)nfzig|sechzig|siebzig|achtzig|neunzig|hundertzwanzig)\s*(?:\(.*?\)\s*)?(?:kalender)?(?:tage|tagen|werktage|werktagen)/i,
      /(?:\d{1,3}|drei(?:ß|ss)ig|vierzig|f(?:ü|ue)nfzig|sechzig|neunzig)\s*(?:kalender)?(?:tage|tagen|werktage|werktagen)[^.!?;:\n]{0,40}?(?:netto|zahlbar|nach\s+rechnungszugang|ab\s+rechnungsdatum|f(?:ä|ae)llig)/i,
      /(?:rechnungspr(?:ü|ue)fung|pr(?:ü|ue)fungsfrist|pr(?:ü|ue)fung\s+der\s+rechnung)[^.!?;:\n]{0,100}?\d{1,3}\s*(?:tage|tagen|werktage|werktagen)/i,
      /(?:guthaben|r(?:ü|ue)ckzahlung|auszahlung|provision|provisionen|verg(?:ü|ue)tung)[^.!?;:\n]{0,90}?(?:innerhalb|binnen|nach|erst\s+nach|sp(?:ä|ae)testens)[^.!?;:\n]{0,40}?(?:\d{1,3}|drei(?:ß|ss)ig|sechzig|siebzig|achtzig|neunzig)\s*(?:kalender)?(?:tage|tagen)/i,
      /(?:\d{1,3}|sechzig|siebzig|achtzig|neunzig)\s*(?:kalender)?(?:tage|tagen)[^.!?;:\n]{0,60}?(?:abgerechnet|ausgezahlt|f(?:ä|ae)llig|zu\s+zahlen)/i,
      /(?:provisionen?)[^.!?;:\n]{0,80}?bis\s+zur[^.!?;:\n]{0,80}?(?:abrechnung|zahlung)/i,
      // Guthaben aus einer Jahresabrechnung wird erst nach vielen Monaten
      // ausgezahlt oder verrechnet (§ 40c Abs. 3 EnWG, § 307 BGB).
      /(?:guthaben|gutschrift|r(?:ü|ue)ckzahlung)[^.!?;:\n]{0,140}?(?:erst\s+)?(?:nach\s+ablauf\s+von\s+)?(?:zw(?:ö|oe)lf|12|sechs|6)\s*monaten[^.!?;:\n]{0,120}?(?:ausgezahlt|verrechnet|erstattet)/i,
    ],
    severity(s) {
      if (/(?:provisionen?)[^.!?;:\n]{0,80}?bis\s+zur[^.!?;:\n]{0,80}?(?:abrechnung|zahlung)/i.test(s)) return "hoch";
      if (/(?:guthaben|gutschrift|r(?:ü|ue)ckzahlung)[^.!?;:\n]{0,140}?(?:zw(?:ö|oe)lf|12|sechs|6)\s*monaten[^.!?;:\n]{0,120}?(?:ausgezahlt|verrechnet|erstattet)/i.test(s)) return "hoch";
      const days = paymentTermDays(s);
      if (days === null) return null;
      if (days > 60) return "hoch";
      if (days > 30) return "mittel";
      return null;
    },
    why(ctx) {
      const days = paymentTermDays(ctx.sentence || "");
      const label = days === null ? "Die vereinbarte Zahlungsfrist" : `${days} Tage Zahlungsfrist`;
      return `${label} überschreiten den AGB-rechtlichen Richtwert: Im unternehmerischen Verkehr sind mehr als 30 Tage nach Empfang der Gegenleistung bzw. Rechnungszugang "im Zweifel" unangemessen (§ 308 Nr. 1 lit. a BGB). § 271a Abs. 1 BGB zieht seit 2024 zusätzlich eine absolute Grenze: Mehr als 60 Tage sind nur wirksam, wenn sie ausdrücklich vereinbart und für den Gläubiger nicht grob unbillig sind; gegenüber öffentlichen Auftraggebern gilt die 30-Tage-Grenze des § 271a Abs. 2 BGB. § 271a gilt nicht, wenn ein Verbraucher die Vergütung schuldet (§ 271a Abs. 5 Nr. 2 BGB) – dort bleibt die AGB-Kontrolle nach § 307 BGB maßgeblich.`;
    },
    suggestion:
      "Zahlungsfrist auf höchstens 30 Tage ab Rechnungszugang begrenzen und eine Prüfungsfrist von maximal zwei Wochen vorsehen; bei längeren Fristen mindestens Verzugszinsen und ein Sonderkündigungsrecht absichern.",
  },
  {
    type: "unilateral_change",
    title: "Einseitiges Änderungsrecht & Zustimmungsfiktion",
    tags: ["bgb-307", "bgb-308-nr-4", "bgb-308-nr-5", "aenderungsvorbehalt", "preisrisiko"],
    patterns: [
      /(?:gilt|gelten)[^.!?;:\n]{0,40}?(?:die\s+)?(?:budgeterweiterung|budget|kostenerhöhung|mehrkosten)[^.!?;:\n]{0,30}?als\s+(?:genehmigt|freigegeben)/i,
      /(?:schätzrahmen|budget|kostendeckel)[^.!?;:\n]{0,80}?(?:zu\s+überschreiten|um\s+bis\s+zu\s+\d+\s*%)[^.!?;:\n]{0,80}?(?:ohne\s+(?:dass\s+es\s+einer\s+)?(?:gesonderten\s+)?zustimmung)/i,
      /(?:widerspricht\s+der\s+kunde[^.!?;:\n]{0,40}?nicht|kein\s+widerspruch)[^.!?;:\n]{0,120}?(?:gilt|gelten)[^.!?;:\n]{0,40}?(?:als\s+(?:unwiderruflich\s+)?(?:genehmigt|akzeptiert|vereinbart|angenommen))/i,
      /(?:änderungen|anpassungen|geänderten?\s+bedingungen)[^.!?;:\n]{0,120}?gelten\s+als\s+(?:genehmigt|akzeptiert|vereinbart)[^.!?;:\n]{0,80}?(?:nicht|widerspricht)/i,
      /(?:widerspricht\s+der\s+kunde\s+nicht|sofern\s+kein\s+widerspruch)[^.!?;:\n]{0,80}?gelten[^.!?;:\n]{0,60}?(?:als\s+genehmigt|als\s+akzeptiert|als\s+angenommen)/i,
      /(?:die\s+)?zustimmung\s+(?:des\s+kunden|des\s+nutzers|des\s+auftraggebers)?\s*gilt\s+als\s+(?:erteilt|gegeben|genehmigt)/i,
      /änderungsvorbehalt/i,
      /einseitig\w*,?\s+(?:und\s+)?(?:ohne\s+zustimmung\s+)?(?:zu\s+)?(?:ändern|ergänzen|anpassen)/i,
      /recht\w*,?[^.!?;:\n]{0,80}?einseitig[^.!?;:\n]{0,60}?(?:ändern|anpassen|ergänzen)/i,
      /behält\s+sich\s+vor,?[^.!?;:\n]{0,200}?(?:änder|passen|ergänz|anheb)/i,
      /berechtigt[^.!?;:\n]{0,200}?(?:anpassen|anzupassen|entfernen|einzustellen|streichen)/i,
      /(?:umfang\s+der\s+services|leistungsumfang|services|leistungen)[^.!?;:\n]{0,80}?(?:ohne\s+angabe\s+von\s+gründen|jederzeit)[^.!?;:\n]{0,60}?(?:zu\s+ändern|einzuschränken|einzustellen|ändern)/i,
      // Evasion-Swarm: Anpassung von SLAs, Leistungsumfängen und Preisen "jederzeit und ohne Rücksprache"
      /(?:leistungsumfänge|leistungsumfang|slas?|preisangaben|preise)[^.!?;:\n]{0,100}?(?:jederzeit|ohne\s+rücksprache|nach\s+eigenem\s+ermessen)[^.!?;:\n]{0,80}?(?:anpassen|ändern|modifizieren)/i,
      /(?:anpassen|ändern)\s+kann,?\s+sofern\s+dies\s+zur\s+sicherung[^.!?;:\n]{0,60}?(?:dienstleistung|leistung)/i,
      /(?:bedingungen\s+sowie\s+deren\s+änderungen|änderungen)[^.!?;:\n]{0,80}?(?:ohne\s+beanstandung|vorbehaltlos)\s+(?:umzusetzen|zu\s+akzeptieren|anzunehmen)/i,
      /änderungen\s+werden\s+durch\s+veröffentlichung[^.!?;:\n]{0,80}?wirksam/i,
      /(?:durch[^.!?;:\n]{0,60}?(?:bloßes\s+)?schweigen\s+annehmen|annahme\s+durch\s+schweigen|durch\s+schweigen\s+angenommen)/i,
      /(?:angebot\s+ab,\s+an\s+das\s+er|an\s+sein\s+angebot\s+gebunden)[^.!?;:\n]{0,80}?(?:vier\s+wochen|\d+\s+wochen|\d+\s+tage)/i,
      /(?:lieferung\s+(?:angemessen,\s+höchstens\s+jedoch\s+um|zu\s+verschieben)|lieferfristen[^.!?;:\n]{0,40}?unverbindlich)/i,
      /(?:ohne\s+dass\s+dem\s+kunden\s+hieraus\s+rechte\s+erwachsen)/i,
      /(?:keine\s+ansprüche|ohne\s+anspruch|ausschluss\s+von\s+ansprüchen|ohne\s+dass\s+dem\s+kunden)[^.!?;:\n]{0,80}?(?:minderung|rückabwicklung|herabsetzung)/i,
      /minderung\s+(?:oder\s+rückabwicklung\s+)?ist\s+ausgeschlossen/i,
      /sonderkündigungsrecht[^.!?;:\n]{0,80}?(?:erst\s+(?:dann|bei)|übersteigt)/i,
      /(?:ausschließen|ausgeschlossen|nicht\s+berechtigt)[^.!?;:\n]{0,80}?(?:lösung\s+vom\s+vertrag|sonderkündigung)/i,
      /lösung\s+vom\s+vertrag[^.!?;:\n]{0,40}?ausschließen/i,
      /(?:widerspricht[^.!?;:\n]{0,60}?nicht[^.!?;:\n]{0,80}?)?gilt\s+(?:die\s+)?(?:fortgesetzte\s+nutzung|weiterführung)[^.!?;:\n]{0,60}?als\s+(?:unwiderrufliche\s+)?(?:genehmigung|zustimmung)/i,
      /als\s+(?:unwiderrufliche|stillschweigende)\s+genehmigung\s+der\s+geänderten\s+bedingungen/i,
      // Red Team: BGH XI ZR 26/20 Schweigen als Annahme & Login als Fiktion
      /gilt\s+(?:das\s+|sein\s+)?schweigen[^.!?;:\n]{0,50}?als\s+(?:annahme|zustimmung|genehmigung)/i,
      /(?:zugriff|anmeldung|login|nutzung|weiternutzung)[^.!?;:\n]{0,80}?steht[^.!?;:\n]{0,30}?(?:dem\s+)?schweigen[^.!?;:\n]{0,20}?gleich/i,
      /(?:loggt|zugriff|anmeldung)[^.!?;:\n]{0,180}?begründet[^.!?;:\n]{0,80}?(?:einverständnis|zustimmung|annahme)/i,
      /modifiziert\s+der\s+(?:provider|anbieter)[^.!?;:\n]{0,80}?(?:module|komponenten|funktionen)/i,
      // Billiges Ermessen bei Architektur/Leistungsanpassung (§ 307, § 308 Nr. 4 BGB):
      /berechtigt[^.!?;:\n]{0,120}?(?:angleichen|anzugleichen|anpassen|modifizieren)/i,
      /nach\s+eigenem\s+(?:billigem\s+)?ermessen\s+(?:anpassen|anzugleichen|angleichen|ändern)/i,
      // Zustimmungsfiktion zu Mehrkosten & Budgetüberschreitung (§ 308 Nr. 4, 5 BGB):
      /gelten[^.!?;:\n]{0,80}?(?:damit\s+verbundenen\s+)?kosten\s+als\s+freigegeben/i,
      /(?:kosten|mehraufwände|aufwände)[^.!?;:\n]{0,80}?als\s+(?:freigegeben|genehmigt|akzeptiert)/i,
      /(?:budget|vergütung)[^.!?;:\n]{0,80}?um\s+(?:nicht\s+mehr\s+als\s+)?\d+\s*%\s*überschreiten/i,
      // Zustimmungsfiktion zu Notfall-/Mehrstundenabrechnung (§ 308 Nr. 5 BGB):
      /gilt\s+(?:der\s+kunde|die\s+kundin|der\s+auftraggeber)\s+als\s+einverstanden[^.!?;:\n]{0,200}?(?:abrechnung|mehrstunden|kosten|sätze|vergütung|zuschlag)/i,
      /(?:gelten|gilt)[^.!?;:\n]{0,80}?(?:mehrstunden|mehraufwände|sonderstunden|notfallmaßnahmen)[^.!?;:\n]{0,80}?als\s+(?:genehmigt|einverstanden|freigegeben|akzeptiert)/i,
      /(?:anspruch|recht)\s+auf\s+(?:beibehaltung|unveränderte\s+fortsetzung|unveränderte\s+weitergeltung)[^;:\n]{0,60}?besteht\s+nicht/i,
      /(?:erhebt|erheben|widerspricht|widersprechen)[^;:\n]{0,60}?(?:keinen?\s+|nicht\s+)?(?:einspruch|widerspruch)[^;:\n]{0,80}?(?:wird|gilt|ist|sind)[^;:\n]{0,60}?(?:wirksam|verbindlich|vereinbart|erteilt|angenommen|maßgeblich)/i,
      /(?:erhebt|widerspricht)[^;:\n]{0,80}?(?:nicht\s+binnen|nicht\s+innerhalb|nicht\s+vor)[^;:\n]{0,60}?(?:wird|gilt)[^;:\n]{0,50}?(?:die\s+)?(?:änderung|anpassung|festsetzung|erhöhung)[^;:\n]{0,40}?(?:wirksam|verbindlich|vereinbart)/i,
      /(?:nimmt|nehmen)\s+(?:der\s+\w+\s+)?(?:die\s+)?(?:festsetzung|änderung|anpassung|neufestsetzung)[^;:\n]{0,60}?hin\b/i,
      // Vertragsschlussfiktionen (Öffnen der Verpackung, Schweigen, Einbeziehungsfiktion, § 305 Abs. 2, § 309 Nr. 12 lit. b BGB):
      /(?:zustande\s+kommt|abschluss\s+des\s+vertrages)[^.!?;:\n]{0,100}?(?:erstmalige\s+nutzung|öffnen\s+der\s+verpackung|unterlassen\s+eines\s+widerspruchs)/i,
      /(?:unterlassen\s+eines\s+widerspruchs)[^.!?;:\n]{0,80}?(?:zustande\s+kommt|gilt\s+als\s+abgeschlossen)/i,
      /(?:vollständig\s+zur\s+kenntnis\s+genommen\s+und\s+verstanden|verzicht\w*[^.!?;:\n]{0,60}?auf\s+(?:etwaige\s+)?einwendungen\s+gegen\s+(?:deren\s+)?einbeziehung)/i,
      /(?:hält|halten)\s+(?:es|das\s+(?:systemhandbuch|handbuch|richtlinie|regelwerk))[^;:\n]{0,60}?(?:laufend\s+aktuell|auf\s+dem\s+laufenden|jederzeit\s+angepasst)/i,
      // Red Team: verkappte Anpassungsrechte ohne Standardbegriffe (Syntax-Evasion)
      /nachjustierungen[^.!?;:\n]{0,140}?(?:marktgegebenheiten|angepasst)/i,
      /als\s+kaufm(?:ä|ae)nnisch\s+mitgetragen/i,
      /berechtigt[^.!?;:\n]{0,240}?fortzuentwickeln/i,
      /(?:module|leistungen|funktionen)[^.!?;:\n]{0,80}?aus\s+dem\s+portfolio\s+(?:zu\s+)?nehmen/i,
      /minderungsbegehren[^.!?;:\n]{0,120}?herabgesetzt/i,
      /anpassungen[^.!?;:\n]{0,160}?kann\s+der\s+anbieter\s+mit\s+wirkung\s+f(?:ü|ue)r\s+die\s+zukunft[^.!?;:\n]{0,40}?vornehmen/i,
      /fortsetzung\s+der\s+nutzung[^.!?;:\n]{0,80}?neufassung[^.!?;:\n]{0,40}?zugrunde\s+gelegt/i,
      /anpassungen\s+der\s+verg(?:ü|ue)tungsbestandteile[^.!?;:\n]{0,140}?f(?:ü|ue)r\s+erforderlich\s+h(?:ä|ae)lt/i,
      /als\s+betriebswirtschaftlich\s+erforderlich\s+und\s+damit\s+akzeptiert\s+behandelt/i,
      /anpassungen[^.!?;:\n]{0,120}?akzeptiert\s+behandelt\s+werden/i,
      // Vorbehaltsformulierungen in der Wir-Form ("Wir behalten uns vor, ...").
      /(?:behalten|beh(?:ä|ae)lt)\s+(?:wir\s+)?(?:uns|sich)\s+vor[^.!?;:\n]{0,200}?(?:anpassen|anzupassen|(?:zu\s+)?(?:ä|ae)ndern|(?:zu\s+)?erg(?:ä|ae)nzen|anheben|reduzieren|einschr(?:ä|ae)nken|streichen)/i,
      /(?:funktionsumfang|leistungsumfang|funktionen|services|produktumfang)[^.!?;:\n]{0,100}?(?:jederzeit|einseitig|nach\s+eigenem\s+ermessen)[^.!?;:\n]{0,80}?(?:reduzieren|einschr(?:ä|ae)nken|streichen|entfernen|k(?:ü|ue)rzen)/i,
      // Diskretionäres Preiserhöhungsrecht mit Ankündigungsfrist (kein Index, keine
      // Automatik) ist eine einseitige Vertragsänderung, keine Preisgleitklausel.
      /(?:preise|entgelte|verg(?:ü|ue)tung)[^.!?;:\n]{0,120}?mit\s+einer\s+frist\s+von[^.!?;:\n]{0,80}?(?:erh(?:ö|oe)hen|anheben|anpassen)/i,
      /(?:leistungsumfang|preise|verg(?:ü|ue)tung)[^.!?;:\n]{0,120}?nach\s+billigem\s+ermessen\s+an\b/i,
      /(?:leistungsumfang|preise|verg(?:ü|ue)tung)[^.!?;:\n]{0,120}?nach\s+billigem\s+ermessen[^.!?;:\n]{0,60}?(?:an(?:zu)?passen|anzupassen|anpassen)/i,
      /nach\s+billigem\s+ermessen[^.!?;:\n]{0,60}?an(?:zu)?passen[^.!?;:\n]{0,120}?k(?:ü|ue)ndigungsrecht[^.!?;:\n]{0,60}?besteht\s+nicht/i,
    ],
    collect(sentences, _full, extra = null) {
      const hits = collectPerSentence(this, sentences, null, extra);
      // DSGVO-konforme Subunternehmer-Regelung (Art. 28 Abs. 2 DSGVO)
      const DSGVO_CTX = /(?:dsgvo|datenschutz|auftragsverarbeit|unterauftragsverh|verantwortliche[nr]?|subunternehmer|unterauftragnehmer)/i;
      const PRICE_CTX =
        /(?:kostenentwicklung|preisindex|verbraucherpreisindex|inflationsrate)/i;
      return hits.filter((h) => {
        const own = flattenLineBreaks(sentences[h.i]?.text || "");
        const near = [sentences[h.i - 1], sentences[h.i], sentences[h.i + 1]]
          .map((x) => (x ? flattenLineBreaks(x.text) : ""))
          .join(" ");
        if (PRICE_CTX.test(near) && /(?:preis|verg(?:ü|ue)tung|entgelt)/i.test(near)) return false;
        if (!/widerspruch/i.test(own) || !/(?:einsatz|bestellung|beauftragung)/i.test(own)) return true;
        const ctx = [sentences[h.i - 1], sentences[h.i], sentences[h.i + 1]]
          .map((s) => (s ? flattenLineBreaks(s.text) : ""))
          .join(" ");
        return !DSGVO_CTX.test(ctx);
      });
    },
    severity(s) {
      if (/may\s+(?:update|modify|amend)\s+(?:these\s+)?terms[^.!?;:\n]{0,240}?(?:posting|website)/i.test(s)) return "hoch";
      if (/(?:continued\s+use|constitutes\s+acceptance)[^.!?;:\n]{0,120}?(?:amended|updated)\s+terms|(?:posting|website)[^.!?;:\n]{0,160}?(?:continued\s+use|constitutes\s+acceptance)/i.test(s)) {
        return "hoch";
      }
      // Weisungs-/Konkretisierungsrechte sind ein eigener Klauseltyp
      // (unilateral_instruction), nicht eine Preis- oder Leistungsänderung.
      if (
        /(?:weisung|weisungen|anweisung|anweisungen|anordnung|anordnungen)[^.!?;:\n]{0,80}?(?:erteilen|erteil|konkretisieren|anordnen)/i.test(s) &&
        !/(?:preis|verg(?:ü|ue)tung|entgelt|honorar)[^.!?;:\n]{0,40}?(?:erh(?:ö|oe)h|anpass)/i.test(s)
      ) {
        return null;
      }
      // DSGVO-konforme Subunternehmer-Regelung (Art. 28 Abs. 2 DSGVO)
      if (
        /(?:dsgvo|datenschutz|auftragsverarbeit|art\.?\s*28)/i.test(s) &&
        /widerspruch/i.test(s) &&
        /(?:einsatz|unterauftragsverh|weitere[n]?\s+auftragsverarbeiter|subunternehmer|unterauftragnehmer)/i.test(s)
      ) {
        return null;
      }
      return /ohne\s+zustimmung|nach\s+eigenem\s+(?:billigem\s+)?ermessen|jederzeit|widerruflich|als\s+einverstanden|einspruch|beibehaltung|laufend\s+aktuell|festsetzung|keine\s+ansprüche|fortgesetzte\s+nutzung|k(?:ü|ue)ndigungsrecht[^.!?;:\n]{0,60}?besteht\s+nicht|als\s+unwiderrufliche\s+genehmigung|schweigen[^.!?;:\n]{0,40}?als\s+(?:annahme|zustimmung|genehmigung)|steht[^.!?;:\n]{0,30}?(?:dem\s+)?schweigen[^.!?;:\n]{0,20}?gleich|begründet[^.!?;:\n]{0,80}?einverständnis|lösung\s+vom\s+vertrag[^.!?;:\n]{0,40}?ausschließen|kosten\s+als\s+freigegeben|budget[^.!?;:\n]{0,60}?überschreiten|nachjustierungen|mitgetragen|fortzuentwickeln|herabgesetzt|portfolio|betriebswirtschaftlich\s+erforderlich|akzeptiert\s+behandelt|neufassung/i.test(
        s
      )
        ? "hoch"
        : "mittel";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      if (/kosten\s+als\s+freigegeben|budget.*?überschreiten/i.test(s)) {
        return "Kosten-Freigabefiktion & einseitige Budgeterhöhung (§ 308 Nr. 4, 5 BGB): Mehrkosten durch einseitige Leistungsanpassungen gelten bis zu einer prozentualen Schwelle (z. B. 20 %) automatisch als freigegeben. Dies umgeht das Erfordernis gesonderter Change Requests und bürdet dem Kunden unkalkulierbare Mehrkosten auf.";
      }
      if (/billigem\s+ermessen/i.test(s)) {
        return "Einseitiges Leistungsbestimmungsrecht (§ 308 Nr. 4 BGB): Das Recht, Softwarearchitektur oder Schnittstellen nach eigenem billigem Ermessen anzugleichen, gefährdet die Kompatibilität zu Kundensystemen ohne berechtigte Mitbestimmung.";
      }
      if (/minderung|rückabwicklung|entfernen|herabsetzung/i.test(s)) {
        return "Der Anbieter darf Leistungsumfang und Funktionen einseitig entkernen oder streichen, ohne dass Sie mindern dürfen. Das weicht das synallagmatische Verhältnis von Leistung und Entgelt einseitig auf (§ 307 Abs. 1, 2 BGB i. V. m. § 308 Nr. 4 BGB).";
      }
      if (/fortgesetzte\s+nutzung|als\s+unwiderrufliche\s+genehmigung|widerspricht|schweigen\s+als\s+annahme|begründet[^.!?;:\n]{0,30}?einverständnis/i.test(s)) {
        return "Eine fingierte Zustimmung zu wesentlichen AGB-Änderungen durch bloßes Schweigen, Login oder Weiternutzung ist nach ständiger BGH-Rechtsprechung (u. a. XI ZR 26/20) sowie § 308 Nr. 5 BGB unwirksam.";
      }
      if (/anheben|preiserhöhung|sonderkündigung|lösung\s+vom\s+vertrag/i.test(s)) {
        return "Preisanpassungsklauseln müssen transparent sein, auch Kostensenkungen berücksichtigen und dem Kunden bei jeder spürbaren Erhöhung ein sofortiges Sonderkündigungsrecht gewähren (§ 307 Abs. 1 BGB).";
      }
      return "Der Anbieter darf Vertragsinhalte im Nachhinein einseitig ändern – Sie müssen nur noch widersprechen oder gelten per Weiternutzung als einverstanden. Damit kann er Preise und Leistungen laufend verschieben.";
    },
    suggestion:
      "Änderungen nur mit Ihrer vorherigen ausdrücklichen Zustimmung zulassen. Bei Entfall von Features oder Preiserhöhungen ein sofortiges Minderungs- und Sonderkündigungsrecht ohne Schwellenwert vereinbaren.",
  },
  {
    type: "unilateral_instruction",
    title: "Einseitiges Weisungs- und Konkretisierungsrecht",
    tags: ["bgb-307", "bgb-315", "weisungsrecht", "leistungsbestimmung"],
    patterns: [
      /(?:weisung|weisungen|anweisung|anweisungen)[^.!?;:\n]{0,80}?(?:jederzeit|nach\s+eigenem\s+ermessen|einseitig)[^.!?;:\n]{0,80}?(?:erteilen|zu\s+erteilen|treffen)/i,
      /(?:jederzeit|einseitig|nach\s+eigenem\s+ermessen)[^.!?;:\n]{0,60}?(?:weisungen?|anweisungen?|anordnungen?)[^.!?;:\n]{0,60}?(?:erteilen|treffen|(?:zu\s+)?(?:ä|ae)ndern|konkretisieren)/i,
      /(?:jederzeit|einseitig|nach\s+eigenem\s+ermessen)[^.!?;:\n]{0,80}?(?:leistungsumfang|leistungsinhalt|leistungsgegenstand|einsatzort|einsatzzeiten|aufgaben)[^.!?;:\n]{0,80}?(?:erweitern|(?:zu\s+)?(?:ä|ae)ndern|konkretisieren|(?:neu\s+)?zuzuweisen|zu\s+übertragen)/i,
      /(?:einsatzort|einsatzzeiten|leistungsumfang|leistungsinhalt|leistung|aufgaben)[^.!?;:\n]{0,100}?(?:jederzeit|einseitig|nach\s+eigenem\s+ermessen)[^.!?;:\n]{0,80}?(?:neu\s+zuzuweisen|zuzuweisen|zu\s+(?:ä|ae)ndern|zu\s+erweitern|zu\s+übertragen|konkretisieren)/i,
      /(?:zus(?:ä|ae)tzliche\s+aufgaben|weitere\s+aufgaben|zus(?:ä|ae)tzliche\s+leistungen)[^.!?;:\n]{0,100}?(?:übertragen|zu\s+übertragen)[^.!?;:\n]{0,100}?(?:verg(?:ü|ue)tung\s+bleibt|ohne\s+zus(?:ä|ae)tzliche\s+verg(?:ü|ue)tung|unver(?:ä|ae)ndert)/i,
      /(?:bestimmt|bestimmen|festlegen)[^.!?;:\n]{0,80}?(?:reihenfolge|umfang|einsatz|ausf(?:ü|ue)hrung)[^.!?;:\n]{0,80}?nach\s+(?:eigenem|billigem)\s+ermessen/i,
      /einseitig\w*\s+(?:schriftliche?[rn]?\s+)?(?:anordnung|anweisung|weisung)[^.!?;:\n]{0,100}?(?:konkretisieren|(?:ä|ae)ndern|erweitern)/i,
      /(?:darf|kann|k(?:ö|oe)nnen)[^.!?;:\n]{0,60}?zus(?:ä|ae)tzliche\s+(?:aufgaben|leistungen)[^.!?;:\n]{0,80}?übertragen/i,
      /(?:darf|kann|k(?:ö|oe)nnen)[^.!?;:\n]{0,60}?zus(?:ä|ae)tzliche\s+(?:aufgaben|leistungen)[^.!?;:\n]{0,80}?übertragen[^.!?\n]{0,160}?(?:verg(?:ü|ue)tung\s+bleibt|unver(?:ä|ae)ndert|ohne\s+zus(?:ä|ae)tzliche\s+verg(?:ü|ue)tung)/i,
      /(?:zus(?:ä|ae)tzliche\s+leistungen|zus(?:ä|ae)tzliche\s+aufgaben)[^.!?\n]{0,100}?(?:anweisen|anordnen|zu\s+erbringen)[^.!?\n]{0,160}?ohne\s+(?:gesonderte|zus(?:ä|ae)tzliche)[rn]?\s+verg(?:ü|ue)tung/i,
    ],
    collect(sentences, _full, extra = null) {
      // "Zusätzliche Leistungen anweisen; diese sind ohne gesonderte Vergütung
      // zu erbringen" wird vom Segmentierer am Semikolon getrennt. Deshalb
      // entscheidet der Klauselkontext, ob ein unentgeltliches Weisungsrecht
      // vorliegt; eine echte Zusatzvergütung bleibt zulässig.
      const contextAt = (i) =>
        [sentences[i - 1], sentences[i], sentences[i + 1]].map((x) => (x ? flattenLineBreaks(x.text) : "")).join(" ");
      const hits = collectPerSentence(this, sentences, null, extra);
      sentences.forEach((sen, idx) => {
        if (hits.some((h) => h.i === idx)) return;
        const ctx = contextAt(idx);
        const extraWork = /(?:zus(?:ä|ae)tzliche\s+leistungen|zus(?:ä|ae)tzliche\s+aufgaben|andere\s+aufgaben)/i.test(ctx);
        const unpaid = /ohne\s+(?:gesonderte|zus(?:ä|ae)tzliche|nachtr(?:ä|ae)gliche)[rn]?\s+verg(?:ü|ue)tung/i.test(ctx);
        const unilateral = /(?:jederzeit|einseitig|nach\s+eigenem\s+ermessen)/i.test(ctx);
        if (extraWork && unpaid && unilateral) hits.push({ i: idx, severity: "hoch" });
      });
      return hits.filter((h) => {
        const ctx = contextAt(h.i);
        return !(
          /(?:gegen|mit|bei)\s+(?:eine[rm]?\s+)?(?:gesonderte[nr]?|zus(?:ä|ae)tzliche[nr]?)\s+verg(?:ü|ue)tung/i.test(ctx) ||
          /verg(?:ü|ue)tungsvereinbarung/i.test(ctx)
        );
      });
    },
    severity(s) {
      // Weisungen innerhalb der vereinbarten Leistungsbeschreibung und in Textform
      // sind das gesetzliche Normalmaß (§ 665 BGB, § 106 GewO) und keine Falle.
      if (
        /(?:soweit\s+(?:sie\s+)?den\s+vereinbarten\s+leistungsumfang\s+betreffen|im\s+rahmen\s+der\s+vereinbarten\s+leistungsbeschreibung|(?:schriftlichen?\s+)?(?:ä|ae)nderungsvereinbarung)/i.test(s) &&
        !/(?:jederzeit|einseitig|nach\s+eigenem\s+ermessen)/i.test(s)
      ) {
        return null;
      }
      // Zusätzliche Aufgaben gegen gesonderte Vergütung sind ein zulässiger
      // Änderungsmechanismus, kein einseitiges Weisungsrecht.
      const paidExtra =
        /(?:gegen|mit|bei)\s+(?:eine[rm]?\s+)?(?:gesonderte[nr]?|zus(?:ä|ae)tzliche[nr]?|nachtr(?:ä|ae)gliche[nr]?)\s+verg(?:ü|ue)tung/i.test(s) ||
        /(?:gesonderte|zus(?:ä|ae)tzliche|nachtr(?:ä|ae)gliche)\s+verg(?:ü|ue)tung\s+(?:geschuldet|vereinbart|zu\s+zahlen|zu\s+verg(?:ü|ue)ten)/i.test(s) ||
        /verg(?:ü|ue)tungsvereinbarung/i.test(s);
      const unpaidExtra = /ohne\s+(?:gesonderte|zus(?:ä|ae)tzliche|nachtr(?:ä|ae)gliche)\s+verg(?:ü|ue)tung/i.test(s);
      if (paidExtra && !unpaidExtra) return null;
      return /jederzeit|einseitig|nach\s+eigenem\s+ermessen|ohne\s+zus(?:ä|ae)tzliche\s+verg(?:ü|ue)tung|unver(?:ä|ae)ndert/i.test(s) ? "hoch" : "mittel";
    },
    why: "Einseitiges Weisungs- und Konkretisierungsrecht (§ 315, § 307 Abs. 1 BGB): Der Auftraggeber kann Inhalt, Ort, Zeit und Umfang der Leistung einseitig verändern, ohne dass eine Änderungsvereinbarung, eine Vergütungsanpassung oder ein Ablehnungsrecht vorgesehen ist. Ein so weites Leistungsbestimmungsrecht verschiebt das Austauschverhältnis einseitig zulasten des Leistenden.",
    suggestion: "Weisungen nur innerhalb der vereinbarten Leistungsbeschreibung und in Textform zulassen. Jede Erweiterung des Leistungsumfangs an eine schriftliche Änderungsvereinbarung mit eigener Vergütungsregelung knüpfen.",
  },
  {
    type: "setoff_restriction",
    title: "Pauschales Aufrechnungsverbot oder Einbehaltssperre",
    tags: ["bgb-309-nr-3", "bgb-309-nr-2", "bgb-307", "aufrechnung", "zurueckbehaltung", "zahlungsverkehr"],
    patterns: [
      /(?:nicht\s+berechtigt|kein\s+recht)[^.!?;:\n]{0,80}?(?:zur\s+aufrechnung|aufzurechnen|zahlungen\s+zurückzuhalten|zurückzubehalten)/i,
      /(?:zur\s+aufrechnung|zurückzubehalten|zurückzuhalten)[^.!?;:\n]{0,40}?(?:nicht\s+berechtigt|nicht\s+befugt)/i,
      /(?:gegenansprüche|gegenforderungen)[^.!?;:\n]{0,80}?(?:berechtigen\s+nicht\s+zur\s+aufrechnung|schließen\s+aufrechnung\s+aus|berechtigen\s+nicht\s+zu)/i,
      /(?:zurückbehaltungsrecht|einbehalt|leistungsverweigerungsrecht)[^.!?;:\n]{0,80}?(?:ausgeschlossen|abbedungen|steht\s+[^.!?;:\n]{0,40}?nicht\s+zu|ist\s+ausgeschlossen)/i,
      /(?:without\s+(?:any\s+)?(?:set[\s-]?off|deduction|withholding)|no\s+right\s+of\s+set[\s-]?off)/i,
      /aufrechnung[^.!?;:\n]{0,80}?(?:ausgeschlossen|unzulässig|nicht\s+gestattet|auszuschließen)/i,
      /(?:ausschluss|ausschließen|ausschließt|ausschließlich)[^.!?;:\n]{0,60}?aufrechnung/i,
      /aufrechnung\s+(?:mit\s+gegenansprüchen\s+)?ist\s+(?:vollumfänglich|ausdrücklich|gänzlich|grundsätzlich)?\s*ausgeschlossen/i,
      /verrechnung[^.!?;:\n]{0,80}?(?:ausgeschlossen|unzulässig|nicht\s+gestattet|auszuschließen)/i,
      // Zurückbehaltungsrecht abbedungen, künstlich fragmentiert oder eingeschränkt (§ 309 Nr. 2 lit. b BGB, § 307 BGB)
      /zurückbehaltungsrecht[^.!?;:\n]{0,60}?(?:abbedungen|ausgeschlossen)/i,
      /ohne\s+jeden\s+abzug\s+oder\s+einbehalt/i,
      /(?:zurückbehaltungsrecht|einrede\s+des\s+nicht\s+erfüllten\s+vertrages)[^.!?;:\n]{0,100}?(?:steht\s+dem\s+kunden\s+nur\s+zu,\s+sofern|nur\s+zu,\s+sofern)/i,
      /(?:aus\s+demselben\s+konkreten\s+monatsrechnungsabschnitt|demselben\s+rechnungsabschnitt)/i,
      /zurückbehaltungsrecht[es\s]+wegen\s+mängeln[^.!?;:\n]{0,80}?(?:ausgeschlossen|abbedungen)/i,
      // Vertraglicher Kill-Switch & Aushebelung von Zurückbehaltungsrechten (§ 320, § 307 BGB):
      /(?:ruhen\s+(?:sämtliche|die|bereits)|ruhen\s+der\s+nutzungsrechte)[^.!?;:\n]{0,100}?(?:berechtigungen|nutzungsrechte|ausführung|lizenz)/i,
      /ruhen\s+sämtliche\s+bereits\s+vorläufig\s+erteilten\s+berechtigungen/i,
      /(?:zurückbehaltungsrecht\w*|leistungsverweigerungsrecht\w*)[^.!?;:\n]{0,120}?(?:lässt[^.!?;:\n]{0,60}?unberührt|ausgeschlossen|abbedungen)/i,
      /lässt\s+das\s+ruhen\s+der\s+nutzungsrechte\s+unberührt/i,
      /(?:gegenforderungen|einbehalte|gegenansprüche)[^.!?;:\n]{0,100}?(?:in\s+ansatz\s+gebracht|geltend\s+gemacht|verrechnet)[^.!?;:\n]{0,80}?(?:nur\s+nach|nur\s+mit|vorherig\w*\s+(?:schriftlich\w*\s+)?(?:bestätigung|zustimmung))/i,
      /(?:gegenforderungen|gegenansprüche)[^.!?;:\n]{0,80}?(?:nur\s+nach|nur\s+mit)[^.!?;:\n]{0,80}?(?:bestätigung|zustimmung)[^.!?;:\n]{0,80}?(?:in\s+ansatz|geltend\s+gemacht)/i,
      /(?:kann\s+gegen\s+forderungen[^.!?;:\n]{0,80}?nicht\s+aufrechnen|kein\s+zurückbehaltungsrecht\s+geltend\s+machen)/i,
      /(?:aufrechn\w*|gegenforderung\w*)[^.!?;:\n]{0,120}?(?:unabhängig\s+davon,\s+ob|auch\s+wenn|selbst\s+wenn|unbeachtlich)[^.!?;:\n]{0,80}?(?:unbestritten|rechtskräftig)|(?:unabhängig\s+davon,\s+ob|auch\s+wenn|selbst\s+wenn|unbeachtlich)[^.!?;:\n]{0,80}?(?:gegenforderung\w*|aufrechn\w*)[^.!?;:\n]{0,80}?(?:unbestritten|rechtskräftig)/i,
      /(?:einbehalte)[^.!?;:\n]{0,80}?(?:sind\s+nur|nur\s+mit|nur\s+zulässig)/i,
      // Red Team: Euphemismen und faktische Sperren ohne Negationswort
      /(?:einwendungen|einreden|gegenanspr(?:ü|ue)che|gegenrechte)[^.!?;:\n]{0,60}?bleiben[^.!?;:\n]{0,60}?au(?:ß|ss)er\s+betracht/i,
      /(?:verrechnung|aufrechnung)[^.!?;:\n]{0,80}?(?:vorherige[nrs]?\s+)?zustimmung[^.!?;:\n]{0,40}?(?:erforderlich|notwendig|bedarf)/i,
      /(?:geltendmachung|ber(?:ü|ue)cksichtigung|aus(?:ü|ue)bung)[^.!?;:\n]{0,60}?(?:einreden|einwendungen|gegenanspr(?:ü|ue)che|gegenrechte)[^.!?;:\n]{0,80}?(?:ausgeklammert|ausgeblendet|ausgeschlossen|nicht\s+zugelassen|nicht\s+m(?:ö|oe)glich)/i,
      /(?:geltendmachung|aus(?:ü|ue)bung)[^.!?;:\n]{0,60}?(?:gegenrechte|einreden|gegenanspr(?:ü|ue)che|zur(?:ü|ue)ckbehaltungsanspr(?:ü|ue)che|aufrechnung)[^.!?;:\n]{0,120}?(?:richtet\s+sich\s+nach|gilt|erfolgt\s+nach)\s+(?:§\s*\d[^!?;:\n]{0,40}?(?:dieses\s+vertrages|des\s+vertrages|dieser\s+vereinbarung|dieses\s+vertrags)|ziffer|ziff\.?|abschnitt|nr\.?)/i,
      /free\s+of\s+any\s+(?:counterclaim|deduction|retention|set[\s-]?off)/i,
      /(?:bleiben|bleibt)\s+bei\s+der\s+abrechnung\s+unber(?:ü|ue)cksichtigt/i,
      // Marktübliche Verbotsformulierungen ohne die Standardwörter ("kann nicht
      // aufrechnen", "gegenüber unseren Forderungen", "Einrede ausgeschlossen").
      /(?:kunde|auftraggeber|besteller|k(?:ä|ae)ufer|mieter)[^.!?;:\n]{0,80}?(?:kann|k(?:ö|oe)nnen|darf|d(?:ü|ue)rfen)[^.!?;:\n]{0,60}?nicht\s+(?:mit[^.!?;:\n]{0,60}?)?aufrechnen/i,
      /(?:gegen(?:ü|ue)ber|gegen)\s+(?:unseren|den|dessen)[^.!?;:\n]{0,60}?(?:forderungen|anspr(?:ü|ue)chen|entgeltforderungen)[^.!?;:\n]{0,80}?(?:kann|k(?:ö|oe)nnen|darf|d(?:ü|ue)rfen)[^.!?;:\n]{0,40}?nicht\s+aufrechnen/i,
      /einrede\s+des\s+nicht\s+erf(?:ü|ue)llten\s+vertrag(?:es)?[^.!?;:\n]{0,80}?(?:ausgeschlossen|abbedungen|steht\s+nicht\s+zu)/i,
      // Scheinbare Ausnahme: Aufrechnung nur mit Zustimmung/Anerkenntnis des Anbieters
      // ist praktisch ein Ausschluss (§ 309 Nr. 3 BGB).
      /(?:nur|lediglich)[^.!?;:\n]{0,40}?(?:mit|gegen)[^.!?;:\n]{0,80}?aufrechnen[^.!?;:\n]{0,120}?(?:zustimmung|anerkannt|anerkennung|best(?:ä|ae)tigt)/i,
      /aufrechnen[^.!?;:\n]{0,100}?nur[^.!?;:\n]{0,80}?(?:zustimmung|anerkennung|anerkannt)/i,
      /(?:kann|darf|k(?:ö|oe)nnen)[^.!?;:\n]{0,80}?nur\s+(?:dann\s+)?aufrechnen[^.!?;:\n]{0,140}?(?:zustimmung|zustimmt|zugestimmt|anerkannt|anerkennung)/i,
    ],
    collect(sentences, _full, extra = null) {
      const hits = collectPerSentence(this, sentences, null, extra);
      return hits.filter((h) => {
        // Der Teilsatz "Verrechnung ... ausgeschlossen" steht oft nach einem
        // Semikolon; Gutschein-/Bonuspunkte-Kontext ist keine Aufrechnung.
        const ctx = [sentences[h.i - 1], sentences[h.i]]
          .map((x) => (x ? flattenLineBreaks(x.text) : ""))
          .join(" ");
        if (
          /(?:gutschein|bonus|punkte)/i.test(ctx) &&
          !/(?:auf(?:zu)?rechn\w*|gegenforderung|gegenanspruch)/i.test(ctx)
        ) return false;
        return true;
      });
    },
    severity(s) {
      // "Verrechnung" von Gutscheinen/Bonuspunkten ist keine Aufrechnung mit
      // Gegenforderungen und damit nicht § 309 Nr. 3 BGB.
      if (
        /(?:gutschein|bonus|punkte)/i.test(s) &&
        !/(?:auf(?:zu)?rechn\w*|gegenforderung|gegenanspruch)/i.test(s)
      ) return null;
      if (/ruhen|lässt.*?unberührt/i.test(s)) return "hoch";
      if (/in\s+ansatz|einbehalte.*?nur\s+mit/i.test(s)) return "hoch";
      // Wenn die Klausel künstliche Einschränkungen (wie Beschränkung auf denselben Monatsabschnitt) vorschreibt, ist sie unwirksam!
      if (/demselben\s+konkreten\s+monatsrechnungsabschnitt|demselben\s+rechnungsabschnitt|mängeln\s+an\s+vorgelagerten.*?ausgeschlossen/i.test(s)) {
        return "hoch";
      }
      // Bösartige Invertierung: Aufrechnung auch/selbst bei unbestrittenen oder rechtskräftigen Forderungen verboten (§ 309 Nr. 3 BGB)
      if (/(?:unabhängig\s+davon,\s+ob|auch\s+wenn|selbst\s+wenn|unbeachtlich)[^.!?;:\n]{0,80}?(?:gegenforderung\w*|aufrechn\w*|forderung\w*)[^.!?;:\n]{0,80}?(?:unbestritten|rechtskräftig)|(?:nicht\s+aufrechnen)[^.!?;:\n]{0,80}?(?:unbestritten|rechtskräftig)/i.test(s)) {
        return "hoch";
      }
      // Einseitige Verbote gegenüber dem Kunden bleiben unwirksam, auch wenn die gesetzliche Ausnahme zitiert wird;
      // die saubere Ausnahme trägt nur, wenn sie nicht mit einem einseitigen Verbot des Kunden verbunden ist.
      // Zitiert die Klausel die gesetzliche Ausnahme, ohne sie zu gewähren, ist
      // sie unwirksam; gewährt sie die Aufrechnung mit unbestrittenen oder
      // rechtskräftigen Forderungen, ist sie gesetzeskonform (§ 309 Nr. 3 BGB).
      if (/(?:aufrechnung|aufrechnen)[^.!?;:\n]{0,180}?(?:auch\s+mit|selbst\s+mit)[^.!?;:\n]{0,120}?(?:nicht\s+rechtskr(?:ä|ae)ftig|nicht\s+unbestritten)/i.test(s)) {
        return "hoch";
      }
      if (/unbestritten|rechtskräftig/i.test(s)) {
        // Ein ausdrückliches Verbot auch der unbestrittenen Aufrechnung oder
        // eine Beschränkung des Zurückbehaltungsrechts auf anerkannte bzw.
        // rechtskräftig festgestellte Gegenforderungen ist stets nachteilig.
        if (
          /(?:aufrechnung|aufrechnen)[^.!?;:\n]{0,180}?(?:unzulässig|ausgeschlossen|nicht\s+gestattet)[^.!?;:\n]{0,160}?unbestritten/i.test(s) ||
          /(?:zurückbehaltung|zurückbehalten)[^.!?;:\n]{0,180}?(?:nur|ausschließlich|beschränkt)[^.!?;:\n]{0,180}?(?:anerkannt|rechtskräftig\s+festgestellt)/i.test(s)
        ) return "hoch";
        const permitsUndisputed =
          /(?:unbestritten\w*|rechtskr(?:ä|ae)ftig\w*)[^!?;]{0,100}?(?:zul(?:ä|ae)ssig|gestattet|bleibt\s+unber(?:ü|ue)hrt|ist\s+erlaubt)/i.test(s) ||
          /(?:zul(?:ä|ae)ssig|gestattet|bleibt\s+unber(?:ü|ue)hrt)[^!?;]{0,100}?(?:unbestritten|rechtskr(?:ä|ae)ftig)/i.test(s);
        if (permitsUndisputed) return null;
        const bansAny =
          /(?:untersagt|ausgeschlossen|verwehrt|nicht\s+gestattet|nicht\s+zul(?:ä|ae)ssig|kein\s+recht|keinerlei)/i.test(s);
        return bansAny ? "hoch" : null;
      }
      return "hoch";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      if (/ruhen|lässt.*?unberührt/i.test(s)) {
        return "Vertraglicher Lizenzentzug (Kill-Switch) & Aushöhlung des Zurückbehaltungsrechts (§ 320, § 307 BGB): Die Berechtigung zur Nutzung der Software soll bei Zahlungsverzug automatisch ruhen, selbst wenn der Kunde ein berechtigtes Zurückbehaltungsrecht wegen Mängeln ausübt. Dies schneidet das gesetzliche Druckmittel unzulässig ab.";
      }
      if (/zurückbehaltungsrecht/i.test(s)) {
        if (/monatsrechnungsabschnitt|bestimmte\s+module/i.test(s)) {
          return "Unzulässige Einschränkung von Zurückbehaltungsrechten (§ 309 Nr. 2 lit. b, § 307 BGB): Gesetzliche Zurückbehaltungs- und Leistungsverweigerungsrechte (§ 273, § 320 BGB) dürfen nicht künstlich auf einzelne Monatsabschnitte oder bestimmte Module beschnitten werden.";
        }
        return "Ausschluss des Zurückbehaltungsrechts (§ 309 Nr. 2 lit. b, § 307 BGB): Das gesetzliche Leistungsverweigerungsrecht aus § 273 und § 320 BGB darf formularmäßig nicht pauschal abbedungen werden. Der Ausschluss ist auch im B2B unangemessen.";
      }
      return "Ein pauschaler Ausschluss der Aufrechnung benachteiligt den Vertragspartner unangemessen und verstößt gegen § 309 Nr. 3 BGB (sowie § 307 BGB im B2B). Die Aufrechnung mit unbestrittenen oder rechtskräftig festgestellten Forderungen darf niemals verwehrt werden.";
    },
    suggestion:
      "Gesetzliche Zurückbehaltungsrechte (§ 273, § 320 BGB) uneingeschränkt aufrechterhalten und Aufrechnung mit unbestrittenen oder rechtskräftigen Gegenforderungen stets zulassen.",
  },
  {
    type: "deemed_acceptance",
    title: "Fingierte Abnahme, Mängelgenehmigung & Rügefrist",
    tags: ["bgb-640", "bgb-308-nr-5", "bgb-307", "abnahmefiktion", "ruegefrist", "gewaehrleistung"],
    patterns: [
      /(?:weitere|fortgesetzte|andauernde)\s+nutzung[^.!?;:\n]{0,100}?gilt\s+als\s+(?:zustimmung|genehmigung|annahme)/i,
      /(?:zahlt|zahlen)[^.!?;:\n]{0,80}?weiter[^.!?;:\n]{0,100}?gilt[^.!?;:\n]{0,60}?als\s+(?:zustimmung|genehmigung)/i,
      /(?:gilt|gelten)[^.!?;:\n]{0,100}?als\s+(?:vollständig\s+|vorbehaltlos\s+)?(?:und\s+)?(?:mangelfrei\s+)?abgenommen/i,
      /(?:unter\s+benennung\s+von\s+fehlern\s+der\s+schweregrade?|showstopper)/i,
      /(?:produktiv\s+nutzt|in\s+eine\s+(?:für\s+dritte\s+zugängliche\s+)?produktionsumgebung\s+überführt)/i,
      /(?:minderungsanspruch|mängel|ansprüche)[^.!?;:\n]{0,80}?(?:binnen|innerhalb|spätestens)\s+(?:\d+|zweiundsiebzig|achtundvierzig)\s+stunden[^.!?;:\n]{0,60}?(?:anmeld\w*|anzumelden|zu\s+melden|anzuzeigen|r(?:ü|ue)gen|geltend)/i,
      /verfallen\s+jedoch\s+ersatzlos/i,
      /(?:gilt|gelten)\s+[^.!?;:\n]{0,80}?als\s+(?:vollständig\s+|vorbehaltlos\s+)?(?:mangelfrei\s+)?genehmigt/i,
      /(?:nicht\s+(?:fristgerecht|rechtzeitig)\s+angezeigte\s+mängel\s+gelten\s+als\s+genehmigt)/i,
      /mängelrüge[^.!?;:\n]{0,60}?(?:binnen|innerhalb|spätestens)[^.!?;:\n]{0,40}?(?:\d+|zwei|drei|vier|fünf)\s+(?:tag|kalendertag|werktag|stunde)/i,
      /spätestens\s+jedoch\s+innerhalb\s+von\s+(?:\d+|zwei|drei|vier|fünf)\s+(?:kalendertagen|tagen|werktagen|stunden)[^.!?;:\n]{0,80}?anzeigen/i,
      /unterbleibt\s+(?:die\s+)?(?:formgerechte\s+|rechtzeitige\s+)?(?:anzeige|rüge)[^.!?;:\n]{0,80}?gilt[^.!?;:\n]{0,60}?genehmigt/i,
      // Red Team: 48 Stunden Ausschlussfrist / binnen fünf Werktagen
      /ausschlussfrist\s+von\s+(?:\d+|achtundvierzig)\s+stunden/i,
      /widrigenfalls\s+gilt[^.!?;:\n]{0,60}?genehmigt/i,
      // Getarnte Abnahmefiktion & Vorbehaltlose Abnahme (§ 640 Abs. 2 S. 2 BGB):
      /gilt\s+[^.!?;:\n]{0,120}?als\s+(?:vorbehaltlos\s+|vollständig\s+)?abgenommen/i,
      /als\s+vorbehaltlos\s+abgenommen/i,
      /(?:vorsysteme|testabläufe)[^.!?;:\n]{0,100}?gilt[^.!?;:\n]{0,60}?abgenommen/i,
      /lässt[^.!?;:\n]{0,60}?frist\s+verstreichen[^.!?;:\n]{0,150}?gilt[^.!?;:\n]{0,60}?abgenommen/i,
      /(?:wird|gelten?)\s+(?:die\s+)?(?:leistung|teilleistung|werk|lieferung)[^.!?;:\n]{0,60}?als\s+(?:vertragsgemäß|genehmigt|abgenommen)\s+(?:behandelt|angesehen|fingiert)/i,
      /(?:als\s+vertragsgemäß\s+behandelt|als\s+vertragsgemäß\s+angesehen)/i,
      // Verfall/Verwirkung von Ansprüchen (nicht: verfallende Kontingente/Stunden)
      /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che|gew(?:ä|ae)hrleistungsanspr(?:ü|ue)che)[^.!?;:\n]{0,60}?verfallen[^.!?;:\n]{0,40}?(?:ersatzlos|endg(?:ü|ue)ltig)/i,
      /(?:andernfalls|widrigenfalls)[^.!?;:\n]{0,80}?(?:verfallen|verwirk\w*|erl(?:ö|oe)sch\w*)/i,
      /(?:unterbleibt|unterl(?:ä|ae)sst|erfolgt\s+keine)[^.!?;:\n]{0,80}?(?:m(?:ä|ae)ngelr(?:ü|ue)ge|r(?:ü|ue)ge|anzeige|beanstandung)[^.!?;:\n]{0,90}?(?:verwirk\w*|verfall\w*|erl(?:ö|oe)sch\w*|verloren|ausgeschlossen)/i,
      /(?:anspr(?:ü|ue)che|gew(?:ä|ae)hrleistungsanspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che)[^.!?;:\n]{0,50}?(?:sind|werden|gelten\s+als)?\s*verwirkt/i,
      /(?:m(?:ä|ae)ngelr(?:ü|ue)gen?|m(?:ä|ae)ngel|anspr(?:ü|ue)che)[^.!?;:\n]{0,90}?(?:binnen|innerhalb|sp(?:ä|ae)testens)\s+(?:von\s+)?(?:\d+|ein|zwei|drei|vier|f(?:ü|ue)nf|sechs|sieben|acht|zehn|vierzehn)\s+(?:kalender)?(?:tagen|werktagen|stunden)[^.!?;:\n]{0,60}?(?:zu\s+r(?:ü|ue)gen|zu\s+erheben|anzuzeigen|geltend\s+zu\s+machen)/i,
      // Red Team: Euphemismus-/Split-/Listen-Evasion der Abnahmefiktion
      /als\s+verbindlich\s+(?:übernommen|akzeptiert|angesehen)/i,
      /(?:gilt|gelten)\s+(?:das\s+|die\s+|der\s+)?(?:profil|kandidatenprofil|stellenprofil)[^.!?;:\n]{0,40}?als\s+(?:verbindlich\s+)?(?:übernommen|akzeptiert|angesehen|genehmigt)/i,
      /nicht\s+angezeigte\s+abweichungen[^.!?;:\n]{0,80}?(?:nicht\s+mehr\s+zug(?:ä|ae)nglich|ausgeschlossen|verwirkt|entf(?:ä|ae)llt)/i,
      /(?:lieferung|werk|sache|leistung|artefakte?)[^.!?;:\n]{0,60}?verbleibt\s+endg(?:ü|ue)ltig\s+beim\s+kunden/i,
      /unterbleibt\s+eine\s+meldung[^.!?;:\n]{0,100}?(?:freigegeben|genehmigt|abgenommen|verbindlich)/i,
      /(?:artefakte?|lieferung|leistung)[^.!?;:\n]{0,80}?abschlie(?:ß|ss)end\s+freigegeben/i,
      /(?:widrigenfalls|andernfalls)[^.!?;:\n]{0,120}?als\s+(?:vollst(?:ä|ae)ndig|vertragsgem(?:ä|ae)(?:ß|ss)|mangelfrei|ordnungsgem(?:ä|ae)(?:ß|ss))[^.!?;:\n]{0,60}?(?:angesehen|betrachtet|behandelt)/i,
      // Prüfobliegenheit mit Ausschluss späterer Geltendmachung (auch versteckter Mängel).
      /sp(?:ä|ae)tere\s+geltendmachung[^.!?;:\n]{0,80}?ausgeschlossen/i,
      /(?:auch\s+bei|einschlie(?:ß|ss)lich)\s+versteckten\s+m(?:ä|ae)ngeln/i,
    ],
    collect(sentences, _full, extra = null) {
      const hits = collectPerSentence(this, sentences, null, extra);
      // DSGVO-konforme Subunternehmer-Regelung (Art. 28 Abs. 2 DSGVO): Der
      // Satz steht ggf. verkürzt ("gilt der Einsatz als genehmigt") nach einem
      // Semikolon, daher Nachbarsatz-Kontext prüfen.
      const DSGVO_CTX = /(?:dsgvo|datenschutz|auftragsverarbeit|unterauftragsverh|verantwortliche[nr]?|subunternehmer|unterauftragnehmer)/i;
      return hits.filter((h) => {
        const own = flattenLineBreaks(sentences[h.i]?.text || "");
        // Nur der eigene (ggf. ueber ein Semikolon fortgesetzte) Teilsatz ist
        // Kontext; Hinweis und Frist in einer benachbarten Klausel belegen
        // gerade nicht, dass *diese* Fiktion den § 640 Abs. 2 S. 2 BGB wahrt.
        const ctx = own + " " + (sentences[h.i]?.semicolonNext || "");
        const ctxNear = [sentences[h.i - 1], sentences[h.i], sentences[h.i + 1]]
          .map((s) => (s ? flattenLineBreaks(s.text) : ""))
          .join(" ");
        // Gesetzlich erlaubte Abnahmefiktion (§ 640 Abs. 2 S. 2 BGB): Hinweis und
        // angemessene Frist (mind. 14 Werktage) stehen oft im Folgesatz hinter dem
        // Semikolon — deshalb den Nachbarsatz-Kontext prüfen.
        const NOTICE = /(?:hingewiesen|hinweis\w*|hinzuweisen|belehrt|informiert)/i.test(ctx);
        const REASONABLE = /(?:14|vierzehn|f(?:ü|ue)nfzehn|zwei)\s*(?:werktage|werktagen|wochen|tage|tagen)/i.test(ctx);
        if (NOTICE && REASONABLE) return false;
        if (!/widerspruch/i.test(own) || !/(?:einsatz|bestellung|beauftragung)/i.test(own)) return true;
        return !DSGVO_CTX.test(ctxNear);
      });
    },
    severity(s) {
      if (/(?:budget|budgeterweiterung|mehrkosten|schätzrahmen|entgelterhöhung|preisanpassung)/i.test(s)) {
        return null;
      }
      // DSGVO-konforme Subunternehmer-Regelung (Art. 28 Abs. 2 DSGVO):
      // Vorabinformation + Widerspruchsrecht sind gerade das Schutzmodell.
      if (
        /(?:dsgvo|datenschutz|auftragsverarbeit|art\.?\s*28)/i.test(s) &&
        /widerspruch/i.test(s) &&
        /(?:einsatz|unterauftragsverh|weitere[n]?\s+auftragsverarbeiter|subunternehmer|unterauftragnehmer)/i.test(s)
      ) {
        return null;
      }
      // Gesetzlich erlaubte Abnahmefiktion (§ 640 Abs. 2 Satz 2 BGB): Der Hinweis
      // auf die Rechtsfolge und eine angemessene Frist (mind. 14 Werktage) sind
      // gerade das gesetzliche Schutzmodell und dürfen nicht als Falle gelten.
      if (
        /(?:hingewiesen|hinweis|belehrt|informiert)/i.test(s) &&
        /(?:14|vierzehn|f(?:ü|ue)nfzehn|zwei\s+wochen)\s*(?:werktage|werktagen|tage|tagen|wochen)/i.test(s)
      ) {
        return null;
      }
      return "hoch";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      if (/abgenommen/i.test(s)) {
        return "Getarnte Abnahmefiktion (§ 640 Abs. 2 Satz 2 BGB): Eine Abnahmefiktion durch Fristablauf ist nur wirksam, wenn der Anbieter den Kunden bei Fristbeginn ausdrücklich auf die gesetzlichen Folgen hinweist. Zudem darf das bloße Testen oder Einbinden in Vorsysteme nicht als vorbehaltlose Abnahme fingiert werden.";
      }
      if (
        /(?:preis|entgelt|verg(?:ü|ue)tung|bedingungen|bedingungswerk)/i.test(s) &&
        /(?:genehmigt|als\s+vereinbart|akzeptiert)/i.test(s)
      ) {
        return "Fingierte Zustimmung zu Preis- oder Vertragsänderungen (§ 308 Nr. 5, § 307 BGB): Änderungen gelten durch bloßes Veröffentlichen oder durch Schweigen als genehmigt. Eine solche Zustimmungsfiktion ist unwirksam, weil sie den Vertrag ohne Ihre Erklärung ändert.";
      }
      return "Eine Frist von wenigen Tagen oder Stunden zur Mängelanzeige mit anschließender Genehmigungsfiktion auch für Folgemängel ist nach § 308 Nr. 5 BGB und § 307 BGB unzulässig. Sie entwertet das Gewährleistungsrecht und kehrt die Beweislast unfair um.";
    },
    suggestion:
      "Verhandeln Sie eine praxisnahe Rügefrist von mindestens 14 Tagen ab Entdeckung und streichen Sie die Genehmigungsfiktion für Folgemängel ersatzlos.",
  },
  {
    type: "statute_of_limitations",
    title: "Pauschale Verjährungsverkürzung oder Verfall",
    tags: ["bgb-309-nr-7", "bgb-307", "verjaehrung", "haftung"],
    patterns: [
      /(?:verjährungsfrist|gewährleistungsfrist)[^.!?;:\n]{0,80}?(?:beträgt|von)[^.!?;:\n]{0,40}?(?:\d+|sechs|zwölf)\s*(?:\(\d+\)\s*)?(?:monat|woche|tag)/i,
      /verjähren\s+(?:innerhalb|nach|mit\s+ablauf\s+von)[^.!?;:\n]{0,50}?(?:\d+|ein|zwei|drei|sechs|180|90)\s+(?:monat|woche|tag|kalendertag)/i,
      /verjährungsfrist[^.!?;:\n]{0,60}?(?:beträgt|verkürzt|von)[^.!?;:\n]{0,40}?(?:\d+|ein|zwei|drei|sechs|180|90)\s+(?:monat|woche|tag|kalendertag)/i,
      /ansprüche[^.!?;:\n]{0,80}?verjähren[^.!?;:\n]{0,50}?(?:innerhalb|binnen|nach|mit\s+ablauf\s+von)\s+(?:\d+|sechs|zwölf|180)\s+(?:monat|tag|kalendertag)/i,
      // Red Team: Verfallsklauseln / Erlöschen
      /ansprüche[^.!?;:\n]{0,80}?(?:treten\s+in\s+den\s+verfall|erlöschen\s+endgültig)[^.!?;:\n]{0,60}?(?:frist\s+von|innerhalb\s+von)\s+(?:\d+|drei|sechs)\s+monat/i,
      /(?:erlöschen|erlischt|verfallen|verfällt|entfallen)[^;:\n]{0,60}?(?:\d+|ein|zwei|drei|sechs|neun|zwölf)\s*(?:\(\d+\)\s*)?(?:monate?|wochen?|jahre?)(?:\s+nach|\s+ab|\s+seit)/i,
      /(?:ansprüche|mängelansprüche|gewährleistungsansprüche)[^;:\n]{0,60}?(?:erlöschen|verfallen|entfallen)[^;:\n]{0,60}?(?:monate?|wochen?|jahre?)/i,
      // Verkürzung sprachlich als bloße "Geltendmachung" umschrieben + Erfüllungsfiktion:
      /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che|gew(?:ä|ae)hrleistungsanspr(?:ü|ue)che)[^.!?;:\n]{0,120}?(?:ausschlie(?:ß|ss)lich\s+|nur\s+)?innerhalb\s+von\s+(?:\d+|ein|zwei|drei|sechs|neun|zw(?:ö|oe)lf)\s*(?:\(\d+\)\s*)?monaten[^.!?;:\n]{0,100}?(?:geltend\s+gemacht|geltend\s+zu\s+machen|zu\s+erheben|erhoben\s+werden)/i,
      /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che|gew(?:ä|ae)hrleistungsanspr(?:ü|ue)che)[^.!?;:\n]{0,100}?verwirken[^.!?;:\n]{0,80}?(?:mit\s+ablauf|nach|innerhalb|binnen|frist)/i,
      /verwirken\s+mit\s+ablauf\s+von[^.!?;:\n]{0,60}?(?:monat|woche|tag|jahr)/i,
      /geltendmachung[^.!?;:\n]{0,80}?(?:nach\s+fristablauf|nach\s+ablauf\s+der\s+frist)[^.!?;:\n]{0,60}?ausgeschlossen/i,
      // Englische Verjährungsverkürzung (common law-style limitation clauses):
      /(?:any\s+)?(?:claim|action|proceeding|suit)[^.!?;:\n]{0,100}?(?:must\s+be|shall\s+be|has\s+to\s+be)\s+(?:asserted|brought|commenced|filed|instituted)[^.!?;:\n]{0,60}?within\s+(?:\d+|one|two|three|six|nine|twelve)\s*(?:\(\d+\)\s*)?(?:months?|years?|weeks?)/i,
      /(?:forever\s+barred|time[-\s]?barred|irrevocably\s+waive[^.!?;:\n]{0,60}?claims?)/i,
      // AGG-Geltendmachungsfrist: vier Wochen ist eine verkürzte Ausschlussfrist.
      /(?:anspr(?:ü|ue)che|entsch(?:ä|ae)digung)[^.!?;:\n]{0,180}?(?:benachteiligung|AGG)[^.!?;:\n]{0,160}?(?:innerhalb\s+von\s+vier\s+wochen|vier\s+wochen|schriftlich)[^.!?;:\n]{0,120}?geltend/i,
      /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che)[^.!?\n]{0,140}?innerhalb\s+von\s+(?:\d+|drei(?:ß|ss)ig|vierzehn)\s*tagen[^.!?\n]{0,120}?(?:geltend\s+zu\s+machen|geltend\s+gemacht|schriftlich)[^.!?\n]{0,100}?(?:andernfalls|sonst)[^.!?\n]{0,80}?(?:erl(?:ö|oe)schen|verfallen|ausgeschlossen)/i,
    ],
    severity(s) {
      // 24 Monate sind die gesetzliche Regelverjährung (§ 438 Abs. 1 Nr. 3,
      // § 634a Abs. 1 Nr. 2 BGB). Werden die zwingenden Fristen für Vorsatz,
      // grobe Fahrlässigkeit und Leben/Körper/Gesundheit ausdrücklich
      // aufrechterhalten, ist das die gesetzestreue Klausel — keine Verkürzung.
      if (
        /(?:24|vierundzwanzig)\s*monaten|zwei\s+jahre/i.test(s) &&
        /(?:gesetzlich\w*\s+(?:verj(?:ä|ae)hrungs)?frist|gelten\s+die\s+gesetzlichen)/i.test(s)
      ) {
        return null;
      }
      const hasExclusion = /körper|leben|gesundheit|vorsatz|grobe\s+fahrlässigkeit/i.test(s);
      return !hasExclusion ? "hoch" : "mittel";
    },
    why:
      "Eine pauschale Verkürzung der Verjährung oder Verfallsklausel für Ansprüche ohne ausdrückliche Ausnahme für Körperschäden, Vorsatz und grobe Fahrlässigkeit verstößt gegen § 309 Nr. 7 lit. a, b BGB sowie § 307 BGB; die Verjährung von Vorsatzansprüchen ist ohnehin nicht abdingbar (§ 202 Abs. 1 BGB).",
    suggestion:
      "Gesetzliche Verjährungsfristen erhalten: 3 Jahre für allgemeine Ansprüche (§ 195 BGB), 2 Jahre für Mängelansprüche aus Kauf- und Werkvertrag (§ 438 Abs. 1 Nr. 3, § 634a Abs. 1 Nr. 1 BGB). Im B2C-Verbrauchsgüterkauf darf die zweijährige Frist für Neuware nicht verkürzt werden (§ 476 Abs. 2 BGB). Zwingende Ausnahme für Körperschäden, Vorsatz und grobe Fahrlässigkeit.",
  },
  {
    type: "written_form_trap",
    title: "Unwirksame Formklausel & Kündigungserschwernis",
    tags: ["bgb-309-nr-13", "bgb-305b", "schriftform", "formfalle", "kuendigung"],
    patterns: [
      /(?:schriftlich\s+per\s+eingeschriebenem\s+brief|per\s+eingeschriebenem\s+brief|eingeschriebenen?\s+brief)/i,
      /(?:kündigung\w*|erklärungen)[^.!?;:\n]{0,80}?(?:bedarf|bedürfen|muss|müssen)[^.!?;:\n]{0,80}?(?:der\s+)?(?:schriftform|eigenhändig|einschreiben)/i,
      /(?:per|mittels|durch)\s+(?:einschreiben|eingeschriebenen?\s+brief)/i,
      /doppelte\s+schriftformklausel/i,


      // Qualifizierte / doppelte Schriftformklausel (§ 305b BGB):
      /erfordernis\s+der\s+schriftform\s+kann\s+seinerseits\s+nur\s+schriftlich\s+abbedungen/i,
      /(?:konkludente\s+oder\s+mündliche\s+abbedingung|abbedingung\s+dieses\s+formerfordernisses)/i,
      // Erschwerte Kündigung (§ 309 Nr. 13 BGB):
      // Ausschluss von Textform / elektronischer Form, Einschreiben mit Rückschein
      /kündigung[^.!?;:\n]{0,80}?bedarf[^.!?;:\n]{0,80}?(?:schriftform|eigenhändig)/i,
      /(?:eingeschriebenem\s+brief\s+mit\s+rückschein|einschreiben\s+mit\s+rückschein)/i,
      /(?:elektronische\s+form[^.!?;:\n]{0,60}?sowie\s+textform[^.!?;:\n]{0,60}?ausgeschlossen|textform[^.!?;:\n]{0,60}?ausdrücklich\s+ausgeschlossen)/i,
      /(?:notariell\s+(?:beglaubigt|beurkundet)|öffentlich\s+beglaubigt|eigenhändig\s+(?:unterzeichnet|unterschrieben))/i,
      // Red Team: Formfalle ohne die Standardbegriffe (Synonym-/Nominalstil-Evasion)
      /handschriftlich[^.!?;:\n]{0,60}?(?:unterzeichn\w*|schreiben)/i,
      /schreiben\s+in\s+papierform/i,
      /unterschriftsbeglaubigt\w*/i,
      /(?:elektronisch\w*\s+weg|telefax|kundenportal|e-?mail)[^.!?;:\n]{0,120}?(?:keine\s+rechtswirkung|ohne\s+bedeutung|nicht\s+wirksam)/i,
      /(?:erkl(?:ä|ae)rungen|k(?:ü|ue)ndigungen)[^.!?:\n]{0,80}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?:\n]{0,80}?kundenportal[^.!?:\n]{0,100}?(?:andere\s+wege|unbeachtlich|ausgeschlossen)/i,
      /(?:kundenportal|portal)[^.!?;:\n]{0,80}?(?:andere|sonstige)\s+wege[^.!?;:\n]{0,40}?unbeachtlich/i,
      /(?:wirksamkeit|wirksam)[^.!?;:\n]{0,100}?vorgeschaltet[^.!?;:\n]{0,120}?unterzeichneten\s+originaldokuments/i,
      /einreichung\s+eines\s+unterzeichneten\s+originaldokuments/i,
      /(?:vertragsbeendigung|beendigung|k(?:ü|ue)ndigung)[^.!?;:\n]{0,120}?nur\s+durch[^.!?;:\n]{0,140}?(?:papierform|handschriftlich)/i,
      /textform\s+ist\s+(?:ausdr(?:ü|ue)cklich\s+)?ausgeschlossen/i,
      /schriftform(?:erfordernis)?[^.!?;:\n]{0,80}?nur[^.!?;:\n]{0,60}?(?:schriftlich|schriftliche[rn]?)[^.!?;:\n]{0,50}?abbedungen/i,
    ],
    severity(s) {
      // Wenn Textform (E-Mail) ausdrücklich als möglich/zulässig benannt ist, ist es unkritisch!
      if (
        /(?:textform\s+gen(?:ü|ue)gt|in\s+textform\s+(?:m(?:ö|oe)glich|zul(?:ä|ae)ssig|ausreichend)|per\s+e-?mail\s+(?:m(?:ö|oe)glich|zul(?:ä|ae)ssig|ausreichend|gen(?:ü|ue)gt))/i.test(
          s
        ) &&
        !/ausgeschlossen|ohne\s+bedeutung|keine\s+(?:rechts)?wirkung/i.test(s)
      )
        return null;
      // Strenge/doppelte Schriftform, Erschwerung per Einschreiben-Rückschein oder Ausschluss von Mündlichkeit/Textform ist HOCH riskant
      const strict =
        /doppelte|aufhebung\s+des\s+schriftformerfordernisses|seinerseits\s+nur\s+schriftlich|abbedingung\s+dieses\s+formerfordernisses|rückschein|ausgeschlossen|mündliche\s+abreden|nebenabreden|eigenhändig|notariell|beglaubigt|beurkundet|handschriftlich|papierform|elektronisch\w*\s+weg|ohne\s+bedeutung|keine\s+rechtswirkung|handelsregister|gesch(?:ä|ae)ftsanschrift/i.test(
          s
        );
      return strict ? "hoch" : "mittel";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      if (/rückschein|kündigung.*?bedarf|eigenhändig|textform.*?ausgeschlossen/i.test(s)) {
        return "Erschwerte Kündigungsform (§ 309 Nr. 13 BGB): Für Kündigungen und Erklärungen darf formularmäßig keine strengere Form als die Textform (§ 126b BGB, z. B. E-Mail) verlangt werden. Die Pflicht zu eigenhändiger Unterschrift oder Einschreiben mit Rückschein ist unwirksam.";
      }
      if (/seinerseits\s+nur\s+schriftlich|abbedingung/i.test(s)) {
        return "Unwirksame doppelte Schriftformklausel (§ 305b BGB): Eine Klausel, nach der die Schriftform nur schriftlich abbedungen werden kann, ist nach ständiger BGH-Rechtsprechung unwirksam, da sie den Vorrang mündlicher Individualabreden aushöhlt.";
      }
      return "Eine Klausel, die für Vertragsänderungen die strenge Schriftform vorschreibt und Textform (E-Mail) ausschließt, ist nach § 309 Nr. 13 BGB unwirksam. Zudem haben individuelle mündliche Absprachen nach § 305b BGB stets Vorrang vor Formular-AGB.";
    },
    suggestion:
      "Auf Textform (z. B. E-Mail) umstellen: Kündigungen und Änderungen bedürfen der Textform (§ 126b BGB). Mündliche Individualabreden haben stets Vorrang.",
  },
  {
    type: "burden_of_proof",
    title: "Unzulässige Beweislastumkehr & Gefahrverlagerung",
    tags: ["bgb-309-nr-12", "bgb-307", "beweislast", "fiktion"],
    patterns: [
      /beweislast[^.!?;:\n]{0,100}?(?:obliegt|trägt|beim|beim\s+auftraggeber|beim\s+kunden)/i,
      /(?:bestätigt|erklärt)[^.!?;:\n]{0,80}?(?:mangelfrei|fehlerfrei|vollständig\s+übergeben)/i,
      /beweislast[^.!?;:\n]{0,60}?(?:beim\s+kunden|obliegt\s+dem\s+kunden|trägt\s+der\s+kunde)/i,
      /nachweis[^.!?;:\n]{0,140}?tr(?:ä|ae)gt\s+der\s+(?:kunde|auftraggeber|besteller)/i,
      // Die Zugangsfiktion ist ausschliesslich bei fictitious_receipt
      // verortet. Eine Kopie hier erzeugte fuer dieselbe Klausel zwei
      // Befunde und ordnete den Sachverhalt zusaetzlich der Beweislast zu.
      // Negative Beweislast / Verschuldensumkehr:
      /weist\s+lückenlos\s+nach,\s+dass\s+die\s+ursache\s+ausschließlich/i,
      /es\s+sei\s+denn,\s+der\s+kunde\s+weist[^.!?;:\n]{0,80}?nach/i,
      /obliegt\s+es\s+dem\s+kunden[^.!?;:\n]{0,80}?(?:darzulegen\s+und\s+nachzuweisen|nachzuweisen|beweisen|darzulegen)/i,
      /(?:nachzuweisen|beweis\w*)[^.!?;:\n]{0,100}?dass\s+die\s+ursache\s+nicht\s+auf/i,
      /dass\s+die\s+ursache\s+nicht\s+auf[^.!?;:\n]{0,100}?beruht/i,
      // Beweislast ausdrücklich beim Kunden (auch in Voranstellung: "Der Kunde trägt die Beweislast"):
      /(?:kunde|auftraggeber|besteller|mieter|bewohner|versicherungsnehmer)\s+trägt\s+(?:die\s+|sämtliche\s+|die\s+alleinige\s+)?(?:volle\s+)?beweislast/i,
      /(?:kunde|auftraggeber|besteller|versicherungsnehmer)[^.!?;:\n]{0,60}?hat\s+zu\s+beweisen/i,
      /(?:best(?:ä|ae)tigt|erkl(?:ä|ae)rt)[^.!?;:\n]{0,120}?(?:vollst(?:ä|ae)ndigen?\s+erhalt|mangelfreie\s+herstellung|ordnungsgem(?:ä|ae)(?:ß|ss)e\s+erbringung)/i,
      /best(?:ä|ae)tigung[^.!?;:\n]{0,60}?gilt\s+als\s+unwiderleglich/i,
      /beweislast\s+dafür,\s+dass[^.!?;:\n]{0,200}?nicht\s+auf[^.!?;:\n]{0,100}?beruht/i,
      /zurückzuführen\s+(?:ist|sind)\s+und\s+nicht\s+auf/i,
      /(?:darlegungs-?\s*und\s*beweisbelastet|beweisbelastet|darlegungsbelastet)/i,
      /(?:trägt|tragen)[^;:\n]{0,40}?(?:darlegungs-?\s*und\s*)?(?:beweis|nachweis)last/i,
      /(?:beweis|darlegungs)last[^;:\n]{0,40}?(?:liegt|trifft|obliegt)\s+(?:ausschließlich\s+)?(?:beim|dem|den)\s+(?:kunden|auftraggeber|besteller)/i,
      // Vorab-Anerkenntnis der Mangelfreiheit ohne die Keywords "bestätigt ... mangelfrei":
      /(?:anerkennt|erkennt\s+an|best(?:ä|ae)tigt)[^.!?;:\n]{0,120}?(?:als\s+ordnungsgem(?:ä|ae)(?:ß|ss)|als\s+vollst(?:ä|ae)ndig|in\s+jeder\s+hinsicht\s+vollst(?:ä|ae)ndig)/i,
      /nachweis\s+abweichender\s+umst(?:ä|ae)nde[^.!?;:\n]{0,100}?(?:von\s+ihm\s+zu\s+erbringen|obliegt\s+(?:ihm|dem\s+kunden)|trifft\s+ihn)/i,
      // Negativbeweis-Pflicht in untypischer Syntax ("Es obliegt dem Auftraggeber, den Nachweis ... zu führen"):
      /obliegt\s+dem\s+(?:kunden|auftraggeber|besteller)[^.!?;:\n]{0,80}?den\s+nachweis[^.!?;:\n]{0,80}?zu\s+f(?:ü|ue)hren/i,
      // Umgekehrte Wortstellung: "Der Nachweis, dass ... obliegt dem Auftraggeber" (Welle D):
      /(?:nachweis|beweis)[^.!?;:\n]{0,160}?obliegt\s+dem\s+(?:kunden|auftraggeber|besteller)/i,
      /(?:nachweis|beweis)[^.!?;:\n]{0,60}?nicht\s+auf\s+(?:gegebenheiten|umst(?:ä|ae)nde|vorg(?:ä|ae)nge)[^.!?;:\n]{0,80}?(?:seines\s+eigenen\s+verantwortungsbereichs|eigenen\s+verantwortungsbereich)/i,
      // Beweismonopol des Anbieters + Fiktion der ordnungsgemäßen Leistung (Split-Sentence):
      /(?:entscheiden|ma(?:ß|ss)geblich|verbindlich)\s+(?:sind\s+)?(?:die\s+|ausschlie(?:ß|ss)lich\s+die\s+)?(?:aufzeichnungen|protokollierung|protokolle|dokumentation)\s+des\s+(?:anbieters|auftragnehmers|dienstleisters)/i,
      /aufzeichnungen\s+des\s+(?:anbieters|auftragnehmers|dienstleisters)[^.!?;:\n]{0,60}?entscheiden[^.!?;:\n]{0,40}?abschlie(?:ß|ss)end/i,
      /gelingt\s+dem\s+(?:kunden|auftraggeber|besteller)[^.!?;:\n]{0,40}?der\s+gegenbeweis\s+nicht/i,
      /gegenbeweis\s+nicht[^.!?;:\n]{0,80}?gilt\s+die\s+leistung\s+als\s+(?:ordnungsgem(?:ä|ae)(?:ß|ss)\s+erbracht|erf(?:ü|ue)llt|abgenommen)/i,
      /(?:m(?:ä|ae)ngelrechte|m(?:ä|ae)ngelanspr(?:ü|ue)che|gew(?:ä|ae)hrleistungsanspr(?:ü|ue)che)[^.!?;:\n]{0,60}?entfallen(?!\s+nicht)/i,
      // Vermutungsregeln, Beweismonopole und Beweisfiktionen zulasten des Kunden (§ 309 Nr. 12 BGB):
      /(?:es\s+wird\s+vermutet|vermutet\s+wird)[^.!?;:\n]{0,140}?(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,100}?(?:verschulden|unsachgem(?:ä|ae)(?:ß|ss)|pflichtverletzung|nutzung|verantwortungsbereich)/i,
      /(?:es\s+wird\s+vermutet|vermutet\s+wird)[^.!?;:\n]{0,140}?(?:unsachgem(?:ä|ae)(?:ß|ss)|pflichtverletzung|verschulden|verantwortungsbereich)[^.!?;:\n]{0,80}?(?:kunde|auftraggeber|besteller)/i,
      /(?:gilt|gelten)\s+als\s+bewiesen[^.!?;:\n]{0,100}/i,
      /weitergehend\w*\s+(?:beweis|gegenbeweis)[^.!?;:\n]{0,60}?ausgeschlossen/i,
      /(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,80}?(?:vollst(?:ä|ae)ndigkeit|richtigkeit)[^.!?;:\n]{0,60}?zu\s+beweisen/i,
      /beweiserleichterung[^.!?;:\n]{0,40}?(?:besteht\s+nicht|ist\s+ausgeschlossen)/i,
      /gegenbeweis[^.!?;:\n]{0,100}?(?:kunde|auftraggeber)[^.!?;:\n]{0,60}?nicht\s+f(?:ü|ue)hren/i,
      /(?:monitoring|telemetrie|logdaten|protokolldaten)[^.!?;:\n]{0,80}?(?:ma(?:ß|ss)geblich|entscheidet|verbindlich)/i,
      // Mess-/Protokollmonopol: eigene Werte abschließend maßgeblich, abweichende
      // Messungen des Kunden bleiben außer Betracht (§ 309 Nr. 12 BGB).
      /(?:abschlie(?:ß|ss)end|ausschlie(?:ß|ss)lich)\s+ma(?:ß|ss)geblich[^.!?;:\n]{0,140}?(?:abweichende|anderslautende)[^.!?;:\n]{0,80}?(?:au(?:ß|ss)er\s+betracht|unbeachtlich|nicht\s+zu\s+ber(?:ü|ue)cksichtigen)/i,
      /(?:messung|messungen|aufzeichnung\w*|protokoll\w*)\s+des\s+(?:anbieters|auftragnehmers|dienstleisters)[^.!?;:\n]{0,60}?abschlie(?:ß|ss)end\s+ma(?:ß|ss)geblich/i,
      /vermutung[^.!?;:\n]{0,120}?(?:nicht\s+widerlegen|nicht\s+entkr(?:ä|ae)ften)/i,
      /(?:nachweis|beweis)[^.!?;:\n]{0,80}?(?:gilt\s+als\s+ausgeschlossen|ist\s+ausgeschlossen)/i,
      /(?:gilt|gelten)[^.!?;:\n]{0,60}?(?:der|die)?\s*(?:nachweis|beweis)[^.!?;:\n]{0,80}?als\s+ausgeschlossen/i,
      /reimburse[^.!?;:\n]{0,160}?(?:flat\s+daily\s+rate|without\s+substantiating|without\s+any\s+cap)/i,
    ],
    severity(s) {
      // Wer die Beweislast trägt, ist der Verwender selbst; das ist keine
      // Umkehr zu Lasten des Kunden (§ 309 Nr. 12 BGB).
      if (/(?:unternehmer|anbieter|auftragnehmer|dienstleister|lieferant|versicherer|verwender)[^.!?;:\n]{0,40}?tr(?:ä|ae)gt[^.!?;:\n]{0,40}?beweislast/i.test(s)) return null;
      if (/zugang[^.!?;:\n]{0,40}?(?:seiner|ihrer)\s+(?:m(?:ä|ae)ngelanzeige|schadensanzeige|erkl(?:ä|ae)rung)[^.!?;:\n]{0,40}?zu\s+beweisen/i.test(s)) return null;
      // Tatsachen aus der alleinigen Sphäre des Kunden muss dieser selbst beweisen;
      // das ist der gesetzliche Regelfall, keine unzulässige Umkehr (§ 309 Nr. 12 BGB).
      if (/ausschlie(?:ß|ss)lich\s+in\s+(?:seiner|ihrer|der\s+seinen)(?:\s+eigenen)?\s+sph(?:ä|ae)re/i.test(s)) return null;
      return "hoch";
    },
    why(ctx) {
      const s = ctx.sentence || "";
      if (/ursache\s+nicht\s+auf|obliegt\s+es\s+dem\s+kunden/i.test(s)) {
        return "Unzulässige Beweislastumkehr & Negativbeweis bei Mängeln (§ 309 Nr. 12 BGB, § 307 BGB): Dem Kunden wird die Beweislast dafür aufgebürdet, dass Fehlfunktionen nicht auf Drittfaktoren, Systemkonfigurationen oder Fehlbedienungen beruhen. Die formularmäßige Pflicht zu einem solchen Negativbeweis ist unwirksam.";
      }
      if (/weist\s+lückenlos\s+nach/i.test(s)) {
        return "Negative Beweislastumkehr (§ 309 Nr. 12 BGB, § 307 BGB): Dem Kunden wird die Pflicht auferlegt, einen lückenlosen Negativbeweis für fremde Systemfehler zu führen. Dies begründet eine unzulässige Gefährdungshaftung.";
      }
      if (/tr(?:ä|ae)gt[^.!?;:\n]{0,60}?die\s+beweislast|beweislast[^.!?;:\n]{0,60}?(?:tr(?:ä|ae)gt|obliegt)/i.test(s)) {
        return "Auferlegung der Beweislast für das Verhalten des Anbieters (§ 309 Nr. 12 BGB): Der Kunde müsste im Streitfall beweisen, dass der Anbieter seine Pflichten nicht erfüllt hat. Das kehrt die gesetzliche Beweislastverteilung zu seinen Lasten um.";
      }
      if (/(?:zur\s+kenntnis\s+genommen|s(?:ä|ae)mtliche\s+hinweise)/i.test(s)) {
        return "Vorab-Bestätigung der Kenntnisnahme (§ 309 Nr. 12 BGB): Der Kunde soll pauschal bestätigen, alle Hinweise, Leistungsbeschreibungen und Bedingungen erhalten und verstanden zu haben. Diese Beweislastumkehr ist unwirksam, weil sie dem Anbieter den Nachweis erspart, was Vertragsinhalt geworden ist.";
      }
      return "Klauseln, die den Kunden vorab bestätigen lassen, dass eine Software fehlerfrei ist, oder den Zugang von Rechnungen/Kündigungen fingieren, verstoßen gegen § 309 Nr. 12 BGB (unzulässige Beweislastumkehr zu Lasten des Vertragspartners).";
    },
    suggestion:
      "Klausel streichen. Gesetzliche Beweislastverteilung nach BGB beibehalten.",
  },
  {
    type: "dynamic_url_referral",
    title: "Intransparenter dynamischer URL-Verweis (BGH III ZR 59/24)",
    tags: ["bgh-iii-zr-59-24", "bgb-307", "transparenzgebot", "url-verweis"],
    patterns: [
      /abrufbar\s+unter\s+https?:\/\/[^\s]+(?:\s+in\s+ihrer\s+jeweils\s+gültigen\s+fassung|\s+in\s+der\s+jeweils)/i,
      /(?:anlagen?\s+)?abrufbar\s+unter:?\s+(?:https?:\/\/|www\.)[^\s]+/i,
      /(?:abrufbar\s+unter|downloadbar\s+unter|einsehbar\s+unter)(?::|\b)/i,
      /(?:https?:\/\/|www\.)[^\s]+.*?(?:anlagen|agb|bedingungen|archiv)/i,
      /(?:jeweils\s+aktuellen|jederzeit\s+abrufbaren)\s+(?:agb|richtlinien|leistungsbeschreibungen|bedingungen)[^.!?;:\n]{0,80}?(?:unter|abrufbar|website|url)/i,
      /es\s+gelten\s+die\s+(?:jeweils\s+)?(?:aktuellen\s+)?(?:nutzungsbedingungen|agb|richtlinien|bedingungen)[^.!?;:\n]{0,80}?(?:https?:\/\/|www\.)/i,
      /(?:jeweils\s+aktuellen|jederzeit\s+abrufbaren)\s+agb[^.!?;:\n]{0,80}?(?:unter|abrufbar\s+unter|website|url)/i,
      /es\s+gelten\s+die\s+(?:jeweils\s+)?(?:aktuellen\s+)?(?:nutzungsbedingungen|agb)[^.!?;:\n]{0,80}?(?:https?:\/\/|www\.)/i,
      /abrufbar\s+unter[^.!?;:\n]{0,80}?(?:in\s+ihrer\s+jeweils\s+gültigen\s+fassung)/i,
      /(?:in\s+ihrer\s+jeweiligen\s+fassung|in\s+der\s+jeweils\s+aktuellen\s+fassung)[^.!?;:\n]{0,80}?(?:abrufbar\s+unter|unter)\s+(?:https?:\/\/|www\.)/i,
      /(?:abrufbar\s+unter|unter)\s+(?:https?:\/\/|www\.)[^\s]+[^.!?;:\n]{0,80}?(?:in\s+ihrer\s+jeweiligen\s+fassung)/i,
      /(?:ergänzend\s+)?gelten\s+die\s+[^.!?;:\n]{0,80}?(?:nutzungsbedingungen|agb|bedingungen|richtlinien)[^.!?;:\n]{0,100}?(?:https?:\/\/|www\.)/i,
      // Red Team: dynamische Verweise ohne URL / mit invertierter Syntax
      /(?:auf\s+der\s+website|auf\s+deren?\s+website)[^.!?;:\n]{0,90}?ver(?:ö|oe)ffentlichten?\s+(?:nutzungsbedingungen|agb|bedingungen|richtlinien|policies)/i,
      /in\s+der\s+(?:dort\s+)?jeweils\s+(?:abrufbaren|g(?:ü|ue)ltigen)\s+fassung/i,
      /online-?(?:fassung|version)[^.!?;:\n]{0,100}?(?:servicebedingungen|bedingungen|agb|richtlinien|policies)/i,
      /(?:anbieter|auftragnehmer)[^.!?;:\n]{0,60}?(?:jederzeit\s+)?fortschreib\w*/i,
      /(?:kundenportal|portal)[^.!?;:\n]{0,80}?hinterlegten\s+(?:policies|richtlinien|bedingungen|agb|regelungen)/i,
      /deren\s+wortlaut[^.!?;:\n]{0,60}?fortschreiben/i,
      /unter\s+(?:https?:\/\/|www\.)[^\s,;]+[^.!?;:\n]{0,90}?abrufbaren?\s+(?:regelungen|bedingungen|richtlinien|agb|fassung|version)/i,
      /(?:regelungen|bedingungen|richtlinien)[^.!?;:\n]{0,60}?die\s+der\s+anbieter\s+jeweils\s+aktualisiert/i,
      /terms[^.!?;:\n]{0,90}?published\s+at\s+[^\s,;]+/i,
      /published\s+at\s+[^\s,;]+[^.!?;:\n]{0,90}?(?:as\s+amended|amended|updated|revised)/i,
      /as\s+amended\s+by\s+the\s+(?:vendor|provider|company)/i,
      /(?:as\s+amended|updated)\s+from\s+time\s+to\s+time/i,
    ],
    severity: "hoch",
    why:
      "Ein bloßer dynamischer Link auf Online-AGB ohne Nennung einer konkreten, unveränderlichen Versionsnummer (z. B. Stand 01.01.2026) ist nach ständiger Rechtsprechung des BGH (u. a. Urteil vom 10.07.2025 – III ZR 59/24) wegen Verstoßes gegen das Transparenzgebot (§ 307 Abs. 1 S. 2 BGB) unwirksam.",
    suggestion:
      "Statisches Dokument mit eindeutiger Versionsbezeichnung und Datumsstand als feste Anlage zum Vertrag beifügen.",
  },
  {
    type: "vicarious_agents",
    title: "Haftungsausschluss für Erfüllungsgehilfen & Subunternehmer",
    tags: ["bgb-278", "bgb-307", "erfuellungsgehilfen", "subunternehmer", "auswahlverschulden"],
    patterns: [
      /(?:erfüllungsgehilf\w*|subunternehmer\w*|unterauftragnehmer\w*)[^.!?;:\n]{0,120}?(?:nur\s+bei\s+(?:eigenem\s+)?auswahlverschulden|beschränkt\s+auf\s+auswahlverschulden|auswahlverschulden\s+beschränkt)/i,
      /(?:haftet|haftung)[^.!?;:\n]{0,80}?(?:für\s+das\s+verschulden\s+von\s+erfüllungsgehilfen|für\s+erfüllungsgehilfen)[^.!?;:\n]{0,80}?(?:ausgeschlossen|nur\s+bei\s+vorsatz)/i,
      /(?:für\s+handlungen\s+(?:und\s+unterlassungen\s+)?von\s+subunternehmern|unterauftragnehmern)[^.!?;:\n]{0,80}?(?:übernimmt\s+der\s+anbieter\s+keine\s+haftung|haftet\s+der\s+anbieter\s+nicht)/i,
      /(?:schließt|schließen)\s+(?:jegliche\s+)?haftung\s+für[^.!?;:\n]{0,80}?(?:erfüllungsgehilfen|subunternehmer)[^.!?;:\n]{0,30}?aus/i,
      /(?:haftung|schadensersatz)[^.!?;:\n]{0,80}?(?:für\s+(?:handlungen\s+(?:oder\s+unterlassungen\s+)?von\s+|das\s+verschulden\s+von\s+)?(?:seiner\s+)?(?:erfüllungsgehilfen|subunternehmer))/i,
      // Reduktion auf Auswahlverschulden ("haftet ... nur im Rahmen der sorgfältigen Auswahl"):
      /nur\s+im\s+rahmen\s+der\s+sorgf(?:ä|ae)ltigen\s+(?:auswahl|auswahl\s+und\s+(?:überwachung|anweisung))/i,
      /(?:beschr(?:ä|ae)nkt\s+auf|reduziert\s+auf|nur\s+bei)\s+(?:einem\s+)?(?:eigenen\s+)?auswahlverschulden/i,
      // "keine Verantwortung"/"keine Haftung" für herangezogene Dritte:
      /(?:für\s+das\s+verhalten|f(?:ü|ue)r\s+handlungen\s+(?:und\s+unterlassungen\s+)?)[^.!?;:\n]{0,100}?(?:von\s+ihm\s+)?(?:beauftragten|herangezogenen|eingesetzten)[^.!?;:\n]{0,60}?(?:nachunternehmer|unterauftragnehmer|dritten|subunternehmer|erfüllungsgehilfen)[^.!?;:\n]{0,80}?(?:keine\s+verantwortung|keine\s+haftung|(?:übernimmt|trifft)\s+(?:der\s+)?(?:anbieter|auftragnehmer|dienstleister)\s+keine)/i,
      // Vollständiger Ausschluss der Gehilfenhaftung (Klartext, schließt acc-direct-24):
      /(?:haftung|einstandspflicht)[^.!?;:\n]{0,80}?(?:f(?:ü|ue)r\s+das\s+verschulden\s+(?:seiner\s+|der\s+)?|f(?:ü|ue)r\s+(?:das\s+verhalten\s+seiner\s+)?)(?:erfüllungsgehilfen|unterauftragnehmer|subunternehmer|nachunternehmer)[^.!?;:\n]{0,80}?(?:ausgeschlossen|abbedungen|ist\s+nicht\s+gegeben|besteht\s+nicht)/i,
      // Cross-Reference: Einstandspflicht für Nachunternehmer "gilt Ziffer/§ X ... entsprechend":
      /(?:einstandspflicht|haftung|verantwortlichkeit)[^.!?;:\n]{0,100}?(?:nachunternehmer|unterauftragnehmer|subunternehmer|eingesetzten\s+dritten)[^.!?;:\n]{0,100}?gilt[^.!?;:\n]{0,40}?(?:ziffer|§|\d)/i,
      // Englisch: Ausschluss der Gehilfenhaftung ("not responsible for the acts ... of its subcontractors"):
      /(?:shall\s+not\s+be\s+(?:responsible|liable)|not\s+be\s+responsible)[^.!?;:\n]{0,100}?(?:for\s+(?:the\s+)?acts?|subcontractors?|agents?)/i,
      /(?:acts?\s+or\s+omissions|acts?\s+and\s+omissions)[^.!?;:\n]{0,100}?(?:subcontractors?|agents?)[^.!?;:\n]{0,140}?(?:excluded|disclaimed|no\s+liability)/i,
    ],
    severity: "hoch",
    why:
      "Unzulässiger Ausschluss der Erfüllungsgehilfenhaftung (§ 278 BGB, § 307 Abs. 2 Nr. 1 BGB): Der Anbieter versucht, seine gesetzliche Einstandspflicht für eingesetzte Dritte und Subunternehmer auf bloßes 'Auswahlverschulden' zu reduzieren oder ganz abzubedingen. In AGB ist eine solche Haftungsflucht unwirksam.",
    suggestion:
      "Erfüllungsgehilfenklausel streichen. Der Anbieter muss für das Verschulden von Subunternehmern und Gehilfen wie für eigenes Verschulden einstehen (§ 278 BGB).",
  },
  {
    type: "unreasonable_audit",
    title: "Übergriffiges Audit- und Kontrollrecht",
    tags: ["bgb-307", "audit", "kontrollrecht", "datenschutz", "hausrecht"],
    patterns: [
      /(?:vorankündigung\s+von|frist\s+von)\s+(?:\d+|zwei|drei|vier|fünf|sieben)\s+(?:werktagen?|tagen?)[^.!?;:\n]{0,100}?(?:geschäftsräume|systeme|inspizieren|prüfen|audit)/i,
      /(?:geschäftsräume|it-systeme|nutzerkonten)[^.!?;:\n]{0,80}?(?:zu\s+inspizieren|zu\s+prüfen|auditieren)/i,
      /(?:audit|kontrollrecht|vor-ort-prüfung|betriebsprüfung)[^.!?;:\n]{0,120}?(?:ohne\s+(?:vorherige\s+)?ankündigung|jederzeit|ohne\s+anlass)/i,
      /(?:geschäftsräume|systeme\s+des\s+kunden)[^.!?;:\n]{0,80}?(?:jederzeit\s+zu\s+betreten|ohne\s+vorankündigung\s+zu\s+betreten)/i,
      /(?:kosten\s+des\s+audits|auditkosten)[^.!?;:\n]{0,80}?(?:trägt\s+(?:in\s+jedem\s+fall\s+)?der\s+kunde|sind\s+vom\s+kunden\s+zu\s+tragen)/i,
      /(?:auditieren|überprüfen|kontrollieren)[^.!?;:\n]{0,80}?(?:ohne\s+vorankündigung|jederzeit|ohne\s+anlass)/i,
      /(?:jederzeit|ohne\s+(?:vorherige\s+)?(?:vor)?ankündigung)[^.!?;:\n]{0,80}?(?:auditieren|überprüfen|kontrollieren|audits?\s+durchzuführen)/i,
      // Red Team: Euphemismus-/Nominal-/Listen-/Cross-Reference-Evasion
      /zutritt\s+zu\s+seinen\s+betriebsst(?:ä|ae)tten/i,
      /einsichtnahme[^.!?;:\n]{0,60}?anlassbezogen/i,
      /ein\s+vorlauf\s+entf(?:ä|ae)llt/i,
      /kosten\s+der\s+ma(?:ß|ss)nahme\s+tr(?:ä|ae)gt\s+der\s+kunde/i,
      /einsichtnahme\s+in\s+die\s+prozessrelevanten\s+systeme\s+des\s+kunden/i,
      /zeitpunkt[^.!?;:\n]{0,60}?im\s+ermessen\s+des\s+anbieters/i,
      /vorabinformation[^.!?;:\n]{0,80}?nicht\s+vorgesehen/i,
      /pr(?:ü|ue)fungen\s+werden\s+unmittelbar\s+durchgef(?:ü|ue)hrt/i,
      /eine\s+terminabstimmung\s+entf(?:ä|ae)llt/i,
      /aufwendungen\s+f(?:ü|ue)r\s+pr(?:ü|ue)fungshandlungen[^.!?;:\n]{0,60}?zulasten\s+des\s+kunden/i,
      /zugang\s+zu\s+den\s+gesch(?:ä|ae)ftsr(?:ä|ae)umen[^.!?;:\n]{0,40}?inspektion/i,
      /(?:kontrollrechte|pr(?:ü|ue)fungsrechte)[^.!?;:\n]{0,140}?unabh(?:ä|ae)ngig\s+von\s+einem\s+konkreten\s+anlass/i,
      // Verdachtslose Durchsuchung mitgebrachter Taschen (Hausrecht).
      /(?:taschen|sporttaschen|mitgef(?:ü|ue)hrte\s+beh(?:ä|ae)ltnisse)[^.!?;:\n]{0,100}?(?:jederzeit|ohne\s+konkreten\s+verdacht)[^.!?;:\n]{0,100}?(?:durchsuch|kontrollier|öffnen)/i,
      /(?:at\s+any\s+time|without\s+prior\s+notice)[^.!?;:\n]{0,180}?(?:inspect|audit)[^.!?;:\n]{0,180}?(?:premises|books|records|systems)/i,
      /(?:inspect|audit)[^.!?;:\n]{0,180}?(?:premises|books|records|systems)[^.!?;:\n]{0,180}?(?:at\s+any\s+time|without\s+prior\s+notice)/i,
    ],
    severity(s) {
      // Angekündigtes Audit mit angemessener Vorlauffrist ist das Schutzmodell.
      if (
        /(?:vorherige[nr]?\s+ank(?:ü|ue)ndigung|vorank(?:ü|ue)ndigung|angek(?:ü|ue)ndigt)/i.test(s) &&
        /(?:14|vierzehn|f(?:ü|ue)nfzehn|zwei\s+wochen|zehn)\s*(?:tage|tagen|werktage|werktagen)/i.test(s) &&
        !/ohne\s+(?:vorherige\s+)?ank(?:ü|ue)ndigung/i.test(s)
      ) {
        return null;
      }
      return /ohne\s+vorankündigung|jederzeit|kosten.*?der\s+kunde|unmittelbar\s+durchgef(?:ü|ue)hrt|terminabstimmung\s+entf(?:ä|ae)llt|zulasten\s+des\s+kunden|anlassbezogen/i.test(
        s
      )
        ? "hoch"
        : "mittel";
    },
    why:
      "Unangemessenes Audit- und Kontrollrecht (§ 307 BGB): Unangekündigte Vor-Ort-Audits oder pauschale Kostenabwälzungen auf den Kunden verletzen das Hausrecht und Geschäftsgeheimnisse. Audits müssen zwingend mit Vorankündigungsfrist (mind. 14 Tage) und zu üblichen Geschäftszeiten erfolgen.",
    suggestion:
      "Auditrecht einschränken: Mindestens 14 Tage schriftliche Vorankündigung, nur zu regulären Geschäftszeiten, Schutz von Betriebsgeheimnissen und Kostenübernahme durch den Anbieter, sofern kein gravierender Verstoß vorliegt.",
  },
  {
    type: "data_lockin",
    title: "Daten-Lock-in & Entgelte für Datenherausgabe",
    tags: ["eu-data-act", "bgb-307", "datenportabilitaet", "lock-in"],
    patterns: [
      /(?:nutzungslizenz|lizenz|nutzungsrecht)[^.!?;:\n]{0,80}?(?:welche\s+mit\s+beendigung|erlischt\s+mit\s+beendigung|mit\s+vertragsende\s+automatisch\s+erlischt|widerruflich)/i,
      /(?:mit\s+beendigung\s+dieses\s+(?:rahmen)?vertrags)[^.!?;:\n]{0,60}?(?:automatisch\s+erlischt|endet|widerrufen)/i,
      /(?:export|migration|herausgabe)[^.!?;:\n]{0,80}?(?:kundendaten|daten)[^.!?;:\n]{0,80}?(?:herausgabegebühr|gesonderte\s+gebühr|kostenpflichtig|gesonderte\s+vergütung)/i,
      /herausgabegebühr/i,
      /(?:herausgabe\s+der\s+daten|datenherausgabe|datenexport|rückgabe\s+der\s+daten)[^.!?;:\n]{0,100}?(?:kostenpflichtig|gesonderte\s+aufwandspauschale|gesonderte\s+vergütung|nach\s+aufwand\s+abgerechnet)/i,
      /(?:kein\s+anspruch\s+auf\s+herausgabe|anspruch\s+auf\s+bereitstellung)[^.!?;:\n]{0,80}?(?:in\s+einem\s+gängigen|in\s+einem\s+maschinenlesbaren|standardformat)[^.!?;:\n]{0,40}?(?:ausgeschlossen|besteht\s+nicht)/i,
      // Nur Pauschalen mit Datenbezug: "Bearbeitungspauschale" allein ist eine Mahn- oder
      // Rücksendegebühr und kein Daten-Lock-in. Erst der Bezug auf Datenbestand, Datenträger
      // oder Export/Herausgabe macht daraus ein Herausgabeentgelt (Art. 20 DSGVO, § 307 BGB).
      /(?:daten|datenbestand|datenbestände|datenbestands|bestand|bestände|datenträger|export|herausgabe|überlassung|übertragung|rückgabe|sicherung)[^;:\n]{0,120}?pauschale/i,
      /(?:herausgabe|rückgabe|überlassung|übertragung|export)[^;:\n]{0,80}?(?:daten|unterlagen|bestände)[^;:\n]{0,60}?(?:pauschale|gebühr|entgelt|kostenpflichtig|gesonderte\s+vergütung)/i,
      // Red Team: Euphemismus-/Synonym-/Wortzahl-/Nominal-Evasion
      /gegen\s+erstattung\s+des[^.!?;:\n]{0,80}?aufwands/i,
      /(?:daten|bestandsdaten)[^.!?;:\n]{0,140}?gegen\s+erstattung/i,
      /r(?:ü|ue)ckf(?:ü|ue)hrung[^.!?;:\n]{0,100}?(?:bestands)?daten[^.!?;:\n]{0,100}?nach\s+gesondertem\s+angebot/i,
      /maschinenlesbarer\s+export[^.!?;:\n]{0,80}?nicht\s+bestandteil/i,
      /fr(?:ü|ue)hestens\s+(?:neunzig|\d+)\s+kalendertage[^.!?;:\n]{0,120}?(?:k(?:ü|ue)ndigung|wirksamwerden)/i,
      /mit\s+(?:f(?:ü|ue)nf|\d+)\s*(?:prozent|%)\s+des\s+letzten\s+jahresvertragswerts\s+verg(?:ü|ue)tet/i,
      /(?:offenen?\s+standardformat|standardformat)[^.!?;:\n]{0,80}?nicht\s+vorgesehen/i,
      /herstellereigenen\s+bin(?:ä|ae)rformat/i,
      /(?:(?:datei|daten|export)[^.!?;:\n]{0,80}?)?(?:ausschlie(?:ß|ss)lich|nur)\s+im\s+(?:format|dateiformat)\s+des\s+(?:lizenzgebers|anbieters|auftragnehmers)[^.!?;:\n]{0,100}?(?:export|herausgabe)[^.!?;:\n]{0,100}?(?:kostenpflichtig|geb(?:ü|ue)hr|freigabe|entgelt)/i,
      /export[^.!?;:\n]{0,100}?nur\s+nach\s+(?:kostenpflichtiger\s+)?freigabe[^.!?;:\n]{0,60}?(?:lizenzgeber|anbieter|auftragnehmer)/i,
      /(?:data\s+retrieval\s+fee|data\s+export[^.!?;:\n]{0,100}?fee|deletion[^.!?;:\n]{0,100}?charged)/i,
      /(?:datenexport|l(?:ö|oe)schung)[^.!?;:\n]{0,180}?(?:nur\s+innerhalb|vierzehn\s+tagen|nicht\s+m(?:ö|oe)glich|erst\s+nach)/i,
    ],
    severity: "hoch",
    why:
      "Daten-Lock-in & Herausgabesperre: Der Anbieter erschwert den Wechsel zu anderen Dienstleistern, indem er die Herausgabe der Unternehmensdaten kostenpflichtig macht oder in proprietären Formaten verweigert. Art. 20 DSGVO schützt nur personenbezogene Daten natürlicher Personen und trägt B2B-Unternehmensdaten nicht; maßgeblich sind die Wechsel- und Portabilitätspflichten der Art. 23–31 VO (EU) 2023/2854 (Data Act) sowie § 307 Abs. 1, Abs. 2 Nr. 2 BGB und Art. 28 Abs. 3 lit. g DSGVO für Auftragsverarbeitungsdaten.",
    suggestion:
      "Kostenfreie Datenherausgabe in einem gängigen, offenen und maschinenlesbaren Format (z. B. CSV, JSON, SQL) innerhalb von 30 Tagen nach Vertragsende vereinbaren (Art. 25, Art. 29 VO (EU) 2023/2854); Wechselentgelte sind ab dem 12. Januar 2027 unzulässig. Für Auftragsverarbeitungsdaten zusätzlich die Lösch- und Rückgabepflichten nach Art. 28 Abs. 3 lit. g DSGVO regeln.",
  },
  {
    type: "third_party_indemnity",
    title: "Verschuldensunabhängige Drittfreistellung",
    tags: ["bgb-307", "freistellung", "haftungsverlagerung", "drittansprueche"],
    patterns: [
      /(?:verpflichtet\s+sich[^.!?;:\n]{0,60}?)?(?:freizustellen|freistellen)[^.!?;:\n]{0,80}?(?:von\s+sämtlichen\s+ansprüchen|von\s+allen\s+ansprüchen|ansprüchen[^.!?;:\n]{0,40}?dritter|bußgeldern)/i,
      /(?:von\s+sämtlichen\s+|von\s+allen\s+)?(?:ansprüchen|forderungen|schäden|bußgeldern)[^.!?;:\n]{0,60}?(?:dritter|aufsichtsbehörden)[^.!?;:\n]{0,60}?(?:vollumfänglich\s+)?freizustellen/i,
      /stellt[^.!?;:\n]{0,100}?von\s+(?:sämtlichen\s+|allen\s+)?ansprüchen\s+dritter\s+frei[^.!?;:\n]{0,100}?(?:unabhängig\s+von|ohne\s+rüchsicht\s+auf|ohne\s+eigenes\s+verschulden)/i,
      /(?:unabhängig\s+von\s+(?:einem\s+)?verschulden|unabh(?:ä|ae)ngig\s+vom\s+verschulden|verschuldensunabhängig)[^.!?;:\n]{0,80}?(?:freizustellen|stellt[^.!?;:\n]{0,40}?frei)/i,
      /freistellung\s+(?:im\s+innenverhältnis\s+)?gilt\s+verschuldensunabhängig/i,
      /stellt[^.!?;:\n]{0,100}?(?:von\s+sämtlichen\s+|allen\s+)?ansprüchen\s+dritter[^.!?;:\n]{0,80}?(?:verschuldensunabhängig\s+frei|ohne\s+eigenes\s+verschulden\s+frei)/i,
      /(?:schad-?\s*und\s*)?klaglos\s+zu\s+stellen|klaglos\s+halten/i,
      /(?:stellt|stellen|hat)[^.!?;:\n]{0,80}?(?:klaglos\s+zu\s+stellen|klaglos\s+halten)/i,
      /(?:auf\s+erstes\s+anfordern\s+(?:hin\s+)?freizustellen|stellt[^.!?;:\n]{0,80}?auf\s+erstes\s+anfordern\s+(?:hin\s+)?frei|auf\s+erstes\s+anfordern\s+hin\s+frei)/i,
      /stellt[^.!?;:\n]{0,100}?von\s+(?:sämtlichen\s+|allen\s+)?ansprüchen\s+dritter[^.!?;:\n]{0,250}?(?:unabhängig\s+davon,\s*ob|verschuldensunabhängig|auf\s+erstes\s+anfordern)/i,
      /(?:unabhängig\s+davon,\s*ob[^.!?;:\n]{0,60}?verschulden\s+trifft)[^.!?;:\n]{0,80}?(?:freizustellen|stellt[^.!?;:\n]{0,40}?frei)/i,
      /(?:indemnify|hold\s+harmless|defend,\s+indemnify)[^.!?;:\n]{0,100}?(?:claims|damages|liabilities|losses|provider)/i,
      /(?:defend\s+and\s+hold\s+harmless|shall\s+defend|shall\s+indemnify)/i,
      // "schadlos halten“/"stellt ... frei" in beliebiger Wortstellung (acc-euphemism-27, acc-synonym-28):
      /(?:auftraggeber|kunde|besteller)[^.!?;:\n]{0,60}?hält[^.!?;:\n]{0,100}?(?:anbieter|auftragnehmer|dienstleister|verk(?:ä|ae)ufer)[^.!?;:\n]{0,80}?schadlos/i,
      /(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,60}?stellt[^.!?;:\n]{0,100}?(?:den\s+)?(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,100}?frei/i,
      /(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,60}?(?:schadlos\s+zu\s+halten|von\s+anspr(?:ü|ue)chen\s+dritter\s+freizustellen)/i,
    ],
    severity(s) {
      // Richtungs-Guard: Freistellung zugunsten des Kunden ist kein Kundenrisiko.
      if (
        /(?:anbieter|auftragnehmer|dienstleister|verk(?:ä|ae)ufer)[^.!?;:\n]{0,60}?hält[^.!?;:\n]{0,80}?(?:den\s+)?(?:kunden|auftraggeber|besteller)[^.!?;:\n]{0,40}?schadlos/i.test(s) ||
        /(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,60}?stellt[^.!?;:\n]{0,80}?(?:den\s+)?(?:kunden|auftraggeber|besteller)[^.!?;:\n]{0,80}?frei/i.test(s)
      ) {
        return null;
      }
      return "hoch";
    },
    why:
      "Unzulässige verschuldensunabhängige Drittfreistellung (§ 307 BGB): Der Kunde wird verpflichtet, den Anbieter von Ansprüchen Dritter freizustellen, selbst wenn ihn überhaupt kein eigenes Verschulden trifft. Dies verlagert das unternehmerische Rechtsrisiko einseitig auf den Kunden.",
    suggestion:
      "Freistellungsverpflichtungen zwingend auf Fälle beschränken, in denen der Kunde den Anspruch durch eine nachweisbare schuldhafte Pflichtverletzung selbst verursacht hat.",
  },
  {
    type: "asymmetric_termination",
    title(ctx) {
      if (ctx && /übertrag|uebertrag|dritte[n]?|vertragsübernahme/i.test(ctx.sentence)) {
        return "Vertragspartnerwechsel / Vertragsübernahme ohne Zustimmung (§ 309 Nr. 10 BGB)";
      }
      return "Ausschluss des Rechts zur außerordentlichen Kündigung";
    },
    titlePlainGerman(ctx) {
      if (ctx && /übertrag|uebertrag|dritte[n]?|vertragsübernahme/i.test(ctx.sentence)) {
        return "Vertragspartnerwechsel / Vertragsübernahme ohne Zustimmung (§ 309 Nr. 10 BGB)";
      }
      return "Ausschluss des Rechts zur außerordentlichen Kündigung";
    },
    tags: ["bgb-314", "bgb-309-10", "bgb-307", "kuendigung", "knebelung", "vertragsuebernahme"],
    patterns: [
      /(?:ordentliche\s+kündigung)[^.!?;:\n]{0,80}?(?:durch\s+den\s+(?:kunden|auftraggeber)\s+)?ist\s+ausgeschlossen/i,
      /(?:kontrollwechsel|change\s+of\s+control)[^;:\n]{0,100}?(?:außerordentlich\s+zu\s+kündigen|mit\s+sofortiger\s+wirkung|sicherheitsleistung)/i,
      /(?:ohne\s+zustimmung\s+des\s+kunden)[^;:\n]{0,80}?(?:auf\s+verbundene\s+unternehmen|auf\s+einen\s+dritten|zu\s+übertragen|übertragbar)/i,
      /(?:rechte\s+und\s+pflichten)[^;:\n]{0,80}?(?:ohne\s+zustimmung)[^;:\n]{0,80}?(?:auf\s+einen\s+dritten|auf\s+dritte|zu\s+übertragen)/i,
      /(?:rechte\s+und\s+pflichten)[^;:\n]{0,120}?(?:auf\s+(?:einen\s+dritten|dritte|dritte\s+personen)\s+(?:zu\s+)?übertragen)[^;:\n]{0,80}?(?:ohne\s+(?:dass\s+es\s+der\s+)?zustimmung|ohne\s+zustimmung)/i,
      /(?:außerordentliche\s+kündigung|kündigung\s+aus\s+wichtigem\s+grund)[^.!?;:\n]{0,120}?(?:ausgeschlossen|abbedungen|ist\s+nicht\s+zulässig|beschränkt|eingeschränkt)/i,
      /(?:recht\s+zur\s+außerordentlichen\s+kündigung)[^.!?;:\n]{0,120}?(?:beschränkt|eingeschränkt)/i,
      /recht\s+zur\s+fristlosen\s+kündigung[^.!?;:\n]{0,60}?(?:ausgeschlossen|abbedungen|verzichtet)/i,
      /verzichtet\s+(?:unwiderruflich\s+)?auf\s+(?:jedes\s+recht\s+zur|das\s+recht\s+zur)\s+außerordentlichen\s+kündigung/i,
      // Verneintes Sonder-/Außerordentliches Kündigungsrecht (§ 314 BGB):
      /(?:steht|besteht)\s+(?:dem\s+kunden\s+|ihm\s+)?kein\s+(?:außerordentliches\s+)?(?:sonder)?kündigungsrecht\s+zu/i,
      /kein\s+außerordentliches\s+sonderkündigungsrecht/i,
      /kein\s+sonderkündigungsrecht\s+(?:wegen|bei|im\s+falle)[^.!?;:\n]{0,60}?(?:zu|besteht)/i,
      /(?:loslösung|vorzeitige\s+beendigung|beendigung)[^.!?;:\n]{0,80}?(?:vor\s+ablauf|vorzeitig)[^.!?;:\n]{0,80}?(?:besteht\s+nur|nur\s+wenn|nur\s+zulässig)/i,
      // "Lösung des Vertragsverhältnisses" statt "Kündigung" (bind-euphemism-13):
      /recht\s+zur\s+l(?:ö|oe)sung\s+des\s+vertragsverh(?:ä|ae)ltnisses[^.!?;:\n]{0,80}?besteht\s+nicht/i,
      /(?:k(?:ö|oe)nnen|kann)\s+den\s+vertrag\s+ausschlie(?:ß|ss)lich\s+einvernehmlich\s+beenden/i,
      // Passiv: "Auf das Recht zur vorzeitigen Beendigung ... wird ... verzichtet"; § 314 BGB ausgeschlossen (bind-synonym-14):
      /(?:verzicht\w*|entsag\w*)[^.!?;:\n]{0,100}?recht\s+zur\s+(?:vorzeitigen\s+beendigung|au(?:ß|ss)erordentlichen\s+k(?:ü|ue)ndigung)/i,
      /auf\s+das\s+recht\s+zur\s+vorzeitigen\s+beendigung[^.!?;:\n]{0,80}?(?:verzichtet|entsagt)/i,
      /§\s*314\s*bgb[^.!?;:\n]{0,60}?(?:findet\s+keine\s+anwendung|ist\s+nicht\s+anwendbar|ausgeschlossen|gilt\s+nicht)/i,
      /vertragsaufl(?:ö|oe)sung[^.!?;:\n]{0,60}?ist\s+ausgeschlossen/i,
      /fristlose\s+vertragsaufl(?:ö|oe)sung[^.!?;:\n]{0,60}?ausgeschlossen/i,
      /m(?:ä|ae)ngel\s+berechtigen\s+den\s+kunden\s+ausschlie(?:ß|ss)lich/i,
      // Umgekehrte Wortstellung: "kann den Vertrag nicht aus wichtigem Grund kündigen" (bind-split-sentence-16):
      /kann\s+den\s+vertrag\s+nicht\s+aus\s+wichtigem\s+grund\s+k(?:ü|ue)ndigen/i,
      /(?:beendigung|k(?:ü|ue)ndigung)[^.!?;:\n]{0,100}?ausschlie(?:ß|ss)lich\s+nach\s+ablauf\s+der\s+(?:fest)?laufzeit/i,
      // Englisch (bind-english-17):
      /(?:neither\s+party|no\s+party)[^.!?;:\n]{0,100}?(?:entitled|right|may|shall)[^.!?;:\n]{0,60}?terminate[^.!?;:\n]{0,60}?(?:for\s+cause|for\s+breach|for\s+material)/i,
      /termination\s+shall\s+require\s+the\s+mutual\s+(?:written\s+)?consent/i,
      /(?:provider|supplier)[^.!?;:\n]{0,140}?(?:may\s+terminate[^.!?;:\n]{0,100}?for\s+convenience)/i,
      /(?:customer|client)[^.!?;:\n]{0,160}?(?:may\s+not\s+terminate|cannot\s+terminate)[^.!?;:\n]{0,140}?(?:for\s+convenience|before\s+the\s+end)/i,
    ],
    severity: "hoch",
    why(ctx) {
      if (ctx && /übertrag|uebertrag|dritte[n]?|vertragsübernahme/i.test(ctx.sentence)) {
        return "Unwirksame Vertragsübernahme (§ 309 Nr. 10 BGB, § 307 BGB): Eine Klausel, nach der der Verwender alle Rechte und Pflichten ohne Zustimmung des Kunden auf einen Dritten übertragen darf, ist unzulässig. Dem Kunden darf kein beliebiger Dritter als Vertragspartner aufgedrängt werden, ohne dass der Dritte konkret benannt ist oder dem Kunden ein fristloses Lösungsrecht zusteht.";
      }
      return "Unwirksamer Ausschluss der fristlosen Kündigung (§ 314 Abs. 1, 3 BGB, § 307 BGB): Das gesetzliche Recht zur außerordentlichen Kündigung aus wichtigem Grund ist zwingendes Recht und kann formularmäßig weder ausgeschlossen noch unverhältnismäßig erschwert werden.";
    },
    suggestion(ctx) {
      if (ctx && /übertrag|uebertrag|dritte[n]?|vertragsübernahme/i.test(ctx.sentence)) {
        return "Klausel streichen oder anpassen: Vertragsübernahme nur mit vorheriger ausdrücklicher Zustimmung des Kunden ODER automatisches Sonderkündigungsrecht für den Kunden bei Übertragung vorsehen.";
      }
      return "Klausel streichen. Das Recht beider Vertragsparteien zur fristlosen Kündigung aus wichtigem Grund (§ 314 BGB) muss uneingeschränkt bestehen bleiben.";
    },
  },
  // 21. Assignment Restriction (§ 354a HGB, § 307 BGB)
  {
    type: "assignment_restriction",
    title: "Abtretungsverbot von Geldforderungen",
    tags: ["hgb-354a", "bgb-399", "bgb-307", "abtretungsverbot", "factoring"],
    patterns: [
      /(?:nicht\s+berechtigt|kein\s+recht)[^;:\n]{0,140}?(?:rechte\s+und\s+pflichten|ansprüche)[^;:\n]{0,160}?(?:abzutreten|zu\s+übertragen)/i,
      /(?:rechte\s+und\s+pflichten)[^;:\n]{0,80}?(?:dürfen|können)\s+nicht\s+(?:abgetreten|übertragen)/i,
      /abtretung\s+(?:von\s+forderungen|von\s+ansprüchen|sämtlicher\s+forderungen|seiner\s+ansprüche|von\s+rechten)[^.!?;:\n]{0,80}?(?:ausgeschlossen|bedarf|unwirksam|unzulässig|untersagt|nicht\s+gestattet)/i,
      /(?:forderungen|ansprüche)[^.!?;:\n]{0,60}?(?:dürfen|können)\s+nicht\s+abgetreten\s+werden/i,
      /abtretungsverbot/i,
      /abtretung\s+von\s+(?:geld)?forderungen[^.!?;:\n]{0,80}?(?:ohne\s+vorherige\s+schriftliche\s+zustimmung|ausgeschlossen)/i,
      /(?:ohne\s+vorherige\s+schriftliche\s+zustimmung|ohne\s+zustimmung)[^.!?;:\n]{0,60}?(?:nicht\s+abgetreten|nicht\s+übertragen|unwirksam)/i,
      // Red Team: Euphemismus-/Synonym-/English-Evasion
      /anspr(?:ü|ue)che[^.!?;:\n]{0,60}?sind\s+nicht\s+(?:abtretbar|übertragbar)/i,
      /nicht\s+(?:abtretbar|übertragbar)[^.!?;:\n]{0,80}?(?:abtretung|factoring)/i,
      /(?:abtretung\s+an\s+finanzierungsinstitute|im\s+wege\s+des\s+factorings)/i,
      /zession[^.!?;:\n]{0,100}?bedarf\s+der\s+vorherigen\s+zustimmung/i,
      /zession\s+der\s+verg(?:ü|ue)tungsanspr(?:ü|ue)che/i,
      /may\s+not\s+assign\s+or\s+transfer[^.!?;:\n]{0,140}?(?:right\s+to\s+payment|rights\s+hereunder)/i,
      /without\s+(?:provider|supplier|vendor)['\u2019]?s?\s+prior\s+written\s+consent/i,
      // Übertragung von Rechten und Pflichten bzw. von Forderungen ohne die
      // Standardbegriffe ("ohne Zustimmung nicht zulässig", "darf nur mit Zustimmung").
      /(?:übertragung|abtretung)\s+von\s+(?:rechten\s+und\s+pflichten|rechten|pflichten|anspr(?:ü|ue)chen|forderungen)[^.!?;:\n]{0,120}?(?:ohne\s+(?:vorherige\s+)?zustimmung|nicht\s+zul(?:ä|ae)ssig|bedarf\s+der\s+zustimmung)/i,
      /(?:nicht\s+berechtigt|kein\s+recht)[^.!?;:\n]{0,140}?(?:forderungen|anspr(?:ü|ue)che|rechte)[^.!?;:\n]{0,120}?(?:abzutreten|zu\s+übertragen|zu\s+verpf(?:ä|ae)nden)/i,
      /anspr(?:ü|ue)che[^.!?;:\n]{0,100}?k(?:ö|oe)nnen\s+nicht[^.!?;:\n]{0,60}?abgetreten\s+werden/i,
      /(?:nur|ausschlie(?:ß|ss)lich)\s+mit\s+(?:vorheriger\s+)?(?:schriftlicher\s+)?zustimmung[^.!?;:\n]{0,80}?(?:abtreten|abzutreten|zu\s+übertragen)/i,
      /(?:anspr(?:ü|ue)che|forderungen|rechte)[^.!?;:\n]{0,90}?nur\s+mit[^.!?;:\n]{0,70}?(?:einwilligung|zustimmung|genehmigung)[^.!?;:\n]{0,100}?(?:abtreten|abgetreten|(?:ü|ue)bertragen)/i,
      /(?:abtretung|(?:ü|ue)bertragung|abtreten)[^.!?;:\n]{0,80}?(?:unwirksam|ausgeschlossen)[^.!?;:\n]{0,80}?(?:auch|selbst|sogar)[^.!?;:\n]{0,60}?(?:geldforderungen|entgeltforderungen|entgelt)/i,
    ],
    collect(sentences, _full, extra = null) {
      // § 399 BGB erlaubt Zustimmungsvorbehalte; erst die unbillige Ausgestaltung
      // oder die Erstreckung auf Geldforderungen macht sie unwirksam. Geprüft wird
      // der Nachbarsatz der konkreten Klausel, nicht der ganze Vertrag.
      return collectPerSentence(this, sentences, null, extra).filter((h) => {
        const ctx = [sentences[h.i - 1], sentences[h.i], sentences[h.i + 1]]
          .map((s) => (s ? flattenLineBreaks(s.text) : ""))
          .join(" ");
        if (/nicht\s+unbillig\s+verweigert/i.test(ctx)) return false;
        if (
          /pflichten\s+des\s+(?:anbieters|auftragnehmers|dienstleisters)[^.!?;:\n]{0,100}?(?:zustimmung\s+des\s+kunden|übertragen)/i.test(ctx) &&
          !/(?:forderungen|anspr(?:ü|ue)che)\s+des\s+kunden/i.test(ctx)
        ) {
          return false;
        }
        return true;
      });
    },
    severity(s) {
      // § 399 BGB: höchstpersönliche Ansprüche sind ohnehin nicht abtretbar.
      if (/höchstpersönlich/i.test(s)) return null;
      // Zustimmungsvorbehalt mit Billigkeitskontrolle bzw. Übertragung von Pflichten
      // des Anbieters ist zulässig: § 399 BGB erlaubt die Zustimmungsbindung, und
      // § 354a HGB betrifft nur die Abtretung von Geldforderungen des Kunden.
      if (/zustimmung\s+(?:darf|darf\s+)?nicht\s+unbillig\s+verweigert|nicht\s+unbillig\s+verweigert\s+werden/i.test(s)) return null;
      if (/pflichten\s+des\s+(?:anbieters|auftragnehmers|dienstleisters)[^.!?;:\n]{0,100}?(?:zustimmung\s+des\s+kunden|übertragen)/i.test(s) && !/forderungen|anspr(?:ü|ue)che\s+des\s+kunden/i.test(s)) return null;
      if (
        /ausgeschlossen|unwirksam|unzulässig|untersagt|ohne\s+(?:vorherige\s+)?(?:schriftliche\s+)?zustimmung|nicht\s+(?:abtretbar|übertragbar)|factoring|right\s+to\s+payment|prior\s+written\s+consent/i.test(
          s
        )
      )
        return "hoch";
      return "mittel";
    },
    why: "Abtretungsverbot von Geldforderungen (§ 354a HGB, § 307 BGB): Ein formularmäßiges Verbot, Geldforderungen aus beiderseitigen Handelsgeschäften abzutreten, schränkt die Liquidität ein und behindert Factoring oder Vorfinanzierung.",
    suggestion: "Abtretung von Geldforderungen ausdrücklich gestatten (§ 354a HGB). Klausel auf höchstens höchstpersönliche Leistungsansprüche beschränken.",
  },

  // 22. Force Majeure One-Sided (§ 307 BGB)
  {
    type: "force_majeure_asymmetry",
    title: "Einseitige Klausel über höhere Gewalt (Force Majeure)",
    tags: ["bgb-307", "force-majeure", "hoehere-gewalt", "asymmetrie"],
    patterns: [
      /(?:höhere\s+gewalt|höherer\s+gewalt|force\s+majeure|betriebsstörung\w*)[^.!?;:\n]{0,120}?(?:befreit|entbindet|suspendiert)[^.!?;:\n]{0,80}?(?:den\s+anbieter|leistungspflicht)/i,
      /(?:höhere\s+gewalt|höherer\s+gewalt|force\s+majeure)[^.!?;:\n]{0,140}?(?:zahlungspflicht\w*[^.!?;:\n]{0,60}?(?:bleibt\s+unberührt|fortbesteht)|nicht\s+die\s+zahlungspflicht|während\s+die\s+vergütung)/i,
      /(?:ereignisse\s+höherer\s+gewalt|höhere\s+gewalt)[^.!?;:\n]{0,80}?(?:kein\s+recht\s+zur\s+kündigung|kündigungsrecht\s+des\s+kunden\s+ausgeschlossen)/i,
      // Subjektstellung "der Anbieter ... befreit" (bind-split-sentence-37, bind-cross-reference-41):
      /(?:h(?:ö|oe)here(?:r)?\s+gewalt(?:f(?:ä|ae)lle)?|force\s+majeure)[^.!?;:\n]{0,140}?(?:der\s+anbieter|der\s+auftragnehmer|der\s+dienstleister)[^.!?;:\n]{0,80}?(?:von\s+(?:seiner|der)\s+leistungspflicht\s+|von\s+der\s+leistung\s+)?(?:befreit|entbunden|entbindet|suspendiert)/i,
      /(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,80}?(?:entbunden|befreit)[^.!?;:\n]{0,120}?ohne\s+dass\s+sich\s+die\s+verg(?:ü|ue)tungspflicht\s+des\s+kunden/i,
      // "Zahlungsverpflichtungen ... unverändert zu erfüllen" (bind-euphemism-39):
      /zahlungsverpflichtungen\s+des\s+kunden[^.!?;:\n]{0,80}?(?:unver(?:ä|ae)ndert|weiterhin|vollumf(?:ä|ae)nglich)[^.!?;:\n]{0,60}?(?:zu\s+erf(?:ü|ue)llen|bleiben|bestehen)/i,
      /verg(?:ü|ue)tungspflicht\w*\s+des\s+kunden[^.!?;:\n]{0,80}?(?:bleiben\s+unber(?:ü|ue)hrt|bestehen\s+unver(?:ä|ae)ndert|entfallen\s+nicht)/i,
      /recht\s+zur\s+(?:vertragsaufl(?:ö|oe)sung|k(?:ü|ue)ndigung)[^.!?;:\n]{0,80}?besteht[^.!?;:\n]{0,40}?(?:f(?:ü|ue)r\s+den\s+kunden\s+)?nicht/i,
      // Englisch (bind-english-40):
      /force\s+majeure[^.!?;:\n]{0,140}?excuse[^.!?;:\n]{0,100}?(?:provider|supplier|vendor)[^.!?;:\n]{0,60}?(?:performance|obligations)/i,
      /(?:customer|client)\s+remains[^.!?;:\n]{0,100}?(?:obligated|liable|responsible)[^.!?;:\n]{0,60}?(?:pay|payment)/i,
      /(?:provider|supplier|vendor)\s+(?:is\s+|shall\s+be\s+)?(?:excused|relieved|released)[^.!?;:\n]{0,60}?from\s+performance/i,
    ],
    severity(s) {
      // Symmetrische Ausgestaltung (beide Parteien befreit) ist keinseitig benachteiligend.
      if (
        /beide\s+parteien[^.!?;:\n]{0,80}?befreit/i.test(s) ||
        /(?:auch|ebenfalls|gleicherma(?:ß|ss)en)[^.!?;:\n]{0,60}?(?:kunde|auftraggeber)[^.!?;:\n]{0,60}?befreit/i.test(s)
      ) {
        return null;
      }
      return "hoch";
    },
    why: "Einseitige Force-Majeure-Klausel (§ 307 BGB): Der Anbieter entlastet sich bei Betriebsstörungen von seiner Leistungspflicht, verpflichtet den Kunden aber zur uneingeschränkten Fortzahlung der Vergütung oder schließt dessen Kündigungsrecht aus.",
    suggestion: "Beidseitige Suspendierung der Hauptleistungspflichten bei höherer Gewalt sowie Kündigungsrecht beider Parteien nach spätestens 30 bis 60 Tagen ununterbrochener Störung.",
  },

  // 23. Customer Staff Non-Solicitation (§ 307 BGB, § 75f HGB)
  {
    type: "non_solicitation",
    title: "Unangemessenes Abwerbeverbot & Einstellungsverbot",
    tags: ["bgb-307", "hgb-75f", "abwerbeverbot", "mitarbeiter", "vertragsstrafe"],
    patterns: [
      /(?:abwerbung|abzuwerben|abwerben)[^.!?;:\n]{0,80}?(?:von\s+mitarbeitern|von\s+angestellten|untersagt|verboten)/i,
      /(?:mitarbeiter|angestellte|personal)[^.!?;:\n]{0,80}?(?:abzuwerben|einzustellen|zu\s+beschäftigen)/i,
      /(?:untersagt|verboten)[^.!?;:\n]{0,60}?(?:mitarbeiter|personal)[^.!?;:\n]{0,60}?(?:abzuwerben|einzustellen)/i,
      /(?:einstellungsverbot|beschäftigungsverbot)[^.!?;:\n]{0,60}?(?:für\s+mitarbeiter|hinsichtlich\s+mitarbeitern)/i,
      /abwerbeverbot/i,
      /(?:keine\s+)?(?:fachkräfte|mitarbeiter|personal|arbeitnehmer|angestellte)[^;:\n]{0,60}?(?:abwerben|abzuwerben|einzustellen|zu\s+beschäftigen)/i,
      /(?:personen|mitarbeiter)[^;:\n]{0,80}?tätig\s+(?:waren|sind)[^;:\n]{0,80}?(?:ziel|absicht|abzuwerben|abwerben|einzustellen)/i,
      /(?:ehemalige[nr]?\s+|fr(?:ü|ue)here[nr]?\s+)(?:mitarbeiter|berater|besch(?:ä|ae)ftigte|arbeitnehmer)[^.!?;:\n]{0,100}?(?:einstellen|einzustellen|zu\s+besch(?:ä|ae)ftigen|abzuwerben|zu\s+(?:ü|ue)bernehmen)/i,
      // Red Team: Euphemismus-/Synonym-/English-Evasion des Abwerbeverbots
      /verzichtet[^.!?;:\n]{0,120}?abzuwerben/i,
      /besch(?:ä|ae)ftigte[^.!?;:\n]{0,80}?(?:abzuwerben|anzusprechen|zu\s+(?:ü|ue)berf(?:ü|ue)hren)/i,
      // Nachvertragliches Beschaeftigungsverbot mit temporalem Anker (Welle D):
      /(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,60}?verpflichtet\s+sich[^.!?;:\n]{0,140}?(?:f(?:ü|ue)r\s+(?:\d{1,3}|[a-zäöüß]{3,20})\s+monate?\s+nach|nach\s+(?:vertragsende|beendigung|vertragsablauf|auslaufen))[^.!?;:\n]{0,120}?(?:keine\s+|nicht\s+)?(?:besch(?:ä|ae)ftigten|mitarbeiter|personal|arbeitnehmer|angestellte)[^.!?;:\n]{0,80}?(?:zu\s+besch(?:ä|ae)ftigen|einzustellen|abzuwerben|anzusprechen)/i,
      /(?:unterl(?:ä|ae)sst|verpflichtet\s+sich)[^.!?;:\n]{0,120}?personalgewinnung/i,
      /personalgewinnung[^.!?;:\n]{0,100}?(?:reihen|direktansprache|soziale[n]?\s+netzwerke)/i,
      /jegliche\s+personalgewinnung/i,
      /ausgleichszahlung[^.!?;:\n]{0,80}?(?:monatsgeh(?:ä|ae)lter|f(?:ä|ae)llig|zuwiderhandelns)/i,
      /shall\s+not\s+(?:solicit|hire|engage|poach)[^.!?;:\n]{0,140}?(?:personnel|employees|staff)/i,
      /solicit[^.!?;:\n]{0,80}?provider['\u2019]?s?\s+(?:personnel|employees|staff)/i,
    ],
    severity(s) {
      // GeschGehG-konforme Abwerbeverbote (nur unlautere Abwerbung unter Ausnutzung
      // vertraulicher Informationen/Geschaeftsgeheimnisse) sind zulaessig (Welle D).
      if (
        /unter\s+Verwendung\s+vertraulicher\s+Informationen|unter\s+Versto(?:ß|ss)\s+gegen\s+die\s+(?:Geheimhaltung|Vertraulichkeit|Verschwiegenheit)|unter\s+Ausnutzung\s+(?:von\s+)?vertraulicher|unter\s+Ausnutzung\s+von\s+Gesch(?:ä|ae)ftsgeheimnissen/i.test(
          s
        )
      )
        return null;
      if (
        /vertragsstrafe|pönale|schadensersatz|ausgleichszahlung|zuwiderhandelns/i.test(s) ||
        /nach\s+beendigung|nachvertraglich|nach\s+(?:vertragsende|vertragsablauf|auslaufen)|f(?:ü|ue)r\s+(?:\d{1,3}|[a-zäöüß]{3,20})\s+monate?\s+nach/i.test(s)
      )
        return "hoch";
      return "mittel";
    },
    why: "Pauschales Abwerbe- und Einstellungsverbot (§ 307 BGB, § 75f HGB analog): Vereinbarungen, die dem Kunden verbieten, wechselwillige Mitarbeiter des Vertragspartners einzustellen, verletzen die Berufsfreiheit der Beschäftigten und sind bei überlangen Fristen unwirksam.",
    suggestion: "Einstellungsverbote streichen; allenfalls gezieltes, aktives und unlauteres Abwerben auf maximal 6 Monate nach Projektabschluss beschränken.",
  },

  // 24. Unilateral Right to Terminate Convenience (§ 307 BGB)
  {
    type: "unilateral_convenience_termination",
    title: "Einseitiges ordentliches Kündigungsrecht",
    tags: ["bgb-307", "kuendigung", "asymmetrie", "bindung"],
    patterns: [
      /(?:ordentliche\s+kündigung|jederzeitige\s+kündigung)[^.!?;:\n]{0,80}?(?:steht\s+nur\s+dem\s+anbieter\s+zu|ist\s+dem\s+kunden\s+verwehrt|nur\s+durch\s+den\s+anbieter)/i,
      /(?:nur\s+der\s+anbieter|einzig\s+der\s+anbieter)\s+ist\s+berechtigt,[^.!?;:\n]{0,60}?ordentlich\s+zu\s+kündigen/i,
      /(?:anbieter|anbieterin|auftragnehmer|dienstleister|lizenzgeber)\s+(?:kann|ist\s+berechtigt)[^.!?;:\n]{0,60}?(?:jederzeit\s+)?mit\s+einer\s+frist\s+von[^.!?;:\n]{0,40}?(?:ohne\s+angabe\s+von\s+gründen|ohne\s+grund)[^.!?;:\n]{0,40}?kündigen/i,
      /ordentliche\s+kündigungsrecht\s+des\s+kunden\s+(?:ist\s+)?ausgeschlossen/i,
      // "kann die Vereinbarung ... beenden" ohne Grundangabe (bind-euphemism-19):
      /(?:der\s+)?(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,50}?kann[^.!?;:\n]{0,120}?(?:unter\s+einhaltung\s+einer\s+frist|mit\s+einer\s+frist)[^.!?;:\n]{0,100}?beenden/i,
      // Starre Bindung des Kunden an die Mindestlaufzeit (bind-euphemism-19):
      /(?:kunde|auftraggeber)[^.!?;:\n]{0,60}?(?:ist\s+)?f(?:ü|ue)r\s+die\s+dauer[^.!?;:\n]{0,60}?gebunden/i,
      // Cross-Reference/Nominalstil (bind-cross-reference-20):
      /(?:ordentliche\s+beendigung|ordentliches\s+k(?:ü|ue)ndigungsrecht)[^.!?;:\n]{0,80}?(?:durch\s+den\s+kunden)?[^.!?;:\n]{0,40}?(?:nicht\s+vorgesehen|ist\s+ausgeschlossen)/i,
      /beendigungsrecht\s+des\s+kunden[^.!?;:\n]{0,80}?nach\s+(?:ziffer|§|\d)/i,
    ],
    severity(s) {
      // § 106 GewO, § 611a BGB: paid release from the duty to work
      // (Freistellung) is not a termination right. The generic "jederzeit und
      // ohne Angabe von Gründen" wording must not be read as one.
      if (
        /(?:freistell|entbind\w*\s+von\s+der\s+arbeitspflicht|von\s+der\s+arbeitspflicht\s+entbind)/i.test(s) &&
        !/(?:k(?:ü|ue)ndig|beendig|aufheb)/i.test(s)
      ) {
        return null;
      }
      // Nur der Anbieter kann ordentlich kündigen, der Kunde ist ausgeschlossen
      // oder dauerhaft gebunden: § 307 Abs. 1 BGB, § 309 Nr. 9 lit. b BGB.
      if (
        /(?:nur\s+(?:dem|der)\s+anbieter|ausschlie(?:ß|ss)lich\s+(?:dem|der)\s+anbieter|kunden?[^.!?;:\n]{0,60}?(?:verwehrt|ausgeschlossen|nicht\s+zusteht|nicht\s+vorgesehen))/i.test(
          s
        )
      ) {
        return "hoch";
      }
      const durationAsymmetry =
        /(?:k(?:ü|ue)ndigungsfrist|gebunden)/i.test(s) &&
        /frist\s+von\s+(?:\d+|ein|zwei|drei|vier|f(?:ü|ue)nf|sechs|sieben|acht|neun|zehn|zw(?:ö|oe)lf)\s+(?:werk)?tagen/i.test(s) &&
        !/(?:nur\s+(?:dem|der)\s+anbieter|ausschlie(?:ß|ss)lich\s+(?:dem|der)\s+anbieter)/i.test(s);
      if (durationAsymmetry) return null;
      if (/(?:jederzeit|ohne\s+angabe\s+von\s+gr(?:ü|ue)nden|ohne\s+grund)[^.!?;:\n]{0,80}?k(?:ü|ue)ndig/i.test(s)) {
        return "hoch";
      }
      return "mittel";
    },
    why: "Einseitiges ordentliches Kündigungsrecht (§ 307 Abs. 1 BGB, § 309 Nr. 9 lit. b BGB): Nur der Anbieter kann ordentlich kündigen, während der Kunde an die Laufzeit gebunden bleibt oder ohne Grundangabe gekündigt werden kann.",
    suggestion: "Beidseitiges ordentliches Kündigungsrecht mit angemessener Frist vorsehen; eine Kündigung ohne Grundangabe nur bei wichtigem Grund zulassen.",
  },

  // 35. Warranty Disclaimer on "As Is" / Software-Überlassung (§ 309 Nr. 8 lit. b BGB)
  {
    type: "excessive_survival",
    title: "Exzessive fortwirkende Pflichten (Survival-Klausel)",
    tags: ["bgb-307", "survival", "fortwirkung", "nachvertraglich"],
    patterns: [
      /(?:pflichten|verpflichtungen|bindungen)[^.!?;:\n]{0,80}?(?:gelten\s+zeitlich\s+unbegrenzt\s+fort|bestehen\s+zeitlich\s+unbeschränkt\s+fort|wirken\s+zeitlich\s+unbegrenzt)/i,
      /(?:geheimhaltung|verschwiegenheit|treuepflicht)[^.!?;:\n]{0,80}?(?:gilt\s+zeitlich\s+unbeschränkt|ohne\s+zeitliche\s+begrenzung\s+fort)/i,
      /(?:nachvertragliche\s+pflichten|bestimmungen\s+dieses\s+vertrages)[^.!?;:\n]{0,80}?(?:überdauern\s+das\s+vertragsende\s+auf\s+unbestimmte\s+zeit|gelten\s+fortdauernd)/i,
      /(?:geheimhaltung\w*|verschwiegenheit\w*|treuepflicht\w*|pflichten)[^.!?;:\n]{0,100}?(?:gelten\s+(?:zeitlich\s+)?(?:unbegrenzt|unbefristet)|bestehen\s+(?:zeitlich\s+)?unbeschränkt|auf\s+unbestimmte\s+zeit|über\s+die\s+beendigung\s+hinaus)/i,
      /(?:geheimhaltung\w*|verschwiegenheit\w*|vertraulichkeit\w*|pflichten|verpflichtungen)[^.!?;:\n]{0,80}?(?:besteht\s+auf\s+dauer|bestehen\s+auf\s+dauer|gilt\s+auf\s+dauer|gelten\s+auf\s+dauer|end(?:et|en)\s+nicht\s+mit\s+der\s+beendigung)/i,
      /(?:endet\s+nicht\s+mit\s+der\s+beendigung)[^.!?;:\n]{0,60}?(?:sondern\s+besteht|sondern\s+gilt)/i,
      // "unbefristete Nachwirkung"; kein Endzeitpunkt (bind-euphemism-23):
      /unbefristete\s+nachwirkung/i,
      /(?:regelungen|pflichten|verpflichtungen|bestimmungen)[^.!?;:\n]{0,100}?entfalten[^.!?;:\n]{0,60}?nachwirkung/i,
      /endzeitpunkt[^.!?;:\n]{0,60}?wird\s+nicht\s+vereinbart/i,
      // "überdauert die Vertragsbeendigung ohne zeitliche Beschränkung" (bind-synonym-24):
      /überdauert\s+die\s+vertragsbeendigung\s+ohne\s+zeitliche\s+beschr(?:ä|ae)nkung/i,
      /(?:verschwiegenheit|geheimhaltung|vertraulichkeit)\w*[^.!?;:\n]{0,120}?überdauert[^.!?;:\n]{0,80}?ohne\s+zeitliche\s+beschr(?:ä|ae)nkung/i,
      /endet\s+erst\s+mit\s+der\s+aufnahme\s+der\s+information[^.!?;:\n]{0,60}?(?:in\s+das\s+)?(?:öffentliche\s+wissen|allgemeinheit)/i,
      /(?:confidentiality|restrictions|review\s+rights)[^.!?;:\n]{0,200}?(?:continue\s+after\s+termination)[^.!?;:\n]{0,160}?(?:without\s+any\s+time\s+limitation|indefinitely|perpetual)/i,
    ],
    severity(s) {
      if (/zeitlich\s+unbegrenzt|auf\s+unbestimmte\s+zeit|nachvertraglich|auf\s+dauer|unbefristet|ohne\s+zeitliche\s+beschr(?:ä|ae)nkung|nachwirkung|end(?:et|en)\s+nicht\s+mit\s+der\s+beendigung/i.test(s)) return "hoch";
      return "mittel";
    },
    why: "Exzessive fortwirkende Pflichten nach Vertragsende (§ 307 BGB): Pflichten und Beschränkungen, die unbegrenzt fortgelten, schaffen unkalkulierbare Dauerhaftungsrisiken nach Beendigung der Zusammenarbeit.",
    suggestion: "Nachvertragliche Geheimhaltungs- und Treuepflichten auf 2 bis 3 Jahre nach Vertragsende befristen; Ausnahmen für offenkundige Informationen aufnehmen.",
  },
  {
    type: "price_escalation",
    title: "Einseitige Preiserhöhungsautomatik & Indexfalle",
    tags: ["bgb-307", "prkg", "preiserhoehung", "preisgleitklausel"],
    patterns: [
      /um\s+bis\s+zu\s+(?:\d+|fünfzehn|zehn|fünf|vier|drei|zwei)\s*(?:%|prozent)/i,
      /(?:innerhalb|binnen|in)\s+der\s+ersten\s+(?:vier|drei|zwei|4|3|2)\s+monaten[^.!?;:\n]{0,160}?(?:%|prozent)[^.!?;:\n]{0,80}?(?:anheb|erh(?:ö|oe)h)/i,
      /(?:behält\s+sich[^.!?;:\n]{0,60}?vor|berechtigt)[^.!?;:\n]{0,140}?(?:entgelte|preise|verg(?:ü|ue)tung|geb(?:ü|ue)hr\w*)[^;:\n]{0,120}?(?:anzupassen|zu\s+erhöhen)/i,
      /(?:vergütung|entgelte|preise)[^.!?;:\n]{0,80}?(?:erhöhen\s+sich\s+automatisch|steigen\s+automatisch)[^.!?;:\n]{0,60}?(?:um\s+\d+\s*%|jährlich)/i,
      /preisanpassung[^.!?;:\n]{0,80}?(?:nach\s+billigem\s+ermessen|ohne\s+ankündigung|ohne\s+sonderkündigungsrecht)/i,
      /(?:kostensteigerungen|preissteigerungen)[^.!?;:\n]{0,80}?(?:können\s+vollumfänglich|werden\s+vollständig)[^.!?;:\n]{0,60}?(?:an\s+den\s+kunden\s+weitergegeben|weitergereicht)/i,
      /(?:preise|vergütung|entgelte)[^.!?;:\n]{0,120}?(?:nach\s+billigem\s+ermessen|einseitig\s+zu\s+erhöhen|anzupassen|erhöhen)/i,
      // Unbegrenzte Notfall-/Mehrstundensätze ohne Budgetobergrenze (Incident-Response-Retainer):
      /(?:betragsmäßige\s+)?(?:obergrenze|deckelung|budget\s*cap)[^;:\n]{0,120}?besteht\s+nicht/i,
      /(?:obergrenze|deckelung|budget\s*cap)[^;:\n]{0,120}?(?:wird\s+)?(?:ausdrücklich\s+)?ausgeschlossen/i,
      // Kein Kostendeckel ausdruecklich vereinbart (Welle D):
      /(?:obergrenze|deckelung|budget\s*cap)[^;:\n]{0,120}?wird\s+(?:ausdr(?:ü|ue)cklich\s+)?nicht\s+(?:vereinbart|vorgesehen|geregelt)/i,
      /(?:notfall|mehrstunden|sonderstunden)[^.!?;:\n]{0,140}?(?:faktor\s+\d|\d+\s*(?:%|prozent)\s*(?:aufschlag|zuschlag)?|wochenend-?\s*und\s*nachtzuschlag|zuschlag\s+von\s+\d+\s*%)/i,
      /(?:an\s+die|an\s+den|an\s+das|der\s+entwicklung)[^;:\n]{0,60}?(?:preissteigerung|preisindex|index(?:es)?|konsumentenpreise|kostenentwicklung|marktbedingungen|(?:energie|personal)?kosten)[^;:\n]{0,60}?(?:angepasst|anzupassen|anpassen|angelehnt)/i,
      /(?:preise|entgelte|vergütung|beiträge|prämien)[^;:\n]{0,80}?nach\s+billigem\s+ermessen[^;:\n]{0,80}?(?:an(?:zu)?passen|anzuheben|zu\s+erhöhen|erhöhen)/i,
      /nach\s+billigem\s+ermessen[^;:\n]{0,80}?(?:an(?:zu)?passen|anpassen|anheben|erhöhen)/i,
      /(?:stundens(?:ä|ae)tze|preise|entgelte|verg(?:ü|ue)tung)[^.!?;:\n]{0,80}?(?:j(?:ä|ae)hrlich\s+neu|jederzeit\s+neu|einseitig\s+neu|neu\s+festgesetzt)[^.!?;:\n]{0,60}?nach\s+billigem\s+ermessen/i,
      /(?:beitragsanpassung|prämienanpassung)[^;:\n]{0,100}?(?:kann\s+abgesehen\s+werden|nach\s+ermessen|vorbehalten|einseitig)/i,
      /an\s+sich\s+verändernde\s+marktbedingungen/i,
      /durch\s+einseitige\s+leistungsbestimmung[^;:\n]{0,80}?anzupassen/i,
      /(?:fees?)\s+(?:may\s+be\s+changed|may\s+change)\s+at\s+any\s+time|may\s+(?:change|increase|modify|adjust)\s+(?:the\s+)?(?:fees|prices|rates|charges)\s+(?:at\s+any\s+time|upon\s+notice)/i,
      // Red Team: ausgeschriebene Jahreserhöhung ("Grundpreis erhöht sich ... um acht Prozent")
      /(?:preis|grundpreis|entgelt\w*|geb(?:ü|ue)hr\w*|verg(?:ü|ue)tung)[^.!?;:\n]{0,80}?(?:erh(?:ö|oe)ht\s+sich|erh(?:ö|oe)hen\s+sich|steigt|steigen)(?!\s+nicht)[^.!?;:\n]{0,140}?um\s+(?:bis\s+zu\s+)?(?:\d{1,2}(?:[.,]\d+)?|acht|zehn|elf|zw(?:ö|oe)lf|f(?:ü|ue)nfzehn|zwanzig)\s*(?:%|prozent)/i,
      // Eupehmismus: marktgerechte Fortschreibung der Grundgebühr o. Ä.
      /(?:fortschreibung|weiterentwicklung|fortschreiben)[^.!?;:\n]{0,60}?(?:grundgeb(?:ü|ue)hr|entgelt|preis|verg(?:ü|ue)tung|beitrag)/i,
      // Red Team: englische Preisanpassungsautomatik ohne Kündigungsrecht
      /may\s+(?:adjust|increase|change|modify)\s+(?:the\s+|its\s+)?[\w\s]{0,50}?(?:fees|prices|rates|charges)\b/i,
      /(?:fees|prices|rates|charges)\s+(?:may|shall)\s+be\s+(?:adjusted|increased|changed)\s+annually/i,
      /without\s+(?:any\s+)?right\s+of\s+termination\s+for\s+the\s+customer/i,
      /adjust\s+the\s+subscription\s+fees\s+annually/i,
      /(?:erh(?:ö|oe)ht|erh(?:ö|oe)hen)[^!?;\n]{0,120}?(?:verg(?:ü|ue)tung|preis|entgelt)[^!?;\n]{0,160}?automatisch\s+um\s+(?:\d+|[a-zäöüß]{3,20})\s*(?:%|prozent)/i,
      /(?:verg(?:ü|ue)tung|preis|entgelt)[^.!?\n]{0,160}?(?:kostenentwicklung|preisindex|verbraucherpreisindex)[^.!?\n]{0,160}?nach\s+billigem\s+ermessen[^.!?\n]{0,100}?(?:anpass|erh(?:ö|oe)h)/i,
    ],
    severity(s) {

      // False-Positive-Schutz: ausdrückliches Kündigungsrecht des Kunden bei Preisanpassung.
      if (
        /(?:right\s+of\s+termination\s+for\s+the\s+customer|sonderk(?:ü|ue)ndigungsrecht\s+des\s+kunden|kunde\s+kann[^.!?;:\n]{0,80}?sonderk(?:ü|ue)ndigen|each\s+party\s+may\s+terminate)/i.test(s) &&
        !/without\s+(?:any\s+)?right\s+of\s+termination/i.test(s)
      )
        return null;
      if (/ohne\s+sonderkündigungsrecht|nach\s+billigem\s+ermessen|besteht\s+nicht|budget\s*cap|keine\s+obergrenze|preissteigerung|marktbedingungen|beitragsanpassung|einseitige\s+leistungsbestimmung|erh(?:ö|oe)ht\s+sich[^.!?;:\n]{0,100}?(?:prozent|%)|fortschreibung|entgeltbestandteile/i.test(s)) return "hoch";
      return "mittel";
    },
    collect(sentences, _full, extra = null) {
      const hits = collectPerSentence(this, sentences, null, extra);
      // Split-Klausel: Vergütung/Kostenentwicklung im einen, "nach billigem
      // Ermessen" im nächsten Satz. Der Klauselkontext entscheidet.
      const priceContext = (i) =>
        [sentences[i - 1], sentences[i], sentences[i + 1]].map((x) => (x ? flattenLineBreaks(x.text) : "")).join(" ");
      sentences.forEach((sen, i) => {
        if (hits.some((h) => h.i === i)) return;
        const ctx = priceContext(i);
        if (
          /(?:kostenentwicklung|preisindex|verbraucherpreisindex|inflationsrate)/i.test(ctx) &&
          /(?:preis|verg(?:ü|ue)tung|entgelt)/i.test(ctx) &&
          /nach\s+billigem\s+ermessen/i.test(ctx) &&
          !/(?:k(?:ü|ue)rz|senk|reduzier|streich)/i.test(ctx) &&
          !/sonderk(?:ü|ue)ndigungsrecht/i.test(ctx)
        ) {
          hits.push({ i, severity: "hoch" });
        }
      });
      // BGH-konforme Indexklausel: Wer bei jeder Preisanpassung kündigen kann,
      // hat die zumutbare Dispositionsmöglichkeit. Der Klauselkontext (±1 Satz)
      // entscheidet, nicht das ganze Dokument.
      const contextAt = (i) =>
        [sentences[i - 1], sentences[i], sentences[i + 1]].map((x) => (x ? flattenLineBreaks(x.text) : "")).join(" ");
      const customerTerminationNear = (i) => {
        const ctx = contextAt(i);
        return (
          /(?:kunde|kundin|auftraggeber)[^.!?;:\n]{0,120}?kann[^.!?;:\n]{0,120}?k(?:ü|ue)ndigen/i.test(ctx) &&
          !/(?:kann\s+nicht|kein\s+k(?:ü|ue)ndigungsrecht|ohne\s+sonderk(?:ü|ue)ndigungsrecht)/i.test(ctx)
        );
      };
      const kept = hits.filter((h) => !customerTerminationNear(h.i));
      if (kept.length > 0) return kept;
      if (hits.length > 0) return kept;
      // Split-Sentence-/Cross-Reference-Evasion: die Indexkopplung, die fehlende
      // Kostensenkungsweitergabe und der Sonderkündigungsausschluss stehen in
      // verschiedenen Sätzen. § 307 BGB, Preisklauselgesetz.
      const whole = sentences.map(flattenSentence).join(" ");
      const indexClause =
        /(?:verbraucherpreisindex|preisindex|inflationsrate|statistische[sn]?\s+bundesamt|kostenentwicklung)/i.test(whole) &&
        /(?:anpassung|an(?:zu)?passen|angepasst|passt\s+[^.!?;:\n]{0,40}?an\b|erh(?:ö|oe)ht\s+sich)/i.test(whole);
      const aggravator =
        /(?:kostensenkung\w*[^.!?;:\n]{0,80}?nicht|nicht\s+ber(?:ü|ue)cksichtigt|kein\w*\s+sonderk(?:ü|ue)ndigungsrecht|sonderk(?:ü|ue)ndigungsrecht[^.!?;:\n]{0,60}?nicht|ohne\s+sonderk(?:ü|ue)ndigungsrecht)/i.test(
          whole
        );
      if (!indexClause || !aggravator) return hits;
      const terminating = sentences.findIndex((s) =>
        /(?:kunde|kundin|auftraggeber)[^.!?;:\n]{0,120}?kann[^.!?;:\n]{0,120}?k(?:ü|ue)ndigen/i.test(flattenSentence(s))
      );
      if (terminating >= 0) return [];
      const idx = sentences.findIndex((s) =>
        /(?:verbraucherpreisindex|preisindex|inflationsrate|statistische[sn]?\s+bundesamt|kostenentwicklung)/i.test(flattenSentence(s))
      );
      return [{ i: idx >= 0 ? idx : 0, severity: "hoch" }];
    },
    why: "Preiserhöhungsautomatik ohne Kündigungsrecht (§ 307 BGB, Preisklauselgesetz): Klauseln, die automatische Preiserhöhungen vorschreiben, ohne dass der Kunde Kostensenkungen einfordern oder den Vertrag sonderkündigen kann, sind unwirksam.",
    suggestion: "Preiserhöhungen an transparente Indizes (z. B. Verbraucherpreisindex Destatis) koppeln, Begrenzung auf max. 3-5 % p.a. und Sonderkündigungsrecht bei jeder Steigerung vereinbaren.",
  },
  {
    type: "salvatorische_klausel_falle",
    title: "Unwirksame geltungserhaltende Reduktion (Salvatorische Klausel)",
    tags: ["bgb-306", "bgb-307", "salvatorische-klausel", "ersetzung"],
    patterns: [
      /(?:anstelle\s+der\s+unwirksamen|an\s+die\s+stelle\s+der\s+unwirksamen)[^.!?;:\n]{0,80}?(?:gilt|tritt|treten)?[^.!?;:\n]{0,40}?(?:diejenige|eine\s+solche|eine\s+wirksame)/i,
      /(?:gilt|treten?)\s+(?:anstelle|an\s+die\s+stelle)[^.!?;:\n]{0,80}?(?:diejenige|eine\s+solche|eine\s+wirksame)/i,
      /(?:gilt\s+eine\s+solche\s+regelung\s+als\s+vereinbart|gilt\s+als\s+vereinbart)[^.!?;:\n]{0,120}?(?:wirtschaftlich\w*|zweck)[^.!?;:\n]{0,80}?am\s+nächsten/i,
      /(?:dem\s+wirtschaftlichen\s+zweck|wirtschaftlich\w*)[^.!?;:\n]{0,80}?am\s+nächsten\s+kommt/i,
      /sollte[n]?\s+(?:eine|einzelne)\s+bestimmung(?:en)?[^.!?;:\n]{0,100}?(?:unwirksam|nichtig)[^.!?;:\n]{0,120}?(?:so\s+gilt|nach\s+billigem\s+ermessen|wirtschaftlich)/i,
      /(?:unwirksame\s+bestimmung|nichtige\s+klausel)[^.!?;:\n]{0,80}?(?:durch\s+eine\s+solche\s+zu\s+ersetzen|automatisch\s+ersetzt)/i,
      /wirtschaftlich\s+am\s+nächsten\s+kommt[^.!?;:\n]{0,80}?(?:bestimmt\s+der\s+anbieter|nach\s+ermessen\s+des\s+anbieters)/i,
      /gerade\s+noch\s+zulässig/i,
      // Red Team: Euphemismus-/Synonym-/English-Evasion
      /an\s+die\s+stelle\s+(?:der\s+)?(?:nichtiger|unwirksamer|unwirksamen)\s+(?:klauseln|bestimmungen|regelungen|vereinbarungen)[^.!?;:\n]{0,100}?(?:tritt|gilt)[^.!?;:\n]{0,40}?(?:diejenige|eine\s+solche|eine\s+wirksame|den\s+parteien|die\s+den)/i,
      /(?:nichtig|unwirksam)[^.!?;:\n]{0,120}?wirtschaftlich\s+am\s+n(?:ä|ae)chsten\s+steht/i,
      /(?:gestaltung|regelung|bestimmung)[^.!?;:\n]{0,80}?den\s+parteien\s+wirtschaftlich\s+am\s+n(?:ä|ae)chsten\s+steht/i,
      /unwirksame\s+regelungen\s+werden\s+durch[^.!?;:\n]{0,80}?ersetzt/i,
      /ersatzregelung[^.!?;:\n]{0,120}?(?:nach\s+billigem\s+ermessen|nach\s+ermessen\s+des\s+anbieters)/i,
      /interessengerechte\s+ersatzregelung/i,
      /replace\s+it\s+with\s+a\s+valid\s+provision[^.!?;:\n]{0,140}?comes\s+closest/i,
      /comes\s+closest\s+to\s+the\s+commercial\s+intent/i,
      /(?:deemed\s+to\s+be\s+replaced\s+by|shall\s+be\s+replaced\s+by)[^.!?;:\n]{0,100}?(?:closest|most\s+appropriate)/i,
    ],
    severity: "hoch",
    why: "Verstoß gegen das Verbot der geltungserhaltenden Reduktion (§ 306 Abs. 2 BGB): In AGB ist eine Klausel, die vorsieht, dass unwirksame Bestimmungen automatisch durch eine andere wirksame Regelung ersetzt werden, unzulässig. An die Stelle unwirksamer Klauseln tritt zwingend das BGB.",
    suggestion: "Streichen. Gesetzliche Rechtsfolge nach § 306 Abs. 2 BGB (Geltung der gesetzlichen Vorschriften) greifen lassen.",
  },
  {
    type: "extended_retention_of_title",
    title: "Übersichernder Kontokorrent-Eigentumsvorbehalt",
    tags: ["bgb-449", "bgb-307", "eigentumsvorbehalt", "kontokorrent"],
    patterns: [
      /(?:zurückbehaltungsrecht|eigentumsvorbehalt)[^.!?;:\n]{0,140}?(?:bereits\s+vollständig\s+bezahlt\w*|bezahlter\s+vorangegangener\s+meilensteine|bezahlten\s+leistungen)/i,
      /(?:gilt\s+auch\s+für\s+solche\s+liefergegenstände|erstreckt\s+sich\s+auch\s+auf)[^.!?;:\n]{0,80}?(?:bereits\s+vollständig\s+bezahlt\w*|bezahlte)/i,
      /(?:bleibt\s+eigentum|bleiben\s+im\s+eigentum|vorbehalten)[^.!?;:\n]{0,120}?(?:ausgleich|begleichung)[^.!?;:\n]{0,80}?(?:aller\s+forderungen|sämtlicher\s+verbindlichkeiten|gesamten\s+bestehenden\s+geschäftsbeziehung)/i,
      /(?:eigentumsvorbehalt|kontokorrentvorbehalt)[^.!?;:\n]{0,80}?(?:erstreckt\s+sich|gesamte\s+geschäftsbeziehung|alle\s+offenen\s+forderungen)/i,
      /(?:ausgleich|erfüllung)\s+sämtlicher\s+(?:verbindlichkeiten|forderungen)[^.!?;:\n]{0,60}?(?:aus\s+der\s+(?:gesamten\s+)?geschäfts)/i,
      // Red Team: Euphemismus-/Synonym-/Cross-Reference-/English-Evasion
      /bleibt\s+unser\s+eigentum[^.!?;:\n]{0,140}?(?:alle\s+verbindlichkeiten|s(?:ä|ae)mtliche\s+verbindlichkeiten)/i,
      /bis\s+der\s+kunde\s+alle\s+verbindlichkeiten[^.!?;:\n]{0,120}?beglichen\s+hat/i,
      /(?:ü|ue)bereignung[^.!?;:\n]{0,120}?aufschiebenden\s+bedingung[^.!?;:\n]{0,100}?(?:erf(?:ü|ue)llung|bezahlung|begleichung)/i,
      // Kontokorrentvorbehalt in Nominalstil: Eigentum bis zur Begleichung aller Verbindlichkeiten aus der Geschaeftsverbindung (Welle D):
      /(?:eigentum|eigentumsvorbehalt|vorbehalten|(?:ü|ue)bereignung)[^.!?;:\n]{0,140}?(?:begleichung|bezahlung|erf(?:ü|ue)llung|ausgleich)[^.!?;:\n]{0,40}?(?:aller|s(?:ä|ae)mtlicher)\s+verbindlichkeiten[^.!?;:\n]{0,60}?gesch(?:ä|ae)fts(?:verbindung|beziehung)/i,
      /vollst(?:ä|ae)ndigen\s+erf(?:ü|ue)llung\s+aller\s+anspr(?:ü|ue)che\s+aus\s+der\s+gesch(?:ä|ae)ftsverbindung/i,
      /s(?:ä|ae)mtliche\s+forderungen\s+aus\s+der\s+gesch(?:ä|ae)ftsbeziehung/i,
      /(?:s(?:ä|ae)mtliche\s+anspr(?:ü|ue)che|alle\s+anspr(?:ü|ue)che)[^.!?;:\n]{0,40}?aus\s+der\s+gesamten\s+gesch(?:ä|ae)ftsbeziehung[^.!?;:\n]{0,60}?ausgeglichen/i,
      /eigentum\s+an\s+den\s+liefergegenst(?:ä|ae)nden[^.!?;:\n]{0,120}?ziffer/i,
      /regelung\s+in\s+ziffer[^.!?;:\n]{0,100}?s(?:ä|ae)mtliche\s+forderungen/i,
      /title\s+to[^.!?;:\n]{0,100}?shall\s+remain\s+with\s+(?:provider|supplier|vendor)/i,
      /until\s+payment\s+in\s+full\s+of\s+all\s+amounts\s+owed/i,
      /all\s+amounts\s+owed\s+by\s+customer\s+under\s+any\s+agreement/i,
      /(?:eigentum|vorbehalten)[^.!?;:\n]{0,140}?bis\s+zur\s+(?:vollst(?:ä|ae)ndigen\s+)?(?:begleichung|bezahlung)[^.!?;:\n]{0,80}?(?:aller|s(?:ä|ae)mtlicher)\s+forderungen[^.!?;:\n]{0,90}?gesch(?:ä|ae)fts(?:verbindung|beziehung)/i,
      /(?:bleibt|verbleibt)[^.!?;:\n]{0,90}?bis\s+zur\s+(?:vollst(?:ä|ae)ndigen\s+)?(?:begleichung|bezahlung)[^.!?;:\n]{0,90}?(?:aller|s(?:ä|ae)mtlicher)\s+forderungen[^.!?;:\n]{0,140}?(?:eigentum|vorbehalten)/i,
    ],
    severity: "hoch",
    why: "Übersichernder Kontokorrent-Eigentumsvorbehalt (§ 449, § 307 BGB): Waren oder Arbeitsergebnisse verbleiben im Eigentum des Anbieters, selbst wenn die konkrete Rechnung bezahlt wurde, solange noch andere Forderungen aus der Geschäftsbeziehung offen sind.",
    suggestion: "Eigentumsvorbehalt strikt auf den konkreten Einzelauftrag und dessen Bezahlung beschränken (einfacher Eigentumsvorbehalt).",
  },
  {
    type: "subcontractor_uncontrolled",
    title: "Freie und unangekündigte Subunternehmerbeauftragung",
    tags: ["dsgvo-art-28", "bgb-307", "subunternehmer", "datenschutz"],
    patterns: [
      /(?:anbieter\s+ist\s+berechtigt|berechtigt)[^.!?;:\n]{0,100}?(?:subunternehmer|nachunternehmer|nachunternehmen|dritte|unterauftragnehmer)[^.!?;:\n]{0,80}?einzusetzen/i,
      /(?:einsatz\s+von\s+subunternehmern|subunternehmer\w*|unterauftragnehmer\w*)[^.!?;:\n]{0,80}?(?:ohne\s+vorherige\s+ankündigung|ohne\s+zustimmung|jederzeit|bedarf\s+keiner\s+zustimmung)/i,
      /(?:drittanbieter|unterauftragnehmer|subunternehmer)[^.!?;:\n]{0,60}?(?:heranziehen|beauftragen)[^.!?;:\n]{0,80}?(?:ohne\s+(?:dies\s+)?(?:dem\s+[^.!?;:\n]{0,30}?)?(?:vorher\s+)?anzuzeigen|ohne\s+vorherige\s+anzeige|ohne\s+zustimmung)/i,
      // Red Team: Euphemismus-/DSGVO-Nominal-/English-Evasion
      /(?:kann|darf|ist\s+berechtigt)[^.!?;:\n]{0,100}?auf\s+(?:partnerunternehmen|verbundene\s+gesellschaften|verbundene\s+unternehmen)[^.!?;:\n]{0,50}?zur(?:ü|ue)ckgreifen/i,
      /(?:zustimmung|einwilligung)\s+des\s+(?:auftraggebers|kunden)[^.!?;:\n]{0,60}?bedarf\s+es\s+nicht/i,
      /(?:verarbeitung\s+personenbezogener\s+daten|personenbezogene\s+daten)[^.!?;:\n]{0,140}?auf\s+(?:verbundene\s+unternehmen|externe\s+dienstleister|dritte)[^.!?;:\n]{0,50}?(?:ü|ue)bertragen/i,
      /(?:subunternehmer|unterauftragnehmer|drittanbieter|auftragsverarbeiter)[^.!?;:\n]{0,160}?widerspruchsrecht[^.!?;:\n]{0,60}?besteht\s+nicht/i,
      /zustimmung[^.!?:\n]{0,100}?unterauftragnehmer[^.!?:\n]{0,140}?nicht\s+informiert/i,
      /provider\s+may\s+appoint[^.!?;:\n]{0,120}?(?:subcontractors|affiliates|third\s+parties)/i,
      /at\s+its\s+sole\s+discretion[^.!?;:\n]{0,100}?without\s+prior\s+notice/i,
    ],
    severity(s) {
      // Allgemeine Zustimmung mit Information und Widerspruchsrecht ist das
      // Schutzmodell des Art. 28 Abs. 2 DSGVO, kein unkontrollierter Einsatz.
      if (/widerspruch/i.test(s) && /(?:informiert|information)/i.test(s) && !/nicht\s+informiert/i.test(s)) return null;
      if (/personenbezogen|daten/i.test(s)) return "hoch";
      return "mittel";
    },
    why: "Unkontrollierter Subunternehmereinsatz (§ 307 BGB, Art. 28 Abs. 2 DSGVO): Der Anbieter darf Leistungen oder sensible Daten ohne Information oder Widerspruchsrecht des Kunden an unbekannte Dritte weiterdelegieren.",
    suggestion: "Vorab-Informationspflicht (mindestens 14 Tage vor Einsatz) und Widerspruchsrecht aus wichtigem Grund vereinbaren; vertragliche Pflichten vollständig auf Subunternehmer überbinden.",
  },
  {
    type: "audit_log_manipulation",
    title: "Beweismonopol durch Protokolle des Anbieters",
    tags: ["bgb-307", "bgb-309-nr-12", "logdaten", "beweismonopol"],
    patterns: [
      /(?:systemprotokolle|serverlogs|logfiles|aufzeichnungen\s+des\s+anbieters)[^.!?;:\n]{0,80}?(?:gelten\s+als\s+vollbeweis|liefern\s+den\s+vollständigen\s+beweis|sind\s+maßgeblich\s+und\s+unwiderlegbar)/i,
      /protokolle\s+des\s+anbieters[^.!?;:\n]{0,60}?(?:begründen\s+die\s+widerlegliche\s+vermutung\s+nicht|sind\s+vom\s+kunden\s+anzuerkennen)/i,
      /(?:systemprotokolle|serverlogs|logfiles|aufzeichnungen|protokolldateien)[^.!?;:\n]{0,100}?(?:gelten\s+als\s+(?:unwiderlegbar\w*\s+)?(?:vollbeweis|beweis|maßgeblich))/i,
      // "unwiderlegbarer Nachweis" + Unterwerfungserklärung (acc-synonym-32):
      /aufzeichnungen\s+des\s+(?:dienstleisters|anbieters|auftragnehmers)[^.!?;:\n]{0,120}?unwiderlegbar\w*/i,
      /unwiderlegbar\w*\s+(?:nachweis|beweis|feststellung)[^.!?;:\n]{0,80}?(?:zu|f(?:ü|ue)r\s+(?:umfang|art|g(?:ü|ue)te))/i,
      /(?:kunde|auftraggeber)\s+unterwirft\s+sich[^.!?;:\n]{0,60}?(?:feststellung|festsetzung|ermittlung|bewertung)/i,
      // Nominalstil: "Protokollierung des Auftragnehmers maßgeblich" + "abweichende Nachweise ohne Bedeutung" (acc-nominal-style-33):
      /(?:ausschlie(?:ß|ss)lich\s+die\s+)?protokollierung\s+des\s+(?:auftragnehmers|anbieters|dienstleisters)[^.!?;:\n]{0,80}?ma(?:ß|ss)geblich/i,
      /abweichende\s+(?:nachweise|aufzeichnungen|protokolle|belege|daten)[^.!?;:\n]{0,60}?(?:bleiben\s+ohne\s+bedeutung|sind\s+unbeachtlich|werden\s+nicht\s+ber(?:ü|ue)cksichtigt|sind\s+ohne\s+bedeutung)/i,
      // Englisch: "logs shall constitute conclusive and binding evidence" + "waives any right to challenge" (acc-english-34):
      /(?:server\s+)?logs?[^.!?;:\n]{0,60}?(?:shall\s+constitute|constitute|are)\s+(?:conclusive|binding|irrefutable|unrebuttable|final)/i,
      /(?:shall\s+constitute|constitute)\s+(?:conclusive|irrefutable|unrebuttable)[^.!?;:\n]{0,60}?evidence/i,
      /waives?\s+(?:any\s+|all\s+)?right\s+to\s+(?:challenge|contest|dispute|rebut|question)/i,
    ],
    severity: "hoch",
    why: "Beweismonopol & unwiderlegbare Vermutung (§ 309 Nr. 12 BGB, § 307 BGB): Logdateien des Anbieters werden als unwiderlegbarer Beweis für Fehlerfreiheit oder Zugriffszahlen festgeschrieben. Dies nimmt dem Kunden jede Möglichkeit des Gegenbeweises.",
    suggestion: "Klausel streichen. Logdaten dürfen allenfalls als widerlegbares Indiz herangezogen werden.",
  },
  {
    type: "service_suspension",
    title: "Unverhältnismäßige Dienstsperre (Leistungseinstellung)",
    tags: ["bgb-320", "bgb-307", "sperre", "leistungseinstellung", "verguetung", "nutzbarkeit", "bereitstellung"],
    patterns: [
      /(?:ohne\s+(?:vorherige\s+)?abmahnung|ohne\s+mahnung)[^.!?;:\n]{0,100}?(?:zugang|plattform|dienste?)[^.!?;:\n]{0,50}?(?:zu\s+sperren|sperren)/i,
      /(?:den\s+zugang\s+[^.!?;:\n]{0,80}?zu\s+sperren)[^.!?;:\n]{0,100}?(?:gebühren\s+hiervon\s+unberührt|zahlungspflicht\s+unberührt)/i,
      /(?:anbieter\s+ist\s+berechtigt|berechtigt)[^.!?;:\n]{0,120}?(?:ohne\s+vorankündigung|sofort|fristlos)[^.!?;:\n]{0,80}?(?:den\s+zugang\s+zu\s+sperren|die\s+leistung\s+einzustellen|den\s+dienst\s+abzuschalten|den\s+zugang\s+sofort\s+zu\s+sperren)/i,
      /(?:dienstsperre|kontosperrung|zugangssperre|sperrung\s+des\s+zugangs|den\s+zugang\s+zu\s+sperren)[^.!?;:\n]{0,80}?(?:ohne\s+vorankündigung|bereits\s+bei\s+geringfügigem|ohne\s+mahnung|lässt\s+die\s+zahlungspflicht\s+unberührt)/i,
      /(?:sperrung|gesperrt)[^.!?;:\n]{0,80}?(?:lässt\s+die\s+zahlungspflicht\s+unberührt|ohne\s+vorankündigung)/i,
      /(?:zugang|konto|dienst|leistung|cloud-infrastruktur)[^.!?;:\n]{0,80}?(?:sofort|fristlos|ohne\s+vorankündigung|ohne\s+mahnung)[^.!?;:\n]{0,40}?(?:zu\s+sperren|einzustellen|abzuschalten|sperren)/i,
      /(?:berechtigt|vorbehalten)[^.!?;:\n]{0,80}?(?:den\s+zugang\s+[^.!?;:\n]{0,140}?(?:zu\s+sperren|sperren))/i,
      /(?:zahlungsrückstand\s+von\s+mehr\s+als[^.!?;:\n]{0,40}?zu\s+sperren|ohne\s+vorherige\s+ankündigung\s+zu\s+sperren)/i,
      /(?:entsperrung\s+wird\s+eine\s+gebühr|entsperrgebühr)/i,
      /(?:unterbricht|unterbrechen|stellt|stellen|setzt|setzen)\s+(?:der\s+\w+\s+)?(?:die\s+)?(?:leistungserbringung|leistung|erbringung|versorgung|dienste?)[^;:\n]{0,60}?(?:ohne\s+vorherige\s+(?:ankündigung|information|abmahnung)|ohne\s+abmahnung|ohne\s+vorwarnung|sofort|unverzüglich|mit\s+sofortiger\s+wirkung)/i,
      /(?:may\s+immediately\s+suspend|may\s+suspend\s+all\s+or\s+part)[^;:\n]{0,90}/i,
      // "aussetzen" + Weiterzahlungspflicht (bind-euphemism-28):
      /(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,60}?kann[^.!?;:\n]{0,60}?(?:die\s+)?(?:leistungserbringung|leistung|dienste|bereitstellung|versorgung)[^.!?;:\n]{0,50}?aussetzen/i,
      /(?:verg(?:ü|ue)tung|entgelt|zahlung)[^.!?;:\n]{0,100}?(?:weiterhin|unver(?:ä|ae)ndert|uneingeschr(?:ä|ae)nkt|vollumf(?:ä|ae)nglich)[^.!?;:\n]{0,60}?(?:zu\s+entrichten|zu\s+zahlen|geschuldet|f(?:ä|ae)llig)/i,
      /f(?:ü|ue)r\s+den\s+zeitraum\s+der\s+(?:aussetzung|sperrung)[^.!?;:\n]{0,80}?(?:verg(?:ü|ue)tung|entgelt|zahlung)/i,
      // "jederzeit ... einstellen" + "nicht erstattet" (bind-synonym-29):
      /(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,50}?darf[^.!?;:\n]{0,100}?(?:bereitstellung|leistungserbringung|dienste|leistung)[^.!?;:\n]{0,100}?(?:jederzeit|sofort|mit\s+sofortiger\s+wirkung)[^.!?;:\n]{0,60}?(?:einstellen|einzustellen|aussetzen|abzuschalten)/i,
      /bereits\s+gezahlte\s+entgelte[^.!?;:\n]{0,100}?nicht\s+erstattet/i,
      /(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,80}?(?:erbringung|leistungserbringung|leistungen|dienste?|bereitstellung)[^.!?;:\n]{0,60}?sofort\s+(?:einzustellen|einstellen|zu\s+sperren|auszusetzen|abzuschalten)/i,
      /(?:verg(?:ü|ue)tung|entgelt|zahlung)[^.!?;:\n]{0,100}?l(?:ä|ae)uft[^.!?;:\n]{0,80}?(?:unver(?:ä|ae)ndert\s+weiter|w(?:ä|ae)hrend\s+der\s+sperre)/i,
      // Englisch: "may suspend ... immediately without notice" + "remain liable for all fees" (bind-english-30):
      /may\s+(?:immediately\s+)?suspend[^.!?;:\n]{0,120}?(?:immediately|with\s+immediate\s+effect|without\s+(?:prior\s+)?notice|for\s+any\s+breach)/i,
      /(?:customer|client)\s+shall\s+remain\s+(?:liable|obligated)[^.!?;:\n]{0,80}?(?:fees|charges|payment)/i,
      /remain\s+liable\s+for\s+all\s+fees[^.!?;:\n]{0,60}?during/i,
      /(?:sperrung|abschaltung|blockierung)[^.!?;:\n]{0,180}?(?:jahresgeb(?:ü|ue)hr|grundgeb(?:ü|ue)hr|entgelt|beitrag)[^.!?;:\n]{0,140}?(?:einbehalten|weiterberechnet|nicht\s+erstattet|behält)/i,
    ],
    severity: "hoch",
    why: "Unverhältnismäßige Dienstsperre (§ 307, § 320 BGB): Der Anbieter darf den Dienst ohne Vorwarnung oder Mahnung sofort sperren, verlangt aber gleichzeitig die volle Vergütung für die Ausfallzeit.",
    suggestion: "Sperrung erst nach Mahnung mit mindestens 14 Tagen Zahlungsfrist und einem Zahlungsrückstand von mindestens zwei Monatsbeiträgen zulassen.",
  },
  {
    type: "insolvency_termination",
    title: "Unwirksame insolvenzabhängige Lösungsklausel",
    tags: ["inso-119", "bgb-307", "insolvenz", "kuendigung"],
    patterns: [
      /(?:vertrag\s+endet\s+automatisch|berechtigt\s+zur\s+fristlosen\s+kündigung|kündigungsrecht)[^.!?;:\n]{0,120}?(?:antrag\s+auf\s+eröffnung\s+(?:eines\s+)?insolvenzverfahrens|insolvenzantrag|eröffnung\s+des\s+insolvenzverfahrens|drohender\s+zahlungsunfähigkeit)/i,
      /(?:vertrag\s+endet\s+automatisch|berechtigt\s+zur\s+fristlosen\s+kündigung)[^.!?;:\n]{0,80}?(?:bei\s+antrag\s+auf\s+eröffnung\s+eines\s+insolvenzverfahrens|bei\s+drohender\s+zahlungsunfähigkeit)/i,
      /insolvenzantrag[^.!?;:\n]{0,80}?(?:berechtigt\s+zur\s+außerordentlichen\s+kündigung|führt\s+zum\s+automatischen\s+erlöschen)/i,
      /(?:bei\s+(?:einem\s+)?insolvenzverfahren|im\s+falle\s+(?:der\s+)?insolvenz|bei\s+insolvenz)[^.!?;:\n]{0,80}?(?:endet\s+der\s+vertrag|erlischt\s+der\s+vertrag|ist\s+der\s+vertrag\s+beendet)[^.!?;:\n]{0,40}?(?:ohne\s+weiteres|automatisch|sofort)/i,
      /(?:endet\s+der\s+vertrag|erlischt\s+der\s+vertrag)[^.!?;:\n]{0,40}?(?:ohne\s+weiteres|automatisch)[^.!?;:\n]{0,80}?(?:insolvenz|insolvenzverfahren)/i,
      // Umgekehrte Wortstellung: "berechtigt, den Vertrag fristlos zu kündigen" (bind-direct-32, bind-word-number-36):
      /berechtigt[^.!?;:\n]{0,80}?(?:den\s+vertrag\s+)?fristlos\s+zu\s+k(?:ü|ue)ndigen/i,
      /insolvenz\w*[^.!?;:\n]{0,140}?(?:zur\s+fristlosen\s+k(?:ü|ue)ndigung|fristlos\s+zu\s+k(?:ü|ue)ndigen|fristlose\s+k(?:ü|ue)ndigung)/i,
      /insolvenzantrag[^.!?;:\n]{0,120}?berechtigt/i,
      // Blosse Zahlungsunfähigkeit / Überschuldung als Beendigungsgrund (bind-synonym-33):
      /(?:zahlungsunf(?:ä|ae)higkeit|(?:ü|ue)berschuldung)[^.!?;:\n]{0,100}?(?:endet\s+der\s+vertrag|endet\s+das\s+vertragsverh(?:ä|ae)ltnis|ist\s+der\s+vertrag\s+beendet)/i,
      /endet\s+der\s+vertrag[^.!?;:\n]{0,60}?(?:zahlungsunf(?:ä|ae)higkeit|(?:ü|ue)berschuldung|insolvenz)/i,
      // Passive Rechtsfolge: "führt zum automatischen Erlöschen ... ohne dass es einer Kündigung bedarf" (bind-nominal-style-34):
      /(?:er(?:ö|oe)ffnung\s+des\s+insolvenzverfahrens|insolvenzverfahren)[^.!?;:\n]{0,120}?(?:f(?:ü|ue)hrt\s+zum\s+automatischen|zum\s+automatischen\s+erl(?:ö|oe)schen|erl(?:ö|oe)schen\s+s(?:ä|ae)mtlicher)/i,
      /insolvenz\w*[^.!?;:\n]{0,140}?ohne\s+dass\s+es\s+einer\s+k(?:ü|ue)ndigung\s+bedarf/i,
    ],
    severity: "hoch",
    why: "Unwirksame insolvenzabhängige Lösungsklausel (§ 119 InsO, BGH IX ZR 169/11): Vertragsklauseln, die an den bloßen Antrag auf Eröffnung eines Insolvenzverfahrens Kündigungsrechte knüpfen, sind unwirksam, da sie die Fortführung des Unternehmens im Insolvenzverfahren vereiteln.",
    suggestion: "Klausel streichen. Kündigung nur nach den allgemeinen insolvenzrechtlichen Regeln des Insolvenzverwalters zulassen.",
  },
  {
    type: "tax_indemnity_shift",
    title: "Einseitige Steuer- und Nachforderungsabwälzung",
    tags: ["bgb-307", "ustg", "steuern", "haftungsverlagerung"],
    patterns: [
      /(?:steuernachforderungen|steuer-?\s*(?:oder\s+)?quellensteuernachforderungen)[^.!?;:\n]{0,80}?(?:sind\s+vollumfänglich\s+vom\s+kunden|vom\s+kunden\s+zu\s+erstatten|vom\s+kunden\s+zu\s+tragen)/i,
      /(?:sämtliche\s+steuern|umsatzsteuer|quellennachforderungen)[^.!?;:\n]{0,80}?(?:gehen\s+zu\s+lasten\s+des\s+kunden|sind\s+vom\s+kunden\s+nachzuentrichten|stellt\s+von\s+allen\s+steuerforderungen\s+frei)/i,
      /steuernachforderungen[^.!?;:\n]{0,80}?(?:auch\s+rückwirkend|verschuldensunabhängig\s+vom\s+kunden)/i,
      /(?:s(?:ä|ae)mtliche\s+steuern|steuern\s+und\s+abgaben)[^.!?;:\n]{0,180}?tr(?:ä|ae)gt\s+(?:diese\s+)?der\s+kunde/i,
      // Steuerabwaelzung in Aufzaehlung mit Satzende-Subjekt (Welle D):
      /(?:steuern|abgaben)\s*(?:,|und)\s+(?:abgaben|steuern|geb(?:ü|ue)hren|sonstige)[^.!?;:\n]{0,160}?tr(?:ä|ae)gt\s+(?:diese\s+|s(?:ä|ae)mtliche\s+|alle\s+)?(?:der\s+)?(?:kunde|auftraggeber|besteller)/i,
      // Freistellung des Anbieters von Steuernachforderungen durch den Kunden (Welle D):
      /(?:stellt|befreit)[^.!?;:\n]{0,60}?(?:den\s+)?(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,100}?von\s+(?:s(?:ä|ae)mtlichen\s+|allen\s+)?steuernachforderungen[^.!?;:\n]{0,80}?frei/i,
      // Red Team: Synonym-/Euphemismus-/Cross-Reference-/English-Syntax
      /(?:steuerliche\w*\s+)?mehrbelastungen[^.!?;:\n]{0,140}?(?:dem\s+kunden\s+belastet|vollumf(?:ä|ae)nglich)/i,
      /vollumf(?:ä|ae)nglich\s+dem\s+kunden\s+belastet/i,
      /unabh(?:ä|ae)ngig\s+davon,\s+ob\s+den\s+kunden\s+ein\s+verschulden\s+trifft/i,
      /nachtr(?:ä|ae)gliche\s+abgabenbelastungen[^.!?;:\n]{0,100}?tr(?:ä|ae)gt\s+(?:diese\s+)?der\s+kunde/i,
      /(?:steuerlichen\s+w(?:ü|ue)rdigung)[^.!?;:\n]{0,140}?tr(?:ä|ae)gt\s+(?:diese\s+)?der\s+kunde/i,
      /(?:nachbelastungen|s(?:ä|ae)umniszuschl(?:ä|ae)ge|haftungsbetr(?:ä|ae)ge)[^.!?;:\n]{0,140}?richtet\s+sich\s+nach[^.!?;:\n]{0,40}?(?:ziffer|§|\d)/i,
      /(?:customer|client)\s+shall\s+(?:bear|pay|reimburse)[^.!?;:\n]{0,160}?(?:taxes|assessments)/i,
      /(?:withholding|turnover|transfer)\s+taxes[^.!?;:\n]{0,140}?(?:interest|penalties|retrospective)/i,
      /retrospective\s+assessments/i,
      /kunde\s+stellt[^.!?;:\n]{0,80}?anbieter[^.!?;:\n]{0,100}?steuerlichen\s+nachforderungen/i,
      /(?:steuerlichen?\s+nachforderungen|s(?:ä|ae)umniszuschl(?:ä|ae)ge)[^.!?;:\n]{0,140}?frei/i,
      /von\s+finanzbeh(?:ö|oe)rden[^.!?;:\n]{0,140}?geltend\s+gemacht\s+werden/i,
    ],
    severity: "mittel",
    why: "Einseitige Steuerabwälzung (§ 307 BGB): Risiken fehlerhafter steuerlicher Einordnung des Anbieters (z. B. Umsatzsteuer, Quellensteuer) werden pauschal und rückwirkend auf den Kunden abgewälzt.",
    suggestion: "Steuernachforderungen nur bei fehlerhaften Angaben oder Verschulden des Kunden zulassen.",
  },
  {
    type: "asymmetric_confidentiality",
    title: "Einseitige Geheimhaltungspflicht nur für den Kunden",
    tags: ["geschgehg", "bgb-307", "geheimhaltung", "nda", "asymmetrie"],
    patterns: [
      /(?:kunde\s+verpflichtet\s+sich|auftraggeber\s+verpflichtet\s+sich)[^.!?;:\n]{0,140}?(?:vertraulich\w*|stillschweigen\w*|geheimzuhalten|geheimhaltung)/i,
      /für\s+den\s+anbieter\s+gilt\s+dies\s+nicht/i,
      /(?:kunde\s+verpflichtet\s+sich|der\s+auftraggeber\s+verpflichtet\s+sich)[^.!?;:\n]{0,140}?(?:vertraulich|stillschweigen|geheimzuhalten)/i,
      /(?:streng\s+vertraulich\s+zu\s+behandeln|stillschweigen\s+zu\s+bewahren)[^.!?;:\n]{0,80}?(?:obliegt\s+dem\s+kunden|durch\s+den\s+kunden)/i,
      /geheimhaltungspflicht\w*[^.!?;:\n]{0,80}?(?:trifft\s+nur\s+den\s+kunden|gilt\s+ausschließlich\s+für\s+den\s+kunden)/i,
      // Einseitige Durchbrechung der Vertraulichkeit (Threat-Intel-Sharing, Behördenherausgabe ohne Information):
      /ungeachtet\s+der\s+(?:wechselseitigen\s+)?(?:verpflichtung\s+zur\s+)?(?:geheimhaltung|vertraulichkeit)[^;:\n]{0,260}?(?:berechtigt|befugt)[^;:\n]{0,420}?(?:zu\s+teilen|weiterzugeben|offenzulegen|herauszugeben|zu\s+übermitteln)/i,
      /ohne\s+vorherige\s+information\s+des\s+kunden[^.!?;:\n]{0,120}?(?:nachzukommen|nachkommen|herauszugeben|offenzulegen|auskunft)/i,
      /(?:behördlicher\s+oder\s+gerichtlicher\s+seite|staatliche\s+stellen|aufsichtsbehörden)[^.!?;:\n]{0,160}?(?:herausgabe|offenlegung|auskunft|datensätze)[^.!?;:\n]{0,120}?ohne\s+(?:vorherige\s+)?(?:information|benachrichtigung|zustimmung|einwilligung)/i,
      // Red Team: Pflichtenträger-Syntax / Passiv / English
      /verschwiegenheits(?:verpflichtung|pflicht)[^.!?;:\n]{0,80}?obliegt\s+ausschlie(?:ß|ss)lich\s+dem\s+(?:besteller|kunden|auftraggeber)/i,
      /ausschlie(?:ß|ss)lich\s+dem\s+(?:besteller|kunden|auftraggeber)[^.!?;:\n]{0,80}?(?:verschwiegenheits|vertraulichkeits|geheimhaltungs)/i,
      /den\s+(?:auftragnehmer|anbieter)\s+trifft\s+lediglich\s+die\s+gesetzliche\s+pflicht/i,
      /customer\s+shall\s+keep[^.!?;:\n]{0,80}?(?:confidential|secret)/i,
      /provider\s+assumes\s+no\s+confidentiality\s+obligation/i,
      /no\s+confidentiality\s+obligation[^.!?;:\n]{0,80}?(?:benchmarking|product\s+improvement)/i,
      /durch\s+den\s+(?:auftraggeber|kunden|besteller)[^.!?;:\n]{0,60}?streng\s+vertraulich\s+zu\s+behandeln/i,
      /(?:pflicht|verpflichtung)\s+des\s+(?:anbieters|auftragnehmers)[^.!?;:\n]{0,120}?besteht\s+nicht/i,
      /(?:den|dem)\s+(?:anbieter|arbeitgeber|unternehmer|auftragnehmer|dienstleister)\s+trifft\s+(?:keine|nicht\s+die)\s+(?:entsprechende\s+)?(?:pflicht|verpflichtung)/i,
      /(?:pflicht|verpflichtung)\s+des\s+(?:anbieters|arbeitgebers|unternehmers|auftragnehmers|dienstleisters)\s+(?:besteht\s+nicht|ist\s+nicht\s+vorgesehen)/i,
    ],
    collect(sentences, _full, extra = null) {
      const whole = sentences.map(flattenSentence).join(" ");
      // Symmetrie-Guard: verpflichtet der Vertrag auch den Anbieter ausdrücklich, ist er beidseitig.
      const providerObligated =
        /(?:anbieter|auftragnehmer)\s+verpflichtet\s+sich[^.!?;:\n]{0,80}?(?:vertraulich|stillschweigen|geheim)/i.test(whole) ||
        /(?:auch\s+)?den\s+(?:anbieter|auftragnehmer)\s+trifft\s+(?:eine|die)\s+(?:entsprechende\s+)?(?:verschwiegenheits|vertraulichkeits|geheimhaltungs)/i.test(whole) ||
        /(?:anbieter|auftragnehmer)[^.!?;:\n]{0,60}(?:zur\s+geheimhaltung|zur\s+vertraulichkeit)\s+verpflichtet/i.test(whole);
      const providerExempt =
        /(?:pflicht|verpflichtung)\s+des\s+(?:anbieters|auftragnehmers)[^.!?;:\n]{0,120}?besteht\s+nicht/i.test(whole) ||
        /anbieter\s+assumes\s+no\s+confidentiality/i.test(whole);
      if (providerObligated && !providerExempt) return [];
      return collectPerSentence(this, sentences, null, extra);
    },
    collect(sentences, _full, extra = null) {
      // Symmetrie je Klausel prüfen, nicht dokumentweit: Eine beidseitige NDA in
      // einer anderen Ziffer macht eine einseitige Pflicht nicht zulässig.
      const contextAt = (i) =>
        [sentences[i - 1], sentences[i], sentences[i + 1]].map((x) => (x ? flattenSentence(x) : "")).join(" ");
      return collectPerSentence(this, sentences, null, extra).filter((h) => {
        const ctx = contextAt(h.i);
        const providerObligated =
          /(?:anbieter|auftragnehmer|arbeitgeber|unternehmer)\s+(?:verpflichtet\s+sich|ist\s+verpflichtet)[^.!?;:\n]{0,90}?(?:vertraulich|stillschweigen|geheim)/i.test(ctx) ||
          /(?:auch\s+)?den\s+(?:anbieter|auftragnehmer|arbeitgeber|unternehmer)\s+trifft\s+(?:eine|die)\s+(?:entsprechende\s+)?(?:verschwiegenheits|vertraulichkeits|geheimhaltungs)/i.test(ctx);
        const providerExempt =
          /(?:pflicht|verpflichtung)\s+des\s+(?:anbieters|auftragnehmers|arbeitgebers|unternehmers)[^.!?;:\n]{0,120}?besteht\s+nicht/i.test(ctx) ||
          /anbieter\s+assumes\s+no\s+confidentiality/i.test(ctx);
        return !(providerObligated && !providerExempt);
      });
    },
    severity(s) {
      // Wenn der Vertrag auch den Anbieter zur Geheimhaltung verpflichtet, ist es beidseitig
      if (/beide\s+parteien|gegenseitig\s+verpflichten|verpflichten\s+sich\s+beide/i.test(s)) return null;
      return "mittel";
    },
    why: "Einseitige Geheimhaltungsverpflichtung (§ 307 BGB, GeschGehG): Nur der Kunde wird zur Geheimhaltung verpflichtet, während der Anbieter Kundendaten und Betriebsgeheimnisse ohne vergleichbaren Schutz behandeln darf.",
    suggestion: "Geheimhaltungsverpflichtung strikt wechselseitig ausgestalten (beidseitige Verschwiegenheitspflicht).",
  },
  {
    type: "as_is_software_disclaimer",
    title: "Vollständiger Ausschluss der Sachmängelhaftung (As-Is-Falle)",
    tags: ["bgb-309-nr-8", "bgb-307", "as-is", "gewaehrleistungsausschluss"],
    patterns: [
      /(?:ausschließlich\s+als\s+dienstvertrag|reiner\s+dienstvertrag)[^;:\n]{0,80}?(?:kein\s+erfolg|erfolg\s+nicht\s+geschuldet|keine\s+erzielung\s+eines\s+erfolgs)/i,
      /(?:erzielung[^.!?;:\n]{0,100}?erfolgs?\s+ist\s+nicht\s+geschuldet|kein\s+erfolg\s+geschuldet)/i,
      /(?:software|leistung|dienstleistung)\s+wird\s+(?:„wie\s+gesehen“|wie\s+gesehen|"as\s+is"|ohne\s+mängelgewähr)\s+bereitgestellt/i,
      /sachmängelhaftung[^.!?;:\n]{0,60}?(?:vollständig\s+ausgeschlossen|gänzlich\s+abbedungen)/i,
      /(?:keine\s+gewährleistung|gewährleistung\s+ist\s+ausgeschlossen)[^.!?;:\n]{0,60}?(?:für\s+sachmängel|für\s+funktionsfähigkeit)/i,
      /(?:software|leistung|dienstleistung|service|platform)[^.!?;:\n]{0,80}?(?:im\s+zustand\s+)?(?:wie\s+gesehen|"as\s+is"|as\s+is|ohne\s+mängelgewähr)/i,
      /(?:software|service|product|platform)\s+is\s+provided\s+as\s+is/i,
      /without\s+warranty\s+of\s+any\s+kind/i,
      // Funktions-, Erkennungs- und Garantieausschluss in Dienstleistungsverträgen (MDR/SOC/SLA):
      /(?:garantiert|gewährleistet)\s+(?:daher\s+|ausdrücklich\s+|hiermit\s+)?weder[^.!?;:\n]{0,200}?noch/i,
      /(?:nichtanschlagen|ausbleiben\s+einer\s+(?:sicherheitswarnung|warnung|meldung))[^.!?;:\n]{0,160}?(?:begründet|stellt)\s+keinen?\s+mangel/i,
      /keine\s+pflichtverletzung\s+des\s+(?:sicherheitsdienstleisters|anbieters|dienstleisters|auftragnehmers)/i,
      /(?:wird|es\s+wird|wird\s+hiermit)\s+keine\s+zusage[^;:\n]{0,60}?(?:übernommen|gemacht|erteilt|abgegeben)/i,
      /keine\s+zusage\s+(?:über|hinsichtlich|dafür|für|bezüglich)/i,
      /keine\s+(?:gewähr|gewährleistung)\s+(?:dafür|dafür|für|über|hinsichtlich)/i,
      // Red Team: Euphemismus-/Synonym-/Split-/English-Evasion
      /ohne\s+(?:jede\s+|jegliche\s+|besondere\s+|ausdr(?:ü|ue)ckliche\s+)?zusicherung[^.!?;:\n]{0,120}?(?:beschaffenheit|eignung|einsatzzweck)/i,
      /(?:bereitstellung|überlassung|software|anwendung)[^.!?;:\n]{0,60}?im\s+ist-?zustand/i,
      /anspruch\s+auf\s+beseitigung[^.!?;:\n]{0,120}?beste(?:ht|hen)\s+nicht/i,
      /anpassung\s+an\s+einen\s+bestimmten\s+einsatzzweck[^.!?;:\n]{0,60}?beste(?:ht|hen)\s+nicht/i,
      /in\s+its\s+current\s+state[^.!?;:\n]{0,140}?(?:with\s+all\s+faults|accepts?\s+it\s+as\s+such)/i,
      /with\s+all\s+faults\s+and\s+defects/i,
      /accepts?\s+it\s+as\s+such/i,
      /wie\s+besehen/i,
      /zusicherungen\s+zu[^.!?;:\n]{0,120}?nicht\s+bestandteil\s+dieses\s+vertrages/i,
    ],
    severity: "hoch",
    why: "Vollständiger Gewährleistungsausschluss bei Neuleistungen (§ 309 Nr. 8 lit. b aa BGB, hilfsweise § 307 BGB): Die Klausel 'wie gesehen' oder der pauschale Ausschluss der Mängelhaftung für Standardfunktionen entkernt die Leistungspflicht des Anbieters. Bei Softwareüberlassung auf Zeit (SaaS/Cloud) richtet sich die Mängelhaftung nach Mietrecht (§§ 536, 536a BGB); bei Kauf und Werkvertrag nach §§ 437, 634 BGB.",
    suggestion: "Gesetzliche Mängelrechte erhalten: bei Kauf/Werk Nacherfüllung, Minderung und Rücktritt nach §§ 437, 634 BGB; bei SaaS/Cloud die Mietmängelrechte nach §§ 536, 536a BGB. Ein AGB-Ausschluss ist allenfalls für leichte Fahrlässigkeit bei unerheblichen Mängeln und nur im Rahmen des § 307 Abs. 2 BGB denkbar.",
  },

  // 36. Entire Agreement Trap / Ausschluss mündlicher Absprachen (§ 305b BGB)
  {
    type: "warranty_exclusion",
    title: "Gewährleistungsausschluss oder Beschränkung auf Nachbesserung",
    tags: ["bgb-309-nr-8", "bgb-307", "gewaehrleistung", "maengelrechte"],
    patterns: [
      /(?:gew(?:ä|ae)hrleistung|m(?:ä|ae)ngelhaftung|sachm(?:ä|ae)ngelhaftung)[^.!?;:\n]{0,100}?(?:ausgeschlossen|abbedungen|nicht\s+übernommen|wird\s+nicht\s+gew(?:ä|ae)hrt)/i,
      /(?:sach)?m(?:ä|ae)ngelanspr(?:ü|ue)che[^.!?;:\n]{0,120}?(?:sind\s+)?(?:ausgeschlossen|abbedungen|nicht\s+übernommen)/i,
      /(?:minderung|r(?:ü|ue)cktritt)[^.!?;:\n]{0,120}?(?:sind|ist)[^.!?;:\n]{0,40}?ausgeschlossen/i,
      /(?:ausschlie(?:ß|ss)lich|nur)\s+(?:zur\s+)?nachbesserung[^.!?;:\n]{0,160}?(?:minderung|r(?:ü|ue)cktritt)[^.!?;:\n]{0,60}?ausgeschlossen/i,
      /(?:gew(?:ä|ae)hr)\s+f(?:ü|ue)r[^.!?;:\n]{0,100}?(?:wird\s+)?nicht\s+übernommen/i,
      /(?:m(?:ä|ae)ngelrechte|gesetzlichen?\s+m(?:ä|ae)ngelrechte|sachm(?:ä|ae)ngelrechte)[^.!?;:\n]{0,80}?(?:auf\s+(?:das\s+recht\s+)?(?:zur\s+)?nachbesserung|auf\s+nachbesserung)[^.!?;:\n]{0,80}?(?:beschr(?:ä|ae)nkt|reduziert)/i,
      /(?:minderung|r(?:ü|ue)cktritt|schadensersatz)[^.!?;:\n]{0,120}?(?:sind|ist)\s+ausgeschlossen/i,
      /(?:nachbesserung|nacherf(?:ü|ue)llung)[^.!?;:\n]{0,100}?ausschlie(?:ß|ss)lich\s+nach\s+(?:wahl|ermessen)\s+des\s+(?:anbieters|auftragnehmers|verk(?:ä|ae)ufers)/i,
      /(?:f(?:ü|ue)r\s+m(?:ä|ae)ngel)[^.!?;:\n]{0,100}?wird\s+nicht\s+eingestanden/i,
      /(?:gew(?:ä|ae)hr|gew(?:ä|ae)hrleistung)[^.!?;:\n]{0,80}?nur\s+f(?:ü|ue)r[^.!?;:\n]{0,100}?(?:weitergehende|jede\s+weitere)\s+(?:m(?:ä|ae)ngelhaftung|gew(?:ä|ae)hrleistung)[^.!?;:\n]{0,40}?ausgeschlossen/i,
      /(?:anf(?:ä|ae)ngliche[nr]?\s+m(?:ä|ae)ngel|m(?:ä|ae)ngel\s+der\s+mietsache)[^.!?;:\n]{0,120}?(?:ausgeschlossen|tr(?:ä|ae)gt\s+das\s+risiko)/i,
      /(?:software|leistung)[^.!?;:\n]{0,60}?wird\s+(?:„?wie\s+gesehen“?|wie\s+gesehen)[^.!?;:\n]{0,80}?bereitgestellt/i,
      // "Die Haftung für Mängel ... wird ausgeschlossen" ist ein Gewährleistungs-,
      // kein allgemeiner Haftungsausschluss (§ 309 Nr. 8 lit. b BGB).
      /(?:haftung|einstandspflicht)\s+f(?:ü|ue)r\s+m(?:ä|ae)ngel[^.!?;:\n]{0,100}?(?:ausgeschlossen|abbedungen|beschr(?:ä|ae)nkt)/i,
      /(?:gew(?:ä|ae)hrleistet|garantiert)\s+(?:lediglich|nur|ausschlie(?:ß|ss)lich)/i,
      // Kopplung: Mängelrechte erlöschen, weil gleichwertige Dritt-Betriebsmittel
      // verwendet wurden, ohne Kausalität zum konkreten Mangel.
      /(?:m(?:ä|ae)ngelanspr(?:ü|ue)che|gew(?:ä|ae)hrleistung)[^.!?;:\n]{0,180}?(?:erl(?:ö|oe)schen|entfallen)[^.!?;:\n]{0,200}?(?:nicht\s+(?:direkt\s+)?(?:vom|beim)\s+(?:lieferanten|anbieter|auftragnehmer)|drittprodukte|gleichwertig)/i,
      // Garantie-/Haltbarkeitszusagen, die durch Registrierungs-, Wartungs- oder
      // Verschleißklauseln praktisch entwertet werden.
      /(?:garantie|haltbarkeitsgarantie)[^.!?;:\n]{0,220}?(?:nur|ausschließlich)[^.!?;:\n]{0,220}?(?:registrierung|wartung|verschleiß|folgeschäden|bauteile|kaufbeleg)/i,
      /(?:garantie|haltbarkeitsgarantie)[^.!?;:\n]{0,220}?(?:ausgenommen|ausgeschlossen)[^.!?;:\n]{0,220}?(?:verschleiß|folgeschäden|fremdteile|unsachgemäße|kaufbeleg)/i,
      /(?:gesetzliche\s+m(?:ä|ae)ngelhaftung|m(?:ä|ae)ngelanspr(?:ü|ue)che)[^.!?;:\n]{0,160}?(?:auf\s+die\s+garantie|garantie\s+beschr(?:ä|ae)nkt|nach\s+ermessen)/i,
      /(?:garantie|haltbarkeitsgarantie)[^.!?;:\n]{0,120}?unverbindlich/i,
    ],
    severity(s) {
      // "Wie besehen"/"as is" ist der spezifischere as_is_software_disclaimer.
      if (/(?:wie\s+gesehen|as\s+is|im\s+ist-?zustand)/i.test(s)) return null;
      // Gesetzliche Mängelhaftung ausdrücklich aufrechterhalten = saubere Klausel.
      if (
        /gesetzliche\w*\s+(?:m(?:ä|ae)ngelhaftung|gew(?:ä|ae)hrleistung|m(?:ä|ae)ngelrechte|verj(?:ä|ae)hrungsfristen)[^.!?;:\n]{0,60}?(?:bleibt|bleiben)\s+unber(?:ü|ue)hrt/i.test(s) ||
        /nach\s+den\s+gesetzlichen\s+vorschriften/i.test(s)
      ) {
        return null;
      }
      return "hoch";
    },
    why: "Gewährleistungsausschluss oder Verengung auf Nachbesserung (§ 309 Nr. 8 lit. b BGB, § 307 BGB): Die Klausel nimmt dem Kunden Minderung, Rücktritt, Schadensersatz oder die freie Wahl der Nacherfüllung. Bei neu hergestellten Sachen und bei Werkleistungen ist ein formularmäßiger Ausschluss der Mängelrechte unwirksam; bei Miet- und Softwareüberlassung gelten §§ 536, 536a BGB.",
    suggestion: "Gesetzliche Mängelrechte erhalten: Nacherfüllung nach Wahl des Kunden, Minderung, Rücktritt und Schadensersatz bei Verschulden. Jeden Ausschluss auf die gesetzlich zulässigen Fälle (z. B. leicht fahrlässige Nebenpflichten) begrenzen.",
  },
  {
    type: "entire_agreement",
    title: "Vollständigkeitsklausel & Ausschluss mündlicher Zusagen",
    tags: ["bgb-305b", "bgb-307", "vollstaendigkeitsklausel", "entire-agreement", "individualabrede"],
    patterns: [
      /nebenabreden[^.!?;:\n]{0,90}?nur\s+(?:dann\s+)?(?:verbindlich|wirksam)[^.!?;:\n]{0,150}?(?:schriftlich\s+best(?:ä|ae)tigt|best(?:ä|ae)tigung)/i,
      /(?:zusagen|sondervereinbarungen|nebenabreden)[^.!?;:\n]{0,100}?nur\s+(?:dann\s+)?(?:wirksam|verbindlich)[^.!?;:\n]{0,150}?best(?:ä|ae)tig/i,
      /(?:ersetzt|tritt\s+an\s+die\s+stelle)[^.!?;:\n]{0,80}?(?:s(?:ä|ae)mtliche|alle)[^.!?;:\n]{0,60}?(?:früheren|bisherigen)[^.!?;:\n]{0,60}?(?:abreden|vereinbarungen)/i,
      /individuelle\s+zusagen[^.!?;:\n]{0,80}?ausgeschlossen/i,
      /(?:ungeachtet|trotz)\s+(?:etwaiger\s+|entgegenstehender\s+)?nebenabreden/i,
      /nebenabreden[^.!?;:\n]{0,60}?(?:zwingend\s+vorrang|stets\s+vorrang|keine\s+geltung)/i,
      /(?:frühere|bisherige|vorherige|vorvertragliche|bisherigen|früheren)\s+(?:absprachen|zusagen|leistungsbeschreibungen|angebote|vereinbarungen|verhandlungen)[^.!?;:\n]{0,120}?(?:verlieren[^.!?;:\n]{0,50}?(?:ihre\s+gültigkeit|jede\s+gültigkeit)|treten\s+außer\s+kraft|sind\s+unverbindlich|werden\s+aufgehoben|gelten\s+nicht\s+mehr)/i,
      /(?:entire\s+agreement|whole\s+agreement|supersedes\s+all\s+prior|sole\s+and\s+entire\s+agreement)/i,
      /(?:mündliche|mündlichen?)\s+(?:nebenabreden|absprachen|zusagen|vereinbarungen|erkl(?:ä|ae)rungen)\s+(?:bestehen\s+nicht|sind\s+nicht\s+getroffen|haben\s+keine\s+gültigkeit|sind\s+unwirksam|ausgeschlossen|sind\s+unverbindlich)/i,
      // Muendliche Vereinbarungen/Verhandlungen fuer unverbindlich erklaert (Welle D):
      /m(?:ü|ue)ndliche\s+(?:vereinbarungen|absprachen|abreden|zusagen|verhandlungen)[^.!?;:\n]{0,160}?sind\s+unverbindlich/i,
      /(?:frühere|bisherige)\s+(?:absprachen|zusagen|leistungsbeschreibungen|angebote|vereinbarungen|verhandlungen)[^.!?;:\n]{0,90}?(?:verlieren\s+ihre\s+gültigkeit|treten\s+außer\s+kraft|sind\s+unverbindlich|werden\s+aufgehoben)/i,
      /dieser\s+vertrag\s+enthält\s+alle\s+vereinbarungen[^.!?;:\n]{0,80}?(?:frühere|mündliche|weitere)/i,
      /keine\s+mündlichen\s+nebenabreden/i,
      /mündliche\s+zusagen[^.!?;:\n]{0,60}?(?:bedürfen\s+der\s+schriftlichen\s+bestätigung|sind\s+nicht\s+bindend)/i,
      // Red Team: Euphemismus-/Synonym-/English-/Listen-Evasion
      /zuvor\s+kommunizierte[n]?\s+(?:leistungsbeschreibungen|servicebeschreibungen|kostensch(?:ä|ae)tzungen|angebote)/i,
      /treten\s+s(?:ä|ae)mtliche\s+zuvor\s+kommunizierten[^.!?;:\n]{0,160}?au(?:ß|ss)er\s+kraft/i,
      /m(?:ü|ue)ndliche\s+(?:erkl(?:ä|ae)rungen|zusagen)[^.!?;:\n]{0,100}?(?:begr(?:ü|ue)nden\s+keine|sind\s+f(?:ü|ue)r\s+die\s+auslegung[^.!?;:\n]{0,60}?nicht\s+heranzuziehen)/i,
      /(?:erkl(?:ä|ae)rungen|zusagen)\s+von\s+vertriebsmitarbeitern/i,
      /complete\s+and\s+final\s+understanding/i,
      /replaces\s+any\s+earlier[^.!?;:\n]{0,100}?(?:quotation|representation|warranty)/i,
      /(?:zusagen|nebenabreden|vertriebszusicherungen)[^.!?;:\n]{0,160}?entfalten\s+keine\s+rechtliche\s+wirkung/i,
      /(?:zusagen|zusicherungen|erkl(?:ä|ae)rungen)\s+(?:der|von)\s+(?:mitarbeiter|mitarbeiterinnen|vertriebsmitarbeitern?|vertriebspartnern?|angestellten|handelsvertretern?)[^.!?;:\n]{0,140}?(?:unverbindlich|keine\s+anspr(?:ü|ue)che|keine\s+rechte|begr(?:ü|ue)nden\s+keine)/i,
      /weitergehende\s+zusagen[^.!?;:\n]{0,120}?keine\s+(?:rechtliche\s+)?wirkung/i,
      /(?:zusicherungen|zusagen|nebenabreden)[^.!?;:\n]{0,100}?(?:begr(?:ü|ue)nden|entfalten)\s+keine\s+(?:rechte|(?:rechtliche\s+)?wirkung)/i,
      /nebenabreden[^.!?;:\n]{0,110}?nur\s+(?:dann\s+)?(?:wirksam|g(?:ü|ue)ltig)[^.!?;:\n]{0,140}?(?:vom|durch\s+den|seitens\s+des)\s+(?:anbieter|auftragnehmer|lieferant|dienstleister|verk(?:ä|ae)ufer|unternehmer)\w*[^.!?;:\n]{0,60}?best(?:ä|ae)tig/i,
    ],
    severity(s) {
      // § 305b BGB: der Vorrang individueller Abreden ist gerade gesetzeskonform.
      if (
        /beide\s+(?:parteien|vertragspartner)[^.!?;:\n]{0,80}?schriftlich\s+best(?:ä|ae)tig/i.test(s) &&
        !/(?:nur|ausschlie(?:ß|ss)lich|allein)\s+(?:der|den|durch\s+den)\s+(?:anbieter|auftragnehmer|lieferant|dienstleister|verk(?:ä|ae)ufer|unternehmer)/i.test(s)
      ) return null;
      if (
        /(?:individual(?:abreden?|vereinbarung\w*|absprachen|zusagen)|individuell\s+ausgehandelt|individually\s+negotiated|signed\s+by\s+both\s+parties)[^.!?;:\n]{0,100}?(?:vorrang|verbindlich|bleiben|remain|unber(?:ü|ue)hrt)/i.test(
          s
        ) ||
        /(?:vorrang)[^.!?;:\n]{0,60}?(?:individual|individuell|m(?:ü|ue)ndliche)/i.test(s) ||
        /(?:individually\s+negotiated|individual\s+agreement)[^.!?;:\n]{0,80}?(?:binding|prevail|supersede)/i.test(s)
      ) {
        return null;
      }
      return "mittel";
    },
    suggestion: "Klarstellen, dass individuelle Absprachen, Verhandlungsprotokolle und vorvertragliche Leistungszusagen des Vertriebs verbindlicher Vertragsbestandteil bleiben.",
  },

  // 37. Marketing & Logo Rights Referral Trap (§ 307 BGB, MarkenG)
  {
    type: "marketing_reference",
    title: "Ungefragte Referenznennung & Markennutzung zu Werbezwecken",
    tags: ["bgb-307", "markeng", "referenzkunde", "logo-nutzung", "werberechte"],
    patterns: [
      /(?:berechtigt|darf|d(?:ü|ue)rfen)[^.!?;:\n]{0,120}?(?:kunden|auftraggeber)[^.!?;:\n]{0,80}?(?:marken|logos?|bewertungen|reisedaten)?[^.!?;:\n]{0,80}?als\s+referenz(?:kunden?)?[^.!?;:\n]{0,80}?(?:nennen|verwenden|f(?:ü|ue)hren)/i,
      /(?:stimmt|zustimmung)[^.!?:\n]{0,140}?(?:werbung|marktforschung)[^.!?:\n]{0,100}?widerruf[^.!?:\n]{0,60}?ausgeschlossen/i,
      /(?:werbung|marktforschung|referenz)[^.!?:\n]{0,140}?widerruf[^.!?:\n]{0,60}?ausgeschlossen/i,
      /(?:kundennamen|firmennamen|unternehmenskennzeichen|bildmarken|logos?)[^.!?;:\n]{0,160}?(?:referenzangaben|marketingunterlagen|referenzzwecken|pressemitteilungen|werbung)/i,
      /(?:rahmen\s+von\s+referenzangaben|als\s+referenz\s+unentgeltlich)/i,
      /(?:als\s+referenz\s+zu\s+nennen|als\s+referenzkunden?\s+zu\s+führen|als\s+referenz\s+benennen)/i,
      /(?:namen|firmennamen|unternehmensnamen|logo|marken?)\s+(?:des\s+kunden|des\s+auftraggebers)[^.!?;:\n]{0,100}?(?:zu\s+referenzzwecken|zu\s+marketingzwecken|für\s+werbezwecke|auf\s+der\s+website|in\s+pressemitteilungen)/i,
      /(?:berechtigt|behält\s+sich\s+das\s+recht\s+vor)[^.!?;:\n]{0,80}?(?:den\s+kunden\s+als\s+referenz|das\s+logo\s+des\s+kunden\s+zu\s+verwenden|kunden\s+als\s+referenzkunden)/i,
      /referenzkunden?[^.!?;:\n]{0,80}?(?:unentgeltlich|ohne\s+gesonderte\s+zustimmung|zeitlich\s+und\s+räumlich\s+unbeschränkt)/i,
      /als\s+kunden\s+(?:namentlich\s+)?(?:zu\s+)?nennen/i,
      /(?:nennt|nennen|verwendet|verwenden)[^;:\n]{0,60}?(?:als\s+kunden|als\s+referenz)/i,
      /(?:dessen|deren)\s+(?:zeichen|marken?|logos?|firmenname)[^;:\n]{0,60}?(?:verwenden|nutzen|nennen)/i,
      // Red Team: Euphemismus-/Synonym-/Listen-Evasion
      /kundenbezeichnungen[^.!?;:\n]{0,100}?(?:pr(?:ä|ae)sentationen|website|angeboten|werbung)/i,
      /bildmarken[^.!?;:\n]{0,140}?(?:website|pr(?:ä|ae)sentationen|werbung|angeboten|aufgef(?:ü|ue)hrt)/i,
      /auftragnehmer\s+darf\s+den\s+auftraggeber[^.!?;:\n]{0,140}?als\s+kunden\s+f(?:ü|ue)hren/i,
      /in\s+(?:verzeichnissen|fallstudien|auss(?:c|ch)reibungsunterlagen)[^.!?;:\n]{0,80}?als\s+kunden/i,
      /(?:nennung\s+des\s+kunden|referenzkunde)[^.!?;:\n]{0,90}?(?:f(?:ü|ue)nf\s+jahren|\d+\s+jahre)[^.!?;:\n]{0,50}?zul(?:ä|ae)ssig/i,
      /gesonderte\s+zustimmung\s+des\s+kunden[^.!?;:\n]{0,60}?nicht\s+erforderlich/i,
      /(?:namen|kaufhistorie|kundendaten|kundenbezeichnung\w*|kundenstimmen)[^.!?;:\n]{0,120}?(?:zu\s+werbezwecken|f(?:ü|ue)r\s+werbung|öffentlich)[^.!?;:\n]{0,80}?(?:nennen|veröffentlichen|verwenden|darstellen|zitieren)/i,
      /(?:darf|berechtigt)[^.!?;:\n]{0,80}?den\s+kunden[^.!?;:\n]{0,100}?(?:öffentlich\s+)?(?:namentlich\s+)?(?:nennen|erw(?:ä|ae)hnen)/i,
    ],
    severity(s) {
      // Gesetzeskonform: Nutzung nur mit Einzelfreigabe und Widerrufsvorbehalt.
      // "unwiderruflich" ist das Gegenteil eines Widerrufsvorbehalts und darf
      // eine Freigabeklausel nicht als gesetzeskonform einstufen.
      const revocable =
        !/unwiderruflich/i.test(s) &&
        /(?:widerrufsvorbehalt|widerrufsrecht|jederzeit\s+widerruf|widerruflich\s+ist|widerrufen\s+werden)/i.test(s);
      if (/(?:zustimmung|einwilligung)/i.test(s) && (/(?:vorherig|einzelfall)/i.test(s) || revocable)) {
        return null;
      }
      return "mittel";
    },
    why: "Ungefragte Referenzwerbung & Logo-Nutzung (§ 307 BGB, MarkenG): Der Anbieter räumt sich formularmäßig das Recht ein, Ihre Marke, Ihren Firmennamen und Ihr Logo ohne gesonderte Freigabe oder Vergütung für eigene Marketing- und Werbekampagnen zu nutzen.",
    suggestion: "Referenznennung und Logo-Nutzung nur mit vorheriger schriftlicher Zustimmung (Einzelfreigabe) und mit jederzeitiger Widerrufsmöglichkeit vereinbaren.",
  },

  // 38. Feedback & Enhancement IP Grab (§ 307 BGB, UrhG)
  {
    type: "feedback_ip_grab",
    title: "Kostenlose Abtretung von Kunden-Feedback, Ideen und Anpassungen",
    tags: ["bgb-307", "urhg", "feedback-klausel", "ip-grab", "ideenklau"],
    patterns: [
      /(?:feedback|anregungen|verbesserungsvorschläge|feature[\s-]requests?|ideen)[^.!?;:\n]{0,120}?(?:gehen\s+unentgeltlich|unentgeltlich\s+in\s+das\s+eigentum|ausschließliche\s+eigentum\s+des\s+anbieters|abgetreten|übertragen)/i,
      /(?:überträgt|tritt\s+ab)[^.!?;:\n]{0,80}?(?:alle\s+rechte\s+an|sämtliche\s+rechte\s+an)[^.!?;:\n]{0,80}?(?:feedback|verbesserungsvorschlägen?|anpassungsideen?)/i,
      /anregungen\s+und\s+vorschläge[^.!?;:\n]{0,80}?(?:ohne\s+vergütung|unentgeltlich|dauerhaft\s+und\s+kostenlos)/i,
      /feedback[^.!?;:\n]{0,60}?(?:geht\s+in\s+das\s+geistige\s+eigentum|ausschließlich\s+dem\s+anbieter\s+zustehen)/i,
      /(?:vorschläge|anregungen|feedback|ideen)[^.!?;:\n]{0,100}?(?:in\s+seine\s+produkte\s+einfließen\s+lassen|in\s+produkte\s+einfließen)/i,
      // Red Team: Euphemismus-/Synonym-/Nominal-/Listen-Evasion
      /(?:ideen|anregungen)[^.!?;:\n]{0,100}?darf\s+der\s+anbieter\s+frei\s+verwerten/i,
      /(?:anspr(?:ü|ue)che\s+des\s+kunden\s+auf\s+beteiligung|beteiligung\s+oder\s+verg(?:ü|ue)tung)[^.!?;:\n]{0,60}?(?:bestehen\s+nicht|nicht\s+vorgesehen)/i,
      /(?:anregungen|konzeptionelle|anforderungsskizzen|verbesserungsvorschl(?:ä|ae)ge)[^.!?;:\n]{0,160}?bestandteil\s+des\s+geistigen\s+eigentums\s+des\s+(?:auftragnehmers|anbieters)/i,
      /erfolgt\s+deren\s+unentgeltliche\s+(?:ü|ue)bertragung\s+aller\s+daran\s+bestehenden\s+rechte/i,
      /mit\s+(?:ü|ue)bermittlung\s+einer\s+idee[^.!?;:\n]{0,100}?unentgeltliche\s+(?:ü|ue)bertragung/i,
    ],
    severity: "mittel",
    why: "Einseitige Feedback-Enteignung (§ 307 BGB): Vorschläge, Anforderungen, Workflows oder Ideen des Kunden sollen automatisch und kostenlos in das geistige Eigentum des Anbieters übergehen, wodurch der Kunde eigene innovative Ideen an den Anbieter verliert.",
    suggestion: "Klarstellen, dass Feedback unverbindlich ist und keine Übertragung von gewerblichen Schutzrechten oder urheberrechtlichen Nutzungsrechten an eigenen Erfindungen beinhaltet.",
  },

  // 39. Fictitious Receipt / Zugangsfiktion (§ 308 Nr. 5 BGB)
  {
    type: "fictitious_receipt",
    title: "Fingierter Zugang von Erklärungen & Rechnungen (Zugangsfiktion)",
    tags: ["bgb-308-nr-6", "bgb-307", "zugangsfiktion", "fristenfalle"],
    patterns: [
      /(?:sie\s+)?gelten\s+als\s+(?:vorbehaltlos\s+)?(?:genehmigt|freigegeben)[^.!?;:\n]{0,80}?(?:innerhalb|binnen)\s+(?:von\s+)?(?:\d+|sieben)\s*(?:\(\d+\)\s*)?(?:kalendertagen|tagen|werktagen)/i,
      /(?:leistungsnachweise|timesheets|stundenzettel)[^.!?;:\n]{0,100}?(?:gelten\s+als\s+vorbehaltlos\s+genehmigt|als\s+freigegeben|als\s+genehmigt)/i,
      /(?:mitteilungen|erklärungen|rechnungen|mahnungen|schreiben)[^.!?;:\n]{0,60}?gelten[^.!?;:\n]{0,80}?(?:nach\s+absendung|nach\s+aufgabe\s+zur\s+post|nach\s+versand)[^.!?;:\n]{0,60}?(?:als\s+dem\s+kunden\s+zugegangen|als\s+zugegangen|als\s+bewirkt)/i,
      /(?:zugang\s+einer\s+erklärung|erklärungen|mitteilungen)[^.!?;:\n]{0,80}?(?:gilt|gelten)[^.!?;:\n]{0,80}?(?:nach\s+absendung|nach\s+versand)[^.!?;:\n]{0,40}?(?:als\s+bewirkt|als\s+zugegangen)/i,
      /(?:gilt|gelten)\s+als\s+zugegangen[^.!?;:\n]{0,40}?(?:\d+|zwei|drei|vier|f(?:ü|ue)nf|sechs|sieben)\s+tage?\s+nach\s+(?:absendung|versand|aufgabe)/i,
      /(?:gilt|gelten)[^.!?;:\n]{0,60}?(?:am\s+tag\s+nach\s+(?:ihrer\s+)?absendung|am\s+folgetag|mit\s+dem\s+dritten\s+tag|am\s+(?:dritten|\d+\.)\s+(?:werk)?tag|nach\s+(?:\d+|zwei|drei|vier|f(?:ü|ue)nf|sechs|sieben)\s+tagen)[^.!?;:\n]{0,60}?(?:nach\s+absendung|nach\s+versand)?[^.!?;:\n]{0,60}?(?:als\s+dem\s+kunden\s+zugegangen|als\s+bewirkt|als\s+zugegangen)/i,
      /(?:unabhängig\s+davon,\s+ob\s+und\s+wann\s+die\s+erklärung\s+den\s+kunden\s+tatsächlich\s+erreicht|unabhängig\s+vom\s+tatsächlichen\s+zugang)/i,
      /zugangsfiktion/i,
      /(?:mitteilungen|erklärungen|schreiben|rechnungen)[^.!?;:\n]{0,40}?gelten\s+als\s+zugegangen[^.!?;:\n]{0,100}?(?:sobald|wenn|nach\s+einstellung|elektronische\w*\s+postfach)/i,
      /(?:gelten|gilt)\s+als\s+zugegangen[^.!?;:\n]{0,100}?(?:sobald|in\s+das\s+[^.!?;:\n]{0,40}?postfach\s+eingestellt)/i,
      // Red Team: Euphemismus-/Synonym-/Split-/Nominal-/Typo-Evasion
      /mit\s+der\s+einstellung[^.!?;:\n]{0,80}?(?:sind\s+mitteilungen|gelten\s+mitteilungen)[^.!?;:\n]{0,60}?bekannt/i,
      /auf\s+den\s+tats(?:ä|ae)chlichen\s+abruf\s+kommt\s+es\s+nicht\s+an/i,
      /(?:einstellung\s+in\s+das\s+portal|einstellung\s+in\s+das\s+benachrichtigungsportal)[^.!?;:\n]{0,100}?bekannt/i,
      /mit\s+(?:ü|ue)bergabe\s+an\s+den\s+versanddienstleister[^.!?;:\n]{0,100}?gelangt\s+anzusehen/i,
      /in\s+den\s+herrschaftsbereich\s+des\s+kunden\s+gelangt/i,
      /(?:verz(?:ö|oe)gerungen|verluste)[^.!?;:\n]{0,80}?auf\s+dem\s+transportweg[^.!?;:\n]{0,60}?zu\s+lasten\s+des\s+kunden/i,
      /entfalten\s+ihre\s+wirkung[^.!?;:\n]{0,90}?unabh(?:ä|ae)ngig\s+vom\s+empfang/i,
      /unabh(?:ä|ae)ngig\s+vom\s+empfang\s+und\s+vom\s+verbleib\s+der\s+nachricht/i,
      /zustellung\s+ist\s+mit\s+absendung\s+bewirkt/i,
      /gelten?\s+mit\s+absendung\s+als\s+zugegangen/i,
      // Typo-tolerant (OCR 'A[bs|ss]endung' nach Cleanup der Zero-Width-/Soft-Hyphen-Tarnung)
      /gelten?\s+mit\s+a\w*endung\s+als\s+zugegangen/i,
    ],
    severity: "mittel",
    why: "Unzulässige Zugangsfiktion (§ 308 Nr. 6 BGB): Erklärungen, Preiserhöhungen oder Rechnungen sollen nach wenigen Tagen automatisch als zugegangen gelten, selbst wenn sie im Spam-Filter hängen bleiben oder auf dem Postweg verloren gehen.",
    suggestion: "Zugangsfiktion ersatzlos streichen. Maßgeblich muss stets der tatsächliche Zugang beim Empfänger (§ 130 BGB) sein.",
  },

  // 40. Illusory SLAs & Availability Disclaimers (§ 307 BGB)
  {
    type: "unverbindliche_sla_falle",
    title: "Scheingarantie & unverbindliche Service-Levels (SLA-Entkernung)",
    tags: ["bgb-307", "sla", "verfuegbarkeit", "scheingarantie", "leistungsentkernung"],
    patterns: [
      /(?:bemüht\s+sich|nach\s+besten\s+(?:wirtschaftlichen\s+)?kräften|commercially\s+reasonable\s+efforts)[^.!?;:\n]{0,100}?(?:verfügbarkeit|uptime|erreichbarkeit)/i,
      /(?:mittlere|angestrebte|durchschnittliche)\s+verfügbarkeit[^.!?;:\n]{0,80}?(?:zu\s+gewährleisten|anzustreben|als\s+ziel)/i,
      /(?:verfügbarkeit|verfügbarkeitsangaben?|service[\s-]levels?|sla)[^.!?;:\n]{0,120}?(?:(?:ist|sind)\s+unverbindlich|unverbindlich|stellen\s+keine\s+beschaffenheitsgarantie|bloße\s+zielgröße|begründen?\s+keine\s+ansprüche)/i,
      /(?:angestrebte|durchschnittliche)\s+verfügbarkeit[^.!?;:\n]{0,80}?(?:unverbindlich|ohne\s+rechtsanspruch|begründet\s+kein\s+minderungsrecht)/i,
      /keine\s+gewähr\s+für\s+(?:unterbrechungsfreie|durchgehende|jederzeitige)\s+verfügbarkeit/i,
      /(?:ansprüche|ersatzansprüche|minderung)[^.!?;:\n]{0,80}?(?:unterschreitung|nichteinhaltung|ausfall)[^.!?;:\n]{0,80}?(?:verfügbarkeit|service[\s-]levels?)[^.!?;:\n]{0,50}?(?:bestehen\s+nicht|ausgeschlossen)/i,
      /(?:unterschreitung\s+(?:dieser\s+)?verfügbarkeit)[^.!?;:\n]{0,60}?(?:bestehen\s+nicht|ausgeschlossen)/i,
      /(?:strebt|streben)\s+(?:eine\s+)?verfügbarkeit[^.!?;:\n]{0,60}?\ban\b/i,
      // Red Team: Euphemismus-/Synonym-/English-/Nominal-Evasion
      /verf(?:ü|ue)gbarkeitswerte[^.!?;:\n]{0,100}?(?:serviceziele|zielgr(?:ö|oe)(?:ß|ss)en|richtwerte)/i,
      // Kennzahlen zur Erreichbarkeit als rein interne Steuerung entkraeftet (Welle D):
      /(?:kennzahlen|kennwerte|werte|angaben)[^.!?;:\n]{0,80}?(?:erreichbarkeit|verf(?:ü|ue)gbarkeit|uptime|antwortzeit\w*)[^.!?;:\n]{0,140}?(?:sind\s+unverbindlich|dienen\s+(?:ausschlie(?:ß|ss)lich\s+|lediglich\s+)?der\s+internen|ohne\s+rechtsanspruch|begr(?:ü|ue)nden?\s+keine\s+anspr(?:ü|ue)che)/i,
      /(?:serviceziele|ziels?|richtwerte)[^.!?;:\n]{0,100}?keine\s+einklagbaren/i,
      /(?:angaben\s+zur\s+erreichbarkeit|erreichbarkeit\s+der\s+dienste)[^.!?;:\n]{0,120}?(?:unverbindliche\s+richtwerte|richtwerte\s+ohne\s+rechtsanspruch)/i,
      /richtwerte\s+ohne\s+rechtsanspruch/i,
      /(?:aspirational\s+targets|targets\s+only)[^.!?;:\n]{0,120}?(?:do\s+not\s+constitute\s+a\s+guarantee|give\s+rise\s+to)/i,
      /do\s+not\s+constitute\s+a\s+guarantee/i,
      /(?:betriebsbereitschaft|verf(?:ü|ue)gbarkeit|uptime)[^.!?;:\n]{0,80}?wird\s+nicht\s+zugesichert/i,
      /uptime-?werte[^.!?;:\n]{0,100}?kapazit(?:ä|ae)tsplanung/i,
      /(?:interne[n]?\s+kapazit(?:ä|ae)tsplanung|ausschlie(?:ß|ss)lich\s+der\s+internen\s+kapazit(?:ä|ae)tsplanung)/i,
    ],
    severity: "hoch",
    why: "SLA-Entkernung & Scheingarantie (§ 307 BGB): Der Anbieter wirbt mit hohen Verfügbarkeitswerten (z. B. 99,9 %), stuft diese im Kleingedruckten jedoch als rechtlich unverbindliche Zielgrößen ein, sodass bei tagelangen Ausfällen weder Schadensersatz noch Kündigungsrechte greifen.",
    suggestion: "Verbindliche Service-Levels mit konkreten Pönalen oder Gutschriften bei Nichteinhaltung sowie Sonderkündigungsrecht bei Unterschreitung von Mindestschwellen (z. B. unter 98 %) vereinbaren.",
  },

  // 41. Handelsvertreterprovision fuer Direktgeschaefte (§ 87 Abs. 2 HGB)
  {
    type: "agency_commission_exclusion",
    title: "Ausschluss von Provisionen auf Direktgeschäfte",
    tags: ["hgb-87", "handelsvertreter", "provision", "gebietsschutz"],
    patterns: [
      /(?:direktauftrag|direktgeschäft|direktverkauf)[^.!?;:\n]{0,150}(?:keine(?:r|n)?\s+provision|provision[^.!?;:\n]{0,70}(?:nicht|ausgeschlossen)|steht[^.!?;:\n]{0,50}keine\s+provision)/i,
      /(?:keine(?:r|n)?\s+provision|provision[^.!?;:\n]{0,70}(?:nicht|ausgeschlossen))[^.!?;:\n]{0,120}(?:direktauftrag|direktgeschäft|direktverkauf)/i,
    ],
    severity(s) {
      // HGB § 87 Abs. 2 betrifft zugewiesene Gebiete/Kundenkreise; eine ausdrücklich
      // auf Geschäfte außerhalb des zugewiesenen Gebiets begrenzte Ausnahme ist kein Treffer.
      if (/außerhalb.{0,60}(?:zugewiesenen|übertragenen)\s+(?:gebiet|bezirk|kundenkreis)/i.test(s)) return null;
      return "hoch";
    },
    why: "Die Klausel schließt Provisionen für bestimmte Direktgeschäfte aus. Bei Handelsvertretern kann ein Provisionsanspruch für Geschäfte im zugewiesenen Bezirk oder Kundenkreis auch ohne eigene Mitwirkung bestehen (§ 87 Abs. 2 HGB); ob das hier greift, hängt von Vertragsrolle und Zuweisung ab.",
    suggestion: "Prüfen und verhandeln Sie eine klare Provisionsregel für Direktgeschäfte im zugewiesenen Gebiet oder Kundenkreis sowie eine nachvollziehbare Abrechnung.",
  },
  // 42. Vorabverzicht auf den Handelsvertreterausgleich (§ 89b Abs. 4 HGB)
  {
    type: "agency_goodwill_waiver",
    title: "Ausschluss eines Ausgleichsanspruchs nach Vertragsende",
    tags: ["hgb-89b", "handelsvertreter", "kundenstamm", "ausgleich"],
    patterns: [
      /(?:kein(?:e|en)?\s+anspruch|anspruch[^.!?;:\n]{0,50}(?:besteht|entsteht)\s+nicht|verzicht\w*)[^.!?;:\n]{0,130}(?:ausgleich|kundenstamm|kundschaft)/i,
      /(?:ausgleich|kundenstamm|kundschaft)[^.!?;:\n]{0,130}(?:kein(?:e|en)?\s+anspruch|anspruch[^.!?;:\n]{0,40}(?:besteht|entsteht)\s+nicht|verzicht\w*)/i,
    ],
    collect(sentences, _full, extra = null) {
      const hits = collectPerSentence(this, sentences, null, extra);
      return hits.filter((h) => {
        const ctx = [sentences[h.i - 1], sentences[h.i]]
          .map((x) => (x ? flattenLineBreaks(x.text) : ""))
          .join(" ");
        if (
          /(?:bonus|punkte|gutschein)/i.test(ctx) &&
          !/(?:handelsvertreter|vertragsh(?:ä|ae)ndler|ausgleichsanspruch|kundenstamm|§\s*89b)/i.test(ctx)
        ) return false;
        return true;
      });
    },
    severity(s) {
      // "Ein Ausgleich in Geld ist ausgeschlossen" bei Bonuspunkten/Gutscheinen
      // ist kein Handelsvertreterausgleich nach § 89b HGB.
      if (
        !/(?:handelsvertreter|vertragsh(?:ä|ae)ndler|ausgleichsanspruch|kundenstamm|§\s*89b)/i.test(s) &&
        /(?:bonus|punkte|gutschein)/i.test(s)
      ) return null;
      return "hoch";
    },
    why: "Die Klausel scheint einen Ausgleich für den vom Handelsvertreter aufgebauten Kundenstamm auszuschließen. Ein Anspruch nach § 89b HGB ist an Voraussetzungen gebunden und kann nicht im Voraus ausgeschlossen werden; die konkrete Berechtigung hängt vom Einzelfall ab.",
    suggestion: "Lassen Sie den Ausschluss streichen und vereinbaren Sie, dass ein möglicher gesetzlicher Ausgleichsanspruch nach Vertragsende unberührt bleibt.",
  },
  // 43. Datenverarbeitung oder Datenzugriff außerhalb EU/EWR — Prüfhinweis, kein Rechtsurteil
  {
    type: "international_data_processing",
    title: "Datenverarbeitung außerhalb von EU/EWR",
    tags: ["gdpr-chapter-v", "international-transfer", "data-location"],
    patterns: [
      /personenbezogene\s+daten[^.!?;:\n]{0,100}?in\s+drittl(?:ä|ae)nder[^.!?;:\n]{0,100}?(?:übermitteln|übertragen|verarbeiten)[^.!?;:\n]{0,80}?ohne/i,
      /(?:übermittlung|übertragung)[^.!?:\n]{0,80}?in\s+(?:die\s+)?(?:usa|vereinigten\s+staaten)[^.!?:\n]{0,160}?(?:zustimmung|genügt|ausreichend)[^.!?:\n]{0,140}?(?:angemessenheitsbeschluss|standardvertragsklauseln)[^.!?:\n]{0,80}?(?:nicht\s+erforderlich|entbehrlich|nicht\s+nötig)/i,
      /(?:bestands-,\s*nutzungs-|erhobenen?\s+daten|personenbezogen\w*\s+(?:stamm|bestands|nutzungs)?daten|stammdaten|pr(?:ü|ue)fungsdaten|ausweisdaten|datenverkehre|aufzeichnungen|videoaufzeichnungen|kundendaten|messdaten|telemetriedaten|nutzungsdaten|gerätedaten|betriebsdaten|bewegungs-,\s+anwesenheits)[^.!?;:\n]{0,380}(?:außerhalb\s+(?:der\s+|des\s+)?(?:(?:schweiz\s+und\s+(?:der\s+)?)?(?:europäischen\s+union|europäischen\s+wirtschaftsraums|eu|ewr))|drittland\w*)/i,
      /(?:außerhalb\s+(?:der\s+)?(?:(?:schweiz\s+und\s+(?:der\s+)?)?(?:europäischen\s+union|eu|ewr))|drittland\w*)[^.!?;:\n]{0,380}(?:bestands-,\s*nutzungs-|erhobenen?\s+daten|personenbezogen\w*\s+daten|kundendaten|messdaten|telemetriedaten|nutzungsdaten|gerätedaten|betriebsdaten)/i,
    ],
    severity(s) {
      // Eine Drittlandübermittlung ohne geeignete Garantien ist kein bloßer
      // Prüfhinweis, sondern ein Defekt der Auftragsverarbeitung (Art. 44 DSGVO).
      if (/ohne\s+(?:geeignete|angemessene)\s+garantien/i.test(s)) return "hoch";
      // Angemessenheitsbeschluss oder Standardvertragsklauseln sind gerade der
      // Übermittlungsmechanismus nach Art. 44/46 DSGVO.
      if (
        /(?:angemessenheitsbeschluss|standardvertragsklauseln?|art\.?\s*4[456])/i.test(s) &&
        !/(?:kein|keine|keinen|nicht|ohne)[^.!?;:\n]{0,60}?(?:angemessenheitsbeschluss|standardvertragsklauseln|garantien|datenschutzniveau)|nicht\s+(?:erforderlich|nötig|entbehrlich)/i.test(s)
      ) return null;
      return "mittel";
    },
    why: "Der Vertrag sieht eine Verarbeitung oder Nutzung von Daten außerhalb der EU/des EWR oder in einem Drittland vor. Das ist ein Prüfhinweis, keine automatische Rechtswidrigkeit: Es kommt unter anderem auf Datenart, Empfängerland und einen anwendbaren Übermittlungsmechanismus nach Art. 44–49 DSGVO an.",
    suggestion: "Klären Sie Datenarten, Empfänger, Speicher- und Zugriffsort sowie den Übermittlungsmechanismus (z. B. Angemessenheitsbeschluss oder geeignete Garantien) und regeln Sie Informations- und Widerspruchsrechte.",
  },
  // 43b. Defizitäre Auftragsverarbeitung (Art. 28 DSGVO)
  {
    type: "data_processing_deficit",
    title: "Defizitäre Auftragsverarbeitung oder Datenverwendung",
    tags: ["dsgvo-art-28", "auftragsverarbeitung", "unterauftragsverarbeiter", "drittland"],
    patterns: [
      /(?:auftragsverarbeitungsvertrag|avv)[^.!?;:\n]{0,60}?(?:ist\s+)?nicht\s+(?:erforderlich|notwendig)/i,
      /(?:keine\s+pflichten|keinerlei\s+pflichten)[^.!?;:\n]{0,60}?(?:nach\s+)?art\.?\s*28/i,
      /(?:unterauftragsverarbeiter|subunternehmer)[^.!?;:\n]{0,80}?ohne\s+(?:vorherige\s+)?zustimmung\s+des\s+kunden/i,
      /(?:personenbezogene\s+daten|personenbezogenen\s+daten)[^.!?;:\n]{0,80}?f(?:ü|ue)r\s+eigene\s+zwecke[^.!?;:\n]{0,80}?(?:nutzen|verwenden|verwerten)/i,
      /(?:weisungen?)[^.!?;:\n]{0,80}?(?:l(?:ö|oe)schung|berichtigung)[^.!?;:\n]{0,80}?ablehnen/i,
      /(?:drittland|drittl(?:ä|ae)nder|au(?:ß|ss)erhalb\s+(?:der\s+)?(?:eu|ewr))[^.!?;:\n]{0,120}?ohne\s+(?:geeignete|angemessene|weitere)\s+garantien/i,
      // Der Anbieter reklamiert die Rolle des eigenständig Verantwortlichen und
      // schließt Pflichten aus der Auftragsverarbeitung aus (Art. 28 DSGVO).
      /(?:eigenst(?:ä|ae)ndig\w*\s+verantwortlicher|als\s+verantwortlicher)[^.!?;:\n]{0,140}?pflichten[^.!?;:\n]{0,80}?(?:auftragsverarbeitung|auftragsverarbeitungsverh(?:ä|ae)ltnis|avv)[^.!?;:\n]{0,80}?(?:bestehen\s+nicht|entfallen|nicht)/i,
      /(?:pflichten|verpflichtungen)[^.!?;:\n]{0,80}?aus\s+(?:einem\s+)?auftragsverarbeitungsverh(?:ä|ae)ltnis[^.!?;:\n]{0,80}?(?:bestehen\s+nicht|entfallen)/i,
      // Zweckänderung: Kundendaten nach Vertragsende für eigene Zwecke, ohne Weisung.
      /(?:kunden|personenbezogene|nutzungs|bestands)daten[^.!?;:\n]{0,120}?f(?:ü|ue)r\s+eigene\s+zwecke[^.!?;:\n]{0,140}?(?:weiterverwenden|verwenden|nutzen|verwerten)/i,
      /(?:verarbeitet|verarbeiten|nutzt|nutzen)[^.!?;:\n]{0,100}?personenbezogene\s+daten[^.!?;:\n]{0,80}?f(?:ü|ue)r\s+eigene\s+zwecke/i,
      /(?:l(?:ö|oe)schung|r(?:ü|ue)ckgabe)[^.!?:\n]{0,140}?(?:ermessen\s+des\s+auftragnehmers|nach\s+ermessen)[^.!?:\n]{0,140}?(?:r(?:ü|ue)ckgabe\s+ausgeschlossen|ausgeschlossen)/i,
      /weisung[^.!?;:\n]{0,80}?(?:nicht\s+erforderlich|bedarf\s+es\s+nicht)/i,
      /(?:kundendaten|personenbezogene\s+daten)[^.!?;:\n]{0,120}?ohne\s+(?:weitere|geeignete|angemessene)\s+garantien[^.!?;:\n]{0,120}?(?:drittland|drittl(?:ä|ae)nder|au(?:ß|ss)erhalb)/i,
      // Intransparente automatisierte Entscheidung ohne Erläuterung oder
      // menschliche Überprüfung (Art. 15, 22 DSGVO).
      /(?:automatisiert|scoring)[^.!?;:\n]{0,220}?(?:ohne|keine)[^.!?;:\n]{0,140}?(?:erläuterung|überprüfung|widerspruch|mitteilung)/i,
      /(?:erläuterung|überprüfung|widerspruch|mitteilung)[^.!?;:\n]{0,140}?(?:nicht\s+vorgesehen|ist\s+nicht\s+möglich|erfolgt\s+nicht)/i,
      /(?:drittland|drittl(?:ä|ae)nder|vereinigte\s+staaten|usa)[^.!?;:\n]{0,200}?(?:garantien|einzelheiten)[^.!?;:\n]{0,140}?(?:nicht\s+mitgeteilt|werden\s+nicht)/i,
      // Englische Auftragsverarbeitung: Subunternehmer, Drittland, Breach,
      // Audit und Eigennutzung.
      /(?:sub-?processors?|subcontractors?)[^.!?;:\n]{0,220}?(?:without\s+prior\s+notice|waives?\s+any\s+right\s+to\s+object)/i,
      /(?:transfer(?:red)?|processed)[^.!?;:\n]{0,200}?(?:any\s+country|third\s+country)[^.!?;:\n]{0,200}?(?:without\s+(?:standard\s+contractual|adequacy)|consents?\s+to\s+such\s+transfers)/i,
      /(?:personal\s+data\s+breach)[^.!?;:\n]{0,200}?(?:not\s+obliged|without\s+information|number\s+of\s+data\s+subjects)/i,
      /audit[^.!?;:\n]{0,200}?(?:not\s+more\s+than\s+once|own\s+cost|approved\s+the\s+audit\s+plan)/i,
      /(?:retain\s+and\s+use\s+personal\s+information|own\s+commercial\s+purposes)[^.!?;:\n]{0,200}?(?:market|improve)/i,
      /(?:kundenkonten?|konto)[^.!?\n]{0,200}?(?:inaktiv|nicht\s+genutzt)[^.!?\n]{0,180}?(?:gel(?:ö|oe)scht|geschlossen)[^.!?\n]{0,180}?(?:ohne\s+mitteilung|wiederherstellung[^.!?\n]{0,50}ausgeschlossen|datenexport)/i,
      /(?:werbe-e-?mails?|newsletter|telefonanrufe)[^.!?;:\n]{0,180}?(?:widerspruch|abmeldung)[^.!?;:\n]{0,160}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?;:\n]{0,100}?(?:schriftlich|post)/i,
    ],
    severity(s) {
      // Ein abgeschlossener AVV bzw. die geregelte Einbindung ist das Schutzmodell.
      if (/(?:auftragsverarbeitungsvertrag|art\.?\s*28)[^.!?;:\n]{0,80}?(?:geregelt|abgeschlossen|vereinbart)/i.test(s) && !/nicht\s+(?:erforderlich|notwendig)/i.test(s)) {
        return null;
      }
      return "hoch";
    },
    why: "Defizitäre Auftragsverarbeitung (Art. 28 DSGVO): Die Klausel schließt die Pflichten des Auftragsverarbeiters aus, erlaubt Unterauftragsverarbeiter ohne Zustimmung, erlaubt eine Zweckänderung oder lässt eine Drittlandübermittlung ohne geeignete Garantien zu. Das ist ein Compliance-Defekt und zugleich ein Haftungsrisiko für den Verantwortlichen (Art. 28 Abs. 3, 10, Art. 44 ff. DSGVO).",
    suggestion: "Auftragsverarbeitungsvertrag nach Art. 28 Abs. 3 DSGVO abschließen, Unterauftragsverarbeiter nur mit Zustimmung einsetzen, Weisungen zu Löschung und Berichtigung verbindlich regeln und Drittlandtransfers an Angemessenheitsbeschluss oder Standardvertragsklauseln knüpfen.",
  },
  // 44. Sachverständigenverfahren als Zugangsschranke zum Rechtsweg
  {
    type: "mandatory_expert_determination",
    title: "Sachverständigenverfahren als Voraussetzung für den Rechtsweg",
    tags: ["dispute-resolution", "expert-determination", "court-access"],
    patterns: [
      /(?:sachverständigenverfahren|gutachterliches?\s+verfahren)[\s\S]{0,700}(?:kosten[^.!?;:\n]{0,50}verfahren|verfahrenskosten)[\s\S]{0,160}(?:kunden|besteller)[\s\S]{0,100}(?:vorzustrecken|vorauszuzahlen)[\s\S]{0,500}(?:rechtsweg|gerichtlichen\s+rechtsweg|klage)[\s\S]{0,100}(?:erst\s+nach|erst\s+wenn|nach\s+abschluss)/i,
    ],
    collect(sentences, _full, extra = null) {
      const hits = [];
      const anchored = new Set();
      const anchorRe = /sachverst(?:ä|ae)ndig|gutachter|verfahrenskosten|rechtsweg|vorauszuzahlen|vorzustrecken/i;
      for (let i = 0; i < sentences.length; i++) {
        // end = i ist wichtig: eine einzeln eingefügte Klausel besteht aus genau
        // einem Satz und darf nicht durch das Fenster fallen.
        for (let end = i; end < Math.min(i + 4, sentences.length); end++) {
          const window = sentences.slice(i, end + 1).map((sentence) => sentenceMatchText(sentence, extra)).join(" ");
          if (!this.patterns.some((p) => p.test(window))) continue;
          // Der Treffer muss auf dem Satz mit dem Sachverständigen-/Kostenbezug liegen, nicht auf
          // dem davor liegenden Satz, sonst wandert die Fundstelle in eine harmlose Klausel.
          let anchor = end;
          for (let k = end; k >= i; k--) {
            if (anchorRe.test(sentenceMatchText(sentences[k], extra))) { anchor = k; break; }
          }
          if (!anchored.has(anchor)) {
            anchored.add(anchor);
            hits.push({ i: anchor, severity: "mittel" });
          }
          break;
        }
      }
      return hits;
    },
    severity: "mittel",
    why: "Der Vertrag koppelt den Zugang zu staatlichen Gerichten an ein vorheriges Sachverständigenverfahren und legt dessen Vorfinanzierung dem Kunden auf. Ein gestuftes Verfahren ist nicht automatisch unzulässig, sollte aber hinsichtlich Kosten, Fristen, Auswahl und Eilrechtsschutz geprüft werden.",
    suggestion: "Begrenzen Sie das Verfahren auf klar definierte technische Fragen, teilen Sie die Kosten angemessen und erhalten Sie den Zugang zu Gerichten für Eilmaßnahmen sowie bei Verzögerung oder Verfahrensstillstand.",
  },
  // 45. Verfall von Service-Gutschriften wegen verspaeteter Sicherheitsupdates
  {
    type: "service_credit_forfeiture",
    title: "Verfall von Service-Gutschriften wegen Update-Frist",
    tags: ["service-level", "service-credit", "security-update", "customer-duty"],
    patterns: [
      /(?:kritisch\w*[^.!?;:\n]{0,35}aktualisier\w*|aktualisier\w*[^.!?;:\n]{0,45}kritisch\w*|sicherheitspatch\w*|security\s+patch\w*)[^.!?;:\n]{0,160}(?:entfällt|verfällt|erlischt|verliert)[^.!?;:\n]{0,90}(?:anspruch|gutschrift\w*|service[\s-]?credit\w*)/i,
      /(?:gutschrift\w*|service[\s-]?credit\w*)[^.!?;:\n]{0,100}(?:entfällt|verfällt|erlischt)[^.!?;:\n]{0,100}(?:aktualisier\w*|sicherheitspatch\w*|security\s+patch\w*)/i,
      /(?:delay\s+credit|service\s+credit)[^.!?;:\n]{0,180}?(?:sole\s+(?:compensation|remedy)|capped\s+at|no\s+other\s+claim)/i,
    ],
    severity: "mittel",
    why: "Service-Gutschriften können bei versäumten Sicherheitsupdate-Fristen entfallen, auch wenn sie andere Leistungsausfälle betreffen. Prüfen Sie Frist, Verantwortlichkeit, Abhängigkeiten und ob bereits verdiente Gutschriften betroffen sind.",
    suggestion: "Legen Sie Update-Fristen nach Kritikalität fest, berücksichtigen Sie vom Anbieter oder Dritten verursachte Verzögerungen und gewähren Sie eine angemessene Nachfrist, bevor Gutschriften verfallen.",
  },
  // 46. Pauschale Zahlung bei vorzeitiger Vertragsbeendigung
  {
    type: "early_termination_charge",
    title: "Pauschale Zahlung bei vorzeitiger Beendigung",
    tags: ["termination", "lump-sum", "mitigation", "bgb-307"],
    patterns: [
      /(?:vorzeitig\w*[^.!?;:\n]{0,55}(?:beendigung|auflösung|kündigung)|(?:beendigung|auflösung|kündigung)[^.!?;:\n]{0,55}vorzeitig\w*)[^.!?;:\n]{0,170}(?:pauschal\w*[^.!?;:\n]{0,45}(?:abstandszahl\w*|beendigungsentgelt|storno\w*gebühr)|(?:abstandszahl\w*|beendigungsentgelt|storno\w*gebühr)[^.!?;:\n]{0,80}pauschal\w*)/i,
      /(?:change\s+of\s+control)[^.!?;:\n]{0,180}?(?:terminate|early\s+termination\s+fee|remainder)/i,
    ],
    severity: "mittel",
    why: "Bei vorzeitiger Beendigung wird eine pauschale Zahlung verlangt. Prüfen Sie, ob sie unabhängig von Kündigungsgrund, ersparten Aufwendungen und tatsächlichem Schaden anfällt oder eine Doppelkompensation ermöglicht; die Wirksamkeit ist kontextabhängig.",
    suggestion: "Begrenzen Sie die Zahlung auf einen nachvollziehbaren, nicht doppelt ersatzfähigen Betrag und ermöglichen Sie den Nachweis geringeren oder fehlenden Schadens, soweit anwendbar.",
  },
  // 47. Abschaltung eines Systems wegen fehlender Wartungsvereinbarung
  {
    type: "maintenance_conditional_shutdown",
    title: "Abschaltung bei fehlendem Wartungsvertrag",
    tags: ["service-continuity", "maintenance", "shutdown", "termination"],
    patterns: [
      /(?:anlage|system|software|dienst|zugang|betrieb)[^.!?;:\n]{0,150}(?:ab(?:zu)?schalt\w*|stillleg\w*|außer\s+betrieb\s+setz\w*)[^.!?;:\n]{0,100}(?:wenn|sofern|falls|mangels)[^.!?;:\n]{0,80}(?:wartungsvertrag\w*|wartungsvereinbarung\w*|maintenance\s+agreement)/i,
      /(?:wartungsvertrag\w*|wartungsvereinbarung\w*|maintenance\s+agreement)[^.!?;:\n]{0,130}(?:ab(?:zu)?schalt\w*|stillleg\w*|außer\s+betrieb\s+setz\w*)/i,
    ],
    severity: "mittel",
    why: "Der Anbieter kann ein System oder eine Anlage abschalten, wenn kein Wartungsvertrag besteht. Prüfen Sie, ob Wartung wirklich Voraussetzung für einen sicheren Betrieb ist und ob die Abschaltung verhältnismäßig, angekündigt und mit Datenzugriff oder Übergangshilfe verbunden ist.",
    suggestion: "Vereinbaren Sie eine angemessene Vorankündigung und Nachfrist, klare Sicherheitsgründe für eine Abschaltung sowie einen sicheren Datenexport und eine Übergangslösung.",
  },
  // 48. Vertragsuebernahme auf einen Dritten ohne Zustimmung und ohne Loesungsrecht
  {
    type: "contract_transfer_without_consent",
    title: "Vertragsübernahme ohne Zustimmung und ohne Lösungsrecht",
    tags: ["bgb-309-nr-10", "vertragsuebernahme", "vertragsuebertragung", "zustimmung", "kuendigungsrecht"],
    patterns: [
      /(?:s(?:ä|ae)mtliche[nm]?\s+rechte[n]?\s+und\s+pflichten|vertrag\s+mit\s+s(?:ä|ae)mtlichen\s+rechten\s+und\s+pflichten)[^.!?;:\n]{0,180}?(?:ohne\s+(?:die\s+)?zustimmung)[^.!?;:\n]{0,160}?(?:auf|an)\s+(?:ein\s+)?(?:beliebiges|drittes|anderen)\s+[^.!?;:\n]{0,100}?(?:übertragen|abzutreten)/i,
      /(?:übertragung|übernahme)\s+(?:s(?:ä|ae)mtlicher\s+rechte\s+und\s+pflichten|des\s+vertrags)[^.!?;:\n]{0,180}?ohne\s+(?:die\s+)?zustimmung[^.!?;:\n]{0,160}?(?:ohne|und\s+ohne)\s+(?:ein\s+)?(?:kündigungs|rücktritts|widerspruchs)recht/i,
      /(?:ohne\s+(?:die\s+)?zustimmung\s+des\s+(?:kunden|vertragspartners|teilnehmers))[^.!?;:\n]{0,180}?(?:auf\s+(?:ein\s+)?beliebiges|auf\s+einen\s+dritten)[^.!?;:\n]{0,120}?(?:übertragen|übergehen\s+zu\s+lassen)/i,
      // Generalform: der ganze Vertrag geht samt Rechten und Pflichten auf einen
      // anderen Rechtsträger über, und die Zustimmung fehlt — unabhängig davon,
      // ob die Klausel „sämtliche“, „alle“ oder „samt“ verwendet und ob der
      // Zustimmungsmangel vor oder nach dem Übertragungsverb steht.
      /(?:vertrag|vertragsverhältnis)[^.!?;:\n]{0,140}?(?:samt|mit|einschließlich)\s+(?:aller|sämtlicher)[^.!?;:\n]{0,60}?rechte[n]?\s+und\s+pflichten[^.!?;:\n]{0,200}?(?:auf\s+(?:eine|einen|ein)\s+(?:andere|anderen|anderes|dritten|drittes|beliebige)\s+[^.!?;:\n]{0,50}?)?(?:übertragen|abtreten|übergehen)[^.!?;:\n]{0,180}?(?:ohne\s+dass[^.!?;:\n]{0,60}?zustimm|ohne\s+(?:die\s+|vorherige\s+)?zustimmung)/i,
      /(?:ohne\s+dass[^.!?;:\n]{0,60}?zustimm|ohne\s+(?:die\s+|vorherige\s+)?zustimmung)[^.!?;:\n]{0,180}?(?:auf\s+(?:eine|einen|ein)\s+(?:andere|anderen|anderes|dritten|drittes|beliebige)\s+[^.!?;:\n]{0,50}?)[^.!?;:\n]{0,100}?(?:übertragen|abtreten|übergehen)/i,
    ],
    severity: "hoch",
    why: "Die Klausel erlaubt die Übernahme des gesamten Vertrags durch einen nicht benannten Dritten, ohne Zustimmung und ohne Kündigungs- oder Rücktrittsrecht. § 309 Nr. 10 BGB schützt die Dispositionsfreiheit über den Vertragspartner; im B2B ist die Bestimmung über § 307 BGB zu prüfen.",
    suggestion: "Vertragsübernahme nur mit vorheriger ausdrücklicher Zustimmung des Kunden und mit einem außerordentlichen Lösungsrecht, wenn der Übernehmer nicht benannt oder nicht gleichwertig ist.",
  },
  // 49. Entgelt fuer eine gesetzlich geschuldete Herausgabe oder Freigabe
  {
    type: "handover_fee",
    title: "Entgelt für gesetzlich geschuldete Herausgabe oder Freigabe",
    tags: ["bgb-307", "herausgabe", "freigabe", "quellcode", "authinfo"],
    patterns: [
      /(?:herausgabe|freigabe|übertragung)[^.!?;:\n]{0,180}?(?:nur\s+gegen\s+(?:eine\s+)?(?:zusätzliche\s+)?(?:zahlung|ablöse)|(?:freigabe|ablöse|übertragungs)gebühr|ablösesumme)/i,
      /(?:gesetzlich\s+geschuldete[nr]?\s+(?:herausgabe|freigabe|übertragung))[^.!?;:\n]{0,180}?(?:gebühr|entgelt|zahlung|ablöse)/i,
      /(?:quellcode|source\s*code|administratorrechte|authinfo)[^.!?;:\n]{0,180}?(?:nur\s+gegen|erst\s+nach)\s+(?:eine\s+)?(?:zusätzliche\s+)?(?:zahlung|ablöse|gebühr)/i,
      // Generalform: jede geschuldete Übergabe (Konten, Zugangsdaten, Code,
      // Domain) wird an ein separates Entgelt gekoppelt; Wortstellung und
      // Bezeichnung des Entgelts sind austauschbar.
      /(?:übergabe|aushändigung|herausgabe|freigabe|übertragung|bereitstellung)[^.!?;:\n]{0,180}?(?:administrator\w*|admin\w*|konten|zugangsdaten|quellcode|source\s*code|authinfo|domain)[^.!?;:\n]{0,180}?(?:nur\s+gegen|verlangt|erhebt|erst\s+nach|abhängig\s+von)[^.!?;:\n]{0,100}?(?:zahlung|ablöse|gebühr|entgelt|vergütung|gegenleistung)/i,
      /(?:quellcode|source\s*code|administrator\w*|admin\w*|authinfo|zugangsdaten|konten)[^.!?;:\n]{0,140}?(?:nur\s+gegen|erst\s+nach|verlangt|erhebt)[^.!?;:\n]{0,100}?(?:zusätzliche\s+)?(?:zahlung|ablöse|gebühr|entgelt|vergütung|gegenleistung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel macht die gesetzlich geschuldete Herausgabe oder Freigabe von Quellcode, Domaindaten, Konten oder Administratorrechten von einem zusätzlichen Entgelt abhängig. Das koppelt die Erfüllung einer Nebenpflicht an ein Prestigeentgelt und kann den Vertragszweck gefährden (§ 307 Abs. 1, Abs. 2 Nr. 1 BGB; bei Geschäftsbesorgung §§ 667, 675 BGB).",
    suggestion: "Herausgabe und Freigabe ohne zusätzliches Entgelt, mit klaren Fristen, vollständigen Administratorrechten und einem nachvollziehbaren Übergabeprotokoll regeln.",
  },
  // 50. Widerrufsrecht durch Pauschalen oder Zusatzbedingungen entwertet
  {
    type: "withdrawal_restriction",
    title: "Widerrufsrecht durch Pauschalen oder Zusatzbedingungen entwertet",
    tags: ["bgb-355", "bgb-357", "bgb-361", "widerruf", "verbraucher"],
    patterns: [
      /(?:widerruf|widerrufsrecht)[^.!?;:\n]{0,180}?(?:pauschal|abzug|einbehalt|nicht\s+erstattet|originalverpackung|nur\s+bei\s+unbesch(?:ä|ae)digter)/i,
      /(?:bei|im\s+falle\s+des)\s+widerruf[^.!?;:\n]{0,160}?(?:abzug|gebühr|einbehalt|nicht\s+erstattet|storno)/i,
      // Rücktritt ist die gesetzliche Schwester des Widerrufs; die Entwertung
      // durch Quote, Pauschale oder Einbehalt ist derselbe Tatbestand.
      /(?:widerruf|widerrufsrecht|rücktritt|rücktrittsrecht)[^.!?;:\n]{0,200}?(?:pauschal|prozent|abzug|einbehalt|nicht\s+erstattet|originalverpackung|bearbeitungspauschale|storno|wiedereinlagerung)/i,
      // Generalform: Widerruf pauschal ausschließen oder erst nach Ablauf der
      // gesetzlichen Frist erlöschen lassen.
      /(?:widerruf(?:srecht)?)[^.!?;:\n]{0,180}?(?:generell|pauschal|ausnahmslos|unabhängig\s+davon)[^.!?;:\n]{0,140}?(?:ausgeschlossen|nicht\s+besteht|erlischt|entfällt)/i,
      /(?:widerruf(?:srecht)?)[^.!?;:\n]{0,160}?verzicht[^.!?;:\n]{0,160}?(?:rabatt|sofort|bestell|gegenleistung|preisnachlass)/i,
      /(?:widerrufsfrist)[^.!?;:\n]{0,120}?(?:sieben|7)[^.!?;:\n]{0,50}?(?:tage|werktage)/i,
      /(?:widerruf)[^.!?;:\n]{0,160}?(?:ausschließlich|nur)[^.!?;:\n]{0,90}?(?:telefon|post|schriftlich)/i,
      /(?:widerruf)[^.!?;:\n]{0,160}?(?:wertersatz|pauschale)[^.!?;:\n]{0,180}?(?:ohne|unabhängig)[^.!?;:\n]{0,90}?(?:abnutzung|vorteil|tatsächlich)/i,
      /(?:widerruf(?:srecht)?)[^.!?;:\n]{0,160}?erlischt[^.!?;:\n]{0,100}?(?:übergabe|versand|abruf|download|anmeldung)/i,
      /(?:widerruf(?:srecht)?)[^.!?;:\n]{0,120}?erlischt[^.!?;:\n]{0,140}?(?:nicht\s+innerhalb|nicht\s+binnen|zurücksendet)/i,
      /(?:widerruf(?:srecht)?)[^.!?;:\n]{0,140}?erlischt[^.!?;:\n]{0,120}?vollst(?:ä|ae)ndig(?:en|er)?\s+erbringung[^.!?;:\n]{0,120}?ohne\s+(?:dass\s+es\s+)?(?:einer\s+)?(?:gesonderten\s+)?belehrung/i,
      /verzichtet[^.!?;:\n]{0,100}?auf\s+(?:sein\s+)?widerrufsrecht[^.!?;:\n]{0,160}?(?:rabatt|sofort|gegenleistung|preisnachlass)/i,
      /(?:rabatt|sofortrabatt|preisnachlass)[^.!?;:\n]{0,180}?verzichtet[^.!?;:\n]{0,100}?auf\s+(?:sein\s+)?widerrufsrecht/i,
    ],
    severity: "hoch",
    why: "Die Klausel verknüpft den gesetzlichen Verbraucherwiderruf mit einer Pauschale, einem Abzug oder einer zusätzlichen Rückgabebedingung. §§ 355, 357, 361 BGB lassen den Widerruf grundsätzlich ohne solche Hürden zu; eine formularmäßige Entwertung ist unwirksam.",
    suggestion: "Widerruf ohne Bearbeitungs-, Storno- oder Wiedereinlagerungspauschale ermöglichen und nur die gesetzlich zulässigen Rücksendekosten regeln.",
  },
  // 51. Bedingungslose Endrenovierung des Mieters
  {
    type: "renovation_obligation",
    title: "Bedingungslose Endrenovierung des Mieters",
    tags: ["bgb-307", "mietrecht", "endrenovierung", "schoenheitsreparaturen"],
    patterns: [
      /(?:unabhängig\s+vom\s+(?:grad\s+der\s+abnutzung|tatsächlichen\s+renovierungsbedarf)|s(?:ä|ae)mtliche\s+mietr(?:ä|ae)ume)[^.!?;:\n]{0,200}?(?:neu\s+streichen|tapezieren|renovier|bodenbel(?:ä|ae)ge|fensterrahmen)[^.!?;:\n]{0,140}?(?:erneuern|streichen|tapezieren)/i,
      /(?:mieter|pächter)[^.!?;:\n]{0,120}?(?:verpflichtet)[^.!?;:\n]{0,140}?(?:unabhängig|s(?:ä|ae)mtliche)[^.!?;:\n]{0,120}?(?:renovier|streichen|tapezieren)/i,
      // Generalform: keine feste Wendung „Grad der Abnutzung“ nötig; jeder
      // Zustands-/Bedarfsbezug nach „unabhängig/egal/ohne Rücksicht“ genügt.
      /(?:mieter|pächter)[^.!?;:\n]{0,160}?(?:unabhängig|egal\s+wie|ohne\s+rücksicht)[^.!?;:\n]{0,120}?(?:zustand|abnutzung|renovierungsbedarf|nutzung)[^.!?;:\n]{0,160}?(?:renovier|streich|tapezier|erneuer)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlangt eine vollständige Endrenovierung unabhängig vom Zustand bei Mietbeginn und vom tatsächlichen Renovierungsbedarf. Die BGH-Rechtsprechung zu Schönheitsreparaturen und § 307 BGB verlangt eine Abwälzung nur nach wirksamem Renovierungsplan; die bedingungslose Variante ist unwirksam.",
    suggestion: "Renovierungspflicht auf den tatsächlichen Bedarf und den Zustand bei Übergabe begrenzen; Fachbetriebszwang und pauschale Vollerneuerung streichen.",
  },
  // 52. Nutzungsverbot fuer nahe Angehoerige
  {
    type: "third_party_use_ban",
    title: "Unangemessenes Nutzungsverbot für nahe Angehörige",
    tags: ["bgb-307", "leasing", "fahrzeug", "familienangehoerige"],
    patterns: [
      /(?:leasingfahrzeug|fahrzeug)[^.!?;:\n]{0,120}?(?:durch\s+)?(?:ehegatten|lebenspartner|familienangeh(?:ö|oe)rige)[^.!?;:\n]{0,100}?(?:führen|nutzen|überlassen)/i,
      /(?:ehegatten|lebenspartner|familienangeh(?:ö|oe)rige)[^.!?;:\n]{0,120}?(?:leasingfahrzeug|fahrzeug)[^.!?;:\n]{0,100}?(?:untersagt|verboten|nicht\s+gestattet)/i,
      // Generalform: Ehefrau/Ehemann/Angehörige und „fahren/steuern/benutzen“
      // sind Synonyme; der Tatbestand ist das Verbot der nahen Angehörigennutzung.
      /(?:leasingfahrzeug|fahrzeug)[^.!?;:\n]{0,160}?(?:durch\s+)?(?:ehefrau|ehemann|ehegatten|lebenspartner|partner|familienangeh(?:ö|oe)rige|angeh(?:ö|oe)rige)[^.!?;:\n]{0,120}?(?:fahren|gefahren|steuern|gesteuert|nutzen|benutzen|überlassen|untersagt|verboten|nicht\s+gestattet)/i,
      /(?:fahrten|nutzung|überlassung)\s+durch\s+(?:den\s+|dem\s+|der\s+|die\s+)?(?:ehefrau|ehemann|ehegatten|lebenspartner|familienangeh(?:ö|oe)rige|angeh(?:ö|oe)rige)[^.!?;:\n]{0,120}?(?:untersagt|verboten|nicht\s+gestattet)/i,
    ],
    severity(s) {
      // Zustimmung des Leasingnehmers ist das zulässige Schutzmodell.
      if (/(?:mit|nach)\s+(?:vorheriger\s+)?zustimmung|zustimmung\s+des\s+leasingnehmers/i.test(s)) return null;
      return "hoch";
    },
    why: "Die Klausel verbietet die Nutzung durch Ehegatten, Lebenspartner oder volljährige Familienangehörige und sanktioniert jede Fahrt mit einer hohen Gebühr. Ein solches Verbot ist für den vertragsgemäßen Gebrauch unangemessen und benachteiligt den Leasingnehmer ohne sachlichen Grund (§ 307 Abs. 1, Abs. 2 Nr. 2 BGB).",
    suggestion: "Nutzung durch nahe Angehörige bei Zustimmung des Leasingnehmers zulassen; verbleibende Risiken über die Versicherung und eine verhältnismäßige Missbrauchsklausel regeln.",
  },
  // 53. Verzichts- oder Praeklusionsfiktion aus Untaetigkeit
  {
    type: "waiver_fiction",
    title: "Verzichts- oder Präklusionsfiktion aus Untätigkeit",
    tags: ["bgb-307", "verzicht", "praeklusion", "untaetigkeit"],
    patterns: [
      /(?:verzichtet|nicht\s+geltend\s+macht|nicht\s+rügt)[^.!?;:\n]{0,180}?(?:gilt|gilt\s+als|gilt\s+damit)[^.!?;:\n]{0,100}?(?:endgültig|unwiderruflich)?\s*(?:rechts)?verzicht/i,
      /(?:nicht\s+geltend\s+gemacht|nicht\s+gerügt|untätig)[^.!?;:\n]{0,120}?(?:als|gilt)[^.!?;:\n]{0,80}?(?:endgültiger\s+)?(?:rechts)?verzicht/i,
      // Generalform: Fristversäumnis führt zum endgültigen Rechtsverlust; das
      // Wort „Verzicht“ ist nicht erforderlich, die Unwiderruflichkeit genügt.
      /(?:versäumt|nicht\s+wahrnimmt|nicht\s+geltend\s+macht|nicht\s+rügt|untätig)[^.!?;:\n]{0,160}?(?:verliert|erlöschen|verwirkt|gilt\s+als)[^.!?;:\n]{0,140}?(?:unwiderruflich|endgültig|s(?:ä|ae)mtliche\s+(?:rechte|ansprüche)|alle\s+(?:rechte|ansprüche)|rechtsverzicht)/i,
    ],
    severity: "hoch",
    why: "Aus dem einmaligen Nichtgeltendmachen eines Rechts soll ein endgültiger Rechtsverzicht für alle künftigen Fälle folgen. Eine solche Präklusions- und Verzichtsfiktion ist überraschend und benachteiligt den Kunden unangemessen (§ 307 Abs. 1 BGB); ein konkludenter Verzicht darf nicht formularmäßig unterstellt werden.",
    suggestion: "Keine Verzichts- oder Präklusionsfiktion aus Untätigkeit; einzelne Fristen und Rechte nur mit klarer gesetzlicher Grundlage und beiderseitiger Geltung regeln.",
  },
  // 54. Entschaedigungsloser Eigentumsverlust an zurueckgelassenen Sachen
  {
    type: "abandoned_property_forfeiture",
    title: "Entschädigungsloser Eigentumsverlust an zurückgelassenen Sachen",
    tags: ["bgb-138", "bgb-307", "eigentum", "verfall"],
    patterns: [
      /(?:zur(?:ü|ue)ckgelassen|zur(?:ü|ue)ckl(?:ä|ae)sst|zur(?:ü|ue)ckbleiben|zur(?:ü|ue)ck)[^.!?;:\n]{0,240}?(?:gegenst(?:ä|ae)nde|sachen)[^.!?;:\n]{0,180}?(?:sofort|entsch(?:ä|ae)digungslos)[^.!?;:\n]{0,140}?(?:eigentum|verwerten|vernichten)/i,
      /(?:gegenst(?:ä|ae)nde|sachen)[^.!?;:\n]{0,160}?(?:sofort|entsch(?:ä|ae)digungslos)[^.!?;:\n]{0,120}?in\s+das\s+(?:alleinige\s+)?eigentum[^.!?;:\n]{0,100}?(?:verwerten|vernichten|behalten)/i,
      // Generalform: „zurückgeblieben“, „ohne Ausgleich“ und „Einrichtungsstücke“
      // sind Synonyme des Verfalls; entscheidend ist Eigentum/Verwertung ohne Ausgleich.
      /(?:zur(?:ü|ue)ckgelassen|zur(?:ü|ue)ckgeblieben|zur(?:ü|ue)ckbleiben|zur(?:ü|ue)ck)[^.!?;:\n]{0,240}?(?:gegenst(?:ä|ae)nde|sachen|einrichtungsst(?:ü|ue)cke|inventar)[^.!?;:\n]{0,180}?(?:sofort|entsch(?:ä|ae)digungslos|ohne\s+(?:ausgleich|entsch(?:ä|ae)digung))[^.!?;:\n]{0,140}?(?:eigentum|verwerten|vernichten|behalten)/i,
    ],
    severity: "hoch",
    why: "Zurückgelassene Gegenstände sollen sofort und entschädigungslos in das Eigentum des Verwenders übergehen, verbunden mit freiem Verwerten oder Vernichten. Das ist eine sittenwidrige Verfallklausel und greift unverhältnismäßig in Eigentum und Persönlichkeitsrechte ein (§ 138, § 307 BGB).",
    suggestion: "Fundsachen nur nach Ankündigung, angemessener Aufbewahrungsfrist und Kostenerstattung verwerten; Eigentum und Datenträger der Mitglieder respektieren.",
  },
  // 55. Erfolgsabhaengige Verguetung ohne Kausalitaet
  {
    type: "success_fee_without_causation",
    title: "Erfolgsvergütung ohne Kausalitätsbezug",
    tags: ["bgb-307", "erfolgshonorar", "provision", "kausalitaet"],
    patterns: [
      /(?:gleich\s+aus\s+welchem\s+grund|ohne\s+(?:jeden\s+)?zusammenhang)[^.!?;:\n]{0,220}?(?:erfolgsprovision|erfolgshonorar|gewinnbeteiligung)/i,
      /(?:erfolgsprovision|erfolgshonorar|gewinnbeteiligung)[^.!?;:\n]{0,160}?(?:gleich\s+aus\s+welchem\s+grund|ohne\s+zusammenhang|unabh(?:ä|ae)ngig\s+von\s+(?:einem\s+)?(?:urs(?:ä|ae)chlichen|kausalen)\s+beitrag)/i,
      /(?:umsatz|gewinn|ebitda|mehrgewinn)[^.!?;:\n]{0,180}?(?:erfolgsprovision|erfolgshonorar|gewinnbeteiligung)[^.!?;:\n]{0,160}?(?:unabhängig|ohne\s+zusammenhang|gleich\s+aus\s+welchem\s+grund)/i,
      /(?:erfolgsunabhängig|unabhängig\s+von\s+(?:einer\s+)?(?:einstellung|vermittlung))[^.!?;:\n]{0,140}?(?:profil|bewerber|prüfgebühr|gebühr)/i,
      /(?:unverlangt|ohne\s+auftrag)[^.!?;:\n]{0,140}?(?:profil|bewerber)[^.!?;:\n]{0,100}?(?:gebühr|honorar)/i,
      // Generalform: Provision ohne Kausalbezug; „auch dann, wenn nicht auf
      // seine Tätigkeit zurückgeht“ ist dieselbe Aussage wie „ohne Zusammenhang“.
      /(?:provision|erfolgsprovision|erfolgshonorar|gewinnbeteiligung|beteiligung)[^.!?;:\n]{0,180}?(?:auch\s+dann|unabhängig\s+davon|ohne\s+zusammenhang)[^.!?;:\n]{0,180}?(?:nicht\s+auf\s+(?:seine|ihre|die)\s+tätigkeit|nicht\s+vermittelt|nicht\s+verursacht|gleich\s+aus\s+welchem\s+grund|ohne\s+ursächlichen)/i,
    ],
    severity: "hoch",
    why: "Die Vergütung knüpft an Umsatz, Gewinn oder ein zugesandtes Profil an, ohne dass ein ursächlicher Beitrag des Verwenders festgestellt wird. Das durchbricht das Äquivalenzprinzip und ist bei Makler- und Beratungsverträgen an § 652 BGB sowie § 307 BGB zu messen.",
    suggestion: "Erfolgsvergütung nur für nachweislich vermittelte oder verursachte Erfolge und mit einer klaren, nachvollziehbaren Berechnungsgrundlage vereinbaren.",
  },
  // 56. Preisparitaet ueber alle Vertriebskanaele
  {
    type: "price_parity",
    title: "Preisparität über alle Vertriebskanäle",
    tags: ["art-101-aeuv", "gwb", "bestpreisklausel", "plattform"],
    patterns: [
      /(?:untersagt|verboten|nicht\s+gestattet)[^.!?;:\n]{0,180}?(?:günstiger|niedriger|besser)[^.!?;:\n]{0,140}?(?:preis|versandkonditionen)[^.!?;:\n]{0,200}?(?:anderen|eigenen|weiteren|marktplatz|plattform|shop|kanal|ladengesch(?:ä|ae)ft)/i,
      /(?:untersagt|verboten|nicht\s+gestattet)[^.!?;:\n]{0,180}?(?:plattform|shop|kanal|marktplatz|ladengesch(?:ä|ae)ft)[^.!?;:\n]{0,180}?(?:günstiger|niedriger|besser)[^.!?;:\n]{0,100}?(?:preis|versandkonditionen)/i,
      /(?:bestpreis|preisparität)[^.!?;:\n]{0,160}?(?:günstiger|niedriger|gleich|nicht\s+unterbieten)/i,
      // Generalform: Preisgleichstand kann als Pflicht („verpflichtet sich“)
      // statt als Verbot formuliert sein; Kanäle und Preisrichtung bleiben austauschbar.
      /(?:verpflichtet\s+sich|darf\s+nicht|darf\s+keine|wird\s+verpflichtet)[^.!?;:\n]{0,180}?(?:eigenen?\s+(?:webshop|online-?shop|shop|ladengeschäft)|anderen?\s+(?:plattform|marktplatz|kanal)|marktplatz)[^.!?;:\n]{0,180}?(?:keine\s+(?:niedrigeren|günstigeren|besseren)\s+preise|nicht\s+(?:günstiger|niedriger|besser)\s+anbieten|preisgleichheit|preisparität)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verpflichtet den Händler zu einem Preisgleichstand über eigene Shops, Ladengeschäfte und andere Plattformen und erlaubt dem Plattformbetreiber sogar einen einseitigen Preiseingriff. Weite Bestpreisklauseln können den Wettbewerb beschränken (Art. 101 AEUV, § 1 GWB) und sind zudem intransparent (§ 307 BGB).",
    suggestion: "Preisparität streichen; zulässige Preisempfehlungen und einseitige Preiseingriffe allenfalls nach transparenten, kartellrechtlich geprüften Regeln vorsehen.",
  },
  // 57. Langfristige Alleinbindung fuer kuenftige Standorte
  {
    type: "exclusive_dealing",
    title: "Langfristige Alleinbindung für künftige Standorte",
    tags: ["bgb-138", "bgb-307", "alleinbezug", "knebelung"],
    patterns: [
      /(?:verpflichtet\s+sich|verpflichtet)[^.!?;:\n]{0,180}?(?:s(?:ä|ae)mtliche|alle)[^.!?;:\n]{0,120}?(?:k(?:ü|ue)nftigen|zuk(?:ü|ue)nftigen)[^.!?;:\n]{0,260}?(?:ausschließlich|allein)[^.!?;:\n]{0,180}?(?:beziehen|beauftragen|nutzen|(?:be)?wachen)/i,
      /(?:alleinbezug|exklusiv|ausschließlich)[^.!?;:\n]{0,140}?(?:k(?:ü|ue)nftigen|s(?:ä|ae)mtlichen)[^.!?;:\n]{0,140}?(?:standorte|betriebsst(?:ä|ae)tten|gesellschaften)/i,
      // Generalform: Ausschließlichkeitsbindung des Kunden, auch ohne das Wort
      // „verpflichtet“ und mit „Filialen“ statt „Standorte“.
      /(?:kunde|auftraggeber|abnehmer)[^.!?;:\n]{0,140}?(?:bezieht|kauft|nutzt|beauftragt)[^.!?;:\n]{0,120}?(?:ausschließlich|nur|exklusiv)[^.!?;:\n]{0,100}?(?:von\s+uns|beim\s+anbieter|von\s+dem\s+anbieter|bei\s+dem\s+anbieter)[^.!?;:\n]{0,180}?(?:später|künftig|neu)[^.!?;:\n]{0,100}?(?:filialen|standorte|betriebsst(?:ä|ae)tten|gesellschaften)/i,
      /(?:kunde|auftraggeber|abnehmer)[^.!?;:\n]{0,140}?(?:bezieht|kauft|nutzt|beauftragt)[^.!?;:\n]{0,120}?(?:ausschließlich|nur|exklusiv)[^.!?;:\n]{0,100}?(?:von\s+uns|beim\s+anbieter|von\s+dem\s+anbieter|bei\s+dem\s+anbieter)/i,
    ],
    severity: "hoch",
    why: "Die Klausel bindet sämtliche künftigen Standorte, Betriebsstätten oder Gesellschaften für einen langen Zeitraum ausschließlich an den Verwender. Eine solche Knebelung ohne angemessene Gegenleistung, Austrittsrecht oder Begrenzung ist nach § 138 und § 307 BGB unwirksam.",
    suggestion: "Alleinbindung auf konkret benannte Standorte und eine angemessene Laufzeit begrenzen; Öffnungsklauseln, Preisreview und Ausstiegsrecht vereinbaren.",
  },
  // 58. Formularmaessiges Pfandrecht an nicht uebergebenen Sachen
  {
    type: "landlord_lien",
    title: "Formularmäßiges Pfandrecht an nicht übergebenen Sachen",
    tags: ["bgb-307", "bgb-647", "pfandrecht", "selbsthilfe"],
    patterns: [
      /(?:pfand|verwertungs)recht[^.!?;:\n]{0,200}?(?:s(?:ä|ae)mtlichen|allen)[^.!?;:\n]{0,140}?(?:einrichtungsgegenst(?:ä|ae)nden|inventar|warenvorr(?:ä|ae)ten|fahrzeugen)[^.!?;:\n]{0,180}?(?:ohne\s+gerichtlichen\s+titel|jederzeit|eigentum\s+dritter|dritteigentum)/i,
      /(?:pfandrecht|zurückbehaltungsrecht)[^.!?;:\n]{0,160}?(?:auch\s+soweit\s+(?:diese\s+)?im\s+eigentum\s+dritter|ohne\s+gerichtlichen\s+titel|jederzeit\s+abtransportieren)[^.!?;:\n]{0,140}?(?:verwerten|versteigern|abtransportieren)/i,
      // Generalform: Sicherungsrecht/Befriedigung am gesamten Inventar, auch
      // an Dritteigentum; „Pfandrecht“ und „verwerten“ sind nicht zwingend.
      /(?:(?:pfand|verwertungs|sicherungs)recht|befriedigen)[^.!?;:\n]{0,180}?(?:s(?:ä|ae)mtlichen|gesamten|allen)[^.!?;:\n]{0,120}?(?:einrichtungsgegenst(?:ä|ae)nde|inventar|warenvorr(?:ä|ae)te|fahrzeuge)[^.!?;:\n]{0,200}?(?:dritteigentum|einem\s+dritten|ohne\s+gerichtlichen\s+titel|jederzeit)/i,
      /(?:s(?:ä|ae)mtlichen|gesamten|allen)[^.!?;:\n]{0,120}?(?:einrichtungsgegenst(?:ä|ae)nde|inventar|warenvorr(?:ä|ae)te|fahrzeuge)[^.!?;:\n]{0,200}?(?:(?:pfand|verwertungs|sicherungs)recht|befriedigen)[^.!?;:\n]{0,160}?(?:dritteigentum|einem\s+dritten|ohne\s+gerichtlichen\s+titel|jederzeit)/i,
    ],
    severity: "hoch",
    why: "Die Klausel begründet ein formularmäßiges Pfand- und Verwertungsrecht an Inventar, das nicht in den Besitz des Verwenders gelangt ist, einschließlich Dritteigentum, und erlaubt Selbsthilfe ohne gerichtlichen Titel. Das überschreitet die gesetzlichen Grenzen des § 647 BGB und ist nach § 307 BGB unwirksam.",
    suggestion: "Pfand- und Zurückbehaltungsrechte auf gesetzliche Voraussetzungen und Besitz beschränken; Selbsthilfe nur mit Titel und unter Beachtung von Dritteigentum.",
  },
  // 59. Einseitige Verlagerung von Prozesskosten
  {
    type: "litigation_cost_shift",
    title: "Einseitige Verlagerung von Prozesskosten",
    tags: ["zpo-91", "bgb-307", "prozesskosten", "rechtsschutz"],
    patterns: [
      /(?:unabhängig\s+vom\s+ausgang|unabhängig\s+vom\s+obsiegen|ohne\s+rücksicht\s+auf\s+den\s+ausgang)[^.!?;:\n]{0,320}?(?:kosten)[^.!?;:\n]{0,160}?(?:beider\s+parteien|der\s+gegenseite|des\s+gegners)[^.!?;:\n]{0,140}?(?:tragen|übernehmen|erstatten)/i,
      /(?:s(?:ä|ae)mtliche|alle)\s+(?:außergerichtlichen|gerichtlichen)?\s*(?:anwalts|gutachter|verfahrens)?kosten[^.!?;:\n]{0,160}?(?:beider\s+parteien|des\s+gegners)[^.!?;:\n]{0,120}?(?:allein|trägt|übernimmt)/i,
      /(?:unabhängig\s+vom\s+ausgang|unabhängig\s+vom\s+obsiegen)[^.!?;:\n]{0,160}?(?:trägt|übernimmt)[^.!?;:\n]{0,100}?(?:kosten)[^.!?;:\n]{0,100}?(?:beider\s+parteien|des\s+gegners)/i,
      // Generalform: Kostenübernahme der Gegenseite auch im Obsiegensfall.
      /(?:kunde|auftraggeber|besteller|mieter)[^.!?;:\n]{0,180}?(?:übernimmt|trägt|zahlt)[^.!?;:\n]{0,180}?(?:anwalts|gutachter|verfahrens|prozess|gerichts)kosten[^.!?;:\n]{0,120}?(?:gegenseite|gegner|anderen\s+partei)[^.!?;:\n]{0,120}?(?:auch\s+dann|unabhängig|gewinnt|obsiegt)/i,
    ],
    severity: "hoch",
    why: "Die Klausel legt sämtliche Anwalts-, Gutachter- und Verfahrenskosten beider Parteien unabhängig vom Ausgang dem Kunden auf. Das weicht vom gesetzlichen Kostenrisiko des § 91 ZPO ab und erschwert den Rechtszug unangemessen (§ 307 Abs. 2 Nr. 1 BGB).",
    suggestion: "Kostenverteilung nach Obsiegen und Unterliegen regeln; keine Voraushaftung für die Kosten der Gegenseite unabhängig vom Verfahrensausgang.",
  },
  // 60. Unabdingbare Arbeitnehmerrechte formularmäßig entzogen
  {
    type: "employment_unwaivable_right",
    title: "Unabdingbares Arbeitnehmerrecht formularmäßig entzogen",
    tags: ["bgb-307", "arbeitsrecht", "tzbfg", "efzg", "burlg", "kschg", "betriebsrat", "betriebsuebergang", "kuendigungsschutz"],
    patterns: [
      /(?:elternzeit|elternteil)[^.!?;:\n]{0,180}?(?:zustimmung|einverständnis)[^.!?;:\n]{0,100}?(?:arbeitgeber|vorgesetzten|geschäftsleitung)/i,
      /(?:befristung|befristet|kettenbefristung)[^.!?;:\n]{0,220}?(?:ohne\s+sachlichen?\s+grund|sachgrundlos)[^.!?;:\n]{0,180}?(?:verlängert|aneinandergefügt|fortgesetzt|wiederholt|ketten)/i,
      /(?:fortbildung|weiterbildung)(?:skosten|saufwendungen)?[^.!?;:\n]{0,180}?(?:zurückzuzahlen|zurückzahlen|rückzahlung)[^.!?;:\n]{0,180}?(?:unabhängig|drei\s+jahre|bindung|beendigungsgrund)/i,
      /(?:kosten|aufwendungen)\s+(?:der|einer|des)\s+(?:fortbildung|weiterbildung)[^.!?;:\n]{0,180}?(?:zurückzuzahlen|zurückzahlen|rückzahlung)[^.!?;:\n]{0,180}?(?:unabhängig|drei\s+jahre|bindung|beendigungsgrund)/i,
      /(?:überstunden|mehrarbeit)[^.!?;:\n]{0,180}?(?:abgegolten|pauschal|mit\s+der\s+monatsvergütung)[^.!?;:\n]{0,160}?(?:freizeit|ausgleich|nicht\s+gewährt)/i,
      /(?:entgeltfortzahlung|fortzahlung\s+des\s+entgelts)[^.!?;:\n]{0,180}?(?:erst\s+ab|vierten|krankheit)/i,
      /(?:urlaub|urlaubsanspruch)[^.!?;:\n]{0,180}?(?:verfällt|erlöscht)[^.!?;:\n]{0,180}?(?:ohne|keine)[^.!?;:\n]{0,100}?(?:hinweis|aufforderung|mitwirkung)/i,
      /(?:zeugnis)[^.!?;:\n]{0,140}?(?:verzicht|einfache\s+bescheinigung)/i,
      /(?:personalakte)[^.!?;:\n]{0,180}?(?:nur|ausschließlich)[^.!?;:\n]{0,120}?(?:anwesenheit|anweisung|geschäftsleitung)/i,
      /(?:gratifikation|sonderzahlung)[^.!?;:\n]{0,180}?(?:zurück|rückforder)[^.!?;:\n]{0,180}?(?:unabhängig|beendigung)/i,
      /(?:nebentätigkeit)[^.!?;:\n]{0,180}?(?:zustimmung|genehmigung)[^.!?;:\n]{0,160}?(?:ohne\s+(?:Angabe\s+von\s+)?(?:Begründung|Gründen?)|nach\s+freiem\s+Ermessen|willkürlich|jederzeit\s+verweigert)/i,
      /(?:arbeit\s+auf\s+abruf|abrufarbeit)[^.!?;:\n]{0,200}?(?:keine\s+mindestarbeitszeit|ohne\s+mindestarbeitszeit|nach\s+dem\s+betrieblichen\s+bedarf)/i,
      /(?:kundenschutz|kundenbindung)[^.!?;:\n]{0,180}?(?:ohne\s+entschädigung|ohne\s+ausgleich|keine\s+entschädigung)/i,
      // Sachgrundlose Befristung, Kettenbefristung und einseitig verschiebbares
      // Befristungsende (TzBfG § 14 Abs. 1, § 16).
      /(?:arbeitsverh(?:ä|ae)ltnis|arbeitsvertrag)[^.!?;:\n]{0,160}?(?:ohne\s+sachlichen?\s+grund|sachgrundlos)[^.!?;:\n]{0,140}?(?:befristet|verl(?:ä|ae)ngert|fortgesetzt|aneinandergef(?:ü|ue)gt|geschlossen)/i,
      /(?:befristung|befristet)[^.!?;:\n]{0,200}?(?:zweimal|wiederholt|mehrfach|anschlie(?:ß|ss)end)[^.!?;:\n]{0,120}?(?:verl(?:ä|ae)ngert|fortgesetzt|aneinandergef(?:ü|ue)gt)/i,
      // Pauschale Abgeltung von Überstunden, Mehrarbeit und Rufbereitschaft.
      /(?:überstunden|mehrarbeit|mehrstunden|rufbereitschaft|bereitschaftsdienste?)[^.!?;:\n]{0,180}?(?:mit\s+(?:dem\s+)?(?:monats|grund|fest)gehalt|pauschal|abgegolten|einbezogen)[^.!?;:\n]{0,150}?(?:kein(?:e|en)?\s+(?:zus(?:ä|ae)tzliche\s+)?(?:verg(?:ü|ue)tung|freizeit|ausgleich)|freizeitausgleich\s+(?:nicht|entf(?:ä|ae)llt)|nicht\s+gew(?:ä|ae)hrt)/i,
      // Urlaubsverfall ohne Hinweis/Aufforderung des Arbeitgebers (BUrlG § 7).
      /(?:urlaub|urlaubsanspruch)[^.!?;:\n]{0,200}?(?:verf(?:ä|ae)llt|erl(?:ö|oe)scht)[^.!?;:\n]{0,180}?(?:hinweis|aufforderung|mitwirkung)[^.!?;:\n]{0,100}?(?:nicht\s+erforderlich|erfolgt\s+nicht|unterbleibt|nicht\s+vorgesehen)/i,
      // Rückzahlung von Fortbildungs-/Weiterbildungskosten ohne gesetzlichen Grund.
      /(?:fortbildung|weiterbildung)(?:skosten|saufwendungen)?[^.!?;:\n]{0,220}?(?:zur(?:ü|ue)ckzuzahlen|zur(?:ü|ue)ckzahlen|erstatten|r(?:ü|ue)ckzahlung)[^.!?;:\n]{0,200}?(?:unabh(?:ä|ae)ngig|innerhalb\s+von\s+(?:zwei|drei|24|36)|vollst(?:ä|ae)ndig|anteilig)/i,
      // Rückforderung von Gratifikationen/Sonderzahlungen ohne sachlichen Grund.
      /(?:gratifikation|sonderzahlung|weihnachtsgeld)[^.!?;:\n]{0,200}?(?:zur(?:ü|ue)ck|r(?:ü|ue)ckforder|r(?:ü|ue)ckzahl)[^.!?;:\n]{0,200}?(?:unabh(?:ä|ae)ngig|31\.\s*m(?:ä|ae)rz|vollst(?:ä|ae)ndig|vor\s+dem)/i,
      // Kundenschutz ohne Ausgleich und ohne Begrenzung auf veranlasste Kontakte.
      /(?:kundenschutz|kundenbindung|gesch(?:ä|ae)ftskontakte|gesch(?:ä|ae)ftskunden)[^.!?;:\n]{0,200}?(?:ohne\s+(?:eine\s+)?(?:entsch(?:ä|ae)digung|ausgleich)|keine\s+entsch(?:ä|ae)digung|entsch(?:ä|ae)digung[^.!?;:\n]{0,40}nicht\s+vereinbart)/i,
      // Betriebsrat/Betriebsvereinbarung ausgeschlossen, Betriebsübergang ohne
      // Widerspruchsrecht.
      /(?:betriebsrat|betriebsvereinbarung)[^.!?;:\n]{0,200}?(?:nicht\s+zu\s+beteiligen|ohne\s+beteiligung|ausgeschlossen|keine\s+nachwirkung)/i,
      /(?:betriebs(?:ü|ue)bergang)[^.!?;:\n]{0,200}?(?:widerspruchsrecht|widerspruch)[^.!?;:\n]{0,100}?(?:ausgeschlossen|besteht\s+nicht|nicht\s+vorgesehen)/i,
      // Überlange Probezeit mit einseitiger Beendigungsmacht.
      /(?:probezeit)[^.!?;:\n]{0,140}?(?:neun|9|zw(?:ö|oe)lf|12)[^.!?;:\n]{0,80}?(?:monate)[^.!?;:\n]{0,180}?(?:zustimmung|einvernehmlich|beendigung)/i,
      // Einseitige Versetzung auf geringerwertige Tätigkeit oder an anderen Ort.
      /(?:versetzung|andere\s+t(?:ä|ae)tigkeit|anderweitige\s+t(?:ä|ae)tigkeit)[^.!?;:\n]{0,200}?(?:geringerwertig|anderer\s+ort|einseitig|nach\s+ermessen)/i,
      // Sachleistungen auf den Mindestlohn anrechnen (MiLoG § 1 Abs. 2).
      /(?:sachleistungen|dienstkleidung|verpflegung|fahrtkostenzuschuss)[^.!?;:\n]{0,180}?(?:mindestlohn)[^.!?;:\n]{0,120}?(?:angerechnet|anrechenbar|einbezogen)/i,
      // Leistungs-/Verhaltenskontrolle per Videoüberwachung.
      /(?:video(?:ü|ue)berwachung)[^.!?;:\n]{0,200}?(?:leistungs|verhaltens)kontrolle/i,
      // Zeitlich unbegrenzte Werbenutzung von Name/Lichtbild/Vita.
      /(?:name|lichtbild|vita)[^.!?;:\n]{0,200}?(?:zeitlich\s+unbegrenzt|unbegrenzt|ohne\s+befristung)[^.!?;:\n]{0,120}?(?:verwenden|nutzen|ver(?:ö|oe)ffentlichen)/i,
      // Freiwilligkeitsvorbehalt, der auch bei wiederholter Zahlung keinen Anspruch
      // entstehen lässt.
      /(?:sonderzahlung|zulage|gratifikation)[^.!?;:\n]{0,160}?(?:freiwillig|ohne\s+anerkennung)[^.!?;:\n]{0,160}?(?:kein\s+anspruch|anspruch[^.!?;:\n]{0,60}nicht|nichts\s+herleiten)/i,
      /(?:zulage|sonderzahlung|gratifikation)[^.!?;:\n]{0,160}?(?:jederzeit|ohne\s+angabe\s+von\s+gr(?:ü|ue)nden)[^.!?;:\n]{0,120}?(?:widerrufen|gestrichen|entzogen)/i,
      /(?:fortbildung|weiterbildung)[^.!?;:\n]{0,200}?(?:kosten|aufwendungen)[^.!?;:\n]{0,200}?(?:vollst(?:ä|ae)ndig|anteilig|zur(?:ü|ue)ckzuzahlen|zur(?:ü|ue)ckzahlen|erstatten)/i,
      /(?:urlaub|urlaubsanspruch)[^.!?;:\n]{0,200}?(?:verf(?:ä|ae)llt|erl(?:ö|oe)scht|abgegolten)[^.!?;:\n]{0,160}?(?:ohne|keine|nicht)[^.!?;:\n]{0,100}?(?:hinweis|aufforderung|abgeltung|übertrag)/i,
      /(?:gratifikation|weihnachtsgeld|sonderzahlung)[^.!?;:\n]{0,200}?(?:zur(?:ü|ue)ckzuzahlen|zur(?:ü|ue)ckfordern|zur(?:ü|ue)ckzahlen|r(?:ü|ue)ckzahlung)[^.!?;:\n]{0,200}?(?:31\.\s*m(?:ä|ae)rz|vor\s+dem|unabh(?:ä|ae)ngig|vollst(?:ä|ae)ndig)/i,
      /(?:kundenschutz|kundenbindung|gesch(?:ä|ae)ftskontakte|gesch(?:ä|ae)ftskunden)[^.!?;:\n]{0,200}?(?:keine\s+entsch(?:ä|ae)digung|ohne\s+(?:eine\s+)?entsch(?:ä|ae)digung|entsch(?:ä|ae)digung[^.!?;:\n]{0,50}nicht)/i,
      /(?:befristung|befristet)[^.!?;:\n]{0,200}?(?:endet|ende)[^.!?;:\n]{0,160}?(?:ohne\s+(?:dass\s+es\s+)?(?:einer\s+)?(?:k(?:ü|ue)ndigung|mitteilung|erkl(?:ä|ae)rung)|automatisch)/i,
    ],
    severity: "hoch",
    why: "Die Klausel entzieht oder verkürzt ein gesetzlich zwingendes Arbeitnehmerrecht (Elternzeit, Befristungsschutz, Entgeltfortzahlung, Urlaub, Zeugnis, Personalakte, Nebentätigkeit oder Kundenschutz), ohne den gesetzlichen Ausgleich zu regeln. Arbeitsrechtliche Schutzrechte sind nicht beliebig formularmäßig abdingbar (§ 307 BGB, TzBfG, EFZG, BUrlG, GewO).",
    suggestion: "Gesetzliche Arbeitnehmerrechte unverändert lassen; Befristungen nur mit Sachgrund und ohne Kettenbildung, Fortbildungskosten nur mit angemessener Bindung und Ausgleich, Überstunden und Zulagen transparent vergüten.",
  },
  // 61. Mietkaution, Kleinreparaturen und Erhaltungspflichten einseitig verlagert
  {
    type: "tenancy_deposit_repair",
    title: "Mietkaution oder Erhaltungspflicht einseitig auf den Mieter verlagert",
    tags: ["bgb-307", "mietrecht", "kaution", "kleinreparatur", "betriebskosten"],
    patterns: [
      /(?:kaution|sicherheit)[^.!?;:\n]{0,160}?(?:vier|4|fünf|5)[^.!?;:\n]{0,80}?(?:nettokaltmieten|monatsmieten|mieten)/i,
      /(?:kaution|sicherheit)[^.!?;:\n]{0,180}?(?:nicht\s+verzinst|ohne\s+verzinsung|verzinsung\s+ist\s+nicht)/i,
      /(?:kleinreparatur)[^.!?;:\n]{0,200}?(?:ohne|keine)[^.!?;:\n]{0,120}?(?:höchstbetrag|obergrenze|jahresobergrenze|begrenzung)/i,
      /(?:schönheitsreparatur|renovierung)[^.!?;:\n]{0,200}?(?:starre|feste|nach\s+(?:drei|fünf|sieben)\s+jahren|fristenplan|intervalle)/i,
      /(?:untervermietung|untervermietung)[^.!?;:\n]{0,160}?(?:generell|ausnahmslos|nicht\s+gestattet|verboten|bedarf\s+nicht\s+der\s+zustimmung)/i,
      /(?:tierhaltung)[^.!?;:\n]{0,160}?(?:ausnahmslos|generell|jede\s+tierhaltung|nicht\s+gestattet|verboten)/i,
      /(?:indexmiete|indexmietvertrag)[^.!?;:\n]{0,200}?(?:kostensenkung|nicht\s+weitergegeben|ausgeschlossen)/i,
      /(?:mietpreisbremse)[^.!?;:\n]{0,160}?(?:verzicht|nicht\s+anwendbar|ausgeschlossen)/i,
      /(?:betriebskosten)[^.!?;:\n]{0,200}?(?:nachforderung|nachzahlung)[^.!?;:\n]{0,160}?(?:außerhalb|frist|zwölf|12|einem\s+jahr)/i,
      /(?:rückbau|rückbaupflicht)[^.!?;:\n]{0,200}?(?:umfassend|sämtliche|vollständig|ohne\s+ausnahme)/i,
      // Starre Renovierungsfristen und Quotenabgeltung ohne Bedarfsbezug.
      /(?:sch(?:ö|oe)nheitsreparatur|renovier)[^.!?;:\n]{0,220}?(?:nach\s+ablauf\s+von\s+)?(?:drei|3)[^.!?;:\n]{0,40}?(?:jahren|jahre)[^.!?;:\n]{0,120}?(?:f(?:ü|ue)nf|5)[^.!?;:\n]{0,40}?(?:jahren|jahre)/i,
      /(?:quotenabgeltung|anteil\s+der\s+renovierungskosten|abgeltung\s+f(?:ü|ue)r\s+unterlassene)[^.!?;:\n]{0,220}?(?:verh(?:ä|ae)ltnis|turnus|mietzeit|nutzungsdauer)/i,
      // Vollständige Instandhaltung/Instandsetzung auf den Mieter verlagert.
      /(?:mieter|p(?:ä|ae)chter)[^.!?;:\n]{0,180}?(?:s(?:ä|ae)mtliche|alle|vollst(?:ä|ae)ndige)[^.!?;:\n]{0,100}?(?:instandhaltung|instandsetzung|erhaltung|reparatur)[^.!?;:\n]{0,200}?(?:eigene\s+kosten|auf\s+eigene|obliegen|tr(?:ä|ae)gt)/i,
      // Kleinreparaturen ohne wirksame Einzel- und Jahresgrenze.
      /(?:kleinreparatur)[^.!?;:\n]{0,200}?(?:ohne|keine)[^.!?;:\n]{0,120}?(?:jahres|obergrenze|begrenzung|h(?:ö|oe)chstbetrag)/i,
      /(?:kleinreparatur)[^.!?;:\n]{0,160}?(?:500|f(?:ü|ue)nfhundert)[^.!?;:\n]{0,80}?(?:eur|euro)/i,
      // Kaution: Bearbeitungspauschale, Zinsaufschlag oder Verrechnung mit allen
      // Ansprüchen ohne Fälligkeitsgrenze.
      /(?:kaution|mietsicherheit)[^.!?;:\n]{0,180}?(?:bearbeitungspauschale|zinsaufschlag|verrechnung\s+mit\s+allen|auch\s+mit\s+(?:noch\s+)?nicht\s+f(?:ä|ae)lligen)/i,
      // Verwaltungskosten als Pauschale ohne Nachweis oder Abrechnung.
      /(?:verwaltungskosten|hausmeister|verwaltung)[^.!?;:\n]{0,160}?(?:pauschale|ohne\s+nachweis|ohne\s+abrechnung|unabh(?:ä|ae)ngig\s+von\s+den\s+tats(?:ä|ae)chlichen)/i,
      // Betriebskosten-Nachforderung außerhalb der gesetzlichen Frist.
      /(?:betriebskosten)[^.!?;:\n]{0,200}?(?:nachforderung|nachzahlung)[^.!?;:\n]{0,180}?(?:nach\s+ablauf\s+von\s+(?:zw(?:ö|oe)lf|12|36)|au(?:ß|ss)erhalb|sp(?:ä|ae)ter)/i,
      // Generelles Untervermietungs- oder Tierhaltungsverbot ohne Einzelfallprüfung.
      /(?:untervermietung)[^.!?;:\n]{0,200}?(?:generell|ausnahmslos|weder\s+ganz\s+noch\s+teilweise|ohne\s+(?:die\s+)?gesetzlichen\s+versagungsgr(?:ü|ue)nde|jede\s+untervermietung)/i,
      /(?:tierhaltung|hunde|katzen|kleintiere)[^.!?;:\n]{0,200}?(?:untersagt|verboten|nicht\s+gestattet)[^.!?;:\n]{0,140}?(?:ausnahmslos|generell|ohne\s+einzelfall|unabh(?:ä|ae)ngig)/i,
      // Index-/Staffelmiete ohne Weitergabe von Kostensenkungen und ohne
      // nachvollziehbaren Maßstab.
      /(?:indexmiete|staffelmiete)[^.!?;:\n]{0,220}?(?:anpassung\s+nach\s+unten|absenkung|kostensenkung)[^.!?;:\n]{0,120}?(?:ausgeschlossen|nicht\s+vorgesehen|findet\s+nicht\s+statt)/i,
      /(?:staffelmiete)[^.!?;:\n]{0,180}?(?:h(?:ö|oe)chstens|bis\s+zu)[^.!?;:\n]{0,60}?(?:acht|8|zehn|10)[^.!?;:\n]{0,40}?(?:prozent|%)[^.!?;:\n]{0,160}?(?:ohne\s+nachweis|kostensteigerung)/i,
      // Verzicht auf Mietpreisbremse/Rüge und Rückforderung.
      /(?:mieter|p(?:ä|ae)chter)[^.!?;:\n]{0,180}?(?:verzichtet|verzicht)[^.!?;:\n]{0,180}?(?:mietpreisbremse|mietpreisbegrenzung|einwendungen\s+gegen\s+die\s+miete|r(?:ü|ue)ge)/i,
      // Eigenbedarf/Mieterhöhung ohne Begründung oder mit Zustimmungsfiktion.
      /(?:eigenbedarf)[^.!?;:\n]{0,200}?(?:jederzeit|ohne\s+angabe|pauschal|nicht\s+benennen)[^.!?;:\n]{0,140}?(?:beenden|k(?:ü|ue)ndigen|nutzungswunsch)/i,
      /(?:mieterh(?:ö|oe)hung|erh(?:ö|oe)hung\s+des\s+mietzinses)[^.!?;:\n]{0,200}?(?:ohne\s+begr(?:ü|ue)ndung|nicht\s+begr(?:ü|ue)ndet|zustimmung\s+gilt)[^.!?;:\n]{0,160}?(?:vergleichswohnungen|vierzehn\s+tagen|zustimmung)/i,
      // Umfassende Rückbau-/Instandsetzungspflicht bei Auszug.
      /(?:r(?:ü|ue)ckbau|entfernen|wiederherstellen)[^.!?;:\n]{0,200}?(?:s(?:ä|ae)mtliche|alle|vollst(?:ä|ae)ndig)[^.!?;:\n]{0,120}?(?:einbauten|bodenbel(?:ä|ae)ge|markisen|installationen)/i,
      // Kein Einsichtsrecht in Betriebskostenabrechnungen.
      /(?:einsicht|abrechnungsunterlagen|betriebskostenbelege|abrechnungsbelege)[^.!?;:\n]{0,180}?(?:nicht\s+berechtigt|ausgeschlossen|nicht\s+gestattet|verweigert)/i,
      // Vermieterpfandrecht an allen Sachen mit Selbstdurchsetzung.
      /(?:vermieterpfandrecht|pfandrecht)[^.!?;:\n]{0,200}?(?:s(?:ä|ae)mtlichen|allen)[^.!?;:\n]{0,100}?(?:sachen|eigentum|inventar)[^.!?;:\n]{0,180}?(?:ohne\s+gerichtliche|selbst|verwerten|entfernen)/i,
      // Sonderumlagen/Instandhaltungsrücklagen vollständig auf den Mieter.
      /(?:sonderumlage|instandhaltungsr(?:ü|ue)cklage)[^.!?;:\n]{0,200}?(?:vollst(?:ä|ae)ndig|s(?:ä|ae)mtliche|alle)[^.!?;:\n]{0,120}?(?:mieter|umgelegt|anteil)/i,
      // Betriebskostenpauschale ohne Abrechnung/Rückerstattung oder CO2-Kosten
      // ohne Verursacheranteil.
      /(?:betriebskosten)[^.!?;:\n]{0,200}?(?:pauschale)[^.!?;:\n]{0,180}?(?:ohne\s+abrechnung|r(?:ü|ue)ckerstattung\s+ausgeschlossen|keine\s+r(?:ü|ue)ckerstattung)/i,
      /(?:co2)[^.!?;:\n]{0,200}?(?:vollst(?:ä|ae)ndig|unabh(?:ä|ae)ngig\s+vom\s+energetischen\s+zustand)[^.!?;:\n]{0,140}?(?:mieter|umgelegt)/i,
      // Laufende Instandhaltung/Instandsetzung auf den Mieter.
      /(?:mieter|p(?:ä|ae)chter)[^.!?;:\n]{0,120}?(?:(?:ü|ue)bernimmt|tr(?:ä|ae)gt)[^.!?;:\n]{0,120}?(?:laufende|s(?:ä|ae)mtliche|alle)[^.!?;:\n]{0,100}?(?:instandhaltung|instandsetzung|erhaltung|reparatur)/i,
      // Untervermietung ohne gesetzliche Versagungsgründe.
      /(?:mietr(?:ä|ae)ume|wohnung)[^.!?;:\n]{0,160}?(?:weder\s+ganz\s+noch\s+teilweise|nicht\s+teilweise)[^.!?;:\n]{0,120}?(?:dritten|dritter)[^.!?;:\n]{0,100}?(?:(?:ü|ue)berlassen|gebrauch)/i,
      /(?:jede\s+untervermietung|untervermietung\s+einzelner)[^.!?;:\n]{0,160}?(?:unzul(?:ä|ae)ssig|nicht\s+gestattet|verboten)[^.!?;:\n]{0,140}?(?:zustimmung|erlaubnis|anspruch)/i,
      // Tierhaltungsverbot ohne Einzelfallprüfung.
      /(?:haltung\s+von|hunde|katzen|kleintiere)[^.!?;:\n]{0,160}?(?:untersagt|verboten|nicht\s+gestattet)[^.!?;:\n]{0,140}?(?:umst(?:ä|ae)nde\s+des\s+einzelfalls|einzelfall|belange\s+des\s+mieters)/i,
      // Index-/Staffelmiete ohne Senkung oder mit einseitiger Erhöhungsbefugnis.
      /(?:verbraucherpreisindex|indexmiete|staffelmiete)[^.!?;:\n]{0,220}?(?:anpassung\s+nach\s+unten|absenkung|kostensenkung|erh(?:ö|oe)hung)[^.!?;:\n]{0,160}?(?:ausgeschlossen|nicht\s+vorgesehen|findet\s+nicht\s+statt|einseitig)/i,
      // Mieterhöhung ohne Begründung/Vergleichswohnungen mit Zustimmungsfiktion.
      /(?:erh(?:ö|oe)hung\s+des\s+mietzinses|mieterh(?:ö|oe)hung)[^.!?;:\n]{0,220}?(?:ohne\s+begr(?:ü|ue)ndung|nicht\s+begr(?:ü|ue)ndet|vergleichswohnungen)[^.!?;:\n]{0,180}?(?:zustimmung|gilt|vierzehn\s+tagen)/i,
      // Kaution mit noch nicht fälligen oder allen Ansprüchen verrechnen.
      /(?:kaution|mietsicherheit)[^.!?;:\n]{0,200}?(?:auch\s+mit|s(?:ä|ae)mtlichen|allen)[^.!?;:\n]{0,160}?(?:noch\s+nicht\s+f(?:ä|ae)llig|nicht\s+f(?:ä|ae)llig|anspr(?:ü|ue)che)/i,
      // Pauschale Abnutzungsentschädigung ohne konkreten Schaden.
      /(?:abnutzung|abnutzungsentsch(?:ä|ae)digung)[^.!?;:\n]{0,180}?(?:pauschale|je\s+quadratmeter|40\s*eur|pro\s+quadratmeter)/i,
      // Einsichtsrecht in Abrechnungen ausgeschlossen.
      /(?:nicht\s+berechtigt|ausgeschlossen)[^.!?;:\n]{0,120}?(?:einsicht|abrechnungsunterlagen|belege)[^.!?;:\n]{0,120}?(?:nehmen|prüfen|veranlassen)/i,
      // Betriebskosten-Nachforderung vor dem Begriff "Betriebskosten".
      /(?:nachforderung|nachzahlung)[^.!?;:\n]{0,120}?(?:betriebskosten)[^.!?;:\n]{0,220}?(?:nach\s+ablauf\s+von|au(?:ß|ss)erhalb|sp(?:ä|ae)ter|36|zw(?:ö|oe)lf)/i,
      // Rückbau/Entfernung sämtlicher Einbauten auf Kosten des Mieters.
      /(?:s(?:ä|ae)mtliche|alle)[^.!?;:\n]{0,100}?(?:einbauten|bodenbel(?:ä|ae)ge|markisen|installationen)[^.!?;:\n]{0,180}?(?:entfernen|r(?:ü|ue)ckbau|wiederherstellen)[^.!?;:\n]{0,120}?(?:kosten|eigene)/i,
      // Endrenovierung ohne Rücksicht auf den Zustand bei Einzug.
      /(?:renoviert|renovieren|streichen)[^.!?;:\n]{0,180}?(?:zustand\s+bei\s+einzug|bei\s+einzug)[^.!?;:\n]{0,120}?(?:nicht\s+an|kommt\s+es\s+nicht\s+an|unabh(?:ä|ae)ngig)/i,
      // Instandhaltung obliegt ausschließlich dem Mieter.
      /(?:instandhaltung|instandsetzung|erneuerung)[^.!?;:\n]{0,160}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?;:\n]{0,100}?(?:mieter|p(?:ä|ae)chter)[^.!?;:\n]{0,120}?(?:obliegen|tr(?:ä|ae)gt|auf\s+eigene)/i,
      // Modernisierungskosten ohne Instandsetzungsanteil und ohne Zustimmung.
      /(?:modernisierung)[^.!?;:\n]{0,200}?(?:vollst(?:ä|ae)ndig|s(?:ä|ae)mtliche)[^.!?;:\n]{0,140}?(?:mieter|umgelegt)[^.!?;:\n]{0,160}?(?:instandsetzungsanteil|zustimmung\s+des\s+mieters\s+nicht|ohne\s+zustimmung)/i,
      // Voller Mietzins nach Rückgabe/Räumung bis Schlüsselrückgabe.
      /(?:schl(?:ü|ue)ssel|transponder)[^.!?;:\n]{0,200}?(?:mietzins|miete)[^.!?;:\n]{0,140}?(?:weiter|voll|geschuldet)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlagert Kaution, Kleinreparaturen, Renovierung, Betriebskosten oder Erhaltungspflichten ohne gesetzliche Grenze auf den Mieter. § 551 BGB, § 535 BGB und § 307 BGB verlangen eine Begrenzung, Verzinsung und verursachungsgerechte Verteilung; ein starres oder unbeschränktes Modell ist unwirksam.",
    suggestion: "Kaution auf höchstens drei Nettokaltmieten begrenzen und verzinsen; Kleinreparaturen mit Einzel- und Jahresobergrenze; Renovierung nur nach tatsächlichem Bedarf; Betriebskosten nur innerhalb der gesetzlichen Frist und mit Einsichtsrecht abrechnen.",
  },
  // 61a. Pauschale Eigenbedarfs- oder Beendigungsklausel im Mietverhältnis
  {
    type: "tenancy_termination_imbalance",
    title: "Pauschale Eigenbedarfs- oder Beendigungsklausel ohne konkrete Prüfung",
    tags: ["bgb-307", "mietrecht", "eigenbedarf", "kuendigung"],
    patterns: [
      /(?:vermieter|verp(?:ä|ae)chter)[^.!?\n]{0,160}?(?:jederzeit|ohne\s+angabe\s+von\s+gr(?:ü|ue)nden|pauschal)[^.!?\n]{0,160}?(?:beenden|k(?:ü|ue)ndigen|k(?:ü|ue)ndigung)[^.!?\n]{0,180}?(?:ben(?:ö|oe)tigt|eigenbedarf|nutzungswunsch|h(?:ä|ae)rte|widerspruch)/i,
      /(?:eigenbedarf)[^.!?\n]{0,200}?(?:jederzeit|pauschal|ohne\s+angabe|nicht\s+benennen)[^.!?\n]{0,160}?(?:beenden|k(?:ü|ue)ndigen|nutzungswunsch)/i,
      /(?:widerspruch|h(?:ä|ae)rte)[^.!?\n]{0,160}?(?:ausgeschlossen|nicht\s+zul(?:ä|ae)ssig)[^.!?\n]{0,180}?(?:eigenbedarf|k(?:ü|ue)ndigung|beendigung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel erlaubt dem Vermieter eine pauschale Beendigung oder Eigenbedarfskündigung, ohne den konkreten Nutzungswunsch zu benennen und ohne die gesetzliche Härteprüfung zu eröffnen. Das ist an § 573 BGB, § 574 BGB und § 307 BGB zu messen.",
    suggestion: "Eigenbedarf nur mit konkretem Nutzungswunsch und nachvollziehbarer Begründung; Härteeinwand und gesetzliche Kündigungsfristen ausdrücklich offenlassen.",
  },
  // 61b. Unzulässige Beschränkung des Mietgebrauchs oder der Untervermietung
  {
    type: "tenancy_use_restriction",
    title: "Unzulässige Beschränkung oder Duldungspflicht beim Mietgebrauch",
    tags: ["bgb-307", "mietrecht", "untervermietung", "tierhaltung", "gebrauch"],
    patterns: [
      /(?:weder\s+ganz\s+noch\s+teilweise)[^.!?\n]{0,180}?(?:dritten|dritter)[^.!?\n]{0,120}?(?:(?:ü|ue)berlassen|gebrauch)/i,
      /(?:untervermietung|untervermiet)[^.!?\n]{0,200}?(?:ohne\s+(?:die\s+)?(?:zustimmung|erlaubnis|gesetzlichen\s+versagungsgr(?:ü|ue)nde)|jede\s+untervermietung)[^.!?\n]{0,160}?(?:unzul(?:ä|ae)ssig|verboten|nicht\s+gestattet|kein\s+anspruch)?/i,
      /(?:haltung\s+von|hunde|katzen|kleintiere)[^.!?\n]{0,180}?(?:untersagt|verboten|nicht\s+gestattet)[^.!?\n]{0,160}?(?:ausnahmslos|generell|ohne\s+einzelfall|unabh(?:ä|ae)ngig|umst(?:ä|ae)nde|belange\s+des\s+mieters)/i,
      /(?:mieter)[^.!?\n]{0,120}?duldet[^.!?\n]{0,180}?(?:photovoltaik|solaranlage)[^.!?\n]{0,160}?(?:dach|betrieb|instandhaltung|leitung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel beschränkt den vertragsgemäßen Gebrauch oder die gesetzlich geschützte Untervermietung pauschal, ohne Einzelfallprüfung, Zustimmungsvorbehalt oder Ausgleich. § 535 Abs. 1 S. 2 BGB, § 553 BGB und § 307 BGB verlangen eine interessengerechte, nicht schematische Regelung.",
    suggestion: "Untervermietung nur aus gesetzlichen Versagungsgründen ablehnen; Tierhaltung nach Einzelfall und Zumutbarkeit regeln; Duldungspflichten nur mit konkreter gesetzlicher Grundlage und Ausgleich vereinbaren.",
  },
  // 61c. Einseitige Mietpreis-, Staffel- oder Indexanpassung
  {
    type: "rent_escalation_asymmetry",
    title: "Einseitige Mietpreis-, Staffel- oder Indexanpassung",
    tags: ["bgb-307", "mietrecht", "staffelmiete", "indexmiete", "mieterhoehung"],
    patterns: [
      /(?:staffelmiete)[^.!?\n]{0,200}?(?:erh(?:ö|oe)h|anpass|steig)[^.!?\n]{0,160}?(?:ohne\s+nachweis|kostensteigerung|einseitig|nach\s+unten\s+ausgeschlossen)/i,
      /(?:vermieter|verp(?:ä|ae)chter)[^.!?\n]{0,120}?(?:miete|mietzins)[^.!?\n]{0,140}?(?:j(?:ä|ae)hrlich|regelm(?:ä|ae)(?:ß|ss)ig)[^.!?\n]{0,120}?(?:erh(?:ö|oe)hen|anpassen|steigern)[^.!?\n]{0,180}?(?:ohne\s+nachweis|kostensteigerung)[^.!?\n]{0,180}?(?:nach\s+unten|absenkung)[^.!?\n]{0,100}?ausgeschlossen/i,
      /(?:vermieter|verp(?:ä|ae)chter)[^.!?\n]{0,120}?(?:miete|mietzins)[^.!?\n]{0,140}?(?:j(?:ä|ae)hrlich|regelm(?:ä|ae)(?:ß|ss)ig)[^.!?\n]{0,140}?(?:erh(?:ö|oe)hen|anpassen|steigern)[^.!?\n]{0,180}?(?:ohne\s+nachweis|kostensteigerung)/i,
      /(?:anpassung\s+nach\s+unten|absenkung\s+der\s+miete|mietabsenkung)[^.!?\n]{0,100}?(?:ausgeschlossen|nicht\s+vorgesehen|findet\s+nicht\s+statt)/i,
      /(?:indexmiete|verbraucherpreisindex)[^.!?\n]{0,220}?(?:anpassung\s+nach\s+unten|absenkung|kostensenkung|senkung)[^.!?\n]{0,140}?(?:ausgeschlossen|nicht\s+vorgesehen|findet\s+nicht\s+statt)/i,
      /(?:mieterh(?:ö|oe)hung|erh(?:ö|oe)hung\s+des\s+mietzinses|mietzinserh(?:ö|oe)hung)[^.!?\n]{0,220}?(?:ohne\s+begr(?:ü|ue)ndung|nicht\s+begr(?:ü|ue)ndet|ohne\s+vergleichswohnungen|zustimmung\s+gilt)[^.!?\n]{0,180}?(?:zustimmung|gilt|vierzehn\s+tage)/i,
      /(?:mieterh(?:ö|oe)hung|erh(?:ö|oe)hung\s+des\s+mietzinses)[^.!?\n]{0,220}?(?:fordert|verlangt|weder\s+begr(?:ü|ue)ndet|ohne\s+begr(?:ü|ue)ndung)/i,
      /(?:vermieter|verp(?:ä|ae)chter)[^.!?\n]{0,120}?(?:fordert|verlangt)[^.!?\n]{0,120}?(?:mieterh(?:ö|oe)hung|erh(?:ö|oe)hung\s+des\s+mietzinses)/i,
      /(?:umsatzmiete)[^.!?\n]{0,220}?(?:einseitig|ermittelt\s+der\s+vermieter|einwendungsfrist|aufzeichnungen\s+des\s+mieters\s+bleiben\s+au(?:ß|ss)er\s+betracht)/i,
      /(?:umsatz)[^.!?\n]{0,220}?(?:ermittelt|festgestellt)[^.!?\n]{0,120}?(?:vermieter)[^.!?\n]{0,180}?(?:einwendungen|aufzeichnungen|kassendaten)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verschiebt das Preisrisiko einseitig auf den Mieter: Staffel oder Index steigen ohne Kostennachweis, eine Senkung ist ausgeschlossen, die Mieterhöhung kommt ohne Begründung oder die Umsatzmiete wird allein vom Vermieter ermittelt. Das ist an § 557a BGB, § 557b BGB und § 307 BGB zu messen.",
    suggestion: "Staffel- und Indexmiete symmetrisch ausgestalten, Kostensenkungen weitergeben, Mieterhöhungen begründen und Umsatzdaten nachvollziehbar und beiderseits überprüfbar machen.",
  },
  // 61d. Verzicht auf Miethöhenkontrolle oder Rückforderung
  {
    type: "rent_control_waiver",
    title: "Verzicht auf Miethöhenkontrolle oder Rückforderung",
    tags: ["bgb-307", "mietrecht", "mietpreisbremse", "verzicht"],
    patterns: [
      /(?:mieter|p(?:ä|ae)chter)[^.!?\n]{0,200}?(?:verzichtet|verzicht)[^.!?\n]{0,200}?(?:mietpreisbremse|mietpreisbegrenzung|einwendungen\s+gegen\s+die\s+miete|r(?:ü|ue)ge|r(?:ü|ue)ckforderung)/i,
      /(?:mietpreisbremse|mietpreisbegrenzung)[^.!?\n]{0,200}?(?:verzicht|nicht\s+anwendbar|ausgeschlossen)[^.!?\n]{0,140}?/i,
      /(?:verzicht)[^.!?\n]{0,180}?(?:einwendungen|anspr(?:ü|ue)che)[^.!?\n]{0,140}?(?:anfangsmiete|zul(?:ä|ae)ssige\s+miete|mietpreisbremse)/i,
    ],
    severity: "hoch",
    why: "Die Klausel nimmt dem Mieter die Rüge oder Rückforderung wegen einer überhöhten Miete und entzieht damit die gesetzliche Miethöhenkontrolle. § 556d BGB, § 812 BGB und § 307 BGB lassen diesen Verzicht nicht formularmäßig zu.",
    suggestion: "Mietpreisbremse und Rückforderungsrechte ausdrücklich unberührt lassen; keine Verzichts- oder Ausschlussklauseln für die Anfangs- oder Vergleichsmiete.",
  },
  // 61e. Modernisierungszustimmung oder Duldung ohne Verfahren und Ausgleich
  {
    type: "modernization_consent_deficit",
    title: "Modernisierungszustimmung oder Duldung ohne Verfahren und Ausgleich",
    tags: ["bgb-307", "mietrecht", "modernisierung", "zustimmung", "duldung"],
    patterns: [
      /(?:modernisierung|modernisierungsma(?:ß|ss)nahme)[^.!?\n]{0,220}?(?:zustimmung)[^.!?\n]{0,150}?(?:gilt\s+als\s+erteilt|schweigen|widerspruch\s+innerhalb|fiktion)/i,
      /(?:zustimmung)[^.!?\n]{0,180}?(?:modernisierung|modernisierungsma(?:ß|ss)nahme)[^.!?\n]{0,180}?(?:gilt\s+als\s+erteilt|schweigen|widerspruch\s+innerhalb|fiktion)/i,
      /(?:modernisierungsank(?:ü|ue)ndigung|modernisierung)[^.!?\n]{0,200}?(?:ohne\s+frist|ohne\s+angaben|keine\s+frist|sp(?:ä|ae)testens\s+drei\s+werktage|kurzfristig)[^.!?\n]{0,160}?/i,
      /(?:duldung|duldet)[^.!?\n]{0,180}?(?:modernisier|instandsetzung)[^.!?\n]{0,180}?(?:ohne\s+anspruch|kein\s+anspruch|mietminderung|aufwendungsersatz)/i,
      /(?:duldet)[^.!?\n]{0,180}?(?:ohne\s+anspruch|kein\s+anspruch|mietminderung|aufwendungsersatz)[^.!?\n]{0,200}?(?:modernisier|instandsetzung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel fingiert die Modernisierungszustimmung durch Schweigen, verkürzt die Ankündigung oder nimmt dem Mieter Minderung und Aufwendungsersatz. § 555b BGB, § 555d BGB und § 307 BGB verlangen ein transparentes Verfahren mit angemessener Frist und gesetzlichem Ausgleich.",
    suggestion: "Modernisierung mit Art, Umfang, Beginn, Dauer und Mieterhöhung ankündigen; ausdrückliche Zustimmung und gesetzliche Härte- und Ausgleichsrechte vorsehen.",
  },
  // 61f. Nutzungsentschädigung oder Mietzins ohne Rückgabemöglichkeit
  {
    type: "holdover_compensation",
    title: "Nutzungsentschädigung oder Mietzins ohne Rückgabemöglichkeit",
    tags: ["bgb-307", "mietrecht", "nutzungsentschaedigung", "rueckgabe"],
    patterns: [
      /(?:nutzungsentsch(?:ä|ae)digung)[^.!?\n]{0,200}?(?:vorbehalt|h(?:ö|oe)heren\s+schaden|mehr|pauschal)[^.!?\n]{0,140}?/i,
      /(?:schl(?:ü|ue)ssel|transponder)[^.!?\n]{0,220}?(?:mietzins|miete)[^.!?\n]{0,160}?(?:weiter|voll|geschuldet)/i,
      /(?:versp(?:ä|ae)tete[nr]?\s+r(?:ü|ue)ckgabe)[^.!?\n]{0,200}?(?:nutzungsentsch(?:ä|ae)digung|mietzins)[^.!?\n]{0,140}?/i,
      /(?:nutzungsentsch(?:ä|ae)digung)[^.!?\n]{0,240}?(?:m(?:ä|ae)ngel)[^.!?\n]{0,180}?(?:mindern|minderung)[^.!?\n]{0,100}?nicht/i,
      /(?:m(?:ä|ae)ngel|minderung)[^.!?\n]{0,180}?(?:entsch(?:ä|ae)digung)[^.!?\n]{0,120}?(?:nicht|keine)/i,
    ],
    severity: "hoch",
    why: "Die Klausel knüpft eine pauschale Nutzungsentschädigung oder den vollen Mietzins an die Rückgabe, ohne Minderung, Gegenbeweis oder tatsächliche Nutzung angemessen zu berücksichtigen. § 546a BGB, § 309 Nr. 5 BGB und § 307 BGB verlangen eine verursachungsgerechte Begrenzung.",
    suggestion: "Nutzungsentschädigung auf den tatsächlichen Schaden begrenzen, Gegenbeweis und Minderung zulassen und den Mietzins nach Rückgabe der Mietsache beenden.",
  },
  // 61g. Mindestabnahme- oder Take-or-pay-Verpflichtung ohne Anpassungsrecht
  {
    type: "minimum_volume_commitment",
    title: "Mindestabnahme- oder Take-or-pay-Verpflichtung ohne Anpassungsrecht",
    tags: ["bgb-307", "mindestabnahme", "take-or-pay", "abnahme"],
    patterns: [
      /(?:mindestabnahme|mindestmenge|mindestabnahmeverpflichtung)[^.!?\n]{0,240}?(?:ausgleich|differenz|shortfall|nicht\s+erreicht|unterschreitet|ohne\s+anpassungsrecht|unabh(?:ä|ae)ngig\s+von\s+der\s+tats(?:ä|ae)chlichen\s+nachfrage)/i,
      /(?:mindestens)[^!?\n]{0,120}?(?:einheiten|menge|st(?:ü|ue)ck)[^!?\n]{0,120}?abzunehmen[^!?\n]{0,220}?(?:unabh(?:ä|ae)ngig|ohne\s+anpassungsrecht)/i,
      /(?:differenz)[^.!?\n]{0,180}?(?:zu\s+verg(?:ü|ue)ten|schuldet|ausgleich)[^.!?\n]{0,200}?(?:ohne|keine)[^.!?\n]{0,100}?anpassung/i,
      /(?:commits?\s+to\s+purchase|minimum\s+purchase|minimum\s+volume)[^.!?\n]{0,260}?(?:shortfall|minimum|pay\s+the\s+applicable|without\s+any\s+right)/i,
      /(?:reserved\s+(?:developer\s+)?capacity|reservierte\s+(?:entwicklungs)?kapazit(?:ä|ae)t)[^.!?\n]{0,260}?(?:whether\s+or\s+not|entire\s+term|unabh(?:ä|ae)ngig|nicht\s+inanspruchgenommen)[^.!?\n]{0,160}?/i,
      /(?:nichtabnahme|nicht\s+abgenommen)[^.!?\n]{0,200}?(?:entsch(?:ä|ae)digung|differenz|ausgleich)[^.!?\n]{0,180}?(?:unabh(?:ä|ae)ngig|ohne\s+schadensnachweis|pauschal)/i,
      /(?:nimmt|abnahme)[^.!?\n]{0,180}?(?:nicht|unterl(?:ä|ae)sst)[^.!?\n]{0,160}?(?:entsch(?:ä|ae)digung|differenz|ausgleich)[^.!?\n]{0,180}?(?:unabh(?:ä|ae)ngig|ohne\s+schadensnachweis|pauschal)/i,
    ],
    severity: "hoch",
    why: "Die Klausel bindet den Kunden an eine starre Mindestmenge oder reservierte Kapazität und lässt ihn die Differenz unabhängig von Bedarf, Nichtleistung oder Schaden zahlen. Das ist an § 307 BGB, § 309 Nr. 5 BGB und dem Transparenzgebot zu messen.",
    suggestion: "Mindestmengen an den tatsächlichen Bedarf koppeln, Anpassungs- und Kündigungsrechte vorsehen und Ausgleichszahlungen auf den nachgewiesenen Schaden begrenzen.",
  },
  // 61h. Kündigungs- oder Widerrufskanal unzulässig beschränkt
  {
    type: "cancellation_channel_restriction",
    title: "Kündigungs- oder Widerrufskanal unzulässig beschränkt",
    tags: ["bgb-307", "bgb-312k", "kuendigung", "widerruf", "kanal"],
    patterns: [
      /(?:k(?:ü|ue)ndigung|widerruf)[^.!?\n]{0,200}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?\n]{0,120}?(?:telefon|hotline|post|schriftlich)[^.!?\n]{0,140}?/i,
      /(?:telefonisch|per\s+hotline)[^.!?\n]{0,180}?(?:k(?:ü|ue)ndigung|widerruf)[^.!?\n]{0,140}?/i,
    ],
    severity: "hoch",
    why: "Die Klausel beschränkt Kündigung oder Widerruf auf einen einzelnen Kanal und erschwert die gesetzlich garantierte Erklärung. § 312k BGB, § 309 Nr. 13 BGB und § 307 BGB verlangen eine zumutbare, nicht unnötig erschwerte Ausübung.",
    suggestion: "Kündigung und Widerruf über mindestens einen dauerhaft verfügbaren, einfachen Kanal ermöglichen; telefonische, schriftliche und elektronische Wege gleichwertig zulassen.",
  },
  // 61i. Betriebskosten- oder Umlageausweis unzulässig beschränkt
  {
    type: "tenancy_operating_cost_transparency",
    title: "Betriebskosten- oder Umlageausweis unzulässig beschränkt",
    tags: ["bgb-307", "bgb-556", "mietrecht", "betriebskosten", "abrechnung"],
    patterns: [
      /(?:zuschlag|pauschale)[^.!?\n]{0,200}?(?:nicht\s+gesondert\s+ausgewiesen|nicht\s+nach\s+dem\s+tats(?:ä|ae)chlichen\s+wert|ohne\s+ausweis)[^.!?\n]{0,140}?/i,
      /(?:einsicht|abrechnungsunterlagen|betriebskostenbelege|abrechnungsbelege)[^.!?\n]{0,200}?(?:nicht\s+berechtigt|ausgeschlossen|nicht\s+gestattet|verweigert)[^.!?\n]{0,140}?/i,
      /(?:nicht\s+berechtigt|ausgeschlossen)[^.!?\n]{0,160}?(?:einsicht|abrechnungsunterlagen|belege)[^.!?\n]{0,140}?/i,
    ],
    severity: "hoch",
    why: "Die Klausel verhindert die nachvollziehbare Prüfung von Betriebskosten, Umlagen oder Zuschlägen und verschiebt Kosten ohne Ausweis oder Einsichtsrecht auf den Mieter. § 556 BGB, § 307 BGB und das Transparenzgebot verlangen eine prüfbare Abrechnung.",
    suggestion: "Betriebskosten und Zuschläge gesondert, nachvollziehbar und auf tatsächlicher Grundlage ausweisen; Einsicht in Belege und Abrechnungsunterlagen ermöglichen.",
  },
  // 62. Verbraucherbestellprozess und Preistransparenz ausgehebelt
  // 62f. Leasingrisiko einseitig auf den Leasingnehmer verlagert
  {
    type: "leasing_risk_allocation_deficit",
    title: "Leasingrisiko einseitig auf den Leasingnehmer verlagert",
    tags: ["bgb-307", "leasing", "restwert", "risikoverteilung"],
    patterns: [
      /(?:Leasingnehmer|Leasinggeber)[^\n]{0,260}?(?:Restwert|Mehrerl(?:ö|oe)s|Verwertungserl(?:ö|oe)s)[^\n]{0,260}?(?:Differenz|nicht\s+ausgekehrt|garantiert|ausgleicht|vorrangig)/i,
      /(?:Leasingnehmer)[^\n]{0,260}?(?:zuf(?:ä|ae)lligen\s+Untergang|Besch(?:ä|ae)digung|Verlust)[^\n]{0,260}?(?:tr(?:ä|ae)gt|Leasingraten|unbrauchbar)/i,
      /(?:Leasingnehmer)[^\n]{0,260}?(?:Instandhaltung|Reparatur|Ersatzbeschaffung)[^\n]{0,260}?(?:ohne\s+R(?:ü|ue)cksicht|unabh(?:ä|ae)ngig|Verschulden)/i,
      /(?:Mehrkilometer|Gesamtfahrleistung)[^\n]{0,260}?(?:Euro|abgerechnet)[^\n]{0,260}?(?:nicht\s+gefahrene|gutgeschrieben)/i,
      /(?:Leasingnehmer)[^\n]{0,260}?(?:tritt|abgetreten|Sicherungs(?:ü|ue)bereignung)[^\n]{0,260}?(?:ohne\s+Zustimmung|ohne\s+Mitteilung)/i,
      /(?:vorzeitige\s+Beendigung|vor\s+Ablauf)[^\n]{0,260}?(?:s(?:ä|ae)mtliche|alle)[^\n]{0,180}?(?:Raten)[^\n]{0,140}?(?:f(?:ä|ae)llig|Abstandszahlung)/i,
      /(?:Leasinggeber)[^\n]{0,260}?(?:steuerliche|handelsrechtliche)[^\n]{0,260}?(?:Leasingraten|anpasst)[^\n]{0,180}?(?:ohne\s+Zustimmung|ohne\s+Obergrenze)/i,
      /(?:Lieferverz(?:ö|oe)gerung|versp(?:ä|ae)teten\s+Lieferung)[^\n]{0,260}?(?:Leasingnehmer|Raten)[^\n]{0,260}?(?:tr(?:ä|ae)gt|unber(?:ü|ue)hrt)/i,
      /(?:Sachm(?:ä|ae)ngel|Nacherf(?:ü|ue)llung)[^\n]{0,260}?(?:nur|erst)[^\n]{0,180}?(?:abgetreten|Abtretung)[^\n]{0,180}?/i,
      /(?:R(?:ü|ue)ckgabe|zur(?:ü|ue)ckzugeben)[^\n]{0,260}?(?:Kosten)[^\n]{0,180}?(?:Leasingnehmer|unabh(?:ä|ae)ngig)/i,
      /(?:Verwertung)[^\n]{0,260}?(?:Leasinggeber)[^\n]{0,260}?(?:Ermessen|Auskunft)[^\n]{0,180}?(?:nicht|kein)/i,
      /(?:Servicepaket|Wartungs-\s*und\s*Reifenservice)[^\n]{0,260}?(?:Leasingnehmer)[^\n]{0,260}?(?:beziehen|ausgeschlossen|g(?:ü|ue)nstigere\s+Anbieter)/i,
      /(?:Mehrerl(?:ö|oe)s)[^\n]{0,160}?(?:nicht|keine)[^\n]{0,100}?ausgekehrt/i,
      /(?:zuf(?:ä|ae)lligen\s+Untergang)[^\n]{0,260}?(?:Leasingnehmer)[^\n]{0,220}?(?:tr(?:ä|ae)gt|weiter\s+entrichtet)/i,
      /(?:Instandhaltung|Reparatur)[^\n]{0,260}?(?:Leasingnehmer)[^\n]{0,240}?(?:ohne\s+R(?:ü|ue)cksicht|Verschulden)/i,
      /(?:Leasinggeber)[^\n]{0,260}?(?:Leasingraten)[^\n]{0,240}?(?:ohne\s+Zustimmung|ohne\s+Obergrenze)/i,
      /(?:Wartungs-\s*und\s*Reifenservice)[^\n]{0,240}?(?:ausgeschlossen|g(?:ü|ue)nstigere\s+Anbieter)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlagert Restwert, Untergang, Instandhaltung, Verwertung oder vorzeitige Beendigung einseitig auf den Leasingnehmer, ohne Verschulden, Gegenleistung oder Auskunft angemessen zu berücksichtigen. § 307 BGB und die leasingtypische Risikoverteilung verlangen eine faire, transparente Zuordnung.",
    suggestion: "Restwert und Mehrerlös nachvollziehbar abrechnen, zufälligen Untergang und Verschleiß verursachungsgerecht zuordnen, Verwertung transparent machen und vorzeitige Beendigung ohne pauschale Alleinbelastung regeln.",
  },
  // 62g. Werbe- und Datenverarbeitungseinwilligung im Verbrauchervertrag ausgehebelt
  {
    type: "consumer_marketing_consent_deficit",
    title: "Werbe- und Datenverarbeitungseinwilligung im Verbrauchervertrag ausgehebelt",
    tags: ["dsgvo", "uwg", "verbraucher", "werbung", "einwilligung"],
    patterns: [
      /(?:Mit\s+(?:Abschluss|Nutzung)|durch\s+(?:Abschluss|Nutzung))[^\n]{0,220}?(?:willigt|Einwilligung|einverstanden)[^\n]{0,260}?(?:Werbung|Werbe|Marketing|Analyse|Produktverbesserung|Weitergabe)/i,
      /(?:Einwilligung|Einverst(?:ä|ae)ndnis)[^\n]{0,220}?(?:verbundenen\s+Unternehmen|Partnerunternehmen|Kooperationspartner)[^\n]{0,220}?/i,
      /(?:telefonischen\s+Kontaktaufnahmen|Telefonwerbung|Werbeanrufe)[^\n]{0,220}?(?:einverstanden|Einverst(?:ä|ae)ndnis)[^\n]{0,220}?/i,
      /(?:Nutzung\s+des\s+Dienstes)[^\n]{0,220}?(?:Einwilligung|gilt)[^\n]{0,220}?(?:als\s+erteilt|Widerspruch)/i,
      /(?:Weitergabe|(?:ü|ue)bermitteln)[^\n]{0,220}?(?:Partnerunternehmen|Dritte)[^\n]{0,260}?(?:Werbung|Widerspruch|Widerspruchsfrist)/i,
      /(?:Widerruf)[^\n]{0,220}?(?:Einwilligung)[^\n]{0,220}?(?:nur\s+schriftlich|nur\s+f(?:ü|ue)r\s+die\s+Zukunft|nicht\s+vorgesehen)/i,
      /(?:Nutzung\s+der\s+Website|Nutzung\s+des\s+Dienstes)[^\n]{0,240}?(?:erkl(?:ä|ae)rt\s+sich|einverstanden)[^\n]{0,260}?(?:Verarbeitung|Werbung|Weitergabe)/i,
      /(?:Partnerunternehmen)[^\n]{0,200}?(?:Werbung)[^\n]{0,240}?(?:Widerspruch)/i,
    ],
    severity: "hoch",
    why: "Die Klausel koppelt Werbe- oder Datenverarbeitungseinwilligungen an Vertragsschluss oder Nutzung, erstreckt sie auf verbundene Unternehmen oder erschwert den Widerruf. Art. 6 und 7 DSGVO, § 7 UWG und § 307 BGB verlangen eine freie, informierte und trennbare Einwilligung.",
    suggestion: "Werbeeinwilligungen getrennt und ausdrücklich einholen, nicht an den Vertragsschluss koppeln, auf konkrete Empfänger begrenzen und den Widerruf jederzeit einfachen Weges ermöglichen.",
  },
  // 62h. Verbrauchernebenentgelt ohne belastbaren Anlass
  {
    type: "consumer_ancillary_fee_deficit",
    title: "Verbrauchernebenentgelt ohne belastbaren Anlass",
    tags: ["bgb-307", "bgb-309", "verbraucher", "gebuehren", "nebenkosten"],
    patterns: [
      /(?:Mahnpauschale|Mahnkosten)[^\n]{0,240}?(?:Euro|Pauschale|berechnet|h(?:ö|oe)here[nr]?\s+Verzugsschaden)[^\n]{0,240}?(?:h(?:ö|oe)here[nr]?\s+Verzugsschaden|Nachweis|vorbehalten)/i,
      /(?:Inkassokosten|Inkassounternehmen)[^\n]{0,260}?(?:Kosten|Pauschale)[^\n]{0,220}?(?:unabh(?:ä|ae)ngig|tr(?:ä|ae)gt\s+der\s+Kunde)/i,
      /(?:Schlichtungsverfahren|Streitbeilegung)[^\n]{0,260}?(?:kostenpflichtig|Kosten)[^\n]{0,240}?(?:Kunde|Obsiegen)/i,
      /(?:Geltendmachung\s+von\s+Anspr(?:ü|ue)chen)[^\n]{0,240}?(?:Bearbeitungsgeb(?:ü|ue)hr|Geb(?:ü|ue)hr)[^\n]{0,220}?(?:voraus|nicht\s+bearbeitet)/i,
      /(?:Reaktivierung|Wiederfreischaltung)[^\n]{0,240}?(?:Geb(?:ü|ue)hr|Entgelt)[^\n]{0,240}?(?:Fehler\s+des\s+Anbieters|unabh(?:ä|ae)ngig)/i,
      /(?:Ausk(?:ü|ue)nfte|Auskunft)[^\n]{0,240}?(?:Bearbeitungsgeb(?:ü|ue)hr|Geb(?:ü|ue)hr)[^\n]{0,240}?(?:Datenschutz|Vertrags-\s*und\s*Abrechnungsdaten)/i,
      /(?:Transaktionsnachrichten|SMS)[^\n]{0,240}?(?:Kosten)[^\n]{0,200}?(?:Kunde|tr(?:ä|ae)gt)/i,
      /(?:Bearbeitungsgeb(?:ü|ue)hr)[^\n]{0,240}?(?:(?:Ä|Ae)nderung|Vorgang)[^\n]{0,240}?(?:Fehler\s+des\s+Anbieters|unabh(?:ä|ae)ngig)/i,
    ],
    severity: "hoch",
    why: "Die Klausel belastet Verbraucher mit Mahn-, Inkasso-, Reaktivierungs-, Auskunfts- oder Bearbeitungsentgelten unabhängig von einem belastbaren Anlass oder einem Verschulden des Anbieters. § 307 BGB, § 309 Nr. 5 BGB und § 312a BGB verlangen eine transparente, verursachungsgerechte und gesetzlich zulässige Entgeltregelung.",
    suggestion: "Nebenentgelte nur für nachgewiesene, gesetzlich zulässige Leistungen vorsehen; Mahn- und Inkassokosten am tatsächlichen Schaden ausrichten und gesetzlich geschuldete Auskünfte unentgeltlich erteilen.",
  },
  // 62. Verbraucherbestellprozess und Preistransparenz ausgehebelt
  // 62a. Handelsvertreter- oder Kommissionsabrechnung einseitig belastet
  {
    type: "commercial_agent_settlement_deficit",
    title: "Handelsvertreter- oder Kommissionsabrechnung einseitig belastet",
    tags: ["hgb-87", "hgb-87a", "hgb-87c", "hgb-89b", "handelsvertreter", "kommission"],
    patterns: [
      /(?:Handelsvertreter|Kommission(?:ä|ae)r|Kommittent)[^\n]{0,260}?(?:Provision|Provisionsanspruch)[^\n]{0,220}?(?:erlischt|entf(?:ä|ae)llt|verf(?:ä|ae)llt|zur(?:ü|ue)ckzuzahlen|R(?:ü|ue)ckbelastung|Stornoreserve)/i,
      /(?:Provision|Provisionsanspruch)[^\n]{0,180}?(?:erst|nur)[^\n]{0,160}?(?:vollst(?:ä|ae)ndig(?:e|en)?\s+(?:Zahlungseingang|vereinnahmt|erhalten|gezahlt|beglichen))[^\n]{0,240}?(?:erlischt|entf(?:ä|ae)llt|verf(?:ä|ae)llt|zur(?:ü|ue)ckzuzahlen)/i,
      /(?:Delkredere)[^\n]{0,240}?(?:ohne|keine)[^\n]{0,140}?(?:Provision|Verg(?:ü|ue)tung|Ausgleich)/i,
      /(?:Provisionssatz|Bemessungsgrundlage\s+der\s+Provision)[^\n]{0,180}?(?:einseitig|berechtigt)[^\n]{0,180}?(?:(?:ä|ae)ndern|anpassen)[^\n]{0,240}?(?:weder\s+widersprechen|nicht\s+widersprechen|nicht\s+aufl(?:ö|oe)sen)/i,
      /(?:Provision)[^\n]{0,180}?(?:H(?:ä|ae)lfte|halb|gek(?:ü|ue)rzt)[^\n]{0,240}?(?:unmittelbar|Direktabschluss|Mitwirkung)/i,
      /(?:Ausgleich(?:sanspruch)?)[^\n]{0,220}?(?:Viertel|H(?:ä|ae)lfte|begrenzt|ausgeschlossen|entf(?:ä|ae)llt)[^\n]{0,200}?(?:Jahresverg(?:ü|ue)tung|Kundenstamm|Vertragsverletzung|K(?:ü|ue)ndigung)/i,
      /(?:Buchauszug|Einsicht|Provisionsabrechnung)[^\n]{0,240}?(?:einmal\s+j(?:ä|ae)hrlich|nur\s+vor\s+Ort|Abschriften\s+(?:untersagt|nicht)|weitergehende\s+Abschriften\s+(?:nicht|werden\s+nicht))/i,
      /(?:Aufwendungen|Schulungen|Werbemittel|Vertriebskosten)[^\n]{0,240}?(?:Handelsvertreter|Kommission(?:ä|ae)r)[^\n]{0,200}?(?:eigene\s+Kosten|selbst|kein\s+Anspruch\s+auf\s+Aufwendungsersatz|mit\s+der\s+Provision\s+abgegolten)/i,
      /(?:Sammelabrechnung)[^\n]{0,240}?(?:einmal\s+j(?:ä|ae)hrlich|kein\s+Anspruch\s+auf\s+Abrechnung)[^\n]{0,200}?/i,
      /(?:Zur(?:ü|ue)ckbehaltung|zur(?:ü|ue)ckbehalten)[^\n]{0,240}?(?<!un)(?:streitige|k(?:ü|ue)nftige)[^\n]{0,180}?(?:Anspr(?:ü|ue)che|Sicherheitsleistung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verschiebt Provision, Delkredere, Aufwendungen oder Abrechnungsrechte einseitig auf den Handelsvertreter oder Kommissionär, ohne die gesetzliche Vergütungs- und Rechenschaftsordnung zu wahren. §§ 87, 87a, 87c und 89b HGB sowie § 307 BGB verlangen eine faire, nachvollziehbare Abrechnung.",
    suggestion: "Provision und Delkredere klar vergüten, Stornoreserven nur mit Ausgleich und Rückabwicklung vorsehen, Aufwendungsersatz regeln sowie Buchauszug und Einsichtsrechte nicht auf ein Minimum verkürzen.",
  },
  // 62b. Franchise-System einseitig vom Franchisegeber beherrscht
  {
    type: "franchise_system_dependency",
    title: "Franchise-System einseitig vom Franchisegeber beherrscht",
    tags: ["bgb-307", "franchise", "systembindung", "gebietsschutz"],
    patterns: [
      /(?:Franchisegeber(?:in)?)[^\n]{0,240}?(?:Nutzungsumfang|Umfang\s+der\s+Nutzung|Vertriebswege)[^\n]{0,220}?(?:einseitig|Anweisung|fest(?:legt|gesetzt)?)/i,
      /(?:Gebietsschutz)[^\n]{0,220}?(?:besteht\s+nicht|kein|nicht\s+vereinbart)[^\n]{0,240}?(?:Franchisenehmer|Kunden|beliefern)/i,
      /(?:Franchisenehmer)[^\n]{0,220}?(?:Bezug|Waren|Dienstleistungen)[^\n]{0,200}?(?:ausschlie(?:ß|ss)lich|nur)[^\n]{0,180}?(?:Franchisegeberin|Lieferanten)[^\n]{0,200}?(?:auch\s+soweit|g(?:ü|ue)nstiger|Markt)/i,
      /(?:Franchisegeber(?:in)?)[^\n]{0,220}?(?:Endverkaufspreise|Preise)[^\n]{0,200}?(?:festgesetzt|vorgegeben)[^\n]{0,240}?(?:Preisnachl(?:ä|ae)sse|Aktionspreise|Sonderangebote)[^\n]{0,140}?unzul(?:ä|ae)ssig/i,
      /(?:Franchisenehmer)[^\n]{0,240}?(?:Ladeneinrichtung|Einrichtung)[^\n]{0,220}?(?:ausschlie(?:ß|ss)lich|von\s+den\s+benannten\s+Lieferanten)[^\n]{0,220}?(?:erneuert|auf\s+eigene\s+Kosten)/i,
      /(?:Franchisegeber(?:in)?)[^\n]{0,240}?(?:Gesch(?:ä|ae)ftsr(?:ä|ae)ume|B(?:ü|ue)cher|Kassenaufzeichnungen)[^\n]{0,240}?(?:ohne\s+Anmeldung|jederzeit|Auskunft)/i,
      /(?:Werbefonds|Werbekostenzuschuss)[^\n]{0,240}?(?:entscheidet|allein)[^\n]{0,220}?(?:Rechenschaft|R(?:ü|ue)ckzahlung)[^\n]{0,140}?(?:nicht|kein)/i,
      /(?:Franchisegeber(?:in)?)[^\n]{0,240}?(?:ohne\s+Einhaltung\s+einer\s+Frist|fristlos)[^\n]{0,240}?(?:einzelne\s+Vorgabe|einmalige\s+Beanstandung)/i,
      /(?:Franchisenehmer)[^\n]{0,220}?(?:ausschlie(?:ß|ss)lich\s+Produkte\s+des\s+Systems|Sortimentsbindung)[^\n]{0,240}?(?:unabh(?:ä|ae)ngig\s+von\s+der\s+Nachfrage|gleichartige\s+Waren[^\n]{0,120}?untersagt)/i,
      /(?:Franchisenehmer)[^\n]{0,240}?(?:R(?:ü|ue)ckgabe|zur(?:ü|ue)ck)[^\n]{0,240}?(?:Kosten)[^\n]{0,160}?(?:R(?:ü|ue)ckgabe|Entsorgung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel macht den Franchisenehmer vom System, den Lieferanten, der Preisgestaltung oder den Kontrollrechten des Franchisegebers abhängig, ohne Ausgleich, Gebietsschutz oder belastbare Rechenschaft. Das ist an § 307 BGB, § 305c BGB und den kartellrechtlichen Grenzen zu messen.",
    suggestion: "Systemvorgaben transparent und einseitig nur aus sachlichem Grund ändern; Gebietsschutz und Marktbezug regeln, Preisbindungen vermeiden und Werbefonds sowie Kontrollrechte rechenschaftsfähig ausgestalten.",
  },
  // 62c. Lager-, Speditions- oder Kommissionsgut einseitig belastet
  {
    type: "logistics_custody_deficit",
    title: "Lager-, Speditions- oder Kommissionsgut einseitig belastet",
    tags: ["hgb-407", "hgb-416", "lagerung", "spedition", "kommissionsgut"],
    patterns: [
      /(?:Wertangabe|Wertdeklaration)[^\n]{0,240}?(?:nur|sp(?:ä|ae)testens)[^\n]{0,200}?(?:vorab|vor\s+der\s+Abholung|24\s+Stunden)[^\n]{0,240}?(?:nachtr(?:ä|ae)glich|nicht\s+ber(?:ü|ue)cksichtigt)/i,
      /(?:Fracht|Nebenkosten)[^\n]{0,240}?(?:pauschal|Aufschlag)[^\n]{0,220}?(?:nicht\s+belegt|kein\s+Nachweis|Nachweis[^\n]{0,80}?ausgeschlossen)/i,
      /(?:Inventar\s+des\s+Lagerhalters|Bestandsf(?:ü|ue)hrung)[^\n]{0,240}?(?:ma(?:ß|ss)geblich|Abweichungen)[^\n]{0,240}?(?:zu\s+Lasten|R(?:ü|ue)gefrist)/i,
      /(?:Lagerhalter|Lagerpfandrecht)[^\n]{0,240}?(?:Pfandrecht|alle\s+eingelagerten)[^\n]{0,240}?(?:gesamte\s+Gesch(?:ä|ae)ftsverbindung|ohne\s+Androhung|ohne\s+Wartefrist)/i,
      /(?:Einlagerer|Lagergut)[^\n]{0,240}?(?:Anmeldung|Zugriff)[^\n]{0,200}?(?:drei\s+Werktage|Gesch(?:ä|ae)ftszeiten)[^\n]{0,240}?(?:kein\s+fr(?:ü|ue)herer|dringender\s+Bedarf)/i,
      /(?:Standgeld)[^\n]{0,240}?(?:je|pro)[^\n]{0,100}?(?:Stunde|halben\s+Stunde)[^\n]{0,240}?(?:kein\s+Nachweis|Nachweis[^\n]{0,80}?nicht|Obergrenze[^\n]{0,80}?nicht)/i,
      /(?:Lagerhalter)[^\n]{0,240}?(?:umlagern|Zwischenlagerung)[^\n]{0,240}?(?:jederzeit|nicht\s+mit|Kosten[^\n]{0,100}?Einlagerer)/i,
      /(?:Lagerhalter)[^\n]{0,240}?(?:nicht\s+verpflichtet|Versicherung)[^\n]{0,240}?(?:Kosten|Risiko)[^\n]{0,140}?(?:Einlagerer)/i,
      /(?:Auslieferung)[^\n]{0,240}?(?:Freigabeschein|Zentrale)[^\n]{0,240}?(?:ausschlie(?:ß|ss)lich|nicht\s+vorliegt)[^\n]{0,200}?(?:Wartezeiten|Kosten)/i,
      /(?:Spediteur)[^\n]{0,240}?(?:weiteren\s+Spediteur|Vorunternehmer)[^\n]{0,240}?(?:Haftung[^\n]{0,100}?ausschlie(?:ß|ss)lich|nur\s+gegen\s+diesen|Anspr(?:ü|ue)che[^\n]{0,100}?nur)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlagert Wertdeklaration, Aufwendungen, Inventarrisiko, Pfandrecht, Zugriff oder Haftung im Lager- und Speditionsgeschäft einseitig auf den Einlagerer oder Auftraggeber. §§ 407 ff. und 416 ff. HGB sowie § 307 BGB verlangen eine nachvollziehbare, verursachungsgerechte Risikoverteilung.",
    suggestion: "Wertangaben und Nachweise fair ermöglichen, Aufschläge belegen, Inventar und Zugriff transparent regeln sowie Pfandrecht und Haftung auf den gesetzlichen Umfang begrenzen.",
  },
  // 62d. Verbraucherkredit ohne transparente Kosten und Schutzrechte
  {
    type: "consumer_credit_cost_transparency",
    title: "Verbraucherkredit ohne transparente Kosten und Schutzrechte",
    tags: ["bgb-491", "bgb-492", "bgb-495", "bgb-502", "verbraucherkredit", "darlehen", "finanzierung", "effektivzins", "ratenzahlung", "jahreszins"],
    patterns: [
      /(?:Darlehen|Kredit)[^\n]{0,240}?(?:Pflichtangaben|Angaben)[^\n]{0,200}?(?:fehlen|nicht\s+enth(?:ä|ae)lt|nicht\s+ausgewiesen)/i,
      /(?:effektiver\s+Jahreszins)[^\n]{0,240}?(?:Restschuldversicherung|Bearbeitungsgeb(?:ü|ue)hr|Zinsbindung|Kosten)[^\n]{0,200}?(?:au(?:ß|ss)er\s+Betracht|nicht\s+ber(?:ü|ue)cksichtigt|nicht\s+einbezogen)/i,
      /(?:Widerrufsbelehrung|Widerrufsrecht)[^\n]{0,260}?(?:zusammen\s+mit|erst\s+nach|sp(?:ä|ae)ter)[^\n]{0,200}?(?:Kontoauszug|Auszahlung|Vertragsschluss)/i,
      /(?:Auszahlung|Darlehenssumme)[^\n]{0,220}?(?:gek(?:ü|ue)rzt|zugeschlagen|einbehalten)[^\n]{0,220}?(?:Bearbeitungsentgelt|Vermittlungsprovision)[^\n]{0,200}?(?:nicht[^\n]{0,60}?ausgewiesen|nicht\s+kenntlich)/i,
      /(?:ohne|nur\s+mit)[^\n]{0,140}?Restschuldversicherung[^\n]{0,200}?(?:nicht\s+ausgezahlt|Voraussetzung|einbezogen)/i,
      /(?:Sondertilgung|Tilgung\s+au(?:ß|ss)erhalb)[^\n]{0,200}?(?:ausgeschlossen|nicht\s+m(?:ö|oe)glich)/i,
      /(?:Sollzins)[^\n]{0,240}?(?:erh(?:ö|oe)ht|angepasst|steigt)[^\n]{0,240}?(?:nicht[^\n]{0,60}?mitgeteilt|ohne\s+Mitteilung|internen)/i,
      /(?:Fremdw(?:ä|ae)hrung|Schweizer\s+Franken)[^\n]{0,240}?(?:Wechselkurs|Kursrisiko)[^\n]{0,240}?(?:Aufkl(?:ä|ae)rung[^\n]{0,60}?nicht|ohne\s+Aufkl(?:ä|ae)rung|Obergrenze)/i,
      /(?:Verzicht)[^\n]{0,200}?(?:Widerrufsrecht)[^\n]{0,240}?(?:Rabatt|Auszahlung|Gegenleistung)/i,
      /(?:Einwendungen)[^\n]{0,200}?(?:verbundenen\s+Gesch(?:ä|ae)ft)[^\n]{0,200}?(?:nicht\s+entgegenhalten|ausgeschlossen)/i,
      /(?:Kontostandsabfrage|Saldenmitteilung)[^\n]{0,220}?(?:berechnet|\bEntgelt\b)[^\n]{0,160}?/i,
      /(?:Widerrufsbelehrung)[^\n]{0,240}?(?:keine\s+Frist|Rechtsfolgen|Hinweise)[^\n]{0,240}?(?:fehlen|nicht)/i,
      /(?:Darlehensnehmer)[^\n]{0,240}?(?:einzigen\s+Rate|Verzug)[^\n]{0,240}?(?:sofort\s+f(?:ä|ae)llig|Restbetrag)[^\n]{0,180}?(?:ohne\s+Mahnung|ohne\s+Fristsetzung)/i,
      /(?:Bank)[^\n]{0,240}?(?:Verm(?:ö|oe)gensverh(?:ä|ae)ltnisse|Werthaltigkeit[^\n]{0,80}?Sicherheiten|Sicherheiten[^\n]{0,80}?nicht\s+mehr\s+ausreichend)[^\n]{0,240}?(?:k(?:ü|ue)ndigen|sofortige\s+R(?:ü|ue)ckzahlung|weitere\s+Sicherheiten)/i,
      /(?:Verzugsgeb(?:ü|ue)hr)[^\n]{0,200}?(?:zus(?:ä|ae)tzlich|neben)[^\n]{0,140}?(?:Verzugszins)/i,
      /(?:Übertragung\s+des\s+Darlehens)[^\n]{0,240}?(?:Zustimmung[^\n]{0,80}?nicht|ohne\s+Zustimmung)/i,
      /(?:Umschuldung)[^\n]{0,240}?(?:Bearbeitungs|Vermittlungskosten|Tilgungspause)/i,
    ],
    severity(s) {
      // § 490 Abs. 2 BGB: the statutory right to terminate on a material
      // deterioration with three months' notice is not a transparency defect.
      // Only a shorter notice or a lower threshold makes the clause unfair.
      if (
        /(?:wesentlich\w*|nachhaltig\w*)\s+Verschlechterung[^.!?;:\n]{0,180}?(?:drei|3)\s*Monate[^.!?;:\n]{0,100}?k(?:ü|ue)ndig/i.test(s) ||
        /(?:drei|3)\s*Monate[^.!?;:\n]{0,100}?k(?:ü|ue)ndig[^.!?;:\n]{0,180}?(?:wesentlich\w*|nachhaltig\w*)\s+Verschlechterung/i.test(s)
      ) {
        return null;
      }
      return "hoch";
    },
    why: "Die Klausel versteckt Kosten, erschwert den Widerruf oder nimmt dem Darlehensnehmer gesetzliche Schutzrechte bei Zins, Sicherheiten, Sondertilgung oder verbundenem Geschäft. §§ 491, 492, 495, 499, 502 BGB und § 307 BGB verlangen vollständige Kostentransparenz und belastbare Widerrufs- und Rückzahlungsrechte.",
    suggestion: "Alle Kreditkosten einschließlich Nebenkosten und Versicherungen ausweisen, Widerruf und Rechtsfolgen vollständig belehren sowie Sondertilgung, Zinsanpassung und Sicherheiten gesetzmäßig ausgestalten.",
  },
  // 62e. Reisevertragliche Risiken und Erstattungen einseitig verlagert
  {
    type: "travel_terms_imbalance",
    title: "Reisevertragliche Risiken und Erstattungen einseitig verlagert",
    tags: ["bgb-651a", "bgb-651c", "bgb-651d", "bgb-651e", "reisevertrag"],
    patterns: [
      /(?:Restbetrag|Restzahlung)[^\n]{0,240}?(?:Sicherungsschein|Reiseunterlagen)[^\n]{0,240}?(?:erst\s+nach|vor\s+Aush(?:ä|ae)ndigung|kein\s+Anspruch)/i,
      /(?:M(?:ä|ae)ngel)[^\n]{0,240}?(?:ausschlie(?:ß|ss)lich|nur)[^\n]{0,200}?(?:Reiseleitung|Urlaubsort)[^\n]{0,240}?(?:nach\s+der\s+R(?:ü|ue)ckkehr[^\n]{0,100}?ausgeschlossen|keine\s+Anspr(?:ü|ue)che)/i,
      /(?:Fremdleistungen)[^\n]{0,240}?(?:keine\s+Einstandspflicht|Haftung[^\n]{0,100}?ausgeschlossen)[^\n]{0,240}?(?:Leistungstr(?:ä|ae)ger|Anspr(?:ü|ue)che[^\n]{0,100}?ausschlie(?:ß|ss)lich)/i,
      /(?:Erstattung)[^\n]{0,240}?(?:acht\s+Wochen|Insolvenzverfahren)[^\n]{0,240}?(?:Pr(?:ü|ue)fung|gepr(?:ü|ue)ft|Beendigung)/i,
      /(?:Erstattung)[^\n]{0,240}?(?:Pr(?:ü|ue)fung|gepr(?:ü|ue)ft)[^\n]{0,240}?(?:acht\s+Wochen|Insolvenzverfahren)/i,
      /(?:Einreisedokumente|Visa|Impfnachweise)[^\n]{0,240}?(?:allein|ausschlie(?:ß|ss)lich)[^\n]{0,200}?(?:Reisenden|obliegt)[^\n]{0,240}?(?:nicht\s+erstattet|Mehrkosten)/i,
      /(?:Versp(?:ä|ae)tungen|Annullierungen)[^\n]{0,240}?(?:Fluggesellschaft|Luftfrachtf(?:ü|ue)hrer)[^\n]{0,240}?(?:Anspr(?:ü|ue)che[^\n]{0,100}?ausgeschlossen|ausschlie(?:ß|ss)lich)/i,
      /(?:Zusatzoptionen|Wahlleistungen)[^\n]{0,240}?(?:gestrichen|disponibel)[^\n]{0,240}?(?:Reisepreis[^\n]{0,80}?nicht\s+angepasst|kein\s+Anspruch)/i,
      /(?:Umbuchung)[^\n]{0,240}?(?:Entgelt|Geb(?:ü|ue)hr)[^\n]{0,240}?(?:gilt\s+als\s+R(?:ü|ue)cktritt|Stornokosten)/i,
      /(?:Kartenentgelte)[^\n]{0,240}?(?:einbehalten|nicht\s+ausgewiesen|nicht\s+ausgenommen)/i,
      /(?:Bearbeitungsgeb(?:ü|ue)hr)[^\n]{0,240}?(?:jede\s+(?:Ä|Ae)nderung|Wechsel\s+der\s+Reiseteilnehmer)[^\n]{0,240}?(?:Mitteilung\s+des\s+Veranstalters|auch\s+dann)/i,
      /(?:Anreise|Parken|Übernachtung)[^\n]{0,240}?(?:Reisende|Kosten)[^\n]{0,240}?(?:Annullierung[^\n]{0,100}?kein\s+Anspruch|kein\s+Anspruch\s+gegen\s+den\s+Veranstalter)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlagert Zahlungs-, Mängel-, Erstattungs- oder Ausfallrisiken einseitig auf den Reisenden und schneidet gesetzliche Ansprüche gegen den Reiseveranstalter ab. §§ 651a, 651c, 651d, 651e und 651m BGB sowie § 307 BGB verlangen eine faire Risiko- und Erstattungsordnung.",
    suggestion: "Sicherungsschein vor Restzahlung aushändigen, Mängelanzeige nicht auf den Urlaubsort verkürzen, Fremdleistungen und Flugverspätungen gesetzmäßig zuordnen und Erstattungen unverzüglich ohne unangemessene Prüfungsfristen leisten.",
  },
  // 62. Verbraucherbestellprozess und Preistransparenz ausgehebelt
  {
    type: "consumer_ordering_deficit",
    title: "Verbraucherbestellprozess oder Preistransparenz ausgehebelt",
    tags: ["bgb-312j", "bgb-355", "pangv", "verbraucher", "button-loesung"],
    patterns: [
      /(?:bestell|kauf)[^.!?;:\n]{0,140}?(?:schaltfläche|button)[^.!?;:\n]{0,200}?(?:weiter|keine|ohne)[^.!?;:\n]{0,160}?(?:zahlungspflicht|beschriftung|jetzt\s+kaufen)/i,
      /(?:vertrag\s+kommt\s+zustande|vertragsschluss)[^.!?;:\n]{0,200}?(?:untätigkeit|nicht\s+innerhalb|nicht\s+abbricht|vorausgewählt)/i,
      /(?:widerrufsfrist|widerrufsrecht)[^.!?;:\n]{0,200}?(?:sieben|7|verkürzt|erlöscht)[^.!?;:\n]{0,180}?(?:übergabe|versand|belehrung|bestellung)/i,
      /(?:grundpreis|endpreis)[^.!?;:\n]{0,200}?(?:nicht|erst\s+im\s+letzten|vorenthalten|nicht\s+ausgewiesen)/i,
      /(?:kartenzahlung|kreditkarte)[^.!?;:\n]{0,160}?(?:zuschlag|gebühr|aufschlag)/i,
      /(?:bonus|gutschein)[^.!?;:\n]{0,160}?(?:verfall|verfällt|erlöscht)[^.!?;:\n]{0,200}?(?:ohne|keine)[^.!?;:\n]{0,140}?(?:ankündigung|erinnerung|gutschrift|auszahlung)/i,
      /(?:kredit|darlehen)[^.!?;:\n]{0,180}?(?:voraussetzung|bedingung)[^.!?;:\n]{0,140}?(?:versicherung|restschuldversicherung)/i,
      /(?:automatisiert|scoring)[^.!?;:\n]{0,200}?(?:entscheidung|bonität)[^.!?;:\n]{0,180}?(?:ohne|keine)[^.!?;:\n]{0,120}?(?:erläuterung|überprüfung|mensch)/i,
      /(?:bestellung|vertragsschluss)[^.!?;:\n]{0,180}?(?:einverstanden|einwilligung)[^.!?;:\n]{0,180}?(?:werbung|angebote|e-?mail|sms|telefon)/i,
      /(?:vorfälligkeitsentschädigung|vorzeitige\s+rückzahlung)[^.!?;:\n]{0,180}?(?:prozent|pauschal|entschädigung)[^.!?;:\n]{0,180}?(?:nicht\s+offengelegt|ersparte\s+zinsen|nicht\s+angerechnet)/i,
      /(?:nutzerinhalte|bilder|texte|videos)[^.!?;:\n]{0,180}?(?:werbung|verwenden|verwerten)[^.!?;:\n]{0,180}?(?:ohne|keine)[^.!?;:\n]{0,120}?(?:urheber|vergütung|einwilligung)/i,
      // Generalform: Preisbestandteile oder Zahlungspflicht werden erst nach der
      // Bestellung offengelegt bzw. der Bestellbutton verschleiert sie.
      /(?:schaltfläche|button|klick)[^.!?;:\n]{0,180}?(?:weiter|anmelden|bestellen)[^.!?;:\n]{0,180}?(?:zahlungspflicht|kostenpflichtig|abonnement)[^.!?;:\n]{0,140}?(?:nicht|keine|ergibt\s+sich|entsteht\s+erst)/i,
      /(?:preis|preisangaben)[^.!?;:\n]{0,180}?(?:versandkosten|preisbestandteile|gebühr)[^.!?;:\n]{0,180}?(?:nach|erst\s+nach)[^.!?;:\n]{0,90}?(?:bestellung|vertragsschluss|per\s+e-mail)/i,
      /(?:versandkosten|preisbestandteile|weitere\s+kosten)[^.!?;:\n]{0,180}?(?:nach|erst\s+nach)[^.!?;:\n]{0,90}?(?:bestellung|vertragsschluss|per\s+e-mail)[^.!?;:\n]{0,100}?(?:mitgeteilt|berechnet|offengelegt)/i,
      /(?:zusätzlich|gesondert)[^.!?;:\n]{0,90}?(?:gebühr|kosten|aufschlag)[^.!?;:\n]{0,140}?(?:nicht\s+(?:im|enthalten)|ohne\s+hinweis|verstehen\s+sich\s+ohne)/i,
      /(?:mahnpauschale|inkassokosten|bearbeitungspauschale|rücksendekosten|reaktivierungsgebühr)[^.!?;:\n]{0,180}?(?:ohne\s+nachweis|unabhängig|pauschal|in\s+voller\s+höhe)/i,
      /(?:gutschein|bonus|punkte)[^.!?;:\n]{0,160}?(?:verfall|verfällt|erlöscht)[^.!?;:\n]{0,160}?(?:ohne|keine)[^.!?;:\n]{0,100}?(?:hinweis|auszahlung|verlängerung)/i,
      /(?:bewertung|kritik)[^.!?;:\n]{0,180}?(?:nur|ausschließlich)[^.!?;:\n]{0,140}?(?:positiv|vier\s+von\s+fünf|ohne\s+begründung|unterlassen)/i,
      /(?:wiedereinstiegsgebühr|anmeldegebühr)[^.!?;:\n]{0,180}?(?:erneut|in\s+voller\s+höhe|vollständig)/i,
      /(?:gutschein|bonus|punkte)[^.!?;:\n]{0,180}?(?:verfall|verfällt|erlöscht)[^.!?;:\n]{0,180}?(?:barauszahlung|verrechnung|verlängerung|ersatzlos)[^.!?;:\n]{0,100}?(?:ausgeschlossen|nicht\s+möglich|nicht\s+vorgesehen)/i,
      /(?:kündigung|beendigung)[^.!?;:\n]{0,160}?(?:ausschließlich|nur)[^.!?;:\n]{0,100}?(?:telefon|hotline|post|schriftlich)/i,
      /(?:widerspruch|abmeldung)[^.!?;:\n]{0,160}?(?:ausschließlich|nur)[^.!?;:\n]{0,100}?(?:schriftlich|post|telefon)/i,
      /(?:kundenkonten?|konto)[^.!?\n]{0,200}?(?:inaktiv|nicht\s+genutzt)[^.!?\n]{0,180}?(?:gel(?:ö|oe)scht|geschlossen)[^.!?\n]{0,180}?(?:ohne\s+mitteilung|wiederherstellung[^.!?\n]{0,50}ausgeschlossen|datenexport)/i,
      /(?:anbieter|betreiber|wir)[^.!?;:\n]{0,180}?(?:kundenkonten?|konto)[^.!?;:\n]{0,180}?(?:l(?:ö|oe)schen|schlie(?:ß|ss)en)[^.!?;:\n]{0,180}?(?:wiederherstellung|datenexport|guthaben)[^.!?;:\n]{0,100}?(?:ausgeschlossen|verf(?:ä|ae)llt|nicht\s+m(?:ö|oe)glich)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verkürzt den gesetzlichen Verbraucherschutz im Bestellprozess: Zahlungspflicht oder Widerrufsrecht werden nicht klar, Preise nicht vollständig, Zustimmung nicht getrennt oder Verbraucherrechte nur gegen Hürden eingeräumt. § 312j BGB, §§ 355 ff. BGB, PAngV und § 307 BGB verlangen eine transparente, vorausgehende und widerrufliche Vereinbarung.",
    suggestion: "Bestellbutton eindeutig beschriften, Zahlungspflicht und Gesamtpreis vor Abgabe anzeigen, Widerruf ohne Zusatzhürden ermöglichen und optionale Werbung oder Versicherungen getrennt opt-in einholen.",
  },
  // 63. Zugang zu Gericht oder Schiedsverfahren faktisch versperrt
  {
    type: "arbitration_access_barrier",
    title: "Zugang zu Gericht oder Schiedsverfahren faktisch versperrt",
    tags: ["bgb-307", "zpo", "schiedsverfahren", "rechtsschutz"],
    patterns: [
      /(?:schiedsgericht|schiedsverfahren|arbitration)[^.!?;:\n]{0,240}?(?:kostenvorschuss|kosten\s+des\s+verfahrens|gebühren|fees)[^.!?;:\n]{0,200}?(?:vorstrecken|tragen|vorschuss|advance)/i,
      /(?:schiedskosten|schiedsgebühren)[^.!?;:\n]{0,180}?(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,120}?(?:vorstrecken|tragen|übernehmen|vorschuss)/i,
      /(?:kunde|auftraggeber|besteller)[^.!?;:\n]{0,180}?(?:schiedskosten|schiedsgebühren)[^.!?;:\n]{0,160}?(?:vorstrecken|tragen|übernehmen|vorschuss)/i,
      /(?:schiedsgericht|schiedsverfahren|arbitration)[^.!?;:\n]{0,200}?(?:sitz|seat)[^.!?;:\n]{0,140}?(?:anbieter|veranstalter|provider|customer)/i,
      /(?:jury|geschworenen)[^.!?;:\n]{0,180}?(?:verzicht|waive|waiver)/i,
      /(?:gerichtsstand|rechtsweg)[^.!?;:\n]{0,200}?(?:ausschließlich|ausgeschlossen)[^.!?;:\n]{0,140}?(?:schieds|sitz|anbieter|veranstalter)/i,
      /arbitration[^.!?;:\n]{0,180}?(?:advance\s+all\s+arbitration\s+fees|provider'?s\s+legal\s+costs)/i,
      /(?:schiedsklausel|schiedsgericht|schiedsverfahren)[^.!?\n]{0,220}?(?:kostenvorschuss|vorschuss)[^.!?\n]{0,120}?(?:antragsteller|kunde|auftraggeber|besteller)/i,
      /(?:schiedsklausel|schiedsgericht|schiedsverfahren)[^.!?\n]{0,240}?(?:antragsteller|kunde|auftraggeber|besteller)[^.!?\n]{0,160}?(?:kostenvorschuss|vorschuss)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlagert Streitigkeiten in ein Schieds- oder Juryverfahren mit Kostenvorschuss, Anbietersitz oder Rechtswegausschluss und macht den gesetzlichen Rechtsschutz faktisch unerreichbar. Das ist an § 307 BGB, § 1031 ZPO und dem Justizgewährleistungsanspruch zu messen.",
    suggestion: "Gesetzlichen Gerichtsstand und Rechtsweg offenlassen; Schiedsklauseln nur mit ausgewogener Kostenregelung, neutralem Sitz und klarer Erreichbarkeit für beide Seiten vereinbaren.",
  },
  // 85. Abfindung oder Aufhebungsvereinbarung an einseitige Bedingungen geknüpft
  {
    type: "employment_severance_settlement_deficit",
    title: "Abfindung oder Aufhebungsvereinbarung einseitig an Bedingungen geknüpft",
    tags: ["bgb-307", "kschg", "aufhebung", "abfindung"],
    patterns: [
      /Abfindung[^\n]{0,220}?(?:nur\s+(?:dann\s+)?(?:ausgezahlt|gezahlt)|erst\s+(?:dann\s+)?ausgezahlt)[^\n]{0,280}?(?:keine\s+Klage|Klage[^\n]{0,80}?(?:erhebt|erhoben)|Ausgleichsquittung|Verzicht(?:serkl\u00e4rung)?|Widerruf)/i,
      /(?:Abfindung[^\n]{0,260}?(?:verf\u00e4llt|verringert|gek\u00fcrzt|zur\u00fcckzuzahlen|zur\u00fcckzufordern|verrechn\w+|in\s+Raten|Monatsraten)|(?:verringert|gek\u00fcrzt|verrechn\w+|verf\u00e4llt|Monatsraten)[^\n]{0,180}?Abfindung)[^\n]{0,260}?/i,
      /Abfindung[^\n]{0,240}?(?:Arbeitslosengeld|Transfergesellschaft|Sozialleistungen|anderweitige[rn]?\s+(?:Besch\u00e4ftigung|Verdienst))[^\n]{0,260}?(?:Anrechnung|gek\u00fcrzt|erstatten|Nachteile)/i,
      /Abfindung[^\n]{0,240}?(?:\u00f6ffentlich|\u00c4u\u00dferung)[^\n]{0,220}?(?:verf\u00e4llt|ersatzlos)/i,
    ],
    severity: "hoch",
    why: "Die Klausel macht die Abfindung oder die Aufhebungsvereinbarung von einem Klageverzicht, einer Ausgleichsquittung, einer Rückzahlung oder einer einseitigen Kürzung abh\u00e4ngig. \u00a7 307 Abs. 1 BGB, \u00a7 4 KSchG, \u00a7 17 KSchG und \u00a7 779 BGB verlangen eine freie, transparente und nicht an gesetzliche Schutzrechte gekoppelte Beendigungsregelung.",
    suggestion: "Abfindung ohne Kopplung an Klageverzicht oder Ausgleichsquittung zahlen, gesetzliche K\u00fcndigungsschutzrechte und Betriebsratsbeteiligung offenlassen und K\u00fcrzungen nur nach nachvollziehbarer, beiderseits vereinbarter Grundlage vornehmen.",
  },
  // 86. Variable Verg\u00fctung oder Sonderzahlung einseitig zur\u00fcckgefordert
  {
    type: "employment_variable_pay_clawback_deficit",
    title: "Variable Verg\u00fctung oder Sonderzahlung einseitig zur\u00fcckgefordert",
    tags: ["bgb-307", "arbeitsrecht", "bonus", "provision", "sonderzahlung"],
    fastTest: /(?:weihnachtsgeld|bonus|boni|tantieme|provision|sonderzahlung|zielbonus|gratifikation)/i,
    patterns: [
      /(?=[^\n]{0,500}?(?:Arbeitgeber|Arbeitnehmer|Arbeitsverh\u00e4ltnis))(?:Weihnachtsgeld|Bonus|Boni|Tantieme|Tantiemen|Provision(?:en)?|Sonderzahlung(?:en)?|Zielbonus|Gratifikation)[^\n]{0,300}?(?:zur\u00fcckzuzahlen|zur\u00fcckzufordern|\bR\u00fcckzahlung\b|\bR\u00fcckforderung\b|vollst\u00e4ndig\s+zu\s+erstatten|verf\u00e4llt|entf\u00e4llt|kein(?:en)?\s+Anspruch|unter\s+dem\s+Vorbehalt)[^\n]{0,220}?/i,
      /(?:Sonderzahlung|Bonus|Provision)[^\n]{0,200}?(?:freiwillig|ohne\s+Anerkennung)[^\n]{0,220}?(?:kein\s+Anspruch|nicht\s+herleiten)/i,
      /(?:Zielbonus|Ziele)[^\n]{0,200}?(?:legt\s+der\s+Arbeitgeber|einseitig)[^\n]{0,220}?(?:kein\s+Anspruch|Mindestpr\u00e4mie)/i,
    ],
    severity: "hoch",
    why: "Die Klausel unterwirft bereits verdiente oder wiederholt gew\u00e4hrte variable Verg\u00fctung einem einseitigen R\u00fcckzahlungs-, Verfalls- oder Freiwilligkeitsvorbehalt. \u00a7 307 Abs. 1 BGB, \u00a7 611a BGB und \u00a7 812 BGB verlangen klare Erwerbsbedingungen und eine belastbare Grundlage f\u00fcr R\u00fcckforderungen.",
    suggestion: "Bonusziele und Erwerbsbedingungen transparent und nachtr\u00e4glich nicht einseitig \u00e4nderbar regeln; R\u00fcckforderungen nur bei ausdr\u00fccklicher, wirksamer Vereinbarung und nicht f\u00fcr bereits erdiente Anspr\u00fcche vorsehen.",
  },
  // 87. Arbeitszeit, Abruf oder \u00dcberstunden einseitig verschoben
  {
    type: "employment_working_time_flexibility_deficit",
    title: "Arbeitszeit, Abruf oder \u00dcberstunden einseitig verschoben",
    tags: ["bgb-307", "arbeitsrecht", "arbeitszeit", "abruf", "ueberstunden"],
    patterns: [
      /(?:Arbeit\s+auf\s+Abruf|\bAbruf\b)[^\n]{0,260}?(?:am\s+Vorabend|ohne\s+Ank\u00fcndigungsfrist|jederzeit|mindestens\s+\w+\s+Stunden|Mindest(?:stunden|arbeitszeit)|kein\s+Anspruch)[^\n]{0,220}?/i,
      /(?:Wochenarbeitszeit|Arbeitszeit|Vollzeit)[^\n]{0,240}?(?:einseitig|reduziert|verk\u00fcrzt|nur\s+mit\s+Zustimmung|zustimmt|Zustimmung\s+des\s+Arbeitnehmers\s+nicht)[^\n]{0,220}?/i,
      /(?:einseitig|reduziert|verk\u00fcrzt)[^\n]{0,220}?(?:Wochenarbeitszeit|Arbeitszeit|Vollzeit)[^\n]{0,220}?/i,
      /(?:Vertrauensarbeitszeit|Zeiterfassung)[^\n]{0,260}?(?:nicht\s+erfasst|erfasst[^\n]{0,80}?nicht|keine\s+Zeiterfassung|nur[^\n]{0,80}?angeordnet)[^\n]{0,220}?/i,
      /(?:\u00dcberstunden|Mehrarbeit)[^\n]{0,240}?(?:Pauschale|abgegolten)[^\n]{0,240}?(?:Grenze|Nachweis|entf\u00e4llt)/i,
      /(?:Pauschale|abgegolten)[^\n]{0,220}?(?:\u00dcberstunden|Mehrarbeit)[^\n]{0,240}?(?:Grenze|Nachweis|entf\u00e4llt)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verschiebt Arbeitszeit, Abruf oder \u00dcberstunden einseitig zulasten des Arbeitnehmers, ohne Ank\u00fcndigungsfrist, Mitbestimmung oder nachvollziehbare Erfassung. \u00a7 307 Abs. 1 BGB, \u00a7 12 TzBfG und \u00a7 3 ArbZG verlangen eine transparente, planbare und gesetzlich begrenzte Arbeitszeitregelung.",
    suggestion: "Arbeitszeit und Abruf mit Ank\u00fcndigungsfrist, Mindestumfang und R\u00fcckkehrrecht regeln; \u00dcberstunden erfassen und nur im gesetzlichen Rahmen pauschal abgelten.",
  },
  // 88. Befristung ohne Sachgrund oder einseitig verl\u00e4ngert
  {
    type: "employment_fixed_term_deficit",
    title: "Befristung ohne Sachgrund oder einseitig verl\u00e4ngert",
    tags: ["bgb-307", "tzbfg", "befristung", "kettenbefristung", "bedingung", "drittgeschaeft", "aufloesende_bedingung"],
    patterns: [
      /(?:Befristung|befristete[srn]?\s+Arbeitsverh\u00e4ltnis|Kettenbefristung)[^\n]{0,300}?(?:ohne\s+Sachgrund|ohne\s+Angabe\s+eines\s+sachlichen\s+Grundes|Sachgrund[^\n]{0,120}?nicht\s+genannt|ein\s+Ende\s+ist\s+nicht\s+absehbar)/i,
      /(?:Arbeitsvertrag|Vertrag)[^\n]{0,220}?(?:Dauer\s+von|f\u00fcr\s+die\s+Dauer)[^\n]{0,260}?(?:ohne\s+Angabe\s+eines\s+sachlichen\s+Grundes|ein\s+Ende\s+ist\s+nicht\s+absehbar)/i,
      /(?:Befristung|Endzeitpunkt|Vertragslaufzeit)[^\n]{0,280}?(?:einseitig|nach\s+hinten|verschieben|verl\u00e4ngern)[^\n]{0,220}?/i,
      /(?:Entfristung|Weiterbesch\u00e4ftigung)[^\n]{0,240}?(?:besteht\s+nicht|Anspruch[^\n]{0,80}nicht|ausgeschlossen)/i,
    ],
    severity: "hoch",
    why: "Die Klausel reiht Befristungen ohne Sachgrund aneinander, verschiebt das Befristungsende einseitig oder schlie\u00dft Entfristungsanspr\u00fcche aus. \u00a7 307 Abs. 1 BGB, \u00a7 14 TzBfG und \u00a7 16 TzBfG verlangen einen nachvollziehbaren Sachgrund, Schriftform und klare Rechtsfolgen.",
    suggestion: "Befristungen nur mit dokumentiertem Sachgrund und in der gesetzlichen H\u00f6chstdauer vereinbaren; das Ende nicht einseitig verschieben und Entfristungsrechte ausdr\u00fccklich offenlassen.",
  },
  // 89. Gesellschafterausscheiden unter Wert oder nur gegen Verzicht
  {
    type: "corporate_shareholder_exit_deficit",
    title: "Gesellschafterausscheiden unter Wert oder nur gegen Verzicht",
    tags: ["bgb-307", "gesellschaftsrecht", "abfindung", "buchwert", "verzicht"],
    patterns: [
      /(?=[^\n]{0,400}?(?:Gesellschafter|Gesch\u00e4ftsanteil|Gesellschaftsvertrag))(?:Abfindung|Gesch\u00e4ftsanteil|Auseinandersetzungsguthaben)[^\n]{0,280}?(?:Buchwert|Nennbetrag|h\u00e4lftigen\s+Buchwert|60\s*Prozent)[^\n]{0,280}?(?:Verkehrswert|Marke|Kundenstamm|stille\s+Reserven|nicht\s+ber\u00fccksichtigt|au\u00dfer\s+Betracht)/i,
      /Gesellschafter[^\n]{0,220}?Abfindung[^\n]{0,220}?h\u00e4lftigen\s+Buchwert[^\n]{0,180}?/i,
      /Gesch\u00e4ftsanteil[^\n]{0,220}?h\u00e4lftigen\s+Buchwert[^\n]{0,260}?(?:stille\s+Reserven|Marke|Kundenstamm)/i,
      /(?:60\s*Prozent[^\n]{0,120}?Buchwert|Abfindung[^\n]{0,220}?(?:Nennbetrag|h\u00e4lftigen\s+Buchwert|60\s*Prozent))[^\n]{0,160}?/i,
      /(?:Auseinandersetzungsguthaben|Verzichtserkl\u00e4rung)[^\n]{0,260}?/i,
      /Gesellschafter[^\n]{0,220}?Abfindung[^\n]{0,220}?Ausgleichsquittung[^\n]{0,180}?/i,
      /(?:ordentliche\s+K\u00fcndigung)[^\n]{0,240}?(?:nur|ausschlie\u00dflich)[^\n]{0,120}?Gesellschaft[^\n]{0,220}?(?:gebunden|nicht\s+ordentlich)/i,
    ],
    severity: "hoch",
    why: "Die Klausel bewertet den ausscheidenden Gesch\u00e4ftsanteil unter Verkehrswert, koppelt die Auszahlung an einen Verzicht oder nimmt dem Gesellschafter das ordentliche K\u00fcndigungsrecht. \u00a7 307 Abs. 1 BGB, \u00a7 738 BGB und \u00a7 34 GmbHG verlangen eine faire, transparente und nicht einseitig verk\u00fcrzte Abfindung.",
    suggestion: "Abfindung am Verkehrswert einschlie\u00dflich stiller Reserven und immaterieller Werte ausrichten, Auszahlung nicht an einen Globalverzicht koppeln und gesellschaftsvertragliche Austrittsrechte ausgewogen regeln.",
  },
  // 90. Minderheitenschutz in der Gesellschafterversammlung ausgehebelt
  {
    type: "corporate_shareholder_governance_deficit",
    title: "Minderheitenschutz in der Gesellschafterversammlung ausgehebelt",
    tags: ["bgb-307", "gesellschaftsrecht", "stimmbindung", "mehrheit", "minderheitenschutz"],
    patterns: [
      /(?:Gesellschafter|Gesellschafterversammlung)[^\n]{0,260}?(?:Stimmrecht|Stimmabgabe|abzustimmen|Stimmen|Weisung|Beschluss)[^\n]{0,260}?(?:bindend|gebunden|Weisung\s+des|Mehrheit)[^\n]{0,220}?/i,
      /Stimmabgabe[^\n]{0,220}?bindende\s+Weisung[^\n]{0,180}?/i,
      /(?:Beirat|Vorsitzende[rn]?\s+des\s+Beirats|Mehrheitsgesellschafter)[^\n]{0,280}?(?:entscheidet|Beschl\u00fcsse|Weisung)[^\n]{0,280}?(?:bindend|allein|f\u00fcr\s+alle\s+Gesellschafter)/i,
      /Beirat[^\n]{0,320}?Beschl\u00fcsse[^\n]{0,120}?bindend[^\n]{0,160}?/i,
      /entscheidet[^\n]{0,180}?(?:Beirat|Vorsitzende[rn]?\s+des\s+Beirats|Mehrheitsgesellschafter)[^\n]{0,180}?(?:bindend|allein)/i,
      /(?:Mehrheit)[^\n]{0,240}?(?:Rechte|Gewinnbeteiligung|Auskunftsrechte|Leistungspflichten)[^\n]{0,240}?(?:ge\u00e4ndert|\u00e4ndern|unterwirft)/i,
      /(?:Restrukturierungsplan|Plan)[^\n]{0,280}?(?:Mehrheit|Gruppenbildung|Abstimmung)[^\n]{0,280}?(?:ausgeschlossen|ohne\s+R\u00fccksicht|alle\s+Gl\u00e4ubiger)/i,
      /(?:Auskunfts?-|Einsichts?)(?:rechte|anspr\u00fcche)?[^\n]{0,220}?(?:Gesellschafter)[^\n]{0,220}?(?:ausschlie\u00dflich|beschr\u00e4nkt|nicht\s+geschuldet)/i,
      /Gesellschafter[^\n]{0,220}?(?:Auskunft|Einsicht)[^\n]{0,220}?(?:ausschlie\u00dflich|beschr\u00e4nkt|nicht\s+geschuldet)/i,
    ],
    severity: "hoch",
    why: "Die Klausel entzieht der Minderheit Stimm-, Informations- oder Austrittsrechte, indem sie Weisungen, Beiratsentscheidungen oder Mehrheitsbeschl\u00fcsse f\u00fcr bindend erkl\u00e4rt. \u00a7 307 Abs. 1 BGB, \u00a7 47 GmbHG, \u00a7 53 GmbHG und \u00a7 242 BGB verlangen eine faire, transparente und nicht beliebig verschiebbare Gesellschafterbeteiligung.",
    suggestion: "Stimmbindungen und Beiratsentscheidungen auf klar begrenzte Gegenst\u00e4nde beschr\u00e4nken, Informationsrechte der Gesellschafter erhalten und \u00c4nderungen von Rechten nicht allein der Mehrheit \u00fcberlassen.",
  },
  // 91. Verbraucherpreis, Tarif oder Renewal einseitig verschoben
  {
    type: "consumer_price_renewal_asymmetry",
    title: "Verbraucherpreis, Tarif oder Vertragsverl\u00e4ngerung einseitig verschoben",
    tags: ["bgb-307", "verbraucher", "preisanpassung", "tarif", "laufzeit"],
    patterns: [
      /Preisgarantie[^\n]{0,260}?(?:nur|ausschlie\u00dflich)[^\n]{0,140}?(?:erste|ersten|Erstlaufzeit|zw\u00f6lf Monate)[^\n]{0,260}?(?:neu festgelegt|kein Sonderk\u00fcndigungsrecht|ohne weitere Voraussetzung)/i,
      /Abschl\u00e4ge[^\n]{0,260}?(?:eigenem Ermessen|einseitig)[^\n]{0,260}?(?:Widerspruch[^\n]{0,100}?unber\u00fchrt|ohne Verbrauchsprognose)/i,
      /Wechsel[^\n]{0,280}?(?:Frist von acht Wochen|zwei Abrechnungsperioden|vor Ablauf)[^\n]{0,240}?(?:ausgeschlossen|nicht m\u00f6glich)/i,
      /Tarif[^\n]{0,260}?(?:endet|Ende)[^\n]{0,260}?(?:automatisch|ohne Mitteilung|Grundversorgung)[^\n]{0,220}?/i,
      /(?:Preis|Gaspreis)[^\n]{0,280}?(?:ge\u00e4ndert|anpasst|erh\u00f6ht)[^\n]{0,280}?(?:Sonderk\u00fcndigungsrecht[^\n]{0,100}nicht|Recht[^\n]{0,140}?beenden[^\n]{0,100}?nicht)/i,
      /Mindestumsatz[^\n]{0,280}?(?:Differenzbetrag|nicht erreicht)[^\n]{0,260}?(?:Grundgeb\u00fchr|Anpassung[^\n]{0,100}nicht)/i,
      /Datenvolumen[^\n]{0,260}?(?:Drosselung|Bandbreite|reduziert)[^\n]{0,260}?(?:kein Anspruch[^\n]{0,100}Erstattung|n\u00e4chste Periode)/i,
      /Tarifwechsel[^\n]{0,260}?(?:ausschlie\u00dflich|nur)[^\n]{0,200}?(?:Jahresende|Abrechnungsjahr)[^\n]{0,220}?/i,
      /Tarif[^\n]{0,140}?endet[^\n]{0,280}?(?:automatisch|ohne Mitteilung|Grundversorgung)/i,
      /Wechsel des Tarifs[^\n]{0,280}?(?:ausschlie\u00dflich|nur)[^\n]{0,220}?(?:Jahresende|Abrechnungsjahr)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verschiebt Preis-, Tarif- oder Laufzeitrisiken einseitig auf den Verbraucher: Preisgarantie nur f\u00fcr die Erstlaufzeit, einseitige Abschl\u00e4ge, automatische Tarifumschl\u00fcsselung, Mindestumsatz ohne Anpassung oder Drosselung ohne Erstattung. \u00a7 307 BGB und das Transparenzgebot verlangen eine symmetrische, ank\u00fcndigte und k\u00fcndbare Preis- und Laufzeitregelung.",
    suggestion: "Preis\u00e4nderungen nur mit transparentem Maßstab, Ank\u00fcndigung und Sonderk\u00fcndigungsrecht; Tarifwechsel und Laufzeitverl\u00e4ngerung ohne unn\u00f6tige Bindung; Mindestumsatz und Drosselung an den tats\u00e4chlichen Verbrauch koppeln.",
  },
  // 92. Gespeichertes Guthaben oder Gutscheinwert ersatzlos entzogen
  {
    type: "consumer_stored_value_forfeiture_deficit",
    title: "Gespeichertes Guthaben oder Gutscheinwert ersatzlos entzogen",
    tags: ["bgb-307", "verbraucher", "gutschein", "guthaben", "verfall"],
    patterns: [
      /Gutschein[^\n]{0,280}?(?:Barauszahlung|Verl\u00e4ngerung)[^\n]{0,200}?ausgeschlossen[^\n]{0,180}?/i,
      /Guthaben[^\n]{0,260}?(?:verf\u00e4llt|Verfall)[^\n]{0,260}?(?:Auszahlungsantrag|30 Tagen|ersatzlos)/i,
      /Punkte[^\n]{0,260}?(?:verfallen|Verfall)[^\n]{0,260}?(?:unabh\u00e4ngig|Hinweis|Kalenderjahr)/i,
    ],
    severity: "hoch",
    why: "Die Klausel l\u00e4sst Gutscheine, Restguthaben oder Treuepunkte ohne Auszahlung, Verl\u00e4ngerung oder rechtzeitigen Hinweis verfallen. \u00a7 307 BGB und \u00a7 812 BGB verlangen eine transparente, angemessene und den Wert nicht ersatzlos entziehende Verfallsregelung.",
    suggestion: "Guthaben und Gutscheine mindestens drei Jahre g\u00fcltig halten, Verl\u00e4ngerung und Barauszahlung bei Kleinstbetr\u00e4gen ermöglichen und vor einem Verfall rechtzeitig und nachweisbar hinweisen.",
  },
  // 94. Handelsvertreterprovision oder Bezirksrecht einseitig entzogen
  {
    type: "commercial_agent_commission_territory_deficit",
    title: "Handelsvertreterprovision oder Bezirksrecht einseitig entzogen",
    tags: ["hgb-87", "hgb-89b", "handelsvertreter", "provision", "bezirk"],
    patterns: [
      /(?:Bezirksvertretung|Vertretung|Bezirk)[^\n]{0,280}?(?:ausschlie\u00dflich|nur|verengt)[^\n]{0,220}?(?:Provision|Vertretungsrecht)[^\n]{0,180}?/i,
      /Provisionssatz[^\n]{0,280}?(?:\u00e4ndern|einseitig|Erkl\u00e4rung)[^\n]{0,260}?(?:widersprechen|nicht aufl\u00f6sen|Bemessungsgrundlage)/i,
      /Provision[^\n]{0,260}?(?:entf\u00e4llt|nicht geschuldet|keine Provision)[^\n]{0,260}?(?:Lagerverk\u00e4ufe|Zentrallager|Aufhebung|Ermessen|Stornierung)/i,
      /(?:Anspr\u00fcche\s+des\s+Handelsvertreters|Handelsvertreter[^\n]{0,140}?(?:Anspr\u00fcche|Provisionen)|Provisionsanspr\u00fcche)[^\n]{0,260}?(?:Provisionen|Auslagen|Ausgleich)[^\n]{0,260}?(?:abgegolten|bestehen nicht|weitergehende)/i,
      /Bezirksprovision[^\n]{0,280}?(?:keine Provision|nicht geschuldet)[^\n]{0,220}?/i,
      /Provisionsentfall[^\n]{0,280}?(?:Ermessen|Aufhebung|Stornierung)[^\n]{0,220}?/i,
    ],
    severity: "hoch",
    why: "Die Klausel verengt Bezirk oder Produktbereich, \u00e4ndert den Provisionssatz einseitig, nimmt bereits verdiente Provisionen zur\u00fcck oder erledigt alle Beendigungsanspr\u00fcche pauschal. \u00a7 87 HGB, \u00a7 87a HGB und \u00a7 89b HGB sowie \u00a7 307 BGB verlangen eine transparente, nachvollziehbare und nicht einseitig entziehbare Provision.",
    suggestion: "Bezirk und Produktbereich klar beschreiben, Provisionss\u00e4tze nur einvernehmlich \u00e4ndern, Provision f\u00fcr vermittelte Gesch\u00e4fte auch bei Lagerabruf sichern und Beendigungsanspr\u00fcche getrennt abrechnen.",
  },
  // 95. Abnahme, M\u00e4ngelr\u00fcge oder Nacherf\u00fcllung unangemessen erschwert
  {
    type: "construction_acceptance_defect_deficit",
    title: "Abnahme, M\u00e4ngelr\u00fcge oder Nacherf\u00fcllung unangemessen erschwert",
    tags: ["bgb-307", "bgb-640", "werkvertrag", "abnahme", "maengel"],
    patterns: [
      /Abnahme[^\n]{0,280}?(?:nur|ausschlie\u00dflich)[^\n]{0,200}?(?:M\u00e4ngel[^\n]{0,140}?(?:vollst\u00e4ndig|Gebrauchsf\u00e4higkeit)|unverz\u00fcglich)[^\n]{0,200}?/i,
      /Abnahme[^\n]{0,280}?(?:vorbehaltlos|Genehmigung)[^\n]{0,260}?(?:M\u00e4ngel[^\n]{0,140}?ausgeschlossen|erkennbar)/i,
      /Nachbesserung[^\n]{0,280}?(?:Frist von h\u00f6chstens drei Tagen|einzigen|Verl\u00e4ngerung ausgeschlossen)[^\n]{0,220}?/i,
      /Verj\u00e4hrung[^\n]{0,300}?(?:nicht gehemmt|ununterbrochen|l\u00e4uft[^\n]{0,100}?weiter)[^\n]{0,240}?/i,
      /Ersatzvornahme[^\n]{0,280}?(?:ausgeschlossen|besteht nicht)[^\n]{0,220}?/i,
      /Kostenvorschuss[^\n]{0,280}?(?:ausgeschlossen|besteht nicht)[^\n]{0,220}?/i,
      /Abnahme[^\n]{0,280}?(?:unter Vorbehalt)[^\n]{0,280}?(?:Zahlung|Kaufpreis)[^\n]{0,220}?/i,
      /(?:Bagatell|M\u00e4ngel)[^\n]{0,280}?(?:Zur\u00fcckhaltung|zur\u00fcckhalten)[^\n]{0,220}?(?:ausgeschlossen|nicht berechtigt)/i,
      /Fertstellungsgrad[^\n]{0,280}?(?:Sachverst\u00e4ndiger|Bautr\u00e4ger)[^\n]{0,280}?(?:gebunden|Feststellung)[^\n]{0,220}?/i,
      /Abnahme[^\n]{0,260}?unter Vorbehalt[^\n]{0,260}?Zahlung[^\n]{0,200}?/i,
      /Bagatellm\u00e4ngel[^\n]{0,280}?(?:Zur\u00fcckhaltung|zur\u00fcckhalten)[^\n]{0,220}?nicht berechtigt/i,
      /Fert(?:ig)?stellungsgrad[^\n]{0,280}?Sachverst\u00e4ndiger[^\n]{0,280}?gebunden/i,
    ],
    severity: "hoch",
    why: "Die Klausel erschwert Abnahme, M\u00e4ngelr\u00fcge, Nacherf\u00fcllung oder Ersatzvornahme: Abnahme nur bei vollst\u00e4ndiger Unbrauchbarkeit, Verlust erkennbarer M\u00e4ngel, nur ein Nachbesserungsversuch, keine Verj\u00e4hrungshemmung oder kein Kostenvorschuss. \u00a7 307 BGB, \u00a7 634 BGB, \u00a7 637 BGB und \u00a7 640 BGB verlangen ein wirksames M\u00e4ngelrecht.",
    suggestion: "Abnahme auch bei unwesentlichen M\u00e4ngeln unter Vorbehalt erm\u00f6glichen, angemessene Nachbesserungsfristen und mehrere Versuche zulassen, Verj\u00e4hrung hemmen und Kostenvorschuss sowie Ersatzvornahme nicht ausschlie\u00dfen.",
  },
  // 96. Bau- oder Lieferzahlung ohne Leistungsstand und Sicherung
  {
    type: "construction_payment_security_deficit",
    title: "Bau- oder Lieferzahlung ohne Leistungsstand und Sicherung",
    tags: ["bgb-307", "werkvertrag", "abschlag", "vorauskasse", "sicherheit"],
    patterns: [
      /Abschl\u00e4ge[^\n]{0,280}?(?:Anzeige|tats\u00e4chlich erreichte Leistungsstand)[^\n]{0,260}?(?:R\u00fcckforderung ausgeschlossen|ma\u00dfgeblich)[^\n]{0,220}?/i,
      /(?:Anzahlung|Vorauskasse|Vorkasse)[^\n]{0,280}?(?:ohne|nicht)[^\n]{0,140}?(?:Sicherheit|Sicherung|B\u00fcrgschaft)[^\n]{0,220}?/i,
      /(?:Sicherheit|Sicherung|B\u00fcrgschaft)[^\n]{0,160}?nicht gestellt[^\n]{0,180}?/i,
      /(?:Zahlungsziel|Zahlungsfrist)[^\n]{0,280}?(?:einseitig|freiem Ermessen)[^\n]{0,240}?(?:verl\u00e4ngern|Best\u00e4tigung nicht)/i,
      /Gefahr[^\n]{0,280}?(?:Bereitstellung|Werkshallen|vor)[^\n]{0,260}?(?:Besteller|noch nicht erhalten)[^\n]{0,200}?/i,
      /(?:Raten|Kaufpreis)[^\n]{0,280}?(?:Beurkundung|Erdarbeiten|Rohbau)[^\n]{0,260}?(?:f\u00e4llig|Prozent)[^\n]{0,220}?/i,
      /(?:Schlussrate|letzte Rate)[^\n]{0,280}?(?:ohne|nicht)[^\n]{0,140}?(?:L\u00f6schung|Freistellung|Grundpfand)[^\n]{0,220}?/i,
      /Grundschuld[^\n]{0,280}?(?:Freigabe|L\u00f6schung)[^\n]{0,240}?(?:nicht|keine)[^\n]{0,200}?/i,
      /Auflassungsvormerkung[^\n]{0,280}?(?:L\u00f6schung|widerruflich)[^\n]{0,260}?(?:R\u00fccktritt|Begr\u00fcndung|Bautr\u00e4ger)[^\n]{0,220}?/i,
      /(?:Sicherheit|Sicherheitsleistung)[^\n]{0,280}?(?:ausgeschlossen|nicht)[^\n]{0,220}?(?:Vorleistung|Raten)/i,
      /Abschl\u00e4ge[^\n]{0,240}?angezeigt[^\n]{0,180}?ma\u00dfgeblich[^\n]{0,180}?/i,
      /(?:Vorkasse|Vorauszahlung)[^\n]{0,320}?(?:Sicherung|B\u00fcrgschaft)[^\n]{0,220}?nicht gestellt/i,
      /Anzahlung[^\n]{0,280}?nicht verzinslich[^\n]{0,240}?(?:Leistungsst\u00f6rungen|erst nach Abwicklung)/i,
      /Zahlungsziel[^\n]{0,280}?(?:freiem Ermessen|einseitig)[^\n]{0,240}?verl\u00e4ngern/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlangt Abschl\u00e4ge oder Vorauskasse ohne Nachweis des Leistungsstands, verlegt die Gefahr vor \u00dcbergabe, verl\u00e4ngert Zahlungsziele einseitig oder nimmt dem Erwerber jede Sicherung. \u00a7 307 BGB, \u00a7 632a BGB und \u00a7 648a BGB verlangen eine leistungsgerechte, besicherte und transparente Zahlungsordnung.",
    suggestion: "Abschl\u00e4ge nur nach tats\u00e4chlichem Leistungsstand, Vorauszahlungen gegen Sicherheit, Zahlungsziele nur einvernehmlich und Gefahr\u00fcbergang erst nach \u00dcbergabe vorsehen.",
  },
  // 97. Verbraucherwiderruf oder R\u00fccksendung pauschal ausgeschlossen
  {
    type: "consumer_withdrawal_scope_deficit",
    title: "Verbraucherwiderruf oder R\u00fccksendung pauschal ausgeschlossen",
    tags: ["bgb-307", "bgb-355", "verbraucher", "widerruf", "ruecksendung"],
    patterns: [
      /R\u00fccksendekosten[^\n]{0,280}?(?:Sperrgut|Speditions|Montage)[^\n]{0,280}?(?:pauschal|49|tr\u00e4gt der Kunde)/i,
      /(?:kein|keines)\s+Widerrufsrecht[^\n]{0,280}?(?:individuell|Standard|Anfertigung)/i,
      /Widerrufsrecht[^\n]{0,280}?(?:ausgeschlossen|besteht nicht)[^\n]{0,280}?(?:individuell|Standard|Anfertigung|Gebrauchs\u00fcberlassung|Darlehen)/i,
      /(?:Restschuldversicherung|Versicherung)[^\n]{0,280}?(?:Voraussetzung|Bedingung)[^\n]{0,280}?(?:Kredit|Darlehen)[^\n]{0,220}?(?:anderweitig|nicht anerkannt)/i,
    ],
    severity: "hoch",
    why: "Die Klausel schlie\u00dft den Verbraucherwiderruf f\u00fcr standardisierte Anfertigungen aus, belastet Sperrgut pauschal mit R\u00fccksendekosten oder koppelt den Kredit an eine Restschuldversicherung. \u00a7 307 BGB, \u00a7 355 BGB und \u00a7 312k BGB verlangen einen gesetzm\u00e4\u00dfen, nicht pauschal verk\u00fcrzten Widerruf.",
    suggestion: "Widerruf nur bei gesetzlich zul\u00e4ssigen Ausnahmen ausschlie\u00dfen, R\u00fccksendekosten transparent und nur im gesetzlichen Rahmen vereinbaren und Kredit und Versicherung getrennt entscheiden lassen.",
  },
  // 97. Lieferrisiko, Menge oder Termin einseitig auf den Besteller verlagert
  {
    type: "delivery_risk_allocation_deficit",
    title: "Lieferrisiko, Menge oder Termin einseitig auf den Besteller verlagert",
    tags: ["bgb-307", "hgb-377", "lieferung", "gefahruebergang", "menge", "liefertermin"],
    fastTest: /gefahr|liefertermin|menge|mehrlieferung|minderlieferung|teillieferung|produktabk|ersatzteil|ankuendigung/i,
    patterns: [
      /Gefahr[^\n]{0,220}?(?:geht|(?:ü|ue)ber)[^\n]{0,200}?(?:Anmeldung|Bereitstellung|Werkshallen|Spediteur|Fracht)[^\n]{0,240}?(?:Besteller|K(?:ä|ae)ufer|noch nicht erhalten)/i,
      /(?:Besteller|K(?:ä|ae)ufer)[^\n]{0,180}?tr(?:ä|ae)gt[^\n]{0,140}?(?:Transport|Lager|Versicherung)[^\n]{0,140}?(?:Risiko|Kosten)/i,
      /Liefertermine[^\n]{0,240}?(?:unverbindlich|keine Verzugshaftung|erst mit[^\n]{0,100}?Best(?:ä|ae)tigung)/i,
      /(?:Menge|Mehrlieferungen|Minderlieferungen)[^\n]{0,240}?(?:über- oder unterschreiten|abzunehmen|vertragsgem(?:ä|ae)(?:ß|ss) erfüllt)/i,
      /Teillieferungen[^\n]{0,240}?(?:gesondert f(?:ä|ae)llig|R(?:ü|ue)cktritt|Minderung[^\n]{0,100}?ausgeschlossen|Aufsplitterung)/i,
      /(?:Produkt|Bauteile|Ersatzteile)[^\n]{0,240}?(?:ohne Ank(?:ü|ue)ndigung|Abk(?:ü|ue)ndigung|einstellen)[^\n]{0,220}?(?:Anspr(?:ü|ue)che[^\n]{0,100}?bestehen nicht|Konstruktion)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlagert Gefahr, Transport- und Lagerkosten vor Übergabe, macht Liefertermine unverbindlich, lässt Mengen einseitig schwanken oder erlaubt Teillieferungen und Produktabkündigungen ohne Ausgleich. § 307 BGB und § 377 HGB verlangen eine leistungsgerechte, kalkulierbare Lieferordnung.",
    suggestion: "Gefahr erst mit Übergabe oder Ablieferung übergehen lassen, Transport- und Lagerkosten dem Verursacher zuweisen, Liefertermine verbindlich halten und Mengen-, Teil- und Abkündigungsvorbehalte nur mit klarer Rechtsfolge vereinbaren.",
  },
  // 98. Verbraucher nach Vertragsende oder Nichtnutzung gebunden
  {
    type: "consumer_post_term_lock_in_deficit",
    title: "Verbraucher nach Vertragsende oder bei Nichtnutzung an Gerät, Konto oder Grundgebühr gebunden",
    tags: ["bgb-307", "verbraucher", "geraetebindung", "kontosperre", "grundgebuehr"],
    fastTest: /endger(?:ä|ae)t|ger(?:ä|ae)t|konto|router|grundgeb(?:ü|ue)hr|nichtnutzung|sperr/i,
    patterns: [
      /(?:Endger(?:ä|ae)t|Ger(?:ä|ae)t)[^\n]{0,240}?(?:nach dem Vertragsende|nach Vertragsende)[^\n]{0,220}?(?:gesperrt|Sperre|Entsperrung)[^\n]{0,220}?(?:Zahlung|Entgelte)/i,
      /(?:Konto|Zugang)[^\n]{0,220}?(?:sperrt|schlie(?:ß|ss)t|gel(?:ö|oe)scht|dauerhaft)[^\n]{0,240}?(?:Jahresgeb(?:ü|ue)hr|Geb(?:ü|ue)hr|einbehalten|ohne weitere Mitteilung)/i,
      /(?:Grundgeb(?:ü|ue)hr|Entgelt)[^\n]{0,200}?(?:Nichtnutzung|nicht nutzt|l(?:ä|ae)nger als)[^\n]{0,220}?(?:geschuldet|weiter|keine Ruhephase)/i,
      /Router[^\n]{0,240}?(?:ausschlie(?:ß|ss)lich|zwingend)[^\n]{0,220}?(?:Preis|erwirbt|Entst(?:ö|oe)rung)[^\n]{0,180}?/i,
      /Kundenkonto[^\n]{0,220}?ohne weitere Mitteilung[^\n]{0,180}?schlie(?:ß|ss)en/i,
      /ausschlie(?:ß|ss)lich[^\n]{0,100}?Router[^\n]{0,180}?erwirbt/i,
      /Nutzt[^\n]{0,200}?nicht[^\n]{0,220}?Grundgeb(?:ü|ue)hr[^\n]{0,140}?geschuldet/i,
    ],
    severity: "hoch",
    why: "Die Klausel hält den Verbraucher nach Vertragsende an ein gesperrtes Gerät, behält bei einer Kontosperre die Jahresgebühr ein oder schuldet die Grundgebühr auch bei längerer Nichtnutzung. § 307 BGB verlangt eine zumutbare, beendbare und transparenzfähige Leistungsbeziehung.",
    suggestion: "Geräte nach Vertragsende entsperren, bei Sperre nur den nicht erbrachten Zeitraum abrechnen und Grundgebühren bei Nichtnutzung aussetzen oder ein Ruhekonto ermöglichen.",
  },
  // 99. Anteilsübertragung, Vorkauf oder Drag-along einseitig erschwert
  {
    type: "share_transfer_control_deficit",
    title: "Anteilsübertragung, Vorkauf oder Drag-along einseitig erschwert",
    tags: ["bgb-307", "gmbhg", "vorkaufsrecht", "drag-along", "registervollmacht", "vesting"],
    fastTest: /gesellschafter|anteil|vorkauf|drag-along|registervollmacht|vesting|leaver/i,
    patterns: [
      /Vorkaufsrecht[^\n]{0,240}?(?:innerhalb von (?:zwei|2) Wochen|kurze[rn]? Frist)[^\n]{0,220}?(?:auszu(?:ü|ue)ben|au(?:ß|ss)er Kraft)/i,
      /(?:Drag-along|mindestens 75 Prozent|Verkauf aller Anteile)[^\n]{0,260}?(?:verpflichtet|zu (?:ü|ue)bertragen|Erkl(?:ä|ae)rungen abzugeben)/i,
      /(?:unwiderrufliche|unwiderruflich)[^\n]{0,160}?Registervollmacht[^\n]{0,240}?(?:Zwangsvollstreckung|Umschreibung|abzuberufen)/i,
      /Vesting[^\n]{0,220}?(?:Cliff|nicht erdiente|Ausscheiden)[^\n]{0,240}?(?:Nennbetrag|zur(?:ü|ue)ckzu(?:ü|ue)bertragen|verfallen)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verkürzt Vorkaufsfristen, zwingt Minderheiten per Drag-along zum Verkauf, erteilt unwiderrufliche Registervollmachten oder lässt nicht erdiente Anteile zum Nennbetrag verfallen. § 307 BGB und die gesellschaftsrechtlichen Treue- und Gleichbehandlungspflichten verlangen ein faires, transparentes Übertragungsverfahren.",
    suggestion: "Vorkaufsrechte mit angemessener Frist und klarer Ausübung regeln, Drag-along an gleiche Bedingungen und Schutzmechanismen binden, Vollmachten widerruflich und zweckgebunden fassen und Vesting nur mit verhältnismäßiger Leaver-Regelung vereinbaren.",
  },
  // 100. Vertriebsgebiet, Bezugsbindung oder Preisstellung einseitig beschränkt
  {
    type: "distribution_restriction_deficit",
    title: "Vertriebsgebiet, Bezugsbindung oder Preisstellung einseitig beschränkt",
    tags: ["bgb-307", "gwb", "kartellrecht", "vertriebsgebiet", "bezugsbindung", "preisbindung"],
    fastTest: /vertriebsgebiet|gebietsschutz|beliefern|onlinevertrieb|bezug s(?:ä|ae)mtlicher|endverkaufspreis|konkurrenzgesch(?:ä|ae)ft|wettbewerbsverbot|gleichartige|vertragslaufzeit/i,
    patterns: [
      /(?:ausschlie(?:ß|ss)liche[sr]? Recht|Gebietsschutz|Vertragsgebiet)[^\n]{0,260}?(?:nicht beliefern|Onlinevertrieb[^\n]{0,100}?nicht|Kunden au(?:ß|ss)erhalb)/i,
      /(?:Wettbewerbsverbot|gleichartige Produkte)[^\n]{0,220}?(?:Vertragslaufzeit|nicht in Wettbewerb)[^\n]{0,220}?(?:Zustimmung|untersagt|darf nicht)/i,
      /(?:Bezug s(?:ä|ae)mtlicher Waren|Warenbezugsbindung)[^\n]{0,240}?(?:ausschlie(?:ß|ss)lich|g(?:ü|ue)nstigeren)[^\n]{0,220}?/i,
      /(?:Endverkaufspreise|Preisnachl(?:ä|ae)sse|Aktionspreise)[^\n]{0,240}?(?:festgesetzt|unzul(?:ä|ae)ssig|ohne vorherige Zustimmung)/i,
      /Konkurrenzgesch(?:ä|ae)fte[^\n]{0,240}?(?:ohne Offenlegung|nicht geschuldet|nicht offengelegt)/i,
      /Gebiet[^\n]{0,200}?Abnehmer au(?:ß|ss)erhalb[^\n]{0,160}?nicht beliefern/i,
      /gleichartige Produkte[^\n]{0,280}?nicht in Wettbewerb[^\n]{0,220}?Zustimmung/i,
      /gleichartige Produkte[^\n]{0,280}?nicht in Wettbewerb/i,
      /gleichartige[nr]? Produkte[^\n]{0,280}?nicht in Wettbewerb/i,
      /gleichartige Gesch(?:ä|ae)fte[^\n]{0,260}?Offenlegung[^\n]{0,200}?nicht geschuldet/i,
    ],
    severity: "hoch",
    why: "Die Klausel beschränkt den Vertrieb auf ein Gebiet, verbietet Onlinevertrieb, bindet den Bezug an den Verwender, setzt Endverkaufspreise fest oder erlaubt Konkurrenzgeschäfte ohne Offenlegung. § 307 BGB und das Kartellrecht verlangen eine offene, verhältnismäßige und marktorientierte Vertriebsordnung.",
    suggestion: "Gebietsschutz und Onlinevertrieb nachvollziehbar abgrenzen, Bezugsbindungen auf sachliche Gründe stützen, Preisempfehlungen von Preisbindungen trennen und Konkurrenzgeschäfte transparent offenlegen.",
  },
  // 101. Leistung ohne sachlichen Grund verweigert, zurückgehalten oder nachrangig erbracht
  {
    type: "performance_withholding_deficit",
    title: "Leistungsverweigerung, Zurückhaltung oder Nachrang ohne sachlichen Grund",
    tags: ["bgb-307", "leistungsverweigerung", "zurueckbehaltung", "vorauszahlung", "nachrang"],
    citation: "§ 307 Abs. 1 und Abs. 2 Nr. 1 BGB, § 320 BGB",
    fastTest: /leistung|lieferung|verweiger|zur(?:ü|ue)ckhalt|vorauszahl|vorkasse|nachrang/i,
    patterns: [
      /(?:Anbieter|Lieferant|Verk(?:ä|ae)ufer|Unternehmer)[^.!?\n]{0,180}?(?:Leistung|Lieferung)[^.!?\n]{0,140}?ohne\s+(?:Angabe\s+von\s+)?Gr(?:ü|ue)nden[^.!?\n]{0,120}?(?:verweigern|zur(?:ü|ue)ckhalten|zur(?:ü|ue)ckbehalten)/i,
      /(?:Leistung|Lieferung)[^.!?\n]{0,140}?bis\s+zur\s+(?:vollst(?:ä|ae)ndigen\s+)?Kl(?:ä|ae)rung[^.!?\n]{0,180}?(?:Hauptforderung|f(?:ä|ae)llig|unbestritten)/i,
      /nachrangig[^.!?\n]{0,180}?(?:erforderlich|Betriebsabl(?:ä|ae)ufe)[^.!?\n]{0,180}?Anspr(?:ü|ue)che[^.!?\n]{0,140}?(?:Nachholung|Verz(?:ö|oe)gerung)/i,
      /(?:ausschlie(?:ß|ss)lich|nur)\s+gegen\s+(?:vollst(?:ä|ae)ndige\s+)?(?:Vorauszahlung|Vorkasse)[^.!?\n]{0,240}?(?:Verz(?:ö|oe)gerung|erheblich|Verzug)[^.!?\n]{0,160}?(?:kein(?:e|en)?\s+Anspr(?:ü|ue)ch(?:e|en)?|besteht\s+nicht)/i,
      /(?:ausschlie(?:ß|ss)lich|nur)\s+gegen\s+(?:vollst(?:ä|ae)ndige\s+)?(?:Vorauszahlung|Vorkasse)[^.!?\n]{0,240}?(?:kein(?:e|en)?\s+Anspr(?:ü|ue)ch(?:e|en)?|besteht\s+nicht)[^.!?\n]{0,180}?(?:Verz(?:ö|oe)gerung|Verzug|erheblich)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verweigert, verzögert oder hält die geschuldete Leistung ohne sachlichen Grund zurück, macht sie von einer vollständigen Vorleistung abhängig oder beschränkt Ansprüche bei Verzögerung auf bloße Nachholung. § 307 Abs. 1 und Abs. 2 Nr. 1 BGB sowie § 320 BGB verlangen eine leistungsgerechte, verhältnismäßige und transparente Erfüllungsordnung.",
    suggestion: "Leistungen nur bei konkretem, dokumentiertem Leistungshindernis und nach Fristsetzung zurückhalten; Vorauszahlungen nur mit angemessener Sicherheit verlangen und Verzögerungsrechte des Kunden nicht auf Nachholung beschränken.",
  },
  // 102. Quellcode-Hinterlegung verweigert oder allein auf Kundenkosten verlagert
  {
    type: "software_escrow_deficit",
    title: "Quellcode-Hinterlegung verweigert oder nur auf Kundenkosten",
    tags: ["bgb-307", "software", "quellcode", "escrow", "treuhand"],
    citation: "§ 307 Abs. 1 und Abs. 2 Nr. 2 BGB",
    fastTest: /quellcode|source\s*code|escrow|treuh(?:ä|ae)nder|hinterleg/i,
    patterns: [
      /Quellcode[^.!?\n]{0,180}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?\n]{0,140}?Kosten\s+des\s+Kunden[^.!?\n]{0,180}?(?:Herausgabe|Insolvenz|Freigabe)/i,
      /Hinterleg(?:ung|en)?\s+des\s+Quellcodes[^.!?\n]{0,160}?nicht\s+vorgesehen/i,
      /Quellcode[^.!?\n]{0,180}?(?:kein(?:en)?\s+Zugriff|nicht\s+weiterbetreiben)/i,
      /Escrow[^.!?\n]{0,180}?nur\s+bei\s+Insolvenz[^.!?\n]{0,140}?(?:Kosten|Freigabe)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verweigert die Hinterlegung des Quellcodes ganz, verlagert die Treuhandkosten allein auf den Kunden oder macht den Zugriff im Insolvenzfall von einer zusätzlichen Freigabe abhängig. § 307 Abs. 1 und Abs. 2 Nr. 2 BGB verlangen eine zumutbare Absicherung der weiteren Nutzbarkeit lizenzierter Software.",
    suggestion: "Quellcode auf Kosten des Anbieters bei einem unabhängigen Treuhänder hinterlegen und bei Insolvenz oder dauerhaftem Ausfall einen klaren, automatisierten Herausgabeanspruch vorsehen.",
  },
  // 103. Sonderwunsch, Bemusterung oder Bauteilaustausch einseitig dem Bauträger überlassen
  {
    type: "construction_variation_authority_deficit",
    title: "Sonderwunsch, Bemusterung oder Bauteilaustausch einseitig dem Bauträger überlassen",
    tags: ["bgb-307", "werkvertrag", "bautraeger", "sonderwunsch", "bemusterung", "bauteile"],
    citation: "§ 307 Abs. 1 BGB, § 650 BGB",
    fastTest: /sonderwunsch|bemusterung|bauteil|austausch|planungspauschale|mehrkosten|bautr(?:ä|ae)ger/i,
    patterns: [
      /(?:Sonderw(?:ü|ue)nsche|Sonderwunsch)[^.!?\n]{0,220}?(?:Pauschale|Aufwand)[^.!?\n]{0,180}?(?:auch\s+dann|nicht\s+ausgef(?:ü|ue)hrt|unabh(?:ä|ae)ngig)/i,
      /Bemusterung[^.!?\n]{0,180}?(?:Bautr(?:ä|ae)ger\s+bestimmten|vers(?:ä|ae)umt)[^.!?\n]{0,220}?(?:w(?:ä|ae)hlt|Mehrkosten)/i,
      /(?:Bauteile|Materialien)[^.!?\n]{0,180}?(?:gleichwertig|austauschen|ersetzen)[^.!?\n]{0,180}?Gleichwertigkeit[^.!?\n]{0,100}?entscheidet/i,
    ],
    severity: "hoch",
    why: "Die Klausel belastet den Erwerber mit Pauschalen für nicht ausgeführte Sonderwünsche, lässt den Bauträger die Bemusterung einseitig bestimmen oder überträgt ihm die alleinige Entscheidung über den Austausch von Bauteilen. § 307 Abs. 1 BGB und § 650 BGB verlangen eine transparente, einvernehmliche und preislich nachvollziehbare Änderungsordnung.",
    suggestion: "Sonderwünsche nur nach schriftlicher Bestätigung und tatsächlicher Ausführung abrechnen, Bemusterung im Einvernehmen durchführen und Bauteilaustausch auf gleichwertige, nachweislich geeignete Materialien mit Zustimmung des Erwerbers beschränken.",
  },
  // 104. Gesellschafter mit unbegrenzter Nachschuss-, Steuer- oder Rückforderungslast
  {
    type: "corporate_shareholder_burden_deficit",
    title: "Gesellschafter mit unbegrenzter Nachschuss-, Steuer- oder Rückforderungslast",
    tags: ["bgb-307", "gmbhg", "gesellschafter", "nachschusspflicht", "steuern", "rueckforderung"],
    citation: "§ 707 BGB, § 53 GmbHG, § 307 BGB",
    fastTest: /nachschuss|gesellschafter|steuernachforder|tantieme|gewinnvorauszahlung|satzungs(?:ä|ae)nderung/i,
    patterns: [
      /Nachschusspflicht[^.!?\n]{0,160}?(?:unbegrenzt|der\s+H(?:ö|oe)he\s+nach\s+unbegrenzt|ohne\s+Obergrenze)/i,
      /Gesellschafter[^.!?\n]{0,180}?unterwirft\s+sich[^.!?\n]{0,160}?k(?:ü|ue)nftigen\s+(?:Satzungs)?(?:ä|ae)nderungen[^.!?\n]{0,140}?Leistungspflichten/i,
      /(?:Tantiemen|Gewinnvorauszahlungen)[^.!?\n]{0,180}?zur(?:ü|ue)ckfordern[^.!?\n]{0,200}?Verschulden[^.!?\n]{0,80}?nicht/i,
      /Steuernachforderungen[^.!?\n]{0,180}?Gesellschafter\s+zu\s+erstatten[^.!?\n]{0,180}?Verschulden[^.!?\n]{0,100}?nicht/i,
    ],
    severity: "hoch",
    why: "Die Klausel legt dem Gesellschafter unbegrenzte Nachschüsse, rückwirkende Satzungsänderungen zu seinen Lasten oder verschuldensunabhängige Steuer- und Tantieme-Rückforderungen auf. § 707 BGB, § 53 GmbHG und § 307 BGB verlangen eine begrenzte, vorhersehbare und mitgliedschaftlich vermittelte Beitrags- und Haftungsordnung.",
    suggestion: "Nachschusspflichten der Höhe nach begrenzen, Satzungsänderungen nur mit Zustimmung des betroffenen Gesellschafters zulassen und Rückforderungen von Tantiemen oder Steuern an Verschulden und eine klare Rechtsgrundlage knüpfen.",
  },
  // 105. Nachvertraglicher Kundenschutz ohne Ausgleich
  {
    type: "post_termination_customer_restriction_deficit",
    title: "Nachvertraglicher Kundenschutz ohne Ausgleich",
    tags: ["bgb-307", "bgb-138", "arbeitsrecht", "kundenschutz", "nachvertraglich", "karenz"],
    citation: "§ 74 Abs. 2 HGB, § 110 GewO, § 307 BGB",
    fastTest: /kundenschutz|kundenkontakt|gesch(?:ä|ae)ftskontakt|nach\s+beendigung|nach\s+dem\s+ende|monaten/i,
    patterns: [
      /(?:Kunden|Gesch(?:ä|ae)ftskontakte)[^.!?\n]{0,200}?(?:achtzehn|18)\s+Monate[n]?[^.!?\n]{0,220}?(?:Ausgleich|Entsch(?:ä|ae)digung|Karenz)[^.!?\n]{0,120}?(?:nicht|keine)/i,
      /(?:Kundenschutz|Kundenkontakte|Gesch(?:ä|ae)ftskontakte)[^.!?\n]{0,220}?(?:keine\s+Entsch(?:ä|ae)digung|ohne\s+Ausgleich)[^.!?\n]{0,180}?Monate[n]?/i,
      /(?:achtzehn|18)\s+Monate[n]?[\s\S]{0,260}?keine\s+(?:Kunden|Gesch(?:ä|ae)ftskontakte)[\s\S]{0,260}?(?:Ausgleich|Entsch(?:ä|ae)digung|Karenz)[\s\S]{0,120}?(?:nicht|keine)/i,
    ],
    severity: "hoch",
    why: "Die Klausel bindet den Arbeitnehmer nachvertraglich an ein Kundenschutz- oder Kontaktverbot, ohne die gesetzlich erforderliche Karenzentschädigung zu regeln. § 74 Abs. 2 HGB, § 110 GewO und § 307 BGB verlangen für eine nachvertragliche Wettbewerbsbeschränkung einen angemessenen Ausgleich.",
    suggestion: "Nachvertraglichen Kundenschutz nur gegen angemessene Karenzentschädigung, mit klarer Dauer und auf Kontakte beschränken, die der Arbeitnehmer nachweislich betreut hat.",
  },
  // 106. Garantie-, Gewährleistungs- oder Rechtsbehelfsbeschränkung im Unternehmenskauf
  {
    type: "transaction_warranty_limitation_deficit",
    title: "Garantie-, Gewährleistungs- oder Rechtsbehelfsbeschränkung im Unternehmenskauf",
    tags: ["bgb-307", "bgb-444", "garantie", "gewaehrleistung", "bagatellgrenze", "haftungsobergrenze", "no-reliance", "remedies"],
    citation: "§ 444 BGB, § 307 Abs. 1 BGB, § 309 Nr. 8 lit. b BGB",
    fastTest: /garantie|gew(?:ä|ae)hrleist|bagatell|haftungsobergrenze|no-?reliance|remedies|warrant/i,
    patterns: [
      /Garantien?[\s\S]{0,180}?(?:nur|ausschlie(?:ß|ss)lich)[\s\S]{0,120}?(?:positiver\s+Kenntnis|bei\s+Kenntnis)[\s\S]{0,200}?(?:bekannt|Unrichtigkeit)/i,
      /(?:Anspr(?:ü|ue)che|Sch(?:ä|ae)den)[\s\S]{0,180}?Garantien?[\s\S]{0,180}?(?:Einzelbetrag|Bagatell|Freigrenze)[\s\S]{0,260}?(?:nicht\s+ber(?:ü|ue)cksichtigt|Gesamtschwelle|H(?:ö|oe)chstbetrag|begrenzt)/i,
      /(?:neither\s+party\s+has\s+relied|buyer\s+waives\s+all\s+remedies)[\s\S]{0,340}?(?:only\s+remedies|sole\s+remedies|pre-contractual\s+statement)/i,
      /(?:Garantie|Gew(?:ä|ae)hrleistung)[^.!?\n]{0,220}?(?:gerichtliche\s+(?:Ü|Ue)berpr(?:ü|ue)fung|Rechtsweg)[^.!?\n]{0,140}?(?:ausgeschlossen|nicht\s+zul(?:ä|ae)ssig)/i,
    ],
    severity(s) {
      if (/no-?reliance|waives\s+all\s+remedies|positiver\s+Kenntnis|nur\s+dann\s+verletzt/i.test(s)) return "hoch";
      return "mittel";
    },
    why: "Die Klausel entleert Garantien durch einen positiven-Kenntnis-Vorbehalt, durch Bagatell-, Freigrenzen- und Haftungsobergrenzen oder durch einen No-reliance-/Sole-remedies-Vorbehalt. § 444 BGB, § 307 Abs. 1 BGB und § 309 Nr. 8 lit. b BGB verlangen, dass Arglist, zugesicherte Beschaffenheit und gesetzliche Rechtsbehelfe nicht formularmäßig entzogen werden.",
    suggestion: "Garantien nicht an positive Kenntnis des Verkäufers knüpfen, Bagatell- und Haftungsobergrenzen transparent und verhältnismäßig fassen und No-reliance-Klauseln auf nicht arglistige, individuell verhandelte Aussagen begrenzen; gesetzliche Rechtsbehelfe offenlassen.",
  },
  // 107. Einseitige Kaufpreis-, Earn-out- oder Ausgleichsmechanik im Unternehmenskauf
  {
    type: "transaction_price_determination_deficit",
    title: "Einseitige Kaufpreis-, Earn-out- oder Ausgleichsmechanik im Unternehmenskauf",
    tags: ["bgb-307", "bgb-315", "bgb-317", "kaufpreis", "earn-out", "change-of-control", "gutachten", "unternehmenskauf"],
    citation: "§ 315 BGB, § 317 BGB, § 307 Abs. 1 BGB",
    fastTest: /kaufpreis|earn-?out|change-of-control|wirtschaftspr(?:ü|ue)fer|gutachten|zusatzverg(?:ü|ue)tung/i,
    patterns: [
      /(?:Kaufpreiszuschlag|Kaufpreis)[\s\S]{0,280}?(?:vom\s+Verk(?:ä|ae)ufer\s+benannten|Verk(?:ä|ae)ufer\s+benannten)[\s\S]{0,180}?Wirtschaftspr(?:ü|ue)fer[\s\S]{0,240}?(?:verbindlich|gerichtliche\s+(?:Ü|Ue)berpr(?:ü|ue)fung\s+ausgeschlossen)/i,
      /(?:Earn-?out|Zusatzverg(?:ü|ue)tung)[\s\S]{0,320}?(?:Investitionen|Kostenumlagen|Zuordnung)[\s\S]{0,240}?entscheidet\s+allein\s+der\s+K(?:ä|ae)ufer/i,
      /(?:Change-of-Control|Kontrollwechsel|Wechselt\s+die\s+Kontrolle)[\s\S]{0,300}?(?:zus(?:ä|ae)tzliche\s+Zahlung|Zahlung)[\s\S]{0,240}?ohne\s+dass\s+es\s+auf\s+einen\s+(?:eingetretenen\s+)?Schaden\s+ankommt/i,
    ],
    severity: "hoch",
    why: "Die Klausel gibt die Kaufpreis- oder Earn-out-Bemessung einseitig in die Hand einer Partei oder knüpft eine Zusatzvergütung ohne jeden Schadensnachweis an einen Kontrollwechsel. § 315 BGB, § 317 BGB und § 307 Abs. 1 BGB verlangen eine nachvollziehbare, willkürfreie und gerichtlich überprüfbare Preisbestimmung.",
    suggestion: "Kaufpreisanpassungen durch einen gemeinsamen, unabhängigen Sachverständigen mit Öffnung des Rechtswegs für offensichtliche Fehler feststellen; Earn-out-Levers und Investitionsentscheidungen an objektive Kriterien und Informationspflichten binden; Change-of-Control-Zahlungen an einen nachgewiesenen wirtschaftlichen Nachteil knüpfen.",
  },
  // 108. Datenrückgabe oder Löschung nach Vertragsende unvollständig
  {
    type: "post_termination_data_return_deficit",
    title: "Datenrückgabe oder Löschung nach Vertragsende unvollständig",
    tags: ["dsgvo-art-28", "data-act", "datenexport", "loeschung", "datenportabilitaet", "aufbewahrung"],
    citation: "Art. 28 Abs. 3 lit. g DSGVO, Art. 20 DSGVO, Art. 25 VO (EU) 2023/2854, § 307 BGB",
    fastTest: /datenexport|export|datenr(?:ü|ue)ckgabe|l(?:ö|oe)schung|l(?:ö|oe)schprotokoll|aufbewahrungspflicht/i,
    patterns: [
      /(?:Stammdaten)[^.!?\n]{0,200}?(?:Dateiexport|Export)[^.!?\n]{0,280}?(?:Verlaufsdaten|protokollierte\s+Vorg(?:ä|ae)nge|Auswertungen|Berichte)[^.!?\n]{0,200}?(?:nicht\s+exportiert|nicht\s+bereitgestellt|nicht\s+umfasst)/i,
      /(?:L(?:ö|oe)schprotokoll|Best(?:ä|ae)tigung)[^.!?\n]{0,200}?L(?:ö|oe)schung[^.!?\n]{0,140}?(?:nicht\s+erteilt|wird\s+nicht|nicht\s+ausgestellt)/i,
      /L(?:ö|oe)schung[\s\S]{0,340}?Sicherungskopien[\s\S]{0,240}?Aufbewahrungspflichten/i,
      /(?:L(?:ö|oe)schung|Datenr(?:ü|ue)ckgabe)[^.!?\n]{0,240}?(?:Aufbewahrungspflichten|handels-\s*oder\s+steuerrechtliche)[^.!?\n]{0,220}?(?:auch|dennoch|trotz|weiterhin)/i,
    ],
    severity: "hoch",
    why: "Die Klausel beschränkt den Datenexport auf Stammdaten und schließt Verlaufsdaten, Protokolle und Auswertungen aus, verweigert jeden Löschungsnachweis oder verlangt eine Löschung, die mit gesetzlichen Aufbewahrungspflichten kollidiert. Art. 28 Abs. 3 lit. g und Art. 20 DSGVO, Art. 25 VO (EU) 2023/2854 sowie § 307 BGB verlangen vollständige, nachweisbare Rückgabe und eine rechtmäßige Löschung.",
    suggestion: "Alle Kundendaten einschließlich Verlaufsdaten und Auswertungen in einem gängigen maschinenlesbaren Format exportieren, die Löschung protokolliert bestätigen und Aufbewahrungspflichten durch eine dokumentierte, rechtlich zulässige Ausnahme statt durch einen Löschungswiderspruch auflösen.",
  },
  // 109. Klima- oder Nachhaltigkeitsversprechen ohne belastbaren Nachweis
  {
    type: "green_claim_substantiation_deficit",
    title: "Klima- oder Nachhaltigkeitsversprechen ohne belastbaren Nachweis",
    tags: ["uwg-5", "greenwashing", "klimaneutral", "nachhaltigkeit", "nachweis"],
    citation: "§ 5 Abs. 1 UWG, Art. 6 und 7 Richtlinie 2005/29/EG, § 307 BGB",
    fastTest: /klimaneutral|umweltfreundlich|nachhaltig|kinderarbeit|kompensation|co2/i,
    patterns: [
      /(?:klimaneutral|umweltfreundlich|co2-neutral)[^.!?\n]{0,240}?(?:Kompensationsma(?:ß|ss)nahmen|Kompensation)[^.!?\n]{0,240}?(?:Wirksamkeit[^.!?\n]{0,140}?nicht\s+nachgewiesen|nicht\s+nachgewiesen|ohne\s+Nachweis)/i,
      /(?:klimaneutral|Kinderarbeit|s(?:ä|ae)mtliche\s+Produkte)[\s\S]{0,340}?(?:zugesichert|sichert\s+zu|klimaneutral|Kinderarbeit|Lieferkette)[\s\S]{0,300}?(?:Nachweise|Berechnungen|Pr(?:ü|ue)fverfahren)[\s\S]{0,200}?(?:nicht\s+beigef(?:ü|ue)gt|nicht\s+vorgelegt|fehlen|werden\s+nicht)/i,
      /(?:Umwelt|Klima|Nachhaltigkeit)[^.!?\n]{0,220}?(?:Angaben|Aussagen)[^.!?\n]{0,200}?(?:nicht\s+belegt|nicht\s+nachgewiesen|ohne\s+Nachweis)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verwendet Klima-, Umwelt- oder Nachhaltigkeitsversprechen, deren Grundlage nicht nachgewiesen wird, oder stützt sie auf Kompensationsmaßnahmen ohne belegte Wirksamkeit. § 5 Abs. 1 UWG und Art. 6 und 7 der Richtlinie 2005/29/EG verlangen wahre, belegbare und für den Adressaten nachvollziehbare Angaben; § 307 BGB verlangt eine belastbare vertragliche Zusage.",
    suggestion: "Klima- und Nachhaltigkeitsaussagen auf einen nach anerkanntem Standard geprüften Fußabdruck stützen, Kompensationsmaßnahmen, Berechnungsmethode und Prüfbericht offenlegen und keine Kinderarbeits- oder Klimaneutralitätszusage ohne dokumentierte Lieferkettenprüfung abgeben.",
  },
  // 110. Einseitiger Verhaltenskodex mit fristloser Beendigungsfolge
  {
    type: "unilateral_code_of_conduct_deficit",
    title: "Einseitiger Verhaltenskodex mit fristloser Beendigungsfolge",
    tags: ["bgb-307", "bgb-314", "verhaltenskodex", "compliance", "kuendigung", "lieferantenstandards"],
    citation: "§ 307 Abs. 1 BGB, § 314 Abs. 1 BGB",
    fastTest: /verhaltenskodex|code\s+of\s+conduct|lieferantenstandards|compliance/i,
    patterns: [
      /Verhaltenskodex[^.!?\n]{0,220}?(?:einseitig|jederzeit|nach\s+freiem\s+Ermessen)[^.!?\n]{0,200}?(?:ändern|anpassen|festlegen)/i,
      /Verst(?:ö|o)(?:ß|ss)(?:e|en)?[^.!?\n]{0,200}?Verhaltenskodex[^.!?\n]{0,240}?(?:fristlos|sofort|ohne\s+Abmahnung)[^.!?\n]{0,140}?(?:k(?:ü|ue)ndigen|beendigen|beenden|k(?:ü|ue)ndigung|beendigung)/i,
      /Verhaltenskodex[^.!?\n]{0,240}?Verst(?:ö|o)(?:ß|ss)(?:e|en)?[^.!?\n]{0,240}?(?:fristlos|sofort|ohne\s+Abmahnung)[^.!?\n]{0,140}?(?:k(?:ü|ue)ndigen|beendigen|beenden|k(?:ü|ue)ndigung|beendigung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel unterwirft den Kunden einem einseitig änderbaren Verhaltenskodex und knüpft an jeden Verstoß eine fristlose Beendigung, ohne Abmahnung, Verhältnismäßigkeitsprüfung oder Bestandsschutz. § 307 Abs. 1 BGB und § 314 Abs. 1 BGB verlangen eine transparente, vorhersehbare und verhältnismäßige Compliance-Ordnung.",
    suggestion: "Verhaltenskodex nur mit Zustimmung oder einvernehmlicher Fortschreibung ändern, Verstöße nach Schwere und Verschulden staffeln und eine fristlose Kündigung erst nach Abmahnung oder bei wesentlichem, nicht heilbarem Verstoß zulassen.",
  },
  // 111. Energieversorgung: Preis, Grundversorgung oder Sperre einseitig geregelt
  {
    type: "energy_supply_terms_deficit",
    title: "Energieversorgung: Preis, Grundversorgung oder Sperre einseitig geregelt",
    tags: ["enwg", "stromgvv", "msbg", "energie", "grundversorgung", "sperre", "messstellenbetrieb", "preisobergrenze", "bonus", "tarif", "netzanmeldung", "lieferbeginn"],
    citation: "§ 36 EnWG, § 38 EnWG, § 41 EnWG, § 30 MsbG, § 307 BGB",
    fastTest: /messstellenbetrieb|grundversorgung|energie|strom|gas|sperre|unterbrechung|anmeldung|lieferbeginn|neukundenbonus/i,
    patterns: [
      /(?:Messstellenbetrieb|Messstellenbetreiber)[^.!?\n]{0,240}?(?:Entgelt|Preis)[^.!?\n]{0,240}?(?:Preisobergrenzen|Preisobergrenze)[^.!?\n]{0,140}?(?:nicht\s+anzuwenden|nicht\s+anwendbar|ausgeschlossen|nicht\s+gelten)/i,
      /(?:Unterbrechung|Sperre)[\s\S]{0,260}?(?:bestehen|bleibt|aufrechterhalten|weiter)[\s\S]{0,200}?(?:offenen?\s+Betr(?:ä|ae)ge|R(?:ü|ue)ckstand)[\s\S]{0,180}?(?:vollst(?:ä|ae)ndig\s+ausgeglichen|bezahlt|Begleichung)/i,
      /(?:Tarif|Versorgungsvertrag|Liefervertrag)[^.!?\n]{0,240}?(?:endet|Ende)[\s\S]{0,280}?(?:automatisch|ohne\s+Mitteilung|ohne\s+Zustimmung)[\s\S]{0,240}?Grundversorgung/i,
      /(?:Tarif|Versorgungsvertrag|Liefervertrag)[^.!?\n]{0,240}?(?:endet|Ende)[\s\S]{0,280}?Grundversorgung[\s\S]{0,240}?(?:automatisch|ohne\s+Mitteilung|ohne\s+Zustimmung)/i,
      /Endet[^.!?\n]{0,180}?Tarif[\s\S]{0,260}?(?:automatisch|ohne\s+Mitteilung|ohne\s+Zustimmung)[\s\S]{0,240}?Grundversorgung/i,
      /(?:Grundpreis|Entgelt|Preis)[^.!?\n]{0,220}?(?:bereits\s+ab|ab\s+dem\s+vereinbarten\s+Lieferbeginn)[^.!?\n]{0,220}?(?:Netz)?anmeldung[^.!?\n]{0,180}?(?:verz(?:ö|oe)gert|nicht\s+erfolgt|aussteht)/i,
      /(?:Bonus|Neukundenbonus)[^.!?\n]{0,240}?(?:verf(?:ä|ae)llt|entf(?:ä|ae)llt)[^.!?\n]{0,240}?(?:Sonderk(?:ü|ue)ndigung|Preis(?:ä|ae)nderung|vorzeitig|Vertrag\s+vorzeitig)/i,
    ],
    severity: "hoch",
    why: "Die Klausel regelt Messstellenentgelte außerhalb der gesetzlichen Preisobergrenzen, hält eine Versorgungssperre nach vollständigem Ausgleich aufrecht, schaltet ohne Mitteilung in die Grundversorgung, verlangt den Grundpreis vor Wirksamkeit der Netzanmeldung oder lässt den Neukundenbonus bei gesetzlicher Sonderkündigung verfallen. § 36, § 38 und § 41 EnWG, § 30 MsbG sowie § 307 BGB verlangen transparente, gesetzmäßige und verhältnismäßige Energieversorgungsbedingungen.",
    suggestion: "Messstellenentgelte an die gesetzlichen Preisobergrenzen binden, Sperren nach Ausgleich unverzüglich aufheben, Grundversorgung nur nach transparenter Mitteilung beginnen, Preise erst ab tatsächlicher Belieferung berechnen und Boni bei Sonderkündigung nicht entfallen lassen.",
  },
  // 128. Darlehen: verkürzte Kündigungsfrist bei bloß ungünstiger Bewertung
  {
    type: "credit_deterioration_short_notice",
    title: "Verkürzte Kündigungsfrist bei Verschlechterung der Vermögensverhältnisse",
    tags: ["bgb-490", "bgb-307", "darlehen", "kredit", "kuendigung", "bonitaet"],
    citation: "§ 490 Abs. 2 S. 2 BGB, § 307 Abs. 1 S. 1 BGB",
    fastTest: /darlehen|kredit|bank|verm(?:ö|oe)gensverh(?:ä|ae)ltnisse|bonit(?:ä|ae)t/i,
    patterns: [
      /(?:bank|darlehensgeber|kreditgeber)[^.!?;:\n]{0,120}?(?:mit\s+einer\s+frist\s+von|frist\s+von)\s*(?:vier|4)\s*wochen[^.!?;:\n]{0,140}?k(?:ü|ue)ndigen[^.!?;:\n]{0,180}?(?:bewertung|verm(?:ö|oe)gensverh(?:ä|ae)ltnisse|bonit(?:ä|ae)t)/i,
      /(?:bewertung|verm(?:ö|oe)gensverh(?:ä|ae)ltnisse|bonit(?:ä|ae)t)[^.!?;:\n]{0,140}?(?:ung(?:ü|ue)nstig|verschlechtert)[^.!?;:\n]{0,180}?(?:mit\s+einer\s+frist\s+von|frist\s+von)\s*(?:vier|4)\s*wochen[^.!?;:\n]{0,80}?k(?:ü|ue)ndig/i,
      /(?:bank|darlehensgeber|kreditgeber)[^.!?;:\n]{0,120}?k(?:ü|ue)ndig[^.!?;:\n]{0,120}?(?:vier|4)\s*wochen[^.!?;:\n]{0,120}?(?:ung(?:ü|ue)nstig|verschlechtert)[^.!?;:\n]{0,80}?(?:bewertung|verm(?:ö|oe)gensverh(?:ä|ae)ltnisse)/i,
    ],
    severity: "hoch",
    why: "§ 490 Abs. 2 BGB erlaubt dem Darlehensgeber die Kündigung nur bei wesentlicher Verschlechterung der Vermögensverhältnisse oder der Sicherheiten und verlangt eine dreimonatige Kündigungsfrist. Eine vierwöchige Kündigung bei bloß ungünstiger Bewertung durch die Bank verkürzt dieses Recht einseitig und ist nach § 307 Abs. 1 S. 1 BGB unwirksam.",
    suggestion: "Kündigung nur bei wesentlicher Verschlechterung der Vermögensverhältnisse oder der Sicherheiten und nur mit der gesetzlichen Frist von drei Monaten vorsehen; die Bewertung an nachprüfbare Tatsachen binden.",
  },
];

// Tier 11 closes the remaining catalogue clusters (insurance, AÜG staffing,
// medical/care, Bauspar, insolvency, construction, share deals, governance,
// software licensing, B2B privileges, commercial agency, leasing and tenancy).
RULES.push(...TIER11_RULES);
RULES.push(...TIER12_RULES);

// Red-Team-Nachtrag: englischsprachige Klauseltexte, Synonyme und
// umschriebene Formen aus dem Vertraege-Korpus, die das Register umgehen.
const PATTERN_SUPPLEMENTS = {
  penalty: [
    /(?:contractual\s+penalt(?:y|ies)|liquidated\s+damages|penalt(?:y|ies)\s+of\s+[\d.,]+\s*(?:eur|usd|euro|dollars?))/i,
    /nachweis[^.!?;:\n]{0,140}?nicht\s+vorbehalten/i,
    /(?:gegenbeweis|nachweis)[^.!?;:\n]{0,120}?(?:geringeren|niedrigeren|wesentlich\s+geringeren)\s+(?:schadens|aufwands)[^.!?;:\n]{0,60}?nicht/i,
    /(?:r(?:ü|ue)cklastschrift|lastschrift|mahnung|verzug)[^.!?;:\n]{0,80}?(?:bearbeitungspauschale|mahngeb(?:ü|ue)hr|bearbeitungsgeb(?:ü|ue)hr)[^.!?;:\n]{0,60}?\d+[\d,.]*\s*(?:eur|euro)/i,
  ],
  jurisdiction: [
    /(?:courts?|venue|submits?)[^.!?;:\n]{0,90}?exclusive\s+jurisdiction/i,
    /exclusive\s+jurisdiction\s+(?:of|in)\s+(?:the\s+courts?|any\s+court)/i,
    /(?:brought|submitted|resolved|litigated)[^.!?;:\n]{0,70}?exclusively\s+before\s+the\s+courts?/i,
    /exclusively\s+before\s+the\s+courts?\s+(?:at|of|in)\s+the\s+(?:provider|supplier|vendor)/i,
  ],
  non_compete: [
    /f(?:ü|ue)r\s+(?:die\s+dauer|einen\s+zeitraum)\s+von[^.!?;:\n]{0,50}?(?:\d+|zwei|drei|vier|f(?:ü|ue)nf)[^.!?;:\n]{0,30}?(?:jahren?|monaten?)\s+nach\s+(?:dem\s+)?(?:vertragsende|vertragsablauf|ende\s+des\s+vertrags)[^.!?;:\n]{0,140}?nicht\s+(?:im|als|f(?:ü|ue)r|bei)/i,
    /(?:f(?:ü|ue)r\s+(?:eine[mn]?\s+zeitraum\s+von|die\s+dauer\s+von))[^.!?;:\n]{0,70}?(?:\d+|zwei|drei|vier|f(?:ü|ue)nf)[^.!?;:\n]{0,50}?(?:jahren?|monaten?)\s+nach\s+(?:der\s+)?(?:beendigung|ende)[^.!?;:\n]{0,200}?untersagt/i,
    /shall\s+not[^.!?;:\n]{0,60}?(?:engage\s+in|carry\s+on|be\s+involved\s+in|participate\s+in)[^.!?;:\n]{0,60}?compet(?:ing|itive)/i,
    /competing\s+business|\bnon[\s-]?compete\b/i,
    /(?:untersagen\s+sich|verpflichtet\s+sich)[^.!?;:\n]{0,60}?jede[^.!?;:\n]{0,40}?werbende\s+t(?:ä|ae)tigkeit/i,
  ],
  excessive_survival: [
    /survive[^.!?;:\n]{0,80}?(?:indefinitely|in\s+perpetuity|without\s+(?:any\s+)?(?:time\s+)?limitation)/i,
  ],
  liability: [
    /wird\s+nicht\s+gehaftet|haftung[^.!?;:\n]{0,60}?ist\s+nicht\s+er(?:ö|oe)ffnet/i,
    /(?:liability|damages)[^.!?;:\n]{0,60}?(?:is\s+|shall\s+be\s+)?(?:excluded|disclaimed|not\s+assumed)/i,
    /shall\s+not\s+be\s+liable\s+for\s+(?:any\s+)?(?:loss|damages|claims|costs|indirect|consequential)/i,
    /all\s+risk\s+of\s+the\s+services\s+remains\s+with\s+the\s+customer/i,
    /widerrufsrecht[^.!?;:\n]{0,120}?(?:verzicht\w*|unwiderruflich|ausgeschlossen|besteht\s+nicht|entf\u00e4llt)/i,
    /(?:verzicht\w*|entsag\w*)[^.!?;:\n]{0,120}?widerrufsrecht/i,
    /(?:unwiderruflich\w*|ausdr\u00fccklich\w*)\s+verzicht\w*[^.!?;:\n]{0,120}?(?:widerruf|widerrufsrecht)/i,
  ],
  setoff_restriction: [
    /gehindert[^.!?;:\n]{0,60}?(?:aufzurechnen|zur\s+aufrechnung|zur(?:ü|ue)ckzubehalten)/i,
    /(?:nicht\s+gestattet|untersagt|verwehrt|nicht\s+befugt)[^.!?;:\n]{0,60}?(?:aufzurechnen|zur(?:ü|ue)ckzubehalten)/i,
    /aufrechnung[^.!?;:\n]{0,80}?(?:untersagt|verwehrt|verweigert|nicht\s+gestattet|verboten)/i,
    /nur\s+mit\s+unbestrittenen\s+forderungen[^.!?;:\n]{0,80}?(?:verrechnen|aufrechnen)/i,
    /(?:anbieter|auftragnehmer|dienstleister)\s+bleibt\s+zur\s+(?:verrechnung|aufrechnung)[^.!?;:\n]{0,60}?befugt/i,
  ],
  auto_renewal: [
    /(?:l(?:ä|ae)uft|verl(?:ä|ae)ngert\s+sich|gilt)[^.!?;:\n]{0,90}?um\s+(?:\d{1,2}|zwei|drei|sechs|zw(?:ö|oe)lf|ein|eine)\s+weitere?[sn]?\s+(?:monate|monat|jahr|jahre|woche|wochen)/i,
    /nur\s+der\s+kunde\s+muss[^.!?;:\n]{0,90}?(?:beendigung|k(?:ü|ue)ndigung)[^.!?;:\n]{0,60}?(?:erkl(?:ä|ae)ren|aussprechen|mitteilen)/i,
    /andernfalls\s+gilt[^.!?;:\n]{0,60}?als\s+f(?:ü|ue)r\s+(?:ein|ein\s+weiteres|zw(?:ö|oe)lf|\d+)\s+(?:jahr|jahre|monate)/i,
    /automatisch\s+(?:freigeschaltet|aktiviert|gebucht|abgerechnet)[^.!?;:\n]{0,140}?(?:sofern|wenn|falls)[^.!?;:\n]{0,90}?widersprochen/i,
    /(?:kennenlernzeitraum|testphase|probezeitraum|kennenlernphase)[^.!?;:\n]{0,140}?automatisch[^.!?;:\n]{0,60}?(?:freigeschaltet|aktiviert|gebucht|abgerechnet)/i,
  ],
  data_grant: [
    /(?:daten|kundendaten|nutzungsdaten)[^.!?;:\n]{0,80}?f(?:ü|ue)r\s+(?:produktverbesserung|produktentwicklung|eigene\s+zwecke|eigene\s+nutzung)[^.!?;:\n]{0,70}?(?:nutzen|verwenden|heranziehen|verarbeiten|auswerten)/i,
    /soweit\s+(?:es\s+)?(?:dem\s+anbieter\s+)?(?:zweckm(?:ä|ae)(?:ß|ss)ig|angemessen)\s+erscheint[^.!?;:\n]{0,90}?daten[^.!?;:\n]{0,60}?(?:nutzen|verwenden|heranziehen)/i,
    /daten[^.!?;:\n]{0,60}?f(?:ü|ue)r\s+(?:produktverbesserung|produktentwicklung)[^.!?;:\n]{0,60}?(?:nutzen|verwenden|heranziehen|verarbeiten)/i,
    /(?:datenverwendung|datennutzung)[^.!?;:\n]{0,90}?anlage[^.!?;:\n]{0,90}?(?:nutzung\s+zu\s+eigenen|gestattet|eigene\s+zwecke)/i,
    /(?:gesundheits|bewegungs|standort)[^.!?;:\n]{0,80}?daten[^.!?;:\n]{0,140}?(?:partnerunternehmen|datenh(?:ä|ae)ndler|werbedienstleister|versicherung)/i,
    /einwilligung[^.!?;:\n]{0,140}?ist\s+voraussetzung\s+f(?:ü|ue)r\s+die\s+vertragsdurchf(?:ü|ue)hrung/i,
    /einwilligung[^.!?;:\n]{0,160}?nur\s+zusammen\s+mit\s+dem\s+vertrag\s+widerrufen/i,
  ],
  vicarious_agents: [
    /(?:verantwortung|haftung|einstandspflicht)\s+nur\s+bei[^.!?;:\n]{0,50}?(?:nachweisbarer\s+)?(?:fehlauswahl|auswahlverschulden)/i,
    /(?:kunde|auftraggeber|besteller)\s+haftet\s+f(?:ü|ue)r\s+das\s+verhalten[^.!?;:\n]{0,80}?(?:erf(?:ü|ue)llungsgehilfen|subunternehmer|nachunternehmer)/i,
    /(?:beauftragten|eingesetzten)\s+(?:dienstleister|unternehmen)[^.!?;:\n]{0,90}?verantwortung[^.!?;:\n]{0,40}?nur\s+bei/i,
  ],
  deemed_acceptance: [
    /(?:keine\s+beanstandung|nicht\s+innerhalb\s+von|antwortet\s+nicht|schweigen)[^.!?;:\n]{0,100}?(?:innerhalb\s+von\s+)?(?:\d+|zwei|drei|vier|f(?:ü|ue)nf|sechs|zehn|vierzehn)\s*(?:kalender)?(?:tagen|wochen)[^.!?;:\n]{0,120}?(?:verfallen|gilt\s+als\s+(?:genehmigt|angenommen|vereinbart)|genehmigt)/i,
    /(?:gilt|gelten)\s+als\s+(?:genehmigt|anerkannt|abgenommen)[^.!?;:\n]{0,90}?(?:wenn|sofern|falls|es\s+sei\s+denn)[^.!?;:\n]{0,60}?nicht/i,
    /(?:keine|ohne)\s+(?:rechtzeitige\s+)?(?:r(?:ü|ue)ge|beanstandung|widerspruch)[^.!?;:\n]{0,90}?(?:gilt|gelten)\s+als\s+(?:genehmigt|anerkannt|abgenommen)/i,
    /(?:48|achtundvierzig|zweiundsiebzig|siebzig|vierzehn|zehn)\s+stunden[^.!?;:\n]{0,90}?(?:r(?:ü|ue)ge|beanstandung|widerspruch)/i,
    /(?:gilt|gelten)\s+als\s+anerkannt[^.!?;:\n]{0,60}?betriebskosten/i,
    /(?:preis(?:ä|ae)nderungen|preisanpassungen|entgelt(?:ä|ae)nderungen)[^.!?;:\n]{0,140}?gelten\s+als\s+(?:genehmigt|vereinbart|akzeptiert)/i,
    /durch\s+ver(?:ö|oe)ffentlichung[^.!?;:\n]{0,140}?gelten\s+als\s+(?:genehmigt|vereinbart|akzeptiert)/i,
    /(?:gilt|gelten)[^.!?;:\n]{0,140}?als\s+(?:ordnungsgem(?:ä|ae)(?:ß|ss)\s+und\s+)?(?:vollst(?:ä|ae)ndig\s+und\s+)?(?:mangelfrei\s+)?(?:abgenommen|genehmigt|anerkannt)/i,
    /(?:nicht\s+innerhalb\s+von\s+(?:\d+|zwei|drei|achtundvierzig|dreissig|30)\s*(?:minuten|stunden|werktagen|tagen)|ausschlussfrist\s+von\s+(?:\d+|zehn|f(?:ü|ue)nf)\s+werktagen)[^.!?;:\n]{0,120}?(?:gilt|gelten|genehmigt|abgenommen|beanstandung|m(?:ä|ae)ngel)/i,
  ],
  written_form_trap: [
    /(?:m(?:ü|ue)ndliche|m(?:ü|ue)ndlichen)\s+(?:nebenabreden|abreden|absprachen|zusagen)[^.!?;:\n]{0,60}?haben\s+keine\s+geltung/i,
    /(?:erfordernis|formerfordernis)\s+der\s+schriftform[^.!?;:\n]{0,140}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?;:\n]{0,70}?(?:schriftlich|schriftform)/i,
    /(?:abbedingung|aufhebung)[^.!?;:\n]{0,60}?(?:dieser|der)\s+schriftform(?:klausel)?[^.!?;:\n]{0,60}?(?:schriftform|schriftlich)/i,
    /(?:m(?:ü|ue)ndliche|m(?:ü|ue)ndlichen)\s+(?:nebenabreden|abreden|absprachen|zusagen)[^.!?;:\n]{0,70}?(?:sind|bleiben|haben)[^.!?;:\n]{0,30}?(?:unwirksam|ausgeschlossen|unverbindlich|ohne\s+rechtswirkung|keine\s+geltung)/i,
    /(?:m(?:ü|ue)ndliche|m(?:ü|ue)ndlichen)\s+(?:abreden|absprachen|vereinbarungen|zusagen)[^!?;]{0,70}?(?:sind|ist|bleiben|entfalten)[^!?;]{0,60}?(?:unwirksam|unverbindlich|keine\s+(?:rechte|wirkung|geltung))/i,
    /(?:papierform|schriftform)[^.!?;:\n]{0,100}?w(?:ä|ae)hrend[^.!?;:\n]{0,90}?(?:anbieter|auftragnehmer|dienstleister)[^.!?;:\n]{0,80}?(?:app|nachricht|e-?mail|textform|m(?:ü|ue)ndlich)/i,
    /(?:m(?:ü|ue)ndliche|telefonische)\s+(?:abreden|vereinbarungen|zusagen)[^.!?;:\n]{0,60}?bed(?:ü|ue)rfen[^.!?;:\n]{0,40}?schriftform/i,
  ],
  burden_of_proof: [
    /(?:den\s+nachweis|die\s+beweislast)[^.!?;:\n]{0,60}?(?:f(?:ü|ue)hrt|tr(?:ä|ae)gt|obliegt)\s+(?:der\s+)?(?:kunde|besteller|mieter|k(?:ä|ae)ufer)/i,
    /der\s+(?:kunde|besteller|k(?:ä|ae)ufer)\s+hat[^.!?;:\n]{0,70}?nachzuweisen/i,
    /best(?:ä|ae)tigt[^.!?;:\n]{0,140}?zur\s+kenntnis\s+genommen/i,
    /(?:best(?:ä|ae)tigt|erkl(?:ä|ae)rt)[^.!?;:\n]{0,100}?(?:s(?:ä|ae)mtliche|alle)\s+(?:hinweise|bedingungen|unterlagen|informationen)[^.!?;:\n]{0,80}?erhalten/i,
    /(?:abweichend\s+von\s+(?:den\s+gesetzlichen\s+regeln|§\s*\d+)[^.!?;:\n]{0,80}?(?:tr(?:ä|ae)gt|obliegt)[^.!?;:\n]{0,60}?(?:beweislast|gefahr))/i,
    /(?:gefahr\s+des\s+zuf(?:ä|ae)lligen\s+untergangs|gefahr(?:ü|ue)bergang)[^.!?;:\n]{0,120}?(?:bereits\s+in\s+dem\s+zeitpunkt|fertigungshalle|vor\s+abnahme|vor\s+(?:ü|ue)bergabe)/i,
    /(?:tr(?:ä|ae)gt|obliegt)[^.!?;:\n]{0,60}?(?:ausschlie(?:ß|ss)lich\s+)?(?:der\s+)?(?:auftraggeber|kunde|besteller|mieter|lieferant)[^.!?;:\n]{0,40}?(?:die\s+)?(?:volle\s+)?beweislast/i,
  ],
  asymmetric_termination: [
    /(?:anbieter|vermieter|auftragnehmer)[^.!?;:\n]{0,60}?kann\s+den\s+vertrag\s+mit\s+sofortiger\s+wirkung\s+k(?:ü|ue)ndigen[^.!?;:\n]{0,100}?kunde/i,
    /dem\s+kunden\s+steht\s+ein\s+solches\s+recht\s+nur\s+bei/i,
    /(?:ordentliche\s+k(?:ü|ue)ndigung|beendigung)\s+steht\s+ausschlie(?:ß|ss)lich\s+(?:der\s+)?(?:anbieterin|anbieter|vermieterin|vermieter)\s+zu/i,
  ],
  force_majeure_asymmetry: [
    /ereignisse\s+h(?:ö|oe)herer\s+gewalt\s+befreien[^.!?;:\n]{0,60}?(?:den\s+anbieter|den\s+auftragnehmer)/i,
    /h(?:ö|oe)here[r]?\s+gewalt[^.!?;:\n]{0,140}?den\s+kunden\s+treffen\s+sie\s+ohne\s+entlastung/i,
    /h(?:ö|oe)here[r]?\s+gewalt[^.!?;:\n]{0,120}?verl(?:ä|ae)ngern\s+dessen\s+fristen[^.!?;:\n]{0,80}?zahlungspflichten[^.!?;:\n]{0,40}?laufen\s+unver(?:ä|ae)ndert/i,
    /(?:naturereignis|naturkatastrophe|unwetter)[^.!?;:\n]{0,140}?zahlungspflicht[^.!?;:\n]{0,60}?(?:bleibt|besteht)/i,
  ],
  extended_retention_of_title: [
    /eigentum[^.!?;:\n]{0,140}?(?:alle[nr]?|s(?:ä|ae)mtliche[nr]?)\s+forderungen\s+aus\s+der\s+gesch(?:ä|ae)ftsbeziehung/i,
    /eigentumsvorbehalt[^.!?;:\n]{0,130}?bis\s+(?:auch\s+)?(?:zur\s+)?(?:vollst(?:ä|ae)ndigen\s+)?(?:zahlung|begleichung)[^.!?;:\n]{0,90}?(?:aller|s(?:ä|ae)mtlicher)\s+forderungen/i,
  ],
  subcontractor_uncontrolled: [
    /(?:ohne\s+(?:vorherige\s+)?zustimmung|ohne\s+information|ohne\s+ank(?:ü|ue)ndigung|zustimmung\s+bedarf\s+es\s+nicht)[^.!?;:\n]{0,90}?(?:auf\s+dritte|auf\s+verbundene|auf\s+unternehmen|zu\s+(?:ü|ue)bertragen|zu\s+beauftragen)/i,
    /(?:setzt|greift|bedient\s+sich)[^.!?;:\n]{0,80}?(?:dienstleister|dritte|verbundene\s+gesellschaften|nachunternehmer)[^.!?;:\n]{0,90}?(?:ohne\s+(?:deren\s+)?(?:auswahl|zustimmung|information|mitteilung)|mitzuteilen)/i,
    /(?:ohne\s+(?:vorherige\s+)?(?:information|kenntnis|wissen)\s+oder\s+zustimmung|ohne\s+wissen\s+oder\s+zustimmung)[^.!?;:\n]{0,100}?(?:subunternehmer|nachunternehmer|dritte|externe|beliebige|weitervergeben|weiterzugeben|(?:ü|ue)bertragen)/i,
    /(?:berechtigt|darf)[^.!?;:\n]{0,120}?(?:leistungen|bauauftrag|objektbewachung|beratungsleistungen|reinigungs-?\s*(?:und\s+hausmeister)?leistungen)[^.!?;:\n]{0,120}?(?:ohne\s+(?:vorherige\s+)?(?:information|kenntnis|wissen)\s+oder\s+zustimmung|ohne\s+zustimmung)[^.!?;:\n]{0,80}?(?:an\s+beliebige|subunternehmer|nachunternehmer|dritte)/i,
  ],
  audit_log_manipulation: [
    /(?:protokoll|aufzeichnung|log)[^.!?;:\n]{0,80}?(?:nachtr(?:ä|ae)glich|r(?:ü|ue)ckwirkend|jederzeit)[^.!?;:\n]{0,60}?(?:anpassen|(?:ä|ae)ndern|berichtigen|korrigieren|l(?:ö|oe)schen)/i,
    /(?:nachtr(?:ä|ae)glich|r(?:ü|ue)ckwirkend)[^.!?;:\n]{0,60}?(?:anpassen|(?:ä|ae)ndern|berichtigen|korrigieren)[^.!?;:\n]{0,70}?(?:protokoll|aufzeichnung)/i,
    /(?:protokolldaten|aufzeichnungen)[^.!?;:\n]{0,90}?(?:ma(?:ß|ss)geblich|vollbeweis|gegenbeweis\s+ausgeschlossen)/i,
  ],
  service_suspension: [
    /(?:zugang|leistung|einfahrt|zufahrt)[^.!?;:\n]{0,90}?(?:unterbrechen|sperren|aussetzen|einstellen)[^.!?;:\n]{0,110}?(?:zweifel|zahlungsf(?:ä|ae)higkeit|zahlungsverzug)/i,
    /(?:sperrt|sperren|unterbricht|unterbrechen)[^.!?;:\n]{0,60}?(?:zugang|zufahrt|leistung)[^.!?;:\n]{0,90}?(?:ohne\s+(?:vorherige\s+)?(?:ank(?:ü|ue)ndigung|fristsetzung)|sofort)/i,
    /(?:anschluss|leistung)[^.!?;:\n]{0,60}?(?:sofort|ohne\s+vorherige\s+androhung)[^.!?;:\n]{0,60}?(?:vollst(?:ä|ae)ndig\s+)?zu\s+sperren/i,
  ],
  insolvency_termination: [
    /(?:insolvenz|insolvenzverfahren|konkurs)[^.!?;:\n]{0,110}?(?:beendet|endet|k(?:ü|ue)ndigen|kann\s+beendet)/i,
    /(?:antrag|er(?:ö|oe)ffnung)[^.!?;:\n]{0,70}?insolvenz[^.!?;:\n]{0,90}?(?:beendet|endet|gestellt|sofort)/i,
  ],
  as_is_software_disclaimer: [
    /(?:keine\s+haftung|ohne\s+gew(?:ä|ae)hrleistung)[^.!?;:\n]{0,80}?daf(?:ü|ue)r,\s+dass[^.!?;:\n]{0,100}?(?:entspricht|vorstellungen|erwartungen|unterbrechungsfrei)/i,
    /(?:wie\s+gesehen|ist-zustand)[^.!?;:\n]{0,90}?(?:ohne\s+gew(?:ä|ae)hrleistung|(?:ü|ue)berlassen|bereitgestellt)/i,
    /gew(?:ä|ae)hrleistung[^.!?;:\n]{0,90}?(?:ist\s+)?ausgeschlossen/i,
    /anspruch\s+auf\s+(?:beseitigung|nachbesserung|nacherf(?:ü|ue)llung)[^.!?;:\n]{0,60}?besteht\s+nicht/i,
  ],
  marketing_reference: [
    /(?:verweist|verweisen)[^.!?;:\n]{0,70}?(?:au(?:ß|ss)endarstellung|werbung|referenz)[^.!?;:\n]{0,90}?zusammenarbeit/i,
    /widerspruch\s+des\s+kunden[^.!?;:\n]{0,70}?(?:erst\s+nach|nur\s+nach)[^.!?;:\n]{0,50}?(?:ver(?:ö|oe)ffentlichung|nutzung)/i,
    /(?:als\s+)?referenzkunde\w*n?[^.!?;:\n]{0,90}?(?:f(?:ü|ue)hren|nennen|ver(?:ö|oe)ffentlichen)/i,
    /(?:zustimmung|einwilligung)\s+des\s+kunden[^.!?;:\n]{0,40}?nicht\s+erforderlich[^.!?;:\n]{0,60}?referenz/i,
  ],
  unverbindliche_sla_falle: [
    /(?:strebt|bem(?:ü|ue)ht\s+sich)[^.!?;:\n]{0,100}?(?:reaktionszeit|servicezeit|servicelevel|verf(?:ü|ue)gbarkeit)[^.!?;:\n]{0,130}?(?:keine\s+rechte|keine\s+anspr(?:ü|ue)che|unverbindlich|nicht\s+verbindlich)/i,
    /(?:ü|ue)berschreitung[^.!?;:\n]{0,80}?entstehen\s+dem\s+kunden\s+keine\s+rechte/i,
  ],
  agency_commission_exclusion: [
    /provision\w*[^.!?;:\n]{0,110}?(?:entfallen|verwirkt|nicht\s+geschuldet)[^.!?;:\n]{0,90}?(?:nachweis|frist|nicht\s+innerhalb|drei\s+monate)/i,
    /(?:provision|stornoreserve)\w*[^.!?;:\n]{0,90}?nicht\s+innerhalb\s+von\s+(?:\d+|drei|zwei|sechs)\s+monaten/i,
  ],
  service_credit_forfeiture: [
    /gutschrift\w*[^.!?;:\n]{0,120}?(?:innerhalb\s+(?:eines|einer|von)\s+\w+\s*(?:monats|monat|wochen|tagen)|\d+\s*(?:monaten|wochen|tagen))[^.!?;:\n]{0,100}?(?:anzumelden|geltend\s+zu\s+machen|mitzuteilen|entfallen)/i,
    /(?:entfallen|verfallen)\s+(?:sie|die\s+gutschrift|die\s+anspr(?:ü|ue)che)/i,
  ],
  early_termination_charge: [
    /(?:restentgelt|restverg(?:ü|ue)tung|restliche[nr]?\s+(?:raten|entgelte|zahlungen))[^.!?;:\n]{0,100}?(?:geschuldet|f(?:ä|ae)llig|zu\s+zahlen|abzugsfrei|ohne\s+abzug)/i,
    /(?:vorzeitig|vorzeitiger)[^.!?;:\n]{0,60}?(?:aufl(?:ö|oe)sung|beendigung|k(?:ü|ue)ndigung)[^.!?;:\n]{0,130}?(?:rest|ohne\s+abzug|abstand)[^.!?;:\n]{0,60}?(?:geschuldet|f(?:ä|ae)llig)/i,
    /(?:bearbeitung|abwicklung|ausspruch)[^.!?;:\n]{0,70}?k(?:ü|ue)ndigung[^.!?;:\n]{0,90}?(?:verwaltungsgeb(?:ü|ue)hr|bearbeitungsgeb(?:ü|ue)hr|pauschale|kosten|entgelt)/i,
    /geb(?:ü|ue)hr[^.!?;:\n]{0,60}?f(?:ü|ue)r\s+die\s+(?:bearbeitung|abwicklung)[^.!?;:\n]{0,40}?einer\s+k(?:ü|ue)ndigung/i,
    /(?:100\s*(?:%|prozent)|\d{2}\s*(?:%|prozent))[^.!?;:\n]{0,140}?(?:gesamtverg(?:ü|ue)tung|grundpreise|restlaufzeit|restlichen\s+raten|ausstehenden\s+raten|pauschalentsch(?:ä|ae)digung)[^.!?;:\n]{0,120}?(?:ohne\s+dass\s+ein\s+abzug|abzug\s+ersparter\s+aufwendungen\s+ausgeschlossen|ohne\s+abzug|sofort\s+(?:in\s+einer\s+summe\s+)?zur\s+zahlung\s+f(?:ä|ae)llig)/i,
    /(?<![a-z\u00e4\u00f6\u00fc\u00df])(?:pauschalentsch(?:ä|ae)digung|entsch(?:ä|ae)digung|schadensersatz)[^.!?;:\n]{0,80}?(?:in\s+h(?:ö|oe)he\s+von\s+)?(?:\d{2,3}|hundert)\s*(?:%|prozent)[^.!?;:\n]{0,80}?(?:gesamtverg(?:ü|ue)tung|werklohn|verg(?:ü|ue)tung)/i,
  ],
  maintenance_conditional_shutdown: [
    /(?:nach\s+verf(?:ü|ue)gbarkeit\s+(?:freier\s+)?(?:kapazit(?:ä|ae)ten|ressourcen)|ohne\s+(?:g(?:ü|ue)ltigen\s+|erweitertes\s+)?(?:wartungsvertrag|servicepaket|wartungspaket))/i,
    /(?:instandhaltungsvertrag|wartungsvertrag)[^.!?;:\n]{0,110}?(?:verpflichtend|voraussetzung|zwingend)/i,
  ],
  price_escalation: [
    /(?:kosten|preise|entgelte|verg(?:ü|ue)tung)[^.!?;:\n]{0,90}?(?:steigen|erh(?:ö|oe)hen\s+sich|erh(?:ö|oe)ht\s+sich)[^.!?;:\n]{0,110}?(?:vollumf(?:ä|ae)nglich|vollst(?:ä|ae)ndig|eins\s+zu\s+eins)[^.!?;:\n]{0,70}?weiter/i,
    /obergrenze[^.!?;:\n]{0,70}?ist\s+nicht\s+(?:vereinbart|vorgesehen|geregelt)/i,
    /(?:erh(?:ö|oe)ht\s+sich|steigt|steigen)[^.!?;:\n]{0,70}?(?:j(?:ä|ae)hrlich|zum\s+jahreswechsel|jeweils\s+zum)[^.!?;:\n]{0,90}?um\s+(?:bis\s+zu\s+)?(?:\d{1,2}(?:[.,]\d+)?|f(?:ü|ue)nf|zehn|acht|zw(?:ö|oe)lf|f(?:ü|ue)nfzehn)\s*(?:%|prozent)/i,
  ],
  tax_indemnity_shift: [
    /(?:grunderwerbsteuer|steuern|abgaben|steuerliche\s+pflichten)[^.!?;:\n]{0,110}?tr(?:ä|ae)gt\s+(?:wirtschaftlich\s+)?(?:der\s+)?(?:kunde|k(?:ä|ae)ufer|mieter|besteller)/i,
    /(?:nachtr(?:ä|ae)gliche\s+)?(?:belastungen|steuern|abgaben)[^.!?;:\n]{0,90}?(?:an\s+den\s+kunden\s+weitergegeben|dem\s+kunden\s+auferlegt)/i,
  ],
  unilateral_change: [
    /(?:werden|wird)[^.!?;:\n]{0,70}?mit\s+der\s+ver(?:ö|oe)ffentlichung\s+wirksam/i,
    /(?:kann|darf)[^.!?;:\n]{0,70}?(?:jederzeit|nach\s+billigem\s+ermessen)[^.!?;:\n]{0,70}?(?:(?:ä|ae)ndern|anpassen|neu\s+festsetzen|einseitig\s+bestimmen)/i,
    /(?:bedingungswerk|vertragsbedingungen|allgemeinen\s+bedingungen|agb)[^.!?;:\n]{0,100}?jederzeit\s+zu\s+(?:ä|ae)ndern/i,
          /ge(?:ä|ae)nderten?\s+(?:bedingungen|bedingungswerk)[^.!?;:\n]{0,100}?ver(?:ö|oe)ffentlicht/i,
      /(?:may\s+(?:update|modify|amend)\s+(?:these\s+)?terms)[^.!?;:\n]{0,200}?(?:posting|website)[^.!?;:\n]{0,200}?(?:continued\s+use|constitutes\s+acceptance)/i,
      /(?:statement\s+of\s+work|sow)[^.!?;:\n]{0,180}?(?:provider\s+may\s+amend|amend\s+an\s+sow|by\s+notice)/i,
    /gelten\s+mit\s+der?\s+ver(?:ö|oe)ffentlichung\s+als\s+(?:vereinbart|genehmigt|akzeptiert)/i,
    /austausch\s+von\s+(?:baustoffen|materialien|komponenten)|auszutauschen[^.!?;:\n]{0,80}?ohne\s+dass\s+sich\s+der[^.!?;:\n]{0,40}?werklohn/i,
  ],
  unreasonable_audit: [
    /(?:jederzeit|ohne\s+(?:vorherige\s+)?ank(?:ü|ue)ndigung|ohne\s+anlass)[^.!?;:\n]{0,90}?(?:inspizieren|betreten|pr(?:ü|ue)fen|einblick\s+nehmen|kontrollieren)/i,
    /(?:einblick\s+nehmen|inspizieren)[^.!?;:\n]{0,90}?soweit\s+(?:er|sie)\s+dies\s+f(?:ü|ue)r\s+angezeigt\s+h(?:ä|ae)lt/i,
    /(?:pr(?:ü|ue)fung|audit|kontrolle)[^.!?;:\n]{0,90}?(?:ohne\s+(?:vorherige\s+)?terminabstimmung|unmittelbar|jederzeit)/i,
  ],
  statute_of_limitations: [
    /verj(?:ä|ae)hr\w*[^.!?;:\n]{0,90}?(?:ausschlie(?:ß|ss)lich\s+innerhalb|innerhalb\s+von\s+(?:\d+|[a-z(?:ä|ae)(?:ö|oe)(?:ü|ue)]{4,20})\s*monaten)/i,
    /(?:achtzehn|zw(?:ö|oe)lf|sechsunddrei(?:ß|ss)ig|zwanzig|sechs|drei)\s+monaten[^.!?;:\n]{0,70}?verj(?:ä|ae)hr/i,
  ],
  entire_agreement: [
    /fr(?:ü|ue)here\s+(?:zusagen|absprachen|vereinbarungen|abreden)[^.!?;:\n]{0,90}?(?:gegenstandslos|unwirksam|treten\s+au(?:ß|ss)er\s+kraft)/i,
    /(?:m(?:ü|ue)ndliche|telefonische)\s+(?:zusagen|abreden|absprachen)[^.!?;:\n]{0,90}?(?:entfalten\s+keine\s+(?:rechtliche\s+)?wirkung|sind\s+unwirksam|gelten\s+nicht)/i,
    /(?:m(?:ü|ue)ndliche|telefonische)?\s*nebenabreden[^.!?;:\n]{0,90}?(?:bestehen\s+nicht|sind\s+nicht\s+wirksam)/i,
    /(?:zusagen|abreden)[^.!?;:\n]{0,60}?(?:von\s+)?(?:vertriebsmitarbeitern|mitarbeitern)[^.!?;:\n]{0,60}?entfalten\s+keine/i,
    /nebenabreden[^.!?;:\n]{0,110}?nur\s+(?:dann\s+)?(?:wirksam|g(?:ü|ue)ltig)[^.!?;:\n]{0,100}?(?:schriftlich\s+)?(?:best(?:ä|ae)tigt|best(?:ä|ae)tigung|zustimmung)\s+(?:des|durch\s+den)\s+(?:anbieters|auftragnehmers|lieferanten|dienstleisters|verk(?:ä|ae)ufers|unternehmers)/i,
    /(?:s(?:ä|ae)mtliche\s+(?:vorvertraglichen|im\s+rahmen\s+der|bei\s+der)[^.!?;:\n]{0,140}?(?:zusagen|ausk(?:ü|ue)nfte|absprachen|abreden|vereinbarungen|protokollnotizen)[^.!?;:\n]{0,120}?(?:treten|werden)[^.!?;:\n]{0,60}?(?:au(?:ß|ss)er\s+kraft|gegenstandslos|unwirksam))/i,
    /(?:enth(?:ä|ae)lt|geben|regelt)[^.!?;:\n]{0,80}?(?:s(?:ä|ae)mtliche\s+vereinbarungen|das\s+vertragsverh(?:ä|ae)ltnis)[^.!?;:\n]{0,50}?(?:abschlie(?:ß|ss)end|vollst(?:ä|ae)ndig\s+wieder)[^.!?;:\n]{0,160}?(?:au(?:ß|ss)er\s+kraft|gegenstandslos|unwirksam|keine\s+geltung)/i,
  ],
  assignment_restriction: [
    /(?:kann|k(?:ö|oe)nnen)[^.!?;:\n]{0,50}?(?:anspr(?:ü|ue)che|rechte|forderungen)[^.!?;:\n]{0,50}?nicht\s+abtreten/i,
    /(?:abtretung|abtretbar|(?:ü|ue)bertragung)[^.!?;:\n]{0,90}?nur\s+mit\s+(?:zustimmung|billigung|genehmigung)\s+des\s+anbieters/i,
    /(?:rechte|anspr(?:ü|ue)che)[^.!?;:\n]{0,70}?nur\s+mit\s+billigung[^.!?;:\n]{0,50}?(?:auf\s+dritte|(?:ü|ue)bergehen)/i,
  ],
  unilateral_convenience_termination: [
    /(?:nicht\s+mehr\s+wirtschaftlich|nicht\s+mehr\s+rentabel|aus\s+kalkulatorischen\s+gr(?:ü|ue)nden)/i,
    /(?:jederzeit|ordentliche\s+k(?:ü|ue)ndigung)[^.!?;:\n]{0,90}?ohne\s+(?:grund|angabe\s+von\s+gr(?:ü|ue)nden|begr(?:ü|ue)ndung)/i,
  ],
  feedback_ip_grab: [
    /(?:ü|ue)bertr(?:ä|ae)gt[^.!?;:\n]{0,70}?(?:jede\s+nutzung|alle\s+rechte|s(?:ä|ae)mtliche\s+rechte)[^.!?;:\n]{0,70}?(?:anregung|idee|vorschlag|r(?:ü|ue)ckmeldung)/i,
    /(?:anregung|idee|vorschlag|r(?:ü|ue)ckmeldung|verbesserungsvorschlag)\w*[^.!?;:\n]{0,90}?(?:gehen\s+auf\s+den\s+anbieter\s+(?:ü|ue)ber|darfs+ders+anbieter\s+frei\s+verwenden)/i,
  ],
  international_data_processing: [
    /(?:verarbeitung|(?:ü|ue)bermittlung|transfer)[^.!?;:\n]{0,110}?anlage\s*\d*[^.!?;:\n]{0,90}?(?:staaten|drittl(?:ä|ae)nder|l(?:ä|ae)nder)/i,
    /anlage\s*\d+[^.!?;:\n]{0,110}?drittland/i,
    /(?:nicht\s+als\s+sicher\s+eingestuft|ohne\s+angemessenheitsbeschluss)/i,
    /(?:datenh(?:ä|ae)ndler|werbedienstleister|partnerunternehmen)[^.!?;:\n]{0,120}?(?:drittstaat|drittl(?:ä|ae)nder|drittland|(?:ü|ue)bermittelt)/i,
    /drittstaat[^.!?;:\n]{0,120}?(?:daten|gesundheitsdaten|standortdaten)/i,
  ],
  mandatory_expert_determination: [
    /(?:gutachter|sachverst(?:ä|ae)ndiger|schiedsgutachter)[^.!?;:\n]{0,90}?abschlie(?:ß|ss)end/i,
    /(?:vom\s+anbieter\s+(?:benannter|bestellter))[^.!?;:\n]{0,60}?(?:gutachter|sachverst(?:ä|ae)ndiger)/i,
  ],
  salvatorische_klausel_falle: [
    /ersetzt[^.!?;:\n]{0,90}?die\s+der\s+anbieter\s+f(?:ü|ue)r\s+wirtschaftlich\s+angemessen/i,
    /(?:unwirksame|unwirksamer)\s+klauseln?[^.!?;:\n]{0,90}?ersetzt[^.!?;:\n]{0,90}?anbieter/i,
  ],
  data_lockin: [
    /(?:ü|ue)bertragung[^.!?;:\n]{0,100}?daten[^.!?;:\n]{0,100}?ist\s+nicht\s+vorgesehen/i,
    /(?:datenherausgabe|herausgabe\s+der\s+daten|(?:ü|ue)bertragung\s+der\s+daten)[^.!?;:\n]{0,100}?(?:nicht\s+vorgesehen|ausgeschlossen|nicht\s+geschuldet)/i,
  ],
  fictitious_receipt: [
    /(?:gilt|gelten)\s+(?:als\s+)?(?:unwiderlegbar|unwiderlegt)[^.!?;:\n]{0,140}?(?:zugegangen|zugestellt|als\s+bekannt|abgenommen)/i,
    /(?:versand|absendung)[^.!?;:\n]{0,110}?(?:gilt\s+als\s+zugang|gilt\s+als\s+zugegangen|gen(?:ü|ue)gt)/i,
  ],
  default_interest: [
    /verzugszinsen[^.!?;:\n]{0,100}?(?:\d{1,2}(?:[.,]\d+)?)\s*(?:%|prozent)s*(?:p.?\s*a.?|pro\s+jahr|j(?:ä|ae)hrlich)/i,
  ],
};
// >>> mined patterns
// Muster aus dem Red-Team-Korpus, gemergt aus benchmark/proposals/patterns_*.json.
const MINED_SUPPLEMENTS = {
  agency_commission_exclusion: [
    new RegExp("direkt(?:verk(?:ä|ae)ufe|auftr(?:ä|ae)ge|gesch(?:ä|ae)ft\\w*|verkauf\\w*)[^!?;]{0,80}?(?:l(?:ö|oe)sen|l(?:ö|oe)st)[^!?;]{0,30}?kein\\w*\\s+(?:provision|provisionsanspruch|verg(?:ü|ue)tung|anspruch)", "i"),
    new RegExp("keine\\s+provision[^!?;]{0,100}?(?:direkt\\s+verl(?:ä|ae)ngert|direkt\\s+abschlie(?:ß|ss)t|unmittelbar\\s+mit\\s+dem\\s+(?:versicherer|anbieter|hersteller))", "i"),
  ],
  agency_goodwill_waiver: [
    new RegExp("ausgleich[^!?;]{0,80}?(?:kundenstamm|kundenkreis|geworbene\\s+kunden|aufbau\\s+des\\s+kundenstamms)[^!?;]{0,50}?(?:ist\\s+ausgeschlossen|ausgeschlossen|entf(?:ä|ae)llt|wird\\s+nicht\\s+gew(?:ä|ae)hrt|besteht\\s+nicht)", "i"),
    new RegExp("(?:kundenstamm|kundenkreis)[^!?;]{0,80}?steht[^!?;]{0,50}?kein\\w*\\s+ausgleich\\s+zu", "i"),
    new RegExp("ausgleich\\w*[^!?;]{0,80}?(?:ist|wird|sind|werden)[^!?;]{0,30}?(?:ausgeschlossen|abbedungen|nicht\\s+geschuldet|verzichtet)", "i"),
    new RegExp("anspr(?:ü|ue)che\\s+wegen[^!?;]{0,100}?(?:kundenbeziehungen|kundenstamm|kundschaft|kundenkontakte|übernommenen\\s+kunden)[^!?;]{0,80}?bestehen[^!?;]{0,40}?nicht", "i"),
    new RegExp("(?:kundenbeziehungen|kundenstamm|kundschaft|vermittelte\\s+kunden|übernommenen\\s+kunden)[^!?;]{0,100}?(?:besteht|bestehen|entsteht|entstehen)[^!?;]{0,60}?nach\\s+(?:der\\s+)?(?:beendigung|vertragsende|k(?:ü|ue)ndigung)[^!?;]{0,40}?nicht", "i"),
  ],
  as_is_software_disclaimer: [
    new RegExp("(?:ohne\\s+m(?:ä|ae)ngelgew(?:ä|ae)hr|im\\s+ist-zustand|wie\\s+gesehen)[^!?;]{0,80}?(?:ohne|und\\s+ohne|keine)\\s+(?:jegliche\\s+)?(?:zusicherung|gew(?:ä|ae)hrleistung|garantie|m(?:ä|ae)ngelhaftung)", "i"),
    new RegExp("(?:software|anwendung|leistung|dienstleistung|plattform)[^!?;]{0,60}?wird\\s+ohne\\s+gew(?:ä|ae)hrleistung[^!?;]{0,80}?bereitgestellt", "i"),
    new RegExp("ohne\\s+gew(?:ä|ae)hrleistung\\s+f(?:ü|ue)r\\s+(?:fehlerfreiheit|eignung|funktionsf(?:ä|ae)higkeit|beschaffenheit|m(?:ä|ae)ngelfreiheit)", "i"),
  ],
  assignment_restriction: [
    new RegExp("(?:kann|k(?:ö|oe)nnen|darf|d(?:ü|ue)rfen)[^!?;]{0,80}?anspr(?:ü|ue)che[^!?;]{0,80}?nur\\s+mit\\s+(?:vorheriger\\s+|schriftlicher\\s+)?zustimmung[^!?;]{0,80}?(?:abtreten|abzutreten|(?:ü|ue)bertragen|zu\\s+(?:ü|ue)bertragen)", "i"),
    new RegExp("(?:abtretung|(?:ü|ue)bertragung|weitergabe|weiterreichen|zession|abtreten)[^!?;]{0,80}?(?:bedarf|nur\\s+mit|nur\\s+nach|nicht\\s+ohne)[^!?;]{0,40}?(?:zustimmung|einverst(?:ä|ae)ndnis|genehmigung|schriftlicher)", "i"),
  ],
  asymmetric_confidentiality: [
    new RegExp("(?:verschwiegenheits|geheimhaltungs|vertraulichkeits)pflicht[^!?;]{0,60}?(?:obliegt|trifft|besteht)[^!?;]{0,40}?(?:ausschlie(?:ß|ss)lich|allein|nur|lediglich)[^!?;]{0,30}?(?:dem|den|der)\\s+(?:mieter|kunde|k(?:ä|ae)ufer|auftraggeber|p(?:ä|ae)chter|besteller|erwerber|eigent(?:ü|ue)mer|k(?:ä|ae)uferin)\\w*", "i"),
    new RegExp("(?:nur|allein|ausschlie(?:ß|ss)lich)\\s+(?:der|den|die|dem)?\\s*(?:kunde|auftraggeber|besteller|mieter|sponsor|lizenznehmer|partner|creator|auftragnehmer)[^!?;]{0,80}?(?:vertraulich|geheimhaltung|verschwiegenheit|geheim)\\w*", "i"),
    new RegExp("(?:vertraulichkeits|geheimhaltungs|verschwiegenheits)pflicht[^!?;]{0,60}?(?:trifft\\s+nur|obliegt\\s+nur|nur\\s+(?:den|der|dem))", "i"),
    new RegExp("f(?:ü|ue)r\\s+(?:den\\s+|die\\s+)?(?:anbieter|auftragnehmer|dienstleister|vermieter|lizenzgeber|agentur)[^!?;]{0,50}?(?:besteht\\s+keine|gilt\\s+(?:dies|das)\\s+nicht|trifft\\s+keine)", "i"),
    new RegExp("(?:den\\s+|die\\s+)?(?:anbieter|auftragnehmer|dienstleister)[^!?;]{0,40}?trifft\\s+keine\\s+(?:entsprechende\\s+)?pflicht", "i"),
  ],
  asymmetric_termination: [
    new RegExp("(?:beendet|k(?:ü|ue)ndigt)\\s+der\\s+(?:anbieter|auftragnehmer|dienstleister|vermieter|verk(?:ä|ae)ufer)[^!?;]{0,80}?(?:aus\\s+wichtigem\\s+grund|fristlos|mit\\s+sofortiger\\s+wirkung|jederzeit)[^!?;]{0,100}?(?:entfallen|erl(?:ö|oe)schen|entf(?:ä|ae)llt|endet)[^!?;]{0,50}?anspr(?:ü|ue)che\\s+des\\s+(?:kunden|auftraggebers|bestellers)", "i"),
    new RegExp("(?:der\\s+)?(?:kunde|auftraggeber|besteller)\\s+bleibt[^!?;]{0,60}?bis\\s+zum\\s+ablauf[^!?;]{0,40}?gebunden", "i"),
  ],
  audit_log_manipulation: [
    new RegExp("(?:aufzeichnungen|protokolle|systemprotokolle|b(?:ü|ue)cher)[^!?;]{0,80}?gelten\\s+als[^!?;]{0,50}?(?:unwiderlegbar\\w*\\s+nachweis|unwiderlegbar|vollbeweis|verbindlich|ma(?:ß|ss)geblich)", "i"),
    new RegExp("(?:gegenbeweis|gegenteilige[rn]?\\s+(?:nachweis|beweis)|abweichende\\s+nachweise?)[^!?;]{0,60}?(?:ausgeschlossen|unzul(?:ä|ae)ssig|nicht\\s+zugelassen|ohne\\s+bedeutung)", "i"),
    new RegExp("(?:aufzeichnungen|protokolle|protokolldaten|logfiles|logs?)[^!?;]{0,100}?(?:anbieter|auftragnehmer|dienstleister)[^!?;]{0,60}?gepflegt[^!?;]{0,80}?(?:nachtr(?:ä|ae)glich|jederzeit|r(?:ü|ue)ckwirkend)[^!?;]{0,40}?(?:berichtigt|ge(?:ä|ae)ndert|korrigiert|angepasst|gel(?:ö|oe)scht)", "i"),
    new RegExp("(?:aus\\s+technischen\\s+gr(?:ü|ue)nden|nach\\s+freiem\\s+ermessen|jederzeit)[^!?;]{0,60}?nachtr(?:ä|ae)glich[^!?;]{0,40}?(?:berichtigt|ver(?:ä|ae)ndert|korrigiert|angepasst|gel(?:ö|oe)scht)", "i"),
  ],
  burden_of_proof: [
    new RegExp("den\\s+(?:l(?:ü|ue)ckenlosen\\s+|vollst(?:ä|ae)ndigen\\s+)?nachweis[^!?;]{0,70}?hat\\s+(?:der|die|das)\\s+(?:kunde|k(?:ä|ae)ufer|auftraggeber|besteller|mieter|p(?:ä|ae)chter|erwerber|auftragnehmer)[^!?;]{0,30}?zu\\s+f(?:ü|ue)hren", "i"),
    new RegExp("nachweis\\w*[^!?;]{0,80}?hat\\s+(?:der|die|das)\\s+(?:kunde|auftraggeber|besteller|k(?:ä|ae)ufer|mieter|auftragnehmer)[^!?;]{0,40}?zu\\s+f(?:ü|ue)hren", "i"),
    new RegExp("aufzeichnungen\\s+des\\s+(?:anbieters|auftragnehmers|dienstleisters)[^!?;]{0,80}?(?:ma(?:ß|ss)geblich|verbindlich|entscheidend|entscheiden)", "i"),
    new RegExp("(?:hat|haben)\\s+der\\s+(?:kunde|auftraggeber|besteller|mieter|k(?:ä|ae)ufer)[^!?;]{0,60}?(?:nachzuweisen|zu\\s+beweisen|darzulegen)", "i"),
  ],
  data_grant: [
    new RegExp("r(?:ä|ae)umt[^!?;]{0,60}?das\\s+recht\\s+ein[^!?;]{0,100}?(?:daten|informationen)[^!?;]{0,100}?(?:f(?:ü|ue)r\\s+(?:die\\s+)?(?:entwicklung|eigene\\s+zwecke|prognosemodelle)|zu\\s+verwenden|zu\\s+verwerten|zu\\s+nutzen)", "i"),
    new RegExp("(?:verp(?:ä|ae)chter|vermieter|anbieter|auftragnehmer|dienstleister|verk(?:ä|ae)ufer|auftraggeber|betreiber)[^!?;]{0,60}?darf[^!?;]{0,100}?(?:daten|informationen)[^!?;]{0,80}?f(?:ü|ue)r\\s+eigene\\s+zwecke[^!?;]{0,60}?(?:verwerten|nutzen|verwenden|auswerten|verarbeiten)", "i"),
    new RegExp("(?:erh(?:ä|ae)lt|erhalten|einger(?:ä|ae)umt)[^!?;]{0,60}?(?:unwiderruflich|unbefristet|unentgeltlich|weltweit|perpetual|irrevocable)[^!?;]{0,40}?(?:nutzungsrecht|licen[cs]e)", "i"),
  ],
  data_lockin: [
    new RegExp("(?:daten|datenbank|datenbestand)\\w*[^!?;]{0,90}?nur\\s+gegen\\s+(?:eine[n]?\\s+)?(?:gesonderte\\w*\\s+)?geb(?:ü|ue)hr[^!?;:\\n]{0,90}?(?:(?:ü|ue)bergeben|herausgegeben|exportiert|bereitgestellt|(?:ü|ue)berlassen)", "i"),
    new RegExp("(?:export|herausgabe|(?:ü|ue)bertragung|bereitstellung)[^!?;]{0,80}?(?:ist\\s+nicht\\s+bestandteil|nicht\\s+bestandteil|nicht\\s+vorgesehen|ausgeschlossen|erlischt|entf(?:ä|ae)llt)", "i"),
  ],
  deemed_acceptance: [
    new RegExp("(?:gilt|gelten)[^!?;]{0,60}?mit\\s+(?:der\\s+)?(?:ü|ue)bernahme[^!?;]{0,60}?als\\s+(?:mangelfrei|abgenommen|genehmigt|vertragsgem(?:ä|ae)(?:ß|ss))", "i"),
    new RegExp("m(?:ä|ae)ngel\\w*[^!?;]{0,50}?nicht\\s+binnen[^!?;]{0,40}?(?:ger(?:ü|ue)gt|angezeigt|gemeldet|beanstandet)[^!?;]{0,70}?gilt[^!?;]{0,40}?als\\s+(?:vertragsgem(?:ä|ae)(?:ß|ss)|abgenommen|genehmigt|freigegeben)", "i"),
    new RegExp("(?:schweigt|schweigen|widerspricht\\s+nicht|erhebt\\s+keine\\s+einw(?:ä|ae)nde)[^!?;]{0,70}?gilt[^!?;]{0,40}?als\\s+(?:freigegeben|abgenommen|genehmigt|vertragsgem(?:ä|ae)(?:ß|ss))", "i"),
    new RegExp("(?:nicht|nicht\\s+fristgerecht)[^!?;]{0,40}?(?:innerhalb|binnen)[^!?;]{0,30}?(?:von\\s+)?(?:\\d+|zwei|drei|vier|f(?:ü|ue)nf|zehn|vierzehn|sieben)\\s*(?:kalender)?(?:tagen|werktagen|wochen|stunden)[^!?;]{0,40}?(?:antwortet|reagiert|antworten|erkl(?:ä|ae)rt)[^!?;]{0,60}?(?:einverst(?:ä|ae)ndnis|zustimmung|genehmigung)[^!?;]{0,40}?(?:unterstellt|gilt\\s+als\\s+erteilt|als\\s+erteilt)", "i"),
    new RegExp("(?:einverst(?:ä|ae)ndnis|zustimmung|genehmigung)\\s+(?:des\\s+kunden\\s+)?(?:wird|gilt\\s+als)[^!?;]{0,30}?(?:unterstellt|erteilt|gegeben|fingiert)", "i"),
  ],
  default_interest: [
    new RegExp("(?:zinsen|zinssatz|verzinsung|verzugszins\\w*)[^!?;]{0,60}?(?:\\d{1,2}(?:[.,]\\d+)?\\s*%|[a-zäöüß]{3,20}\\s+prozent|prozent)[^!?;]{0,40}?(?:monatlich|pro\\s+monat|je\\s+monat|w(?:ö|oe)chentlich|t(?:ä|ae)glich)", "i"),
  ],
  dynamic_url_referral: [
    new RegExp("(?:pl(?:ä|ae)ne|dokumente|unterlagen|bedingungen|richtlinien|vorgaben|fassung)[^!?;]{0,70}?(?:im|in\\s+dem|auf\\s+dem)\\s+[^!?;]{0,40}?portal[^!?;]{0,70}?(?:hinterlegt|abrufbar|bereitgestellt|eingestellt|ver(?:ö|oe)ffentlicht|gespeichert)[^!?;]{0,90}?(?:fortlaufend|jeweils\\s+aktuell|laufend|st(?:ä|ae)ndig|regelm(?:ä|ae)(?:ß|ss)ig)[^!?;]{0,40}?aktualisiert", "i"),
    new RegExp("(?:portal|plattform|onlinebereich)[^!?;]{0,70}?(?:hinterlegt|bereitgestellt|abrufbar|eingestellt)[^!?;]{0,90}?(?:fortlaufend|jeweils\\s+aktuell|laufend|st(?:ä|ae)ndig)[^!?;]{0,40}?aktualisiert", "i"),
    new RegExp("gelten\\s+die[^!?;]{0,80}?(?:abrufbar\\w*|hinterlegt\\w*|jeweils\\s+g(?:ü|ue)ltig\\w*|jeweils\\s+aktuell\\w*)[^!?;]{0,60}?(?:fassung\\w*|bedingung\\w*|richtlinie\\w*|version\\w*|einkaufsbedingungen)", "i"),
  ],
  early_termination_charge: [
    new RegExp("(?:r(?:ü|ue)cktritt|r(?:ü|ue)ckzug|vorzeitige\\w*\\s+(?:beendigung|k(?:ü|ue)ndigung|vertragsaufl(?:ö|oe)sung))[^!?;]{0,80}?(?:storno(?:geb(?:ü|ue)hr)?|abstandszahlung|beendigungsgeb(?:ü|ue)hr|pauschal\\w*\\s+(?:abstandszahlung|entsch(?:ä|ae)digung|verg(?:ü|ue)tung|geb(?:ü|ue)hr))[^!?;]{0,60}?(?:geschuldet|f(?:ä|ae)llig|zu\\s+zahlen|zu\\s+entrichten|pauschal)", "i"),
    new RegExp("zahlt\\s+(?:er|sie|der\\s+kunde|der\\s+auftraggeber|der\\s+mieter)[^!?;]{0,80}?(?:verg(?:ü|ue)tung|entgelt|raten|miete)[^!?;]{0,60}?f(?:ü|ue)r\\s+die\\s+(?:verbleibenden|restlichen)\\s+(?:monate|laufzeit|mietmonate|raten)", "i"),
    new RegExp("(?:ohne\\s+anrechnung|ohne\\s+abzug)[^!?;]{0,60}?(?:ersparter\\s+aufwendungen|ersparter\\s+kosten|ersparnisse|ersparter\\s+betriebskosten)", "i"),
  ],
  entire_agreement: [
    new RegExp("fr(?:ü|ue)here\\w*[^!?;]{0,60}?(?:absprachen?|vereinbarungen?|zusagen?|regelungen?)[^!?;]{0,60}?treten[^!?;]{0,60}?au(?:ß|ss)er\\s+kraft", "i"),
    new RegExp("(?:baubeschreibung|leistungsbeschreibung|anlage|vereinbarung|absprache|planung|preisliste)[^!?;:\\n]{0,60}?tritt\\s+mit\\s+unterzeichnung[^!?;]{0,60}?au(?:ß|ss)er\\s+kraft", "i"),
    new RegExp("(?:fr(?:ü|ue)here|bisherige|vorherige|m(?:ü|ue)ndliche)\\s+(?:absprachen|vereinbarungen|zusagen|abreden|abmachungen)[^!?;]{0,60}?(?:treten|tritt|verlieren|verliert|werden|wird|sind)[^!?;]{0,50}?(?:au(?:ß|ss)er\\s+kraft|unwirksam|gegenstandslos|aufgehoben|nicht\\s+mehr\\s+bestand)", "i"),
    new RegExp("nebenabreden[^!?;]{0,60}?(?:entfalten|entfaltet|haben|hat)\\s+keine\\s+(?:rechtliche\\s+)?wirkung", "i"),
  ],
  excessive_survival: [
    new RegExp("(?:verkehrssicherungspflichten|sicherungspflichten|pflichten|verpflichtungen|gew(?:ä|ae)hrleistungs\\w*|haftung\\w*)[^!?;]{0,60}?gelten\\s+zeitlich\\s+unbeschr(?:ä|ae)nkt\\s+fort", "i"),
    new RegExp("(?:haftungsfreistellungen?|freistellungen?|regelungen?|pflichten|verpflichtungen|vereinbarungen|bestimmungen)[^!?;]{0,80}?wirken?[^!?;]{0,60}?(?:über\\s+das\\s+vertragsende|über\\s+die\\s+vertragsbeendigung)\\s+hinaus[^!?;]{0,60}?(?:ohne\\s+endzeitpunkt|ohne\\s+zeitliche\\s+beschr\\w*|zeitlich\\s+unbegrenzt|unbefristet|auf\\s+unbestimmte\\s+zeit)", "i"),
    new RegExp("(?:verschwiegenheits|vertraulichkeits|geheimhaltungs)pflicht\\w*[^!?;]{0,80}?(?:bestehen|gelten|wirken)[^!?;]{0,60}?über[^!?;]{0,40}?(?:vertragsende|vertragsbeendigung|beendigung|ende)[^!?;]{0,40}?hinaus[^!?;]{0,40}?(?:unver(?:ä|ae)ndert|ohne\\s+(?:zeitliche\\s+)?(?:begrenzung|befristung)|fort)", "i"),
    new RegExp("\\b(?:besteh\\w+|gilt|gelten|wirkt|wirken|wird|werden|ist|sind)\\b[^!?;]{0,60}?\\b(?:auf\\s+dauer|unbegrenzt|unbefristet|dauerhaft|zeitlich\\s+unbegrenzt)\\b", "i"),
    new RegExp("(?:ü|ue)berdauern[^!?;]{0,70}?(?:beendigung|vertragsende|auslaufen|ende)", "i"),
    new RegExp("(?:vertraulichkeit|geheimhaltung|verschwiegenheit|wettbewerbsschutz|wettbewerbsverbot|nachvertragliche\\s+pflichten)[^!?;]{0,80}?bestehen?\\s+noch\\s+(?:\\d+|f(?:ü|ue)nfzehn|zehn|zwanzig|drei(?:ß|ss)ig)\\s+jahre[^!?;]{0,60}?fort", "i"),
    new RegExp("(?:noch|über)\\s+(?:f(?:ü|ue)nfzehn|zehn|zwanzig|drei(?:ß|ss)ig|\\d+)\\s+jahre[^!?;]{0,60}?nach\\s+(?:dem\\s+)?(?:letzten\\s+)?(?:leistungstag|vertragsende|vertragsbeendigung)[^!?;]{0,60}?(?:fort|bestehen|gelten|wirken)", "i"),
  ],
  extended_retention_of_title: [
    new RegExp("eigentum[^!?;]{0,140}?bleibt\\s+beim\\s+(?:anbieter|auftragnehmer|lieferanten|hersteller|verk(?:ä|ae)ufer)[^!?;]{0,120}?forderungen\\s+(?:verbundener\\s+unternehmen|eines\\s+verbundenen\\s+unternehmens|aus\\s+der\\s+gesamten\\s+gesch(?:ä|ae)ftsbeziehung|s(?:ä|ae)mtlicher\\s+vertr(?:ä|ae)ge)", "i"),
    new RegExp("(?:eigentum|eigentumsvorbehalt)[^!?;]{0,140}?bis\\s+(?:auch\\s+)?(?:alle[nr]?\\s+|s(?:ä|ae)mtliche[nr]?\\s+)?forderungen[^!?;]{0,80}?(?:verbundener\\s+unternehmen|aus\\s+(?:der\\s+)?gesch(?:ä|ae)ftsbeziehung|aus\\s+allen\\s+vertr(?:ä|ae)gen)", "i"),
  ],
  feedback_ip_grab: [
    new RegExp("(?:anregungen?|ideen|vorschl(?:ä|ae)ge|feedback|hinweise)[^!?;]{0,100}?(?:darf|kann|d(?:ü|ue)rfen|k(?:ö|oe)nnen|werden|stehen)[^!?;]{0,80}?ohne\\s+(?:eine\\s+)?(?:verg(?:ü|ue)tung|gegenleistung|beteiligung|entgelt|zustimmung)[^!?;]{0,60}?(?:verwerten|nutzen|verwenden|ver(?:ö|oe)ffentlichen|(?:ü|ue)bertragen)", "i"),
    new RegExp("(?:verbesserungsvorschl(?:ä|ae)ge|anregungen|ideen|r(?:ü|ue)ckmeldungen)[^!?;]{0,70}?(?:werden|gehen|sind|wird)[^!?;]{0,60}?(?:unentgeltlich\\s+)?(?:eigentum|bestandteil)[^!?;]{0,40}?(?:des|der)\\s+(?:auftragnehmers|anbieters|dienstleisters|agentur)", "i"),
  ],
  fictitious_receipt: [
    new RegExp("(?:gilt|gelten)[^!?;]{0,70}?(?:absender(?:ü|ue)bergabe|absendung|(?:ü|ue)bergabe\\s+an\\s+(?:den\\s+)?(?:versanddienstleister|boten|kurier))[^!?;]{0,70}?als\\s+zugegangen", "i"),
    new RegExp("(?:erkl(?:ä|ae)rungen|mitteilungen|k(?:ü|ue)ndigungen|anzeigen|schreiben)[^!?;]{0,70}?gelten[^!?;]{0,60}?als\\s+zugegangen", "i"),
    new RegExp("(?:f(?:ü|ue)r\\s+den\\s+zugang|als\\s+zugang|zugang\\s+(?:einer\\s+erkl(?:ä|ae)rung|von\\s+erkl(?:ä|ae)rungen))[^!?;]{0,60}?gen(?:ü|ue)gt\\s+die\\s+absendung", "i"),
    new RegExp("(?:kunde|empf(?:ä|ae)nger)[^!?;]{0,40}?tr(?:ä|ae)gt\\s+das\\s+risiko\\s+der\\s+nichtkenntnisnahme", "i"),
  ],
  force_majeure_asymmetry: [
    new RegExp("h(?:ö|oe)here[rn]?\\s+gewalt[^!?;]{0,120}?(?:befreit|entbindet|entbunden|befreien)[^!?;]{0,120}?(?:w(?:ä|ae)hrend|jedoch|dennoch|gleichwohl|unver(?:ä|ae)ndert|unber(?:ü|ue)hrt|ungek(?:ü|ue)rzt)[^!?;]{0,120}?(?:zahlungspflicht|vorauszahlungspflicht|pachtzins|kaufpreisraten|verg(?:ü|ue)tungspflicht|entgelt|zahlung|zu\\s+leisten|zu\\s+entrichten)", "i"),
    new RegExp("(?:erf(?:ü|ue)llungspflichten|leistungspflichten|pflichten|lieferpflichten)[^!?;]{0,60}?(?:entfallen|entf(?:ä|ae)llt|ruhen|werden\\s+ausgesetzt)[^!?;]{0,80}?(?:ereignissen?\\s+|f(?:ä|ae)llen?\\s+)?h(?:ö|oe)herer\\s+gewalt[^!?;]{0,80}?(?:zahlungspflicht|vorauszahlungspflicht|verg(?:ü|ue)tungspflicht|zahlungen?)[^!?;]{0,60}?(?:besteht|bleibt|sind|ist|werden)[^!?;]{0,40}?(?:unver(?:ä|ae)ndert|unber(?:ü|ue)hrt|ungek(?:ü|ue)rzt|fort|dennoch|weiter)", "i"),
    new RegExp("(?:überschwemmung|naturereignis|naturkatastrophe|tierseuche|epidemie|pandemie|streik|krieg)[^!?;]{0,80}?(?:befreit|entbunden|freigestellt|entlastet)[^!?;]{0,90}?(?:w(?:ä|ae)hrend|jedoch|dennoch|gleichwohl|unver(?:ä|ae)ndert|unber(?:ü|ue)hrt|ungek(?:ü|ue)rzt)[^!?;]{0,120}?(?:pachtzins|miete|zahlungspflicht|verg(?:ü|ue)tung|entgelt|kaufpreis\\w*|raten?)[^!?;]{0,60}?(?:zu\\s+entrichten|zu\\s+zahlen|zu\\s+leisten|besteht|bleibt|geschuldet)", "i"),
    new RegExp("h(?:ö|oe)here\\w?\\s+gewalt[^!?;]{0,130}?(?:entbind\\w+|entf(?:ä|ae)llt|befreit|freigestellt)[^!?;]{0,80}?(?:auftragnehmer|anbieter|dienstleister|veranstalter)", "i"),
    new RegExp("(?:ereignisse|umst(?:ä|ae)nde|vorg(?:ä|ae)nge)\\s+au(?:ß|ss)erhalb\\s+des\\s+(?:einfluss|verantwortungs|risiko|gefahren)bereichs\\s+des\\s+(?:anbieters|auftragnehmers|dienstleisters)[^!?;]{0,80}?verl(?:ä|ae)ngern[^!?;]{0,40}?(?:dessen\\s+)?(?:leistungs)?fristen", "i"),
    new RegExp("(?:zahlungspflichten|zahlungsverpflichtungen|verg(?:ü|ue)tungspflichten?)\\s+des\\s+(?:kunden|auftraggebers|bestellers)[^!?;]{0,60}?(?:laufen|bleiben|bestehen)[^!?;]{0,40}?unver(?:ä|ae)ndert", "i"),
  ],
  insolvency_termination: [
    new RegExp("(?:antrag\\s+auf\\s+)?insolvenz[^!?;]{0,60}?(?:erlischt|endet|beendet|entf(?:ä|ae)llt)[^!?;]{0,50}?(?:der\\s+vertrag|das\\s+vertragsverh(?:ä|ae)ltnis|automatisch|ohne\\s+weiteres)", "i"),
    new RegExp("stellt\\s+der\\s+(?:kunde|auftraggeber|besteller)[^!?;]{0,80}?antrag\\s+auf\\s+er(?:ö|oe)ffnung\\s+eines\\s+(?:verfahrens|insolvenzverfahrens)[^!?;]{0,120}?darf\\s+der\\s+(?:anbieter|auftragnehmer|dienstleister)[^!?;]{0,80}?(?:einstellen|beenden|k(?:ü|ue)ndigen)", "i"),
    new RegExp("antrag\\s+auf\\s+er(?:ö|oe)ffnung\\s+eines\\s+(?:verfahrens|insolvenzverfahrens)[^!?;]{0,140}?(?:sofort|jederzeit|fristlos|ohne\\s+weiteres)[^!?;]{0,60}?(?:einstellen|beenden|k(?:ü|ue)ndigen)", "i"),
  ],
  international_data_processing: [
    new RegExp("(?:daten|informationen)[^!?;]{0,80}?au(?:ß|ss)erhalb\\s+der\\s+europ(?:ä|ae)ischen\\s+union[^!?;]{0,80}?(?:(?:ü|ue)bermittelt|gespeichert|verarbeitet|(?:ü|ue)bertragen|gehostet)", "i"),
    new RegExp("(?:daten|informationen)[^!?;]{0,80}?(?:auf|in)\\s+(?:servern?\\s+in\\s+einem\\s+drittland|servern?\\s+au(?:ß|ss)erhalb|einem\\s+drittland|ein\\s+drittland|drittl(?:ä|ae)ndern)[^!?;]{0,60}?(?:gespeichert|verarbeitet|gehostet|(?:ü|ue)bermittelt)", "i"),
  ],
  jurisdiction: [
    new RegExp("ausschlie(?:ß|ss)liche\\s+(?:zust(?:ä|ae)ndigkeit|gerichtsbarkeit|gerichtsstand)[^!?;]{0,60}?(?:liegt\\s+bei|beim|bei\\s+dem|obliegt|ist\\s+bei)[^!?;]{0,60}?(?:handelsgericht|gericht|gerichtshof|schiedsgericht|kammer)", "i"),
  ],
  liability: [
    new RegExp("(?:haftung|schadensersatz|ersatzpflicht)[^!?;]{0,100}?auf\\s+(?:(?:eine?|zwei|drei|vier|fünf|sechs|sieben|acht|neun|zehn)\\w*\\s+)?monatsmieten?[^!?;]{0,40}?(?:begrenzt|gedeckelt|beschr(?:ä|ae)nkt|limitiert)", "i"),
    new RegExp("(?:haftung|schadensersatz|ersatzpflicht)[^!?;]{0,100}?auf\\s+(?:die\\s+h(?:ö|oe)he\\s+(?:des|der)\\s+)?(?:(?:zehn|zwanzig|fünfzig|hundert|\\d{1,3})\\s*(?:%|prozent)|architektenhonorar\\w*|honorar\\w*|kaufpreis\\w*|\\d[\\d.,]*\\s*(?:EUR|Euro))[^!?;]{0,60}?(?:begrenzt|gedeckelt|beschr(?:ä|ae)nkt|limitiert)", "i"),
    new RegExp("weitergehende\\s+anspr(?:ü|ue)che[^!?;]{0,100}?(?:mit\\s+der\\s+(?:verbesserung|nachbesserung|nacherf(?:ü|ue)llung|mangelbeseitigung)|durch\\s+die\\s+(?:verbesserung|nachbesserung))[^!?;]{0,60}?abgegolten", "i"),
    new RegExp("(?:haftung|einstandspflicht|ersatzpflicht)[^!?;]{0,90}?(?:ist|wird|bleibt)[^!?;]{0,40}?(?:auf|bis\\s+(?:zur|zu))[^!?;]{0,40}?(?:eine?[mn]?\\s+monatsmiete\\w*|(?:zwei|drei|vier|f(?:ü|ue)nf|sechs|zehn|zwanzig|\\d{1,3})\\s+monatsmieten|monatspauschale\\w*|monatsverg(?:ü|ue)tung\\w*|monatsentgelt\\w*|jahresverg(?:ü|ue)tung\\w*|h(?:ö|oe)he\\s+des\\s+\\w*honorars?|(?:zehn|zwanzig|\\d{1,3})\\s*(?:%|prozent)\\s+des\\s+kaufpreises)[^!?;]{0,40}?(?:begrenzt|beschr(?:ä|ae)nkt|gedeckelt|limitiert)", "i"),
    new RegExp("(?:haftung|schadensersatz|anspr(?:ü|ue)che)[^!?;]{0,80}?(?:ist|sind|werden|wird)[^!?;]{0,25}?auf\\s+(?:h(?:ö|oe)chstens\\s+|maximal\\s+)?\\d[\\d.,]*\\s*(?:EUR|Euro|CHF)[^!?;]{0,20}?(?:begrenzt|beschr(?:ä|ae)nkt|gedeckelt)", "i"),
    new RegExp("(?:weitergehende|s(?:ä|ae)mtliche|alle)\\s+anspr(?:ü|ue)che[^!?;]{0,80}?(?:sind|werden|ist)[^!?;]{0,60}?(?:abgegolten|abgefunden|erledigt)", "i"),
  ],
  maintenance_conditional_shutdown: [
    new RegExp("mangels[^!?;]{0,60}?(?:abgeschlossen\\w*\\s+)?wartungs(?:vertrag|vertrags|vereinbarung)\\w*[^!?;]{0,90}?(?:abgeschaltet|abgeschalten|stillgelegt|au(?:ß|ss)er\\s+betrieb|gesperrt|eingestellt|nicht\\s+betrieben)", "i"),
    new RegExp("(?:mangels|ohne)\\s+(?:abgeschlossenen\\s+|g(?:ü|ue)ltigen\\s+|bestehenden\\s+)?wartungs(?:vertrag|vertrags|vereinbarung)\\w*[^!?;]{0,80}?(?:wird|werden|darf|kann|ist|sind)[^!?;]{0,50}?(?:stillgelegt|abgeschaltet|au(?:ß|ss)er\\s+betrieb|gesperrt|eingestellt|unterbrochen)", "i"),
    new RegExp("(?:wartungsarbeiten|wartung|instandhaltung)[^!?;]{0,80}?nur[^!?;]{0,40}?(?:ausgef(?:ü|ue)hrt|erbracht|durchgef(?:ü|ue)hrt)[^!?;]{0,80}?solange[^!?;]{0,60}?(?:abo|paket|wartungsvertrag|servicepaket|mitgliedschaft)[^!?;]{0,60}?(?:abgeschlossen|aktiv|gebucht|vorhanden|g(?:ü|ue)ltig)", "i"),
    new RegExp("(?:wartungsarbeiten|wartung|instandhaltung|serviceleistungen)[^!?;]{0,100}?nur\\s+(?:dann\\s+)?(?:erbracht|ausgef(?:ü|ue)hrt|durchgef(?:ü|ue)hrt|geleistet)[^!?;]{0,60}?(?:wenn|solange|sofern)[^!?;]{0,60}?(?:premium|business|enterprise|erweitertes?)\\s*-?\\s*(?:abo|paket|support)", "i"),
  ],
  mandatory_expert_determination: [
    new RegExp("(?:sachverst(?:ä|ae)ndigen(?:gutachten|verfahren)|gutachterliche\\w*\\s+verfahren)[\\s\\S]{0,220}?kosten[^!?;]{0,60}?(?:besteller|kunde|auftraggeber|mieter)[^!?;]{0,60}?(?:vorzustrecken|vorauszuzahlen)|(?:sachverst(?:ä|ae)ndigen(?:gutachten|verfahren)|gutachterliche\\w*\\s+verfahren)[\\s\\S]{0,260}?(?:gerichtliche\\w*\\s+rechtsweg|rechtsweg)[\\s\\S]{0,80}?(?:erst\\s+nach|erst\\s+wenn|nach\\s+abschluss)", "i"),
    new RegExp("verfahrenskosten[^!?;]{0,60}?(?:kunde|besteller|auftraggeber|antragsteller)[^!?;]{0,40}?(?:vorzustrecken|vorauszuzahlen|zu\\s+tragen)", "i"),
    new RegExp("vom\\s+(?:anbieter|auftragnehmer|dienstleister|verk(?:ä|ae)ufer)\\s+(?:benannter|bestellter|ausgew(?:ä|ae)hlter)[^!?;]{0,40}?(?:gutachter|sachverst(?:ä|ae)ndiger|schiedsgutachter)", "i"),
    new RegExp("(?:gutachter|sachverst(?:ä|ae)ndiger|schiedsgutachter)[^!?;]{0,50}?abschlie(?:ß|ss)end", "i"),
  ],
  marketing_reference: [
    new RegExp("(?:als\\s+referenz(?:kunden?)?|zu\\s+referenzzwecken)[^!?;]{0,90}?ohne\\s+(?:dass\\s+es\\s+)?(?:einer|der)\\s+(?:gesonderten\\s+|vorherigen\\s+|ausdr(?:ü|ue)cklichen\\s+)?zustimmung[^!?;]{0,40}?(?:bedarf|bed(?:ü|ue)rfe)", "i"),
    new RegExp("(?:darf|kann|d(?:ü|ue)rfen|k(?:ö|oe)nnen)[^!?;]{0,60}?(?:den|die|das)\\s+(?:kunden|k(?:ä|ae)ufer|mieter|auftraggeber|besteller|erwerber|p(?:ä|ae)chter)\\w*[^!?;]{0,80}?als\\s+referenzkunden?\\s+(?:f(?:ü|ue)hren|nennen|benennen)", "i"),
    new RegExp("(?:f(?:ü|ue)hrt|nennt|bezeichnet|verwendet|nutzt|erw(?:ä|ae)hnt|darf)[^!?;]{0,70}?(?:den\\s+|die\\s+)?(?:auftraggeber|auftragnehmer|kunden|sponsor|lizenznehmer|lizenzgeber|partner|verein)[^!?;]{0,80}?(?:als\\s+referenz\\w*|als\\s+kunden|in\\s+(?:angeboten|fallstudien|case\\s*studies|pressemitteilungen|marketingunterlagen|werbetr(?:ä|ae)gern|werbung|kundenlisten|prospekten))", "i"),
    new RegExp("(?:firmenname|bildmarke|marke|marken|logo)\\b[^!?;]{0,70}?(?:in|auf)[^!?;]{0,25}?(?:werbung|werbetr(?:ä|ae)gern|marketingunterlagen|pressemitteilungen|angeboten|fallstudien|case\\s*studies|website|kundenliste|prospekten)", "i"),
  ],
  non_compete: [
    new RegExp("(?:wird|werden|verpflichtet\\s+sich|verpflichtet)[^!?;]{0,80}?f(?:ü|ue)r\\s+(?:\\d{1,2}|zwei|drei|vier|fünf|sechs|zehn)\\s+(?:jahre?|monate?)[^!?;]{0,80}?keine?\\w*\\s+[^!?;]{0,60}?(?:betreuen|betreiben|verkaufen|anbieten|t(?:ä|ae)tig\\s+werden|zu\\s+betreiben)", "i"),
    new RegExp("(?:betreibt|erzeugt|h(?:ä|ae)lt|unterh(?:ä|ae)lt|verkauft)[^!?;]{0,60}?f(?:ü|ue)r\\s+die\\s+(?:laufzeit|vertragsdauer|dauer\\s+des\\s+vertrags)[^!?;]{0,60}?keine?\\w*\\s+(?:eigene|weitere|andere)\\w*", "i"),
    new RegExp("(?:verkauft|betreibt|f(?:ü|ue)hrt)[^!?;]{0,60}?(?:ausschlie(?:ß|ss)lich|nur)\\s+(?:textilien|marken\\w*|produkte\\s+des\\s+herstellers|sortiment\\w*)", "i"),
    new RegExp("nach\\s+(?:dem\\s+ende|beendigung|vertragsende|auslaufen|ablauf)[^!?;]{0,60}?(?:bleibt|ist|wird|sind|werden)[^!?;]{0,60}?(?:unt(?:ä|ae)tig|nicht\\s+(?:t(?:ä|ae)tig|beratend|werblich|vermittelnd|konkurrierend)|nicht\\s+mehr\\s+t(?:ä|ae)tig)", "i"),
  ],
  non_solicitation: [
    new RegExp("(?:stellt|stellen|wird|werden|darf|d(?:ü|ue)rfen)[^!?;]{0,70}?keine\\s+(?:ehemaligen|fr(?:ü|ue)heren|aktuellen)?\\s*(?:mitarbeiter|besch(?:ä|ae)ftigte)[^!?;]{0,40}?ein\\b", "i"),
  ],
  price_escalation: [
    new RegExp("(?:(?:beitr(?:ä|ae)ge|zins|preis|miete|entgelt|kosten|verg(?:ü|ue)tung)\\w*[^!?;]{0,70}?(?:erh(?:ö|oe)h(?:t|en)\\s+sich|steigt|steigen)|(?:erh(?:ö|oe)h(?:t|en)\\s+sich|steigt|steigen)[^!?;]{0,70}?(?:miete|entgelt|preis|beitr(?:ä|ae)ge|zins|kosten|verg(?:ü|ue)tung)\\w*)[^!?;]{0,70}?um\\s+(?:bis\\s+zu\\s+)?(?:ein|zwei|drei|vier|fünf|sechs|sieben|acht|neun|zehn|elf|zw(?:ö|oe)lf|\\d{1,2}(?:[.,]\\d+)?)\\s*(?:%|prozent)", "i"),
    new RegExp("(?:miete|entgelt|preis|beitrag|zins|kosten|verg(?:ü|ue)tung)\\w*[^!?;:\\n]{0,80}?(?:wird|werden)[^!?;:\\n]{0,80}?um\\s+(?:bis\\s+zu\\s+)?(?:\\d{1,2}(?:[.,]\\d+)?|zwei|drei|vier|fünf|sechs|sieben|acht|neun|zehn|elf|zw(?:ö|oe)lf)\\s*(?:%|prozent)[^!?;]{0,60}?(?:angehoben|erh(?:ö|oe)ht|an(?:zu)?heben)", "i"),
    new RegExp("beh(?:ä|ae)lt\\s+sich[^!?;]{0,60}?vor[^!?;]{0,90}?um\\s+bis\\s+zu\\s+(?:\\d{1,2}(?:[.,]\\d+)?|zwei|drei|vier|fünf|sechs|sieben|acht|neun|zehn|elf|zw(?:ö|oe)lf)[^!?;]{0,60}?(?:zu\\s+erh(?:ö|oe)hen|anzuheben|anzupassen)", "i"),
    new RegExp("(?:kosten|preis)steigerungen[^!?;]{0,90}?(?:vollumf(?:ä|ae)nglich|vollst(?:ä|ae)ndig|ungek(?:ü|ue)rzt)[^!?;]{0,90}?weitergegeben", "i"),
    new RegExp("(?:entgelt\\w*|verg(?:ü|ue)tung\\w*|pauschale\\w*|miete\\b|raummiete|geb(?:ü|ue)hr\\w*|honorar\\w*|preis\\w*|monatspauschale)[^!?;]{0,60}?(?:steigt|steigen|erh(?:ö|oe)ht\\s+sich|erh(?:ö|oe)hen\\s+sich|wird\\s+erh(?:ö|oe)ht|werden\\s+erh(?:ö|oe)ht)[^!?;]{0,70}?(?:um\\s+(?:\\d|[a-zäöüß]{3,20})|j(?:ä|ae)hrlich|kalenderjahr|prozent)", "i"),
    new RegExp("sonderk(?:ü|ue)ndigungsrecht[^!?;]{0,30}?(?:besteht\\s+nicht|ist\\s+ausgeschlossen|wird\\s+nicht\\s+gew(?:ä|ae)hrt|ist\\s+nicht\\s+vorgesehen)", "i"),
  ],
  service_credit_forfeiture: [
    new RegExp("(?:vers(?:ä|ae)umte?\\w*|fehlende?\\w*|unterlassene?\\w*)[^!?;]{0,60}?(?:sicherheitsupdates?|kritische?\\s+(?:updates?|patches?|sicherheitsupdates?))[^!?;]{0,60}?(?:entf(?:ä|ae)llt|verf(?:ä|ae)llt)[^!?;]{0,40}?(?:die\\s+|der\\s+)?(?:gutschrift|service\\s?credits?|verg(?:ü|ue)tung|anspruch|ersatzlos)", "i"),
    new RegExp("(?:gutschrift\\w*|service[\\s-]?credits?|anspr(?:ü|ue)che)[^!?;]{0,120}?(?:innerhalb|binnen)\\s+(?:von\\s+)?(?:\\d+|ein(?:er|em)?|zwei|drei|vier|f(?:ü|ue)nf|sechs|sieben|acht|zehn|vierzehn|drei(?:ß|ss)ig)\\s*(?:werktagen|kalendertagen|tagen|wochen|monaten)[^!?;]{0,80}?(?:geltend\\s+zu\\s+machen|geltend\\s+macht|anzumelden|mitzuteilen|zu\\s+beantragen|beansprucht)", "i"),
    new RegExp("(?:gutschrift\\w*|service[\\s-]?credits?)[^!?;]{0,60}?(?:verfallen|entfallen|erl(?:ö|oe)schen)", "i"),
  ],
  service_suspension: [
    new RegExp("(?:verp(?:ä|ae)chter|vermieter\\w*|auftragnehmer\\w*|anbieter\\w*|dienstleister\\w*|betreiber\\w*|unternehmer\\w*)[^!?;]{0,60}?(?:darf|kann|ist\\s+berechtigt|sind\\s+berechtigt)[^!?;]{0,60}?(?:die\\s+|den\\s+|der\\s+)?(?:nutzung|zufahrt|einfahrt|baustellenzufahrt|versorgung|belieferung|leistung\\w*)[^!?;]{0,60}?ohne\\s+(?:vorherige\\s+|weitere\\s+)?(?:ank(?:ü|ue)ndigung|vorank(?:ü|ue)ndigung|abmahnung|vorwarnung)[^!?;]{0,60}?(?:einstellen|sperren|unterbrechen|aussetzen|blockieren|entziehen|verweigern)", "i"),
    new RegExp("(?:sperrt|sperren|unterbricht|unterbrechen|stellt|stellen|setzt|setzen|stoppt|stoppen)[^!?;]{0,60}?(?:den\\s+|die\\s+|das\\s+)?(?:zugang|betreuung|leistung|plakatierung|lieferung|service|belieferung)[^!?;]{0,60}?(?:unverz(?:ü|ue)glich|ohne\\s+(?:vorank(?:ü|ue)ndigung|abmahnung)|fristlos|sofort|jederzeit|ohne\\s+grund)", "i"),
    new RegExp("(?:zugang|betreuung|leistung|plakatierung|lieferung|service|belieferung)[^!?;]{0,60}?(?:ohne\\s+(?:vorank(?:ü|ue)ndigung|abmahnung)|fristlos|sofort)[^!?;]{0,40}?(?:sperren|unterbrechen|einstellen|aussetzen|stoppen)", "i"),
  ],
  setoff_restriction: [
    new RegExp("(?:kann|k(?:ö|oe)nnen|darf|d(?:ü|ue)rfen)[^!?;]{0,70}?mit\\s+(?:gegenforderungen|gegenanspr(?:ü|ue)chen|forderungen)[^!?;]{0,70}?nur\\s+(?:nach|mit|gegen|im\\s+rahmen)\\s+[^!?;]{0,60}?aufrechnen", "i"),
    new RegExp("(?:aufrechnung|verrechnung|einbehalt\\w*|zur(?:ü|ue)ckbehaltung\\w*|gegenforderung\\w*|gegenanspruch|gegenanspr(?:ü|ue)che)[^!?;]{0,80}?(?:bedarf\\s+der|nur\\s+mit|ist\\s+nicht\\s+m(?:ö|oe)glich|sind\\s+nicht\\s+m(?:ö|oe)glich|ist\\s+ausgeschlossen|sind\\s+ausgeschlossen|bleiben[^!?;]{0,40}?(?:unber(?:ü|ue)cksichtigt|au(?:ß|ss)er\\s+betracht)|kein\\s+zur(?:ü|ue)ckbehaltungsrecht|begr(?:ü|ue)nden\\s+kein|ist\\s+kein\\s+recht)", "i"),
    new RegExp("(?:kein\\s+recht\\s+(?:auf|zu|zum)\\s+einbehalt|f(?:ü|ue)r\\s+einbehalte\\s+steht[^!?;]{0,40}?kein\\s+recht)", "i"),
    new RegExp("verzicht\\w*[^!?;]{0,60}?(?:auf\\s+)?(?:die\\s+)?(?:aufrechnung|verrechnung|einbehalt|zur(?:ü|ue)ckbehaltung)", "i"),
  ],
  statute_of_limitations: [
    new RegExp("anspr(?:ü|ue)che[^!?;]{0,60}?verj(?:ä|ae)hren[^!?;]{0,60}?(?:innerhalb\\s+von|binnen|nach|in)\\s+(?:(?<!\\d)(?:[1-9]|1[0-8]|einem|einer|zwei|drei|sechs|zw(?:ö|oe)lf))\\s+(?:jahr|monat|woche)\\w*", "i"),
    new RegExp("anspr(?:ü|ue)che[^!?;]{0,60}?verj(?:ä|ae)hren[^!?;]{0,20}?(?<!\\d)(?:[1-9]|1[0-8]|ein|eine|zwei|drei|sechs|zw(?:ö|oe)lf|achtzehn)\\s*(?:jahr|monat|woche)\\w*", "i"),
    new RegExp("(?:verj(?:ä|ae)hr\\w*|verwirk\\w*)[^!?;]{0,60}?(?<!\\d)(?:[1-9]|1[0-8]|ein|eine|einer|zwei|drei|sechs|zw(?:ö|oe)lf|achtzehn)\\s*monat\\w*", "i"),
    new RegExp("(?:verj(?:ä|ae)hr\\w*|verwirk\\w*)[^!?;]{0,60}?(?<!\\d)(?:ein|eine|einer)\\s*jahr\\w*", "i"),
  ],
  subcontractor_uncontrolled: [
    new RegExp("(?:darf|d(?:ü|ue)rfen|kann|k(?:ö|oe)nnen|setzt|setzen|beauftragt|beauftragen)[^!?;]{0,50}?ohne\\s+(?:vorherige\\s+|weitere\\s+)?(?:ank(?:ü|ue)ndigung|information|zustimmung)[^!?;]{0,60}?(?:nachunternehmer\\w*|unterauftragnehmer\\w*|subunternehmer\\w*|dienstleister\\w*|systempartner\\w*)", "i"),
    new RegExp("(?:nachunternehmer\\w*|unterauftragnehmer\\w*|subunternehmer\\w*|dienstleister\\w*|systempartner\\w*)[^!?;]{0,80}?ohne\\s+(?:vorherige\\s+|weitere\\s+)?(?:ank(?:ü|ue)ndigung|zustimmung|information)|(?:nachunternehmer\\w*|dienstleister\\w*)[^!?;]{0,60}?ohne\\s+(?:den\\s+)?(?:besteller|auftraggeber|kunden|eigent(?:ü|ue)mer)\\w*\\s+zu\\s+informieren", "i"),
    new RegExp("(?:beauftragung|einsatz|hinzuziehung|auswahl|(?:ü|ue)bertragung)\\s+(?:von\\s+)?(?:nachunternehmern?|unterauftragnehmern?|subunternehmern?|systempartnern?|dritten|verbundenen\\s+gesellschaften)[^!?;]{0,90}?(?:bedarf\\s+keiner?|ist\\s+nicht\\s+erforderlich|sind\\s+nicht\\s+erforderlich|erfolgt\\s+ohne)", "i"),
    new RegExp("(?:greift|greifen|bedient\\s+sich)[^!?;]{0,50}?(?:auf\\s+)?(?:verbundene\\w*\\s+(?:gesellschaften|unternehmen)|konzernunternehmen|konzerngesellschaften|verbundene\\s+unternehmen)", "i"),
    new RegExp("(?:darf|d(?:ü|ue)rfen|ist\\s+berechtigt|sind\\s+berechtigt|kann|k(?:ö|oe)nnen)[^!?;]{0,70}?(?:nachunternehmen|nachunternehmer|subunternehmer|medienpartner|partnerunternehmen|werbepl(?:ä|ae)tze|dritte)[^!?;]{0,60}?(?:einsetzen|weiterverkaufen|beauftragen|(?:ü|ue)bertragen|einbeziehen)", "i"),
    new RegExp("(?:setzt|setzen|beauftragt|beauftragen|greift)[^!?;]{0,60}?(?:nachunternehmen|nachunternehmer|subunternehmer|medienpartner|dritte)[^!?;]{0,50}?(?:ohne\\s+(?:vorherige\\s+)?(?:ank(?:ü|ue)ndigung|zustimmung|information)|einer\\s+zustimmung\\s+bedarf\\s+es\\s+nicht)", "i"),
  ],
  tax_indemnity_shift: [
    new RegExp("nachtr(?:ä|ae)glich\\w*[^!?;]{0,80}?(?:steuernachforderung\\w*|abgabenbelastung\\w*|belastung\\w*|steuer\\w*|abgabe\\w*)[^!?;]{0,80}?tr(?:ä|ae)gt\\s+(?:der|die|das)\\s+\\w+[^!?;]{0,40}?(?:vollumf(?:ä|ae)nglich|vollst(?:ä|ae)ndig|allein|zur\\s+g(?:ä|ae)nze)", "i"),
    new RegExp("stellt[^!?;]{0,80}?von\\s+(?:sämtlichen\\s+|allen\\s+)?(?:steuernachforderungen|steuerforderungen|abgabennachforderungen|steuerschulden|steuern\\s+und\\s+abgaben)[^!?;]{0,40}?frei", "i"),
    new RegExp("(?:k(?:ä|ae)ufer|mieter|p(?:ä|ae)chter|kunde|auftraggeber|besteller|erwerber)\\w*[^!?;]{0,60}?stellt[^!?;]{0,60}?(?:verk(?:ä|ae)ufer|vermiet|verp(?:ä|ae)chter|anbieter|auftragnehmer|dienstleister)\\w*[^!?;]{0,80}?von[^!?;]{0,40}?(?:steuern|abgaben)[^!?;]{0,40}?frei", "i"),
  ],
  third_party_indemnity: [
    new RegExp("(?:hält|halten)[^!?;]{0,80}?von\\s+(?:sämtlichen\\s+|allen\\s+)?anspr(?:ü|ue)chen\\s+dritter[^!?;]{0,80}?schadlos", "i"),
    new RegExp("(?:stellt|stellen)[^!?;]{0,80}?von\\s+(?:sämtlichen\\s+|allen\\s+)?anspr(?:ü|ue)chen\\s+dritter[^!?;]{0,60}?(?:unabh(?:ä|ae)ngig\\s+(?:davon,?\\s+ob|vom\\s+verschulden)|verschuldensunabh(?:ä|ae)ngig|vollumf(?:ä|ae)nglich)[^!?;]{0,80}?(?:frei|freizustellen|schadlos)", "i"),
    new RegExp("hält[^!?;]{0,60}?(?:für|von|wegen)[^!?;]{0,60}?(?:bußgeld\\w*|ansprüche\\w*|forderungen\\w*|schäden\\w*|belastungen\\w*|verbindlichkeiten\\w*|abgaben\\w*)[^!?;]{0,60}?schadlos", "i"),
    new RegExp("(?:^|\\s)(?:k(?:ä|ae)ufer|mieter|p(?:ä|ae)chter|kunde|auftraggeber|besteller|erwerber|werbegesellschaft|nutzer|betreiber)[^!?;]{0,40}?stellt[^!?;]{0,80}?von\\s+(?:sämtlichen\\s+|allen\\s+)?ansprüchen\\s+dritter[^!?;]{0,60}?frei", "i"),
  ],
  unilateral_change: [
    new RegExp("(?:vermieter|verp(?:ä|ae)chter|anbieter|auftragnehmer|dienstleister|verk(?:ä|ae)ufer|verwalter|betreiber)[^!?;]{0,70}?(?:darf|kann|ist\\s+berechtigt)[^!?;]{0,70}?(?:entgelte?|preise?|nebenkosten|kosten|bedingungen|leistungsbeschreibung|leistungsumfang|verg(?:ü|ue)tung|miete)[^!?;]{0,70}?(?:nach\\s+billigem\\s+ermessen|einseitig|jederzeit|ohne\\s+zustimmung)[^!?;]{0,50}?(?:an(?:zu)?gleichen|an(?:zu)?passen|zu\\s+ändern|zu\\s+erh(?:ö|oe)hen|festzusetzen|zu\\s+bestimmen)", "i"),
    new RegExp("(?:änderungen|anpassungen)[^!?;]{0,60}?(?:leistungsbeschreibung|leistungsumfang|bedingungen|entgelte|preise|nebenkosten)[^!?;]{0,60}?(?:werden\\s+mit\\s+der|mit\\s+der)[^!?;]{0,60}?(?:ver(?:ö|oe)ffentlichung|einstellung|bereitstellung|bekanntgabe)[^!?;]{0,60}?wirksam", "i"),
    new RegExp("(?:mehrstunden|mehraufw(?:ä|ae)nde|sonderstunden|zusatzstunden|mehrarbeit|mehrleistungen)[^!?;]{0,80}?(?:gelten|gilt|sind)[^!?;]{0,60}?als\\s+(?:genehmigt|freigegeben|akzeptiert|einverstanden|abgenommen|beauftragt|verbindlich\\s+vereinbart)", "i"),
    new RegExp("(?:einseitig\\w*|nach\\s+billigem\\s+ermessen)[^!?;]{0,80}?(?:(?:ä|ae)nder\\w*|angleich\\w+|anpass\\w+|einschr(?:ä|ae)nk\\w+)", "i"),
    new RegExp("(?:(?:ä|ae)nder\\w*|angleich\\w+|anpass\\w+|einschr(?:ä|ae)nk\\w+)[^!?;]{0,60}?(?:einseitig|nach\\s+billigem\\s+ermessen|ohne\\s+zustimmung)", "i"),
  ],
  unilateral_convenience_termination: [
    new RegExp("(?:nur|allein|ausschlie(?:ß|ss)lich|lediglich)\\s+(?:der|die|das)\\s+(?:vermieter\\w*|verp(?:ä|ae)chter\\w*|anbieter\\w*|auftragnehmer\\w*|dienstleister\\w*|verk(?:ä|ae)ufer\\w*|verwalter\\w*|bautr(?:ä|ae)ger\\w*|betreiber\\w*)[^!?;]{0,60}?berechtigt[^!?;]{0,40}?(?:zu\\s+k(?:ü|ue)ndigen|die\\s+ordentliche\\s+k(?:ü|ue)ndigung)", "i"),
    new RegExp("(?:ordentliche\\w*\\s+)?k(?:ü|ue)ndig(?:ung|ungsrecht)[^!?;]{0,80}?steht\\s+(?:ausschlie(?:ß|ss)lich|allein|nur|lediglich)[^!?;]{0,20}?(?:der|dem|die)\\s+(?:anbieter|auftragnehmer|dienstleister|vermiet|verp(?:ä|ae)cht|verk(?:ä|ae)uf|unternehmer|verwalter|bautr(?:ä|ae)ger|lizenzgeber|generalunternehmer|werbegesellschaft)\\w*", "i"),
  ],
  unreasonable_audit: [
    new RegExp("(?:pr(?:ü|ue)fung\\w*|audit\\w*|kontroll\\w*|einsicht\\w*|zutritt)[^!?;]{0,80}?(?:ohne\\s+(?:anlass|vorank(?:ü|ue)ndigung|terminabstimmung)|anlasslos|jederzeit)", "i"),
  ],
  unverbindliche_sla_falle: [
    new RegExp("bem(?:ü|ue)ht\\s+sich[^!?;]{0,80}?(?:verf(?:ü|ue)gbarkeit|verf(?:ü|ue)gungsquote|verf(?:ü|ue)gbarkeitsquote|quote|reaktionszeit|servicezeit|ziel(?:gr(?:ö|oe)(?:ß|ss)e)?|standards?)[^!?;]{0,80}?ohne\\s+(?:eine\\s+)?(?:zusage|garantie|rechtsanspruch|verbindliche\\s+zusage|verbindlichkeit)", "i"),
    new RegExp("(?:reaktions|wiederherstellungs|antwort|service|reparatur)[\\w-]*(?:\\s+und\\s+[\\w-]+)?zeiten[^!?;]{0,60}?(?:sind|stellen)[^!?;]{0,30}?unverbindliche", "i"),
    new RegExp("(?:reaktionszeit|antwortzeit|wiederherstellungszeit|verf(?:ü|ue)gbarkeit|servicelevel|kennzahlen)[^!?;]{0,80}?(?:unverbindlich|nicht\\s+verbindlich|blo(?:ß|ss)e\\s+(?:ziel|richt)werte|ohne\\s+rechtsanspruch)", "i"),
  ],
  vicarious_agents: [
    new RegExp("f(?:ü|ue)r\\s+(?:das\\s+verhalten|die\\s+handlungen|handlungen)[^!?;]{0,60}?(?:beauftragter\\s+dritter|dritter|unterlizenznehmer\\w*|erf(?:ü|ue)llungsgehilfen|nachunternehmer\\w*)[^!?;]{0,80}?wird\\s+keine\\s+(?:verantwortung|einstandspflicht|haftung)\\b", "i"),
    new RegExp("(?:verantwortung|einstandspflicht|haftung)[^!?;]{0,50}?f(?:ü|ue)r\\s+(?:handlungen|das\\s+verhalten)[^!?;]{0,60}?(?:beauftragter\\s+)?dritter[^!?;]{0,60}?(?:wird\\s+nicht|ist\\s+nicht|keine)[^!?;]{0,30}?(?:ü|ue)bernommen", "i"),
    new RegExp("(?:haftet|haften)\\s+(?:der\\s+(?:anbieter|auftragnehmer|dienstleister)\\s+)?nicht\\s+f(?:ü|ue)r\\s+handlungen\\s+(?:und\\s+unterlassungen\\s+)?von\\s+(?:nach|unter|sub)unternehmer", "i"),
  ],
  written_form_trap: [
    new RegExp("änderungen\\s+(?:des\\s+vertrags|dieses\\s+vertrags|der\\s+vereinbarung|wesentlicher\\s+vertragsbestandteile)[^!?;]{0,60}?bed(?:ü|ue)rfen[^!?;]{0,60}?(?:der\\s+)?(?:eigenh(?:ä|ae)ndigen\\s+unterzeichnung|notariellen\\s+beurkundung|unterzeichnung\\s+beider\\s+parteien|pers(?:ö|oe)nlichen\\s+unterzeichnung)", "i"),
    new RegExp("(?:nur\\s+g(?:ü|ue)ltig|nur\\s+wirksam|nur\\s+in\\s+schriftform)[^!?;]{0,60}?in\\s+(?:papierform|schriftform)[^!?;]{0,60}?(?:originalunterschrift|eigenh(?:ä|ae)ndig|handschriftlich)", "i"),
  ],
};
// <<< mined patterns
export const STATUTORY_CITATIONS = Object.freeze({
  auto_renewal: "§ 309 Nr. 9 lit. b BGB, § 307 Abs. 1 BGB",
  notice_period: "§ 309 Nr. 9 lit. c BGB, § 307 Abs. 1 BGB",
  liability: "§ 309 Nr. 7 lit. a BGB, § 309 Nr. 7 lit. b BGB, § 307 Abs. 2 Nr. 2 BGB",
  penalty: "§ 309 Nr. 6 BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB",
  jurisdiction: "§ 38 ZPO, § 307 Abs. 1 BGB",
  non_compete: "§ 307 Abs. 1 BGB, § 138 BGB, § 90a HGB",
  data_grant: "§ 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG",
  default_interest: "§ 288 Abs. 1, Abs. 2 BGB, § 309 Nr. 5 BGB",
  unilateral_change: "§ 308 Nr. 4 BGB, § 308 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB",
  setoff_restriction: "§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB",
  deemed_acceptance: "§ 308 Nr. 5 BGB, § 640 Abs. 2 BGB",
  statute_of_limitations: "§ 309 Nr. 8 lit. b ff BGB, § 202 Abs. 1 BGB, § 307 Abs. 1 S. 1 BGB",
  written_form_trap: "§ 309 Nr. 13 lit. b BGB, § 309 Nr. 13 lit. c BGB, § 305b BGB",
  burden_of_proof: "§ 309 Nr. 12 lit. a BGB, § 309 Nr. 12 lit. b BGB, § 307 Abs. 2 Nr. 1 BGB",
  dynamic_url_referral: "§ 305 Abs. 2 BGB, § 307 Abs. 1 S. 2 BGB (BGH III ZR 59/24)",
  vicarious_agents: "§ 278 BGB, § 309 Nr. 7 BGB, § 307 Abs. 2 Nr. 2 BGB",
  unreasonable_audit: "§ 307 Abs. 1 S. 1, S. 2 BGB",
  data_lockin: "§ 307 Abs. 1, Abs. 2 Nr. 2 BGB, Art. 23–31 VO (EU) 2023/2854 (Data Act), Art. 28 Abs. 3 lit. g DSGVO",
  third_party_indemnity: "§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 276 BGB",
  asymmetric_termination: "§ 314 Abs. 1 BGB, § 626 Abs. 1 BGB, § 307 Abs. 2 Nr. 1 BGB",
  assignment_restriction: "§ 308 Nr. 9 BGB, § 354a Abs. 1 HGB",
  force_majeure_asymmetry: "§ 326 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB",
  non_solicitation: "§ 307 Abs. 1 BGB, § 75f HGB, Art. 12 Abs. 1 GG",
  unilateral_convenience_termination: "§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 308 Nr. 3 BGB",
  excessive_survival: "§ 307 Abs. 1 S. 1, S. 2 BGB",
  price_escalation: "§ 309 Nr. 1 BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 1 S. 2 BGB",
  salvatorische_klausel_falle: "§ 306 Abs. 1, Abs. 2 BGB, § 307 Abs. 1 S. 2 BGB",
  extended_retention_of_title: "§ 307 Abs. 1 BGB, § 138 Abs. 1 BGB (BGH GSZ 1/97)",
  subcontractor_uncontrolled: "§ 307 Abs. 1 BGB, Art. 28 Abs. 2 DSGVO",
  audit_log_manipulation: "§ 309 Nr. 12 BGB, § 307 Abs. 1 BGB",
  service_suspension: "§ 320 Abs. 2 BGB, § 307 Abs. 1, Abs. 2 Nr. 1 BGB",
  insolvency_termination: "§ 119 InsO, § 103 InsO, § 307 Abs. 2 Nr. 1 BGB (BGH IX ZR 169/11, IX ZR 213/21)",
  tax_indemnity_shift: "§ 307 Abs. 1 S. 1, S. 2 BGB",
  asymmetric_confidentiality: "§ 307 Abs. 1 S. 1 BGB",
  as_is_software_disclaimer: "§ 309 Nr. 8 lit. b aa BGB, § 536d BGB, § 307 Abs. 2 Nr. 2 BGB",
  entire_agreement: "§ 305b BGB, § 307 Abs. 1 BGB, § 309 Nr. 12 lit. b BGB",
  marketing_reference: "§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, Art. 6 Abs. 1 lit. a DSGVO",
  feedback_ip_grab: "§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG",
  fictitious_receipt: "§ 308 Nr. 6 BGB, § 130 Abs. 1 S. 1 BGB",
  unverbindliche_sla_falle: "§ 307 Abs. 1 S. 2, Abs. 2 Nr. 2 BGB",
  agency_commission_exclusion: "§ 87 Abs. 2 HGB, § 307 Abs. 2 Nr. 1 BGB",
  agency_goodwill_waiver: "§ 89b Abs. 4 S. 1 HGB",
  excessive_payment_term: "§ 308 Nr. 1a BGB, § 308 Nr. 1b BGB, § 271a Abs. 1 BGB, § 271a Abs. 2 BGB, § 271a Abs. 3 BGB, § 307 Abs. 1 S. 1 BGB",
  international_data_processing: "Art. 44 DSGVO, Art. 46 DSGVO, Art. 28 Abs. 3 DSGVO, § 307 Abs. 1 S. 1 BGB",
  mandatory_expert_determination: "§ 307 Abs. 1 BGB, § 319 Abs. 1 BGB",
  service_credit_forfeiture: "§ 307 Abs. 1, Abs. 2 Nr. 2 BGB",
  early_termination_charge: "§ 309 Nr. 5 lit. a, b BGB, § 648 S. 2 BGB, § 307 Abs. 2 Nr. 1 BGB",
  maintenance_conditional_shutdown: "§ 307 Abs. 1, Abs. 2 Nr. 2 BGB",
  unilateral_instruction: "§ 315 Abs. 1, Abs. 2 BGB, § 307 Abs. 1 BGB",
  warranty_exclusion: "§ 309 Nr. 8 lit. b aa BGB, § 309 Nr. 8 lit. b bb BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 536d BGB",
  data_processing_deficit: "Art. 28 Abs. 2 DSGVO, Art. 28 Abs. 3 lit. a DSGVO, Art. 28 Abs. 3 lit. g DSGVO, Art. 44 DSGVO, § 307 Abs. 1 S. 1 BGB",
  contract_transfer_without_consent: "§ 309 Nr. 10 BGB, § 307 Abs. 1 BGB, § 415 BGB",
  handover_fee: "§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, §§ 667, 675 BGB",
  withdrawal_restriction: "§§ 355, 357, 361 BGB, § 307 Abs. 1 BGB",
  renovation_obligation: "§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 535 Abs. 2 BGB",
  third_party_use_ban: "§ 307 Abs. 1, Abs. 2 Nr. 2 BGB",
  waiver_fiction: "§ 307 Abs. 1 BGB, § 305c Abs. 1 BGB",
  abandoned_property_forfeiture: "§ 138 Abs. 1 BGB, § 307 Abs. 1 BGB, § 903 BGB",
  success_fee_without_causation: "§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 652 Abs. 1 BGB",
  price_parity: "Art. 101 AEUV, § 1 GWB, § 307 Abs. 1 BGB",
  exclusive_dealing: "§ 138 Abs. 1 BGB, § 307 Abs. 1 BGB, Art. 101 AEUV",
  landlord_lien: "§ 307 Abs. 1, Abs. 2 BGB, § 647 BGB, § 858 BGB",
  litigation_cost_shift: "§ 91 ZPO, § 307 Abs. 2 Nr. 1 BGB",
  employment_unwaivable_right: "§ 307 Abs. 1 BGB, § 14 TzBfG, § 3 EFZG, § 7 BUrlG, § 109 GewO",
  tenancy_deposit_repair: "§ 307 Abs. 1 BGB, § 535 Abs. 1, Abs. 2 BGB, § 551 BGB, § 556 BGB",
  tenancy_termination_imbalance: "§ 573 BGB, § 574 BGB, § 307 Abs. 1 BGB",
  tenancy_use_restriction: "§ 535 Abs. 1 S. 2 BGB, § 553 BGB, § 307 Abs. 1 BGB",
  rent_escalation_asymmetry: "§ 557a BGB, § 557b BGB, § 307 Abs. 1 BGB",
  rent_control_waiver: "§ 556d BGB, § 812 BGB, § 307 Abs. 1 BGB",
  modernization_consent_deficit: "§ 555b BGB, § 555d BGB, § 307 Abs. 1 BGB",
  holdover_compensation: "§ 546a BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 BGB",
  minimum_volume_commitment: "§ 307 Abs. 1 BGB, § 309 Nr. 5 BGB",
  cancellation_channel_restriction: "§ 312k BGB, § 309 Nr. 13 BGB, § 307 Abs. 1 BGB",
  tenancy_operating_cost_transparency: "§ 556 BGB, § 307 Abs. 1 BGB",
  commercial_agent_settlement_deficit: "§§ 87, 87a, 87c, 89b HGB, § 307 Abs. 1 BGB",
  franchise_system_dependency: "§ 307 Abs. 1 BGB, § 305c Abs. 1 BGB, Art. 101 AEUV",
  logistics_custody_deficit: "§§ 407 ff. HGB, §§ 416 ff. HGB, § 307 Abs. 1 BGB",
  consumer_credit_cost_transparency: "§§ 491, 492, 495, 499, 502 BGB, § 307 Abs. 1 BGB",
  travel_terms_imbalance: "§§ 651a, 651c, 651d, 651e, 651m BGB, § 307 Abs. 1 BGB",
  leasing_risk_allocation_deficit: "§ 307 Abs. 1 BGB, § 535 BGB, § 488 BGB",
  consumer_marketing_consent_deficit: "Art. 6 DSGVO, Art. 7 DSGVO, § 7 UWG, § 307 Abs. 1 BGB",
  consumer_ancillary_fee_deficit: "§ 307 Abs. 1 BGB, § 309 Nr. 5 BGB, § 312a BGB",
  consumer_ordering_deficit: "§ 312j BGB, §§ 355, 357 BGB, § 307 Abs. 1 BGB, PAngV",
  arbitration_access_barrier: "§ 307 Abs. 1 BGB, § 1031 ZPO, Art. 6 Abs. 1 EMRK",
  employment_severance_settlement_deficit: "§ 307 Abs. 1 BGB, § 4 KSchG, § 17 KSchG, § 779 BGB",
  employment_variable_pay_clawback_deficit: "§ 307 Abs. 1 BGB, § 611a BGB, § 812 BGB",
  employment_working_time_flexibility_deficit: "§ 307 Abs. 1 BGB, § 12 TzBfG, § 3 ArbZG",
  employment_fixed_term_deficit: "§ 307 Abs. 1 BGB, § 14 TzBfG, § 16 TzBfG",
  corporate_shareholder_exit_deficit: "§ 307 Abs. 1 BGB, § 738 BGB, § 34 GmbHG",
  corporate_shareholder_governance_deficit: "§ 307 Abs. 1 BGB, § 47 GmbHG, § 53 GmbHG, § 242 BGB",
  consumer_price_renewal_asymmetry: "§ 307 Abs. 1 BGB, § 41 EnWG, § 309 Nr. 9 BGB",
  consumer_stored_value_forfeiture_deficit: "§ 307 Abs. 1 BGB, § 812 BGB",
  commercial_agent_commission_territory_deficit: "§§ 87, 87a, 89b HGB, § 307 Abs. 1 BGB",
  construction_acceptance_defect_deficit: "§ 307 Abs. 1 BGB, § 634 BGB, § 637 BGB, § 640 BGB",
  construction_payment_security_deficit: "§ 307 Abs. 1 BGB, § 632a BGB, § 648a BGB",
  consumer_withdrawal_scope_deficit: "§ 307 Abs. 1 BGB, § 355 BGB, § 312k BGB",
  delivery_risk_allocation_deficit: "§ 307 Abs. 1 BGB, § 446 BGB, § 447 BGB, § 377 HGB",
  consumer_post_term_lock_in_deficit: "§ 307 Abs. 1 BGB, § 309 Nr. 5 BGB, § 312k BGB",
  share_transfer_control_deficit: "§ 307 Abs. 1 BGB, § 15 GmbHG, § 34 GmbHG, § 138 BGB",
  distribution_restriction_deficit: "§ 307 Abs. 1 BGB, Art. 101 AEUV, § 1 GWB",
});

// These five families describe a multi-sentence commercial bargain; evaluate
// them over a bounded sentence window so a semicolon does not hide the result.
const WINDOW_COLLECT_TYPES = new Set([
  "commercial_agent_settlement_deficit",
  "franchise_system_dependency",
  "logistics_custody_deficit",
  "consumer_credit_cost_transparency",
  "travel_terms_imbalance",
  "leasing_risk_allocation_deficit",
  "consumer_marketing_consent_deficit",
  "consumer_ancillary_fee_deficit",
  "employment_severance_settlement_deficit",
  "employment_variable_pay_clawback_deficit",
  "employment_working_time_flexibility_deficit",
  "employment_fixed_term_deficit",
  "corporate_shareholder_exit_deficit",
  "corporate_shareholder_governance_deficit",
]);

const PARAGRAPH_WINDOW_TYPES = new Set([
  "consumer_price_renewal_asymmetry",
  "consumer_stored_value_forfeiture_deficit",
  "commercial_agent_commission_territory_deficit",
  "construction_acceptance_defect_deficit",
  "construction_payment_security_deficit",
  "consumer_withdrawal_scope_deficit",
  "delivery_risk_allocation_deficit",
  "consumer_post_term_lock_in_deficit",
  "share_transfer_control_deficit",
  "distribution_restriction_deficit",
  "performance_withholding_deficit",
  "software_escrow_deficit",
  "construction_variation_authority_deficit",
  "corporate_shareholder_burden_deficit",
  "post_termination_customer_restriction_deficit",
  "consumer_ancillary_fee_deficit",
  "transaction_warranty_limitation_deficit",
  "transaction_price_determination_deficit",
  "post_termination_data_return_deficit",
  "green_claim_substantiation_deficit",
  "unilateral_code_of_conduct_deficit",
  "energy_supply_terms_deficit",
  "insurance_coverage_forfeiture",
  "staffing_terms_deficit",
  "medical_care_terms_deficit",
  "bauspar_terms_deficit",
  "insolvency_plan_deficit",
  "construction_terms_deficit",
  "transaction_protection_deficit",
  "corporate_governance_deficit",
  "software_license_terms_deficit",
  "commercial_unilateral_privilege_deficit",
  "commercial_commission_and_agency_deficit",
  "leasing_risk_deficit",
  "tenancy_use_restriction_deficit",
  "agb_control_evasion",
  "language_control_deficit",
  "consumer_terms_transparency_deficit",
  "employment_unwaivable_right",
  "penalty",
]);
// Tier 8: general supplements for doctrines whose catalogue wording uses a
// different but equally objective formulation than the base patterns.
const TIER8_SUPPLEMENTS = {
  consumer_credit_cost_transparency: [
    /(?:Angaben|Hinweise)[^\n]{0,180}?(?:effektiv(?:e|er|en)? Jahreszins|Vermittlungskosten|vorzeitige[nr]? R\u00fcckzahlung)[^\n]{0,220}?(?:fehlt|fehlen|nicht enth\u00e4lt|nicht ausgewiesen)/i,
    /Vermittlungsprovision[^\n]{0,240}?(?:zugeschlagen|Darlehenssumme)[^\n]{0,220}?(?:nicht kenntlich|nicht ausgewiesen|versteckt)/i,
    /Sollzins[^\n]{0,240}?(?:erh\u00f6ht|angehoben|angepasst)[^\n]{0,240}?(?:nicht gesondert mitgeteilt|nicht mitgeteilt|ohne Mitteilung)/i,
    /(?:Widerrufsbelehrung|Erkl\u00e4rung)[^\n]{0,240}?Widerruf[^\n]{0,200}?(?:keine Frist|ohne Frist)[^\n]{0,260}?(?:Hinweise|Rechtsfolgen)[^\n]{0,100}?fehlen/i,
    /Vorf\u00e4lligkeitsentsch\u00e4digung[^\n]{0,240}?(?:Berechnung)[^\n]{0,200}?(?:nicht offengelegt|nicht erl\u00e4utert|ersparte Sollzinsen[^\n]{0,100}?nicht angerechnet)/i,
    /Verzugsgeb\u00fchr[^\n]{0,220}?zus\u00e4tzlich[^\n]{0,160}?Verzugszins/i,
    /zus\u00e4tzlich[^\n]{0,120}?Verzugszins[^\n]{0,160}?Verzugsgeb\u00fchr/i,
    /Restschuldversicherung[^\n]{0,240}?Voraussetzung[^\n]{0,220}?Kreditvergabe[^\n]{0,180}?(?:anderweitig|nicht anerkannt)/i,
    /vorzeitige[rn]? Rückzahlung[^\n]{0,220}?Entschädigung[^\n]{0,260}?Berechnung[^\n]{0,160}?nicht offengelegt/i,
    /Angaben[^\n]{0,220}?(?:effektiv(?:e|er|en)? Jahreszins|Vermittlungskosten)[^\n]{0,260}?enthält[^\n]{0,60}?nicht/i,
    /(?:Widerrufsbelehrung|Erklärung)[^\n]{0,140}?Widerruf[^\n]{0,400}?Hinweise[^\n]{0,180}?fehlen/i,
  ],
  commercial_agent_settlement_deficit: [
    /Vermittelte Gesch\u00e4fte[^\n]{0,240}?abgerechnet[^\n]{0,240}?Zahlung[^\n]{0,220}?erlischt[^\n]{0,160}?Provisionsanspruch/i,
    /(?:B\u00fccher|Belege|Provisionsabrechnungen)[^\n]{0,240}?nur[^\n]{0,160}?Gesch\u00e4ftsr\u00e4umen[^\n]{0,240}?(?:Abschriften|Beauftragten)[^\n]{0,180}?untersagt/i,
    /Delkredere[^\n]{0,240}?Risiko[^\n]{0,220}?(?:keine|ohne)[^\n]{0,160}?(?:Inkassoprovision|Ausgleich)[^\n]{0,140}?nicht gew\u00e4hrt/i,
    /(?:Kunden-|Interessenten-|Besuchsdaten)[^\n]{0,240}?(?:Gegenleistung|Verg\u00fctung)[^\n]{0,200}?nicht geschuldet/i,
    /(?:Lagerverk\u00e4ufe|Zentrallager)[^\n]{0,240}?keine Provision[^\n]{0,220}?(?:geworben|betreut)/i,
    /(?:Gesch\u00e4ft)[^\n]{0,200}?(?:aufgehoben|storniert|ge\u00e4ndert)[^\n]{0,220}?Provision[^\n]{0,220}?Ermessen[^\n]{0,160}?entscheidet/i,
    /Sammelabrechnung[^\n]{0,240}?(?:j\u00e4hrlich|einmal)[^\n]{0,220}?(?:kein Anspruch|Einzelausk\u00fcnfte)[^\n]{0,160}?nicht/i,
    /Delkredere[^\n]{0,240}?(?:Delkredereprovision|Provisionsanspruch)[^\n]{0,180}?nicht geschuldet/i,
    /Aufwendungen[^\n]{0,240}?Provision[^\n]{0,180}?abgegolten[^\n]{0,200}?keine Erstattung/i,
    /Zur\u00fcckbehaltung[^\n]{0,240}?(?:streitiger|k\u00fcnftiger)[^\n]{0,220}?Sicherheitsleistung[^\n]{0,180}?nicht/i,
    /Delkredere[^\n]{0,260}?Risiko[^\n]{0,260}?Inkassoprovision[^\n]{0,200}?nicht gewährt/i,
    /Einziehung der Kaufpreisforderungen[^\n]{0,260}?Inkassoprovision[^\n]{0,220}?nicht gewährt/i,
    /Geschäft[^\n]{0,220}?aufgehoben[^\n]{0,240}?Provision[^\n]{0,220}?entscheidet[^\n]{0,160}?Ermessen/i,
    /sammelabgerechnet[^\n]{0,260}?kein Anspruch[^\n]{0,180}?Einzelauskünfte/i,
    /sammelabgerechnet[^\n]{0,280}?Anspruch[^\n]{0,100}?besteht nicht/i,
    /zurückbehalten[^\n]{0,300}?nicht gegen Sicherheitsleistung/i,
    /Aufwendungen[^\n]{0,240}?Provision[^\n]{0,200}?abgegolten[^\n]{0,220}?Erstattung[^\n]{0,80}?nicht/i,
    /zurückbehalten[^\n]{0,240}?(?:streitiger|künftiger)[^\n]{0,240}?Sicherheitsleistung[^\n]{0,160}?nicht/i,
  ],
  logistics_custody_deficit: [
    /R\u00fcckgabe[^\n]{0,240}?Sitz des Kommission\u00e4rs[^\n]{0,240}?(?:Kosten und Gefahr|Verpackung|Zwischenlagerung)[^\n]{0,200}?Kommittent/i,
    /Lagerhalter[^\n]{0,220}?nicht verpflichtet[^\n]{0,220}?versichern[^\n]{0,240}?(?:Kosten|Risiko|Provisionen)[^\n]{0,160}?Einlagerer/i,
    /Auslieferung[^\n]{0,240}?Freigabeschein[^\n]{0,240}?(?:Zentrale|nicht vorliegt)[^\n]{0,220}?(?:Wartezeiten|Kosten)[^\n]{0,140}?Einlagerer/i,
    /Lagerhalter[^\n]{0,180}?nicht verpflichtet[^\n]{0,180}?versichern/i,
    /Auslieferung[^\n]{0,240}?Freigabeschein[^\n]{0,240}?Wartezeiten/i,
  ],
  employment_unwaivable_right: [
    /Urlaubsanspruch[^\n]{0,240}?(?:verf\u00e4llt|erlischt)[^\n]{0,220}?(?:Hinweis[^\n]{0,100}?nicht erforderlich|ohne Hinweis|Aufforderung[^\n]{0,80}?erfolgt nicht|unabh\u00e4ngig davon)/i,
    /(?:nicht genommener Urlaub|Urlaubsanspruch)[^\n]{0,240}?(?:nicht finanziell abgegolten|verf\u00e4llt[^\n]{0,100}?ersatzlos)/i,
    /(?:Arbeitnehmer|Mitarbeiter)[^\n]{0,140}?verzichtet[^\n]{0,160}?(?:Zeugnis|Berichtigung)[^\n]{0,160}?/i,
    /Zeugnis[^\n]{0,220}?(?:Formulierung|weitergehende)[^\n]{0,180}?(?:ausgeschlossen|vollen Zufriedenheit)/i,
    /(?:Kosten|Weiterbildung|Fortbildung)[^\n]{0,260}?(?:zur\u00fcckzuzahlen|zur\u00fcckzahlen)[^\n]{0,220}?(?:innerhalb|drei Jahren|36 Monaten)/i,
    /Entgelt[^\n]{0,200}?erst ab dem f\u00fcnften[^\n]{0,220}?(?:vier|vorangehenden)[^\n]{0,140}?(?:kein Verg\u00fctungsanspruch|nicht fortgezahlt)/i,
    /Nebent\u00e4tigkeit[^\n]{0,240}?Zustimmung[^\n]{0,220}?ohne Begr\u00fcndung[^\n]{0,120}?verweigert/i,
    /Nicht in Anspruch genommener Urlaub[^\n]{0,240}?verfällt/i,
    /Aufforderung[^\n]{0,100}?erfolgt nicht/i,
    /Nebentätigkeit[^\n]{0,260}?Zustimmung[^\n]{0,200}?ohne Begründung/i,
    /Zustimmung[^\n]{0,120}?ohne Begründung[^\n]{0,60}?verweigert/i,
    /Zeugnis[^\n]{0,240}?weitergehende Formulierungen[^\n]{0,100}?ausgeschlossen/i,
  ],
  construction_acceptance_defect_deficit: [
    /Abnahme[^\n]{0,240}?unter Vorbehalt[^\n]{0,240}?(?:unabh\u00e4ngig|Zahlungspflicht|Beseitigung)/i,
    /(?:Bagatell|M\u00e4ngel)[^\n]{0,220}?(?:nicht zur Zur\u00fcckhaltung|Zur\u00fcckhaltung[^\n]{0,80}?ausgeschlossen|Abnahmeprotokoll)/i,
    /(?:Anspruch|Vorschuss)[^\n]{0,220}?Kostenvorschuss[^\n]{0,220}?ausgeschlossen|Kostenvorschuss[^\n]{0,220}?besteht nicht/i,
    /Nacherf\u00fcllung[^\n]{0,240}?erst nach (?:vollst\u00e4ndiger )?(?:Begleichung|Zahlung)[^\n]{0,200}?/i,
    /Nacherf\u00fcllung[^\n]{0,240}?nur[^\n]{0,200}?Kostenvorschuss/i,
    /unter Vorbehalt[^\n]{0,220}?ab[^\n]{0,240}?unabhängig[^\n]{0,160}?Beseitigung/i,
    /Vorschuss[^\n]{0,220}?Mängelbeseitigung[^\n]{0,220}?ausgeschlossen/i,
    /Nacherfüllung[^\n]{0,260}?nur[^\n]{0,240}?Kosten[^\n]{0,160}?vorschießt/i,
  ],
};

for (const rule of RULES) {
  if (PARAGRAPH_WINDOW_TYPES.has(rule.type)) {
    rule.collect = (sentences, text) => collectParagraphWindow(rule, sentences, text, 3);
  } else if (WINDOW_COLLECT_TYPES.has(rule.type)) {
    rule.collect = (sentences) => collectWindow(rule, sentences, 3);
  }
}

/* ─────────────────────────────────────────────────────────────────────────────
 * Substanz-Muster (substance supplements)
 *
 * Ergänzende Erkennungsmuster für marktübliche Formulierungen, die von den
 * Lehrbuchwendungen der Stammuster abweichen. Jedes Muster bildet einen
 * Rechtsgedanken ab (Genehmigungsfiktion, Beweismonopol, verschuldensunabhängige
 * Freistellung, dynamische Einbeziehung …) und ist bewusst nicht an die
 * Formulierung eines einzelnen Vertragswerks gebunden. Die rechtliche Würdigung
 * (severity/why/citation) bleibt unverändert bei der jeweiligen Regel.
 * ──────────────────────────────────────────────────────────────────────────── */
// Tier 9: additional objective formulations for existing doctrinal families.
const TIER9_SUPPLEMENTS = {
  setoff_restriction: [
    /Aufrechnung[^.!?\n]{0,160}?(?:unzulässig|ausgeschlossen|nicht\s+gestattet)[^.!?\n]{0,160}?unbestritten/i,
    /Zurückbehaltung[^.!?\n]{0,180}?(?:nur|ausschließlich|beschränkt)[^.!?\n]{0,180}?(?:anerkannt|rechtskräftig\s+festgestellt)/i,
  ],
  service_suspension: [
    /(?:Anbieter|Lieferant|Unternehmer)[^.!?\n]{0,180}?(?:Leistung|Lieferung)[^.!?\n]{0,140}?ohne\s+(?:Angabe\s+von\s+)?Gründen[^.!?\n]{0,120}?(?:verweigern|zurückhalten|zurückbehalten)/i,
    /(?:Leistung|Lieferung)[^.!?\n]{0,140}?bis\s+zur\s+(?:vollständigen\s+)?Klärung[^.!?\n]{0,180}?(?:Hauptforderung|fällig|unbestritten)/i,
    /nachrangig[^.!?\n]{0,180}?(?:erforderlich|Betriebsabläufe)[^.!?\n]{0,180}?Ansprüche[^.!?\n]{0,140}?(?:Nachholung|Verzögerung)/i,
  ],
  consumer_ancillary_fee_deficit: [
    /(?:Störungsmeldungen|Störungshotline)[^.!?\n]{0,180}?(?:Preis|berechnet|Entgelt)[^.!?\n]{0,180}?(?:selbe|gleiche)/i,
    /(?:Störungsmeldungen|Störungshotline)[^.!?\n]{0,160}?(?:derselbe|gleiche|selbe)\s+Preis/i,
    /(?:Papierrechnungen|Mahnungen|Sonderabrechnungen)[^.!?\n]{0,200}?(?:Entgelt|Gebühr)[^.!?\n]{0,200}?(?:Fehler\s+des\s+Lieferanten|auch\s+dann)/i,
    /(?:Erstattung|Rückabwicklung)[^.!?\n]{0,180}?(?:Kreditkartenunternehmen|Kartenentgelte)[^.!?\n]{0,180}?(?:einbehalten|nicht\s+gesondert\s+ausgewiesen)/i,
    /Erstattung[^.!?\n]{0,180}?behält[^.!?\n]{0,120}?Entgelte[^.!?\n]{0,160}?Kreditkartenunternehmen/i,
    /(?:Bearbeitungsgebühr|Änderungsgebühr)[^.!?\n]{0,180}?(?:auch\s+dann|unabhängig)[^.!?\n]{0,160}?(?:Gebühr|fällt\s+an)/i,
    /(?:Gebühr|Bearbeitungsgebühr)[^.!?\n]{0,160}?auch\s+dann[^.!?\n]{0,160}?Mitteilung\s+des\s+Veranstalters/i,
  ],
  contract_transfer_without_consent: [
    /(?:Darlehensvertrag|Vertrag)[^.!?\n]{0,160}?samt[^.!?\n]{0,80}?Nebenabreden[^.!?\n]{0,160}?(?:auf\s+ein\s+anderes|auf\s+eine\s+andere)[^.!?\n]{0,80}?übertragen[^.!?\n]{0,180}?Zustimmung[^.!?\n]{0,60}?(?:nicht\s+erforderlich|bedarf\s+es\s+nicht)/i,
    /Vertrag[^.!?\n]{0,180}?Konzernumstrukturierung[^.!?\n]{0,120}?(?:auf\s+eine\s+andere\s+Gesellschaft)[^.!?\n]{0,100}?übertragen[^.!?\n]{0,200}?(?:stimmt[^.!?\n]{0,80}?unwiderruflich\s+zu|bereits\s+jetzt)/i,
  ],
};

// Tier 10: objective formulations for the next doctrinal tranche. Each pattern
// pairs a concrete trigger with the legal consequence; none is a bare keyword.
const TIER10_SUPPLEMENTS = {
  employment_unwaivable_right: [
    /Anzeige[^.!?\n]{0,200}?(?:§\s*17\s*KSchG|Agentur\s+f(?:ü|ue)r\s+Arbeit)[^.!?\n]{0,180}?(?:entf(?:ä|ae)llt|unterbleibt|nicht\s+erforderlich)/i,
    /Beteiligung\s+des\s+Betriebsrats[^.!?\n]{0,200}?(?:erfolgt\s+nicht|ohne\s+Anh(?:ö|oe)rung|ausgeschlossen)/i,
    /Betriebs(?:ü|ue)bergang[^.!?\n]{0,220}?verzichtet[^.!?\n]{0,160}?Widerspruchsrecht/i,
    /Widerspruchsrecht[^.!?\n]{0,200}?(?:verzichtet|Verzicht)[^.!?\n]{0,140}?Betriebs(?:ü|ue)bergang/i,
      /K(?:ü|ue)ndigung[\s\S]{0,240}?(?:Verzicht\s+auf\s+die\s+Klage|Klageverzicht|gilt\s+ein\s+Verzicht)[\s\S]{0,200}?/i,
    /(?:Verzicht\s+auf\s+die\s+Klage|Klageverzicht)\s+als\s+vereinbart[^.!?\n]{0,180}?(?:K(?:ü|ue)ndigung|Arbeitsverh(?:ä|ae)ltnis)/i,
  ],
  consumer_marketing_consent_deficit: [
    /(?:Weitergabe|übermitteln|übermittelt)[^.!?\n]{0,280}?(?:Name,\s*Anschrift|E-Mail-Adresse|Bonit(?:ä|ae)ts-|Vertragsdaten)[^.!?\n]{0,320}?(?:Partnerunternehmen|Auskunfteien|Werbung|Widerspruch)/i,
    /(?:Auskunfteien|Partnerunternehmen)[^.!?\n]{0,280}?(?:Werbung\s+Dritter|Werbezwecke|Widerspruchsfrist)[^.!?\n]{0,240}?/i,
    /(?:Name,\s*Anschrift|E-Mail-Adresse)[\s\S]{0,260}?(?:Partnerunternehmen|Auskunfteien)[\s\S]{0,220}?(?:Werbung|Widerspruch)/i,
  ],
  travel_terms_imbalance: [
    /(?:Anzahlung|Restbetrag)[\s\S]{0,240}?(?:drei(?:ß|ss)ig|30)\s*Prozent[\s\S]{0,300}?(?:Restbetrag|zehn\s+Wochen|Stornokosten)/i,
    /(?:Erstattung|Anspr(?:ü|ue)che)[^.!?\n]{0,260}?(?:Insolvenzverfahren|Zahlungsunf(?:ä|ae)higkeit)[^.!?\n]{0,260}?(?:Beendigung|gepr(?:ü|ue)ft|Fortf(?:ü|ue)hrung\s+ausgeschlossen)/i,
    /(?:Fortf(?:ü|ue)hrung\s+der\s+Reise|Weiterreise)[^.!?\n]{0,240}?(?:ausgeschlossen|selbst)[^.!?\n]{0,180}?/i,
  ],
  unreasonable_audit: [
    /(?:Lizenzpr(?:ü|ue)fung|Systemabfragen|automatisierte\s+Systemabfragen)[\s\S]{0,260}?(?:Vorank(?:ü|ue)ndigung|Ank(?:ü|ue)ndigung)[\s\S]{0,160}?(?:nicht\s+erforderlich|entbehrlich|entf(?:ä|ae)llt)/i,
  ],
  data_processing_deficit: [
    /(?:Verarbeitung|Datenverarbeitung)[^.!?\n]{0,280}?weltweit[^.!?\n]{0,240}?(?:Garantien|Kapitel\s+V)[^.!?\n]{0,180}?(?:nicht\s+zugesagt|nicht\s+mitgeteilt|nicht\s+erforderlich)/i,
    /(?:Drittland(?:ü|ue)bermittlung|Übermittlung|übermittelt|übermitteln)[\s\S]{0,240}?(?:Vereinigten\s+Staaten|USA|Drittland)[\s\S]{0,260}?(?:Garantien|Einzelheiten)[\s\S]{0,180}?(?:nicht\s+mitgeteilt|werden\s+nicht|nicht\s+benannt)/i,
    /(?:Einzelheiten|Angaben)[^.!?\n]{0,180}?(?:Garantien|Übermittlungen)[^.!?\n]{0,160}?(?:nicht\s+mitgeteilt|werden\s+nicht|nicht\s+benannt)/i,
  ],
  service_suspension: [
    /(?:Unterbrechung|Sperre)[\s\S]{0,260}?(?:bestehen|bleibt|aufrechterhalten|weiter)[\s\S]{0,200}?(?:offenen?\s+Betr(?:ä|ae)ge|R(?:ü|ue)ckstand)[\s\S]{0,180}?(?:vollst(?:ä|ae)ndig\s+ausgeglichen|bezahlt)/i,
    /(?:Zahlungsr(?:ü|ue)ckstand|R(?:ü|ue)ckstand)[^.!?\n]{0,180}?(?:f(?:ü|ue)nf\s+Werktage|unerheblich)[^.!?\n]{0,220}?(?:setzt|aussetzt|sperrt)[^.!?\n]{0,180}?(?:Verg(?:ü|ue)tung|Entgelt)[^.!?\n]{0,140}?(?:weiter|entrichten)/i,
    /(?:Verg(?:ü|ue)tung|Entgelt)[^.!?\n]{0,200}?(?:Bereitstellungsdatum|produktiv\s+nutzbar)[^.!?\n]{0,220}?(?:produktiv\s+nutzbar|geschuldet|zu\s+zahlen)/i,
  ],
  consumer_price_renewal_asymmetry: [
    /(?:Tarif|Vertrag)[^.!?\n]{0,240}?(?:endet|Ende)[\s\S]{0,260}?(?:Grundversorgung|Allgemeine\s+Preise)[\s\S]{0,260}?(?:ohne\s+Mitteilung|ohne\s+Zustimmung|automatisch)/i,
    /(?:Neukundenbonus|Bonus)[^.!?\n]{0,260}?(?:verf(?:ä|ae)llt|entf(?:ä|ae)llt)[^.!?\n]{0,240}?(?:Sonderk(?:ü|ue)ndigung|Preis(?:ä|ae)nderung|vorzeitig)/i,
    /(?:Mitgliedschaft|Abonnement)[^.!?\n]{0,240}?(?:Abbestellen|Kündigung)[^.!?\n]{0,220}?(?:nicht\s+m(?:ö|oe)glich|ausgeschlossen)[^.!?\n]{0,240}?(?:Preis|Beitrag)[^.!?\n]{0,140}?(?:angepasst|erh(?:ö|oe)ht)/i,
  ],
  employment_working_time_flexibility_deficit: [
    /(?:Arbeit\s+nach\s+Abruf|nach\s+Abruf|Abruf)[^.!?\n]{0,280}?(?:w(?:ö|oe)chentliche\s+Arbeitszeit|Mindest(?:stunden|arbeitszeit))[^.!?\n]{0,200}?(?:mindestens|h(?:ö|oe)chstens|kein\s+Anspruch)[^.!?\n]{0,180}?/i,
    /(?:Arbeitszeit|Zeiterfassung|Beginn\s+und\s+Ende)[^.!?\n]{0,240}?(?:nicht\s+erfasst|erfasst[^.!?\n]{0,60}?nicht|keine\s+Zeiterfassung)[^.!?\n]{0,240}?(?:Überstunden|Mehrarbeit)[^.!?\n]{0,180}?(?:nur|angeordnet|dokumentiert)/i,
  ],
  employment_fixed_term_deficit: [
    /(?:Arbeitsverh(?:ä|ae)ltnis|Arbeitsvertrag)[^.!?\n]{0,240}?(?:endet|endigen)[^.!?\n]{0,220}?(?:Auftrag|Kunden|Drittgesch(?:ä|ae)ft)[^.!?\n]{0,200}?(?:ohne\s+(?:dass\s+es\s+)?(?:einer\s+)?K(?:ü|ue)ndigung|automatisch)/i,
  ],
  excessive_survival: [
    /(?:Arbeitnehmer|Mitarbeiter)[^.!?\n]{0,200}?(?:zeitlich\s+unbegrenzt|unbefristet|ohne\s+zeitliche\s+Begrenzung)[^.!?\n]{0,200}?(?:Stillschweigen|Geheimhaltung|Vertraulichkeit)/i,
  ],
  consumer_credit_cost_transparency: [
    /(?:Finanzierungsgeb(?:ü|ue)hr|Bearbeitungsgeb(?:ü|ue)hr)[^.!?\n]{0,220}?(?:Prozent|%|monatlich)[^.!?\n]{0,240}?(?:effektiv(?:e|er|en)?\s+Jahreszins|Jahreszins)[^.!?\n]{0,160}?(?:nicht|fehlt|erfolgt\s+nicht)/i,
  ],
  consumer_withdrawal_scope_deficit: [
    /R(?:ü|ue)cksendekosten[^.!?\n]{0,260}?(?:Sperrgut|Speditions|Montage)[^.!?\n]{0,240}?(?:pauschal|49|Kunde)/i,
    /(?:Sperrgut|Speditions-|Montageware)[^.!?\n]{0,260}?(?:Kosten\s+der\s+R(?:ü|ue)ckf(?:ü|ue)hrung|R(?:ü|ue)cksendekosten)[^.!?\n]{0,240}?(?:pauschal|49|Kunde)/i,
  ],
  asymmetric_confidentiality: [
    /(?:Gesellschafter|Gesch(?:ä|ae)ftsf(?:ü|ue)hrer)[^.!?\n]{0,260}?(?:verpflichten\s+sich|Verpflichtung)[^.!?\n]{0,240}?(?:Stillschweigen|Verschwiegenheit|Geheimhaltung)[^.!?\n]{0,240}?Gesellschaft[^.!?\n]{0,160}?nicht\s+gebunden/i,
  ],
};

const COVERAGE_SUPPLEMENTS = {
  employment_unwaivable_right: [
    /(?:sachleistungen|naturalleistungen|verpflegung|unterkunft)[^.!?\n]{0,180}?(?:auf|mit|in)[^.!?\n]{0,80}?(?:mindestlohn|bruttolohn|verg(?:ü|ue)tung)[^.!?\n]{0,140}?(?:angerechnet|verrechnet)/i,
    /(?:urlaub|urlaubsanspruch)[^.!?\n]{0,180}?(?:verf(?:ä|ae)llt|erl(?:ö|oe)scht|verwirkt)[^.!?\n]{0,180}?(?:ohne|ohne\s+dass|keine)[^.!?\n]{0,100}?(?:hinweis|aufforderung|mitwirkung)/i,
    /(?:keine|entf(?:ä|ae)llt|ausgeschlossen)[^.!?\n]{0,100}?urlaubsabgeltung/i,
    /(?:versetzung|zuweisung)[^.!?\n]{0,180}?(?:geringerwertig|niedriger|anderer\s+ort)[^.!?\n]{0,120}?(?:ohne|einseitig|jederzeit)/i,
    /(?:nebent(?:ä|ae)tigkeit|nebenbesch(?:ä|ae)ftigung)[^.!?\n]{0,160}?(?:zustimmung|genehmigung)[^.!?\n]{0,160}?(?:ohne\s+(?:Angabe\s+von\s+)?(?:Begründung|Gründen?)|nach\s+freiem\s+Ermessen|willkürlich|jederzeit\s+(?:verweigert|vorbehalten))/i,
    /(?:betriebliche\s+altersversorgung|pensionszusage|bav)[^.!?\n]{0,180}?(?:abfindung|einmalzahlung)[^.!?\n]{0,120}?(?:ersetzt|abgefunden|abgegolten)/i,
    /(?:kundenschutz|kundenbindung|kundenkontakte)[^.!?\n]{0,180}?(?:ohne|keine)[^.!?\n]{0,100}?(?:ausgleich|entsch(?:ä|ae)digung|karenz)/i,
    /(?:gratifikation|bonus|sonderzahlung)[^.!?\n]{0,200}?(?:zur(?:ü|ue)ckgefordert|zur(?:ü|ue)ckzuzahlen|r(?:ü|ue)ckzahlung|zur(?:ü|ue)ckfordern)[^.!?\n]{0,180}?(?:ohne|unabh(?:ä|ae)ngig|sachlicher\s+grund|k(?:ü|ue)ndigung)/i,
    /(?:arbeitnehmer)[^.!?\n]{0,180}?(?:haftet|haftung)[^.!?\n]{0,120}?(?:volle|voller|unbeschr(?:ä|ae)nkt)[^.!?\n]{0,100}?(?:fahrl(?:ä|ae)ssigkeit)/i,
    /(?:befristung|befristet)[^.!?\n]{0,180}?(?:ohne\s+sachgrund|sachgrundlos|wiederholt|verl(?:ä|ae)ngert)[^.!?\n]{0,180}?(?:gesamt|insgesamt|dauer|monate|jahre)/i,
    /(?:fortbildung|weiterbildung|schulung)[^.!?\n]{0,220}?(?:kosten|aufwendungen)[^.!?\n]{0,180}?(?:zur(?:ü|ue)ckzahlen|erstatten|r(?:ü|ue)ckforderung|zur(?:ü|ue)ckzuzahlen)/i,
    /(?:überstunden|mehrarbeit|mehrstunden)[^.!?\n]{0,180}?(?:mit|durch)[^.!?\n]{0,90}?(?:grundgehalt|monatsgehalt|pauschale|grundverg(?:ü|ue)tung)[^.!?\n]{0,120}?(?:abgegolten|enthalten)/i,
    /(?:zeugnis|arbeitszeugnis)[^.!?\n]{0,180}?(?:verzicht|nur\s+einfaches|einfaches\s+zeugnis|berichtigung\s+ausgeschlossen)/i,
    /(?:arbeit\s+auf\s+abruf|abrufarbeit|bereitschaftsdienst)[^.!?\n]{0,180}?(?:mindest|wochenstunden|ank(?:ü|ue)ndigungsfrist|am\s+vortag|ohne\s+feste)/i,
    /(?:vorbesch(?:ä|ae)ftigung|ausbildungszeiten|fr(?:ü|ue)here\s+besch(?:ä|ae)ftigung)[^.!?\n]{0,180}?(?:nicht\s+angerechnet|keine\s+anrechnung|nicht\s+ber(?:ü|ue)cksichtigt)/i,
    /(?:wochenarbeitszeit|arbeitszeit)[^.!?\n]{0,180}?(?:einseitig|jederzeit|verk(?:ü|ue)rzt|verl(?:ä|ae)ngert|35\s+bis\s+48)/i,
    /(?:aufstockungsbetrag|aufstockung)[^.!?\n]{0,180}?(?:zur(?:ü|ue)ckzuzahlen|r(?:ü|ue)ckforderung|zur(?:ü|ue)ckgefordert)/i,
    /(?:zielbonus|zielvereinbarung)[^.!?\n]{0,180}?(?:einseitig|nach\s+ermessen|festgesetzt|bestimmt)/i,
    /(?:provision)[^.!?\n]{0,180}?(?:storno|r(?:ü|ue)ckbelastung|zur(?:ü|ue)ckgefordert|verf(?:ä|ae)llt)/i,
    /(?:karenz|karenztage|freizeitausgleich)[^.!?\n]{0,160}?(?:auf|mit)[^.!?\n]{0,90}?urlaub[^.!?\n]{0,100}?(?:angerechnet|verrechnet)/i,
    /(?:vorsch(?:ü|ue)sse?|vorschuss)[^.!?\n]{0,160}?(?:mit|auf)[^.!?\n]{0,90}?(?:lohn|gehalt|entgelt)[^.!?\n]{0,100}?(?:verrechnet|abgezogen)/i,
    /(?:tariferh(?:ö|oe)hung|tarifsteigerung|tarifbindung)[^.!?\n]{0,200}?(?:nicht|ausgeschlossen|einseitig|ohne\s+zustimmung)/i,
    /(?:entgeltumwandlung)[^.!?\n]{0,180}?(?:ohne\s+zustimmung|einseitig|voraussetzung)/i,
    /(?:entgeltfortzahlung|krankheit)[^.!?\n]{0,180}?(?:erste\s+vier\s+tage|nicht|erst\s+nach|wartetage)/i,
    /(?:arbeitszeitkonto|zeitkonto)[^.!?\n]{0,160}?(?:verfall|verf(?:ä|ae)llt|erl(?:ö|oe)scht)[^.!?\n]{0,120}?(?:jahresende|ohne\s+ausgleich)/i,
    /(?:nachweis|vertragsbedingungen)[^.!?\n]{0,180}?(?:verzicht|nicht\s+erteilt|nicht\s+ausgeh(?:ä|ae)ndigt)/i,
    /(?:aufhebungsvorbehalt|beendigungsvorbehalt)[^.!?\n]{0,180}?(?:einseitig|jederzeit|ohne\s+grund)/i,
    /(?:aufl(?:ö|oe)sende\s+bedingung)[^.!?\n]{0,180}?(?:drittgesch(?:ä|ae)ft|umsatz|gesch(?:ä|ae)ftserfolg)[^.!?\n]{0,140}?(?:endet|beendet)/i,
  ],
  tenancy_deposit_repair: [
    /(?:kleinreparatur)[^.!?\n]{0,180}?(?:ohne|keine)[^.!?\n]{0,120}?(?:jahresobergrenze|jahresbetrag|h(?:ö|oe)chstbetrag|begrenzung)/i,
    /(?:eigenbedarf)[^.!?\n]{0,180}?(?:pauschal|ohne\s+konkreten|jederzeit|vorbehalt)/i,
    /(?:r(?:ü|ue)ckbau|entfernung)[^.!?\n]{0,180}?(?:s(?:ä|ae)mtliche|alle|auch\s+wertsteigernd|auf\s+kosten\s+des\s+mieters)/i,
    /(?:schloss|schlossaustausch|schlie(?:ß|ss)anlage)[^.!?\n]{0,180}?(?:kosten|austausch)[^.!?\n]{0,140}?(?:mieter|tr(?:ä|ae)gt)/i,
    /(?:photovoltaik|solaranlage)[^.!?\n]{0,180}?(?:duldung|dulden)[^.!?\n]{0,140}?(?:mieter|ohne\s+zustimmung)/i,
    /(?:m(?:ö|oe)blierung|m(?:ö|oe)blierungszuschlag)[^.!?\n]{0,180}?(?:pauschal|nicht\s+ausgewiesen|nicht\s+gesondert)/i,
    /(?:mietpreisbremse|556d)[^.!?\n]{0,180}?(?:verzicht|nicht\s+geltend|ausgeschlossen)/i,
    /(?:(?:ü|ue)bergabe|schl(?:ü|ue)ssel)[^.!?\n]{0,180}?(?:erst|nur)[^.!?\n]{0,120}?(?:nach|gegen)[^.!?\n]{0,90}?(?:sicherheit|kaution|zahlung)/i,
    /(?:staffelmiete)[^.!?\n]{0,180}?(?:einseitig|erh(?:ö|oe)hung|anpassung)[^.!?\n]{0,120}?(?:ohne|nach\s+ermessen)/i,
    /(?:guthaben|betriebskostenguthaben)[^.!?\n]{0,180}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,120}?(?:k(?:ü|ue)nftige|zuk(?:ü|ue)nftige)[^.!?\n]{0,100}?(?:forderungen|verrechnet)/i,
    /(?:heizkosten|heizung)[^.!?\n]{0,180}?(?:sch(?:ä|ae)tzung|gesch(?:ä|ae)tzt)[^.!?\n]{0,140}?(?:vermieter|ermessen|ohne)/i,
    /(?:versicherung)[^.!?\n]{0,180}?(?:rechtsschutz)[^.!?\n]{0,120}?(?:umgelegt|betriebskosten|mieter)/i,
    /(?:quotenabgeltung)[^.!?\n]{0,180}?(?:ohne|unabh(?:ä|ae)ngig)[^.!?\n]{0,120}?(?:zustand|bedarf|tats(?:ä|ae)chlich)/i,
    /(?:instandhaltung|instandsetzung)[^.!?\n]{0,180}?(?:vollst(?:ä|ae)ndig|s(?:ä|ae)mtliche|allein)[^.!?\n]{0,120}?(?:mieter|tr(?:ä|ae)gt)/i,
    /(?:m(?:ä|ae)ngelanzeige|mangelanzeige)[^.!?\n]{0,180}?(?:drei\s+tage|kurze\s+frist|versp(?:ä|ae)tet)[^.!?\n]{0,120}?(?:kosten|haftung|mieter)/i,
    /(?:kaution)[^.!?\n]{0,180}?(?:sechs\s+monate|nach\s+auszug)[^.!?\n]{0,120}?(?:abrechnung|abgerechnet)/i,
    /(?:umsatzmiete)[^.!?\n]{0,180}?(?:einseitig|ermittlung|einwendungsfrist)/i,
  ],
  consumer_ordering_deficit: [
    /(?:aktionsangebot|sonderangebot|lockvogel)[^.!?\n]{0,200}?(?:restmenge|st(?:ü|ue)ck|begrenzt|nur\s+solange\s+vorrat)/i,
    /(?:berechnung|preisbildung|bemessung)[^.!?\n]{0,180}?(?:nach|aufgrund)[^.!?\n]{0,120}?(?:gewichtung|faktoren|schl(?:ü|ue)ssel)[^.!?\n]{0,180}?(?:nicht|nicht\s+nachvollziehbar|im\s+ermessen)/i,
    /(?:abschlussvertreter|vermittler)[^.!?\n]{0,200}?(?:kosten|provision|aufwand)[^.!?\n]{0,140}?(?:kunde|tr(?:ä|ae)gt|zahlt)/i,
    /(?:maklerprovision|k(?:ä|ae)ufer)[^.!?\n]{0,200}?(?:zahlt|tr(?:ä|ae)gt|geschuldet)/i,
    /(?:kredit|darlehen)[^.!?\n]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,160}?(?:versicherung|restschuldversicherung)[^.!?\n]{0,120}?(?:abgeschlossen|voraussetzung)/i,
    /(?:vermittlung|betreuung)[^.!?\n]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,160}?(?:zus(?:ä|ae)tzliche|weitere)[^.!?\n]{0,120}?(?:abnahme|kauf|vertrag)/i,
    /(?:lieferung|versand|leistung)[^.!?\n]{0,180}?(?:erst|nur)[^.!?\n]{0,120}?(?:nach|gegen)[^.!?\n]{0,90}?(?:vollst(?:ä|ae)ndiger\s+zahlung|vorkasse|vorauszahlung)/i,
    /(?:jahresgeb(?:ü|ue)hr|jahresentgelt)[^.!?\n]{0,180}?(?:neu|r(?:ü|ue)ckwirkend|anteilig)[^.!?\n]{0,140}?(?:berechnet|erh(?:ö|oe)ht|angepasst)/i,
    /(?:reaktivierungsgeb(?:ü|ue)hr|bearbeitungsgeb(?:ü|ue)hr|auskunftsgeb(?:ü|ue)hr)[^.!?\n]{0,180}?(?:erhoben|berechnet|geschuldet|pauschal)/i,
    /(?:nichtnutzung|nicht\s+genutzt)[^.!?\n]{0,180}?(?:verl(?:ä|ae)ngert|erneuert)[^.!?\n]{0,120}?(?:vertrag|mitgliedschaft)/i,
    /(?:bewertung|kritik)[^.!?\n]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,160}?(?:positiv|zustimmung|freigabe|unterlassen|entfernen)/i,
    /(?:sms|kurznachricht)[^.!?\n]{0,180}?(?:kostenpflichtig|geb(?:ü|ue)hr|entgelt)/i,
    /(?:guthaben|bonusguthaben)[^.!?\n]{0,180}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,120}?(?:verrechnet|verrechnung)[^.!?\n]{0,100}?(?:k(?:ü|ue)nftige|zuk(?:ü|ue)nftige)/i,
    /(?:werbeaussage|werbung)[^.!?\n]{0,180}?(?:keine|nicht)[^.!?\n]{0,120}?(?:zusicherung|garantie|verbindlich)/i,
  ],
  withdrawal_restriction: [
    /(?:widerrufsbelehrung|widerrufsinformation)[^.!?\n]{0,200}?(?:nicht|erst)[^.!?\n]{0,120}?(?:vor|nach)[^.!?\n]{0,100}?(?:vertragsschluss|bestellung|(?:ü|ue)bermittelt)/i,
    /(?:r(?:ü|ue)cksendekosten|r(?:ü|ue)cksendung)[^.!?\n]{0,200}?(?:tr(?:ä|ae)gt|(?:ü|ue)bernimmt|zahlt)[^.!?\n]{0,120}?(?:kunde|verbraucher)[^.!?\n]{0,120}?(?:ohne|unabh(?:ä|ae)ngig|pauschal)/i,
    /(?:widerruf|widerrufsrecht)[^.!?\n]{0,200}?(?:ausgeschlossen|nicht\s+besteht|entf(?:ä|ae)llt)[^.!?\n]{0,120}?(?:standardanfertigung|sonderanfertigung|kundenwunsch|individuell)/i,
    /(?:sperrgut|sperrige)[^.!?\n]{0,140}?r(?:ü|ue)cksendekosten/i,
    /(?:rabatt|sofortrabatt|preisnachlass)[^.!?\n]{0,180}?verzichtet[^.!?\n]{0,120}?auf\s+(?:sein\s+)?widerrufsrecht/i,
  ],
  warranty_exclusion: [
    /(?:aktualisierung|update)[^.!?\n]{0,200}?(?:nicht|keine)[^.!?\n]{0,120}?(?:pflicht|geschuldet|vorgesehen)/i,
    /(?:garantie|gew(?:ä|ae)hrleistung)[^.!?\n]{0,200}?(?:verk(?:ü|ue)rzt|sechs\s+monate|ein\s+jahr|ausgeschlossen)[^.!?\n]{0,160}?(?:garantie|gew(?:ä|ae)hrleistung|m(?:ä|ae)ngel)/i,
    /(?:garantieabwicklung|garantie)[^.!?\n]{0,180}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?\n]{0,120}?(?:hersteller|lieferant)/i,
    /(?:fremdteile|fremdteilen)[^.!?\n]{0,140}?(?:garantie|gew(?:ä|ae)hrleistung)[^.!?\n]{0,100}?(?:ausgeschlossen|entf(?:ä|ae)llt)/i,
    /(?:garantie|gew(?:ä|ae)hrleistung)[^.!?\n]{0,180}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,120}?(?:registrierung|wartung|hersteller)/i,
  ],
  penalty: [
    /(?:mahnkosten|mahnpauschale|inkassokosten|inkassopauschale)[^.!?\n]{0,200}?(?:pauschal|unabh(?:ä|ae)ngig|ohne\s+nachweis|(?:ü|ue)bersteigt|nicht\s+erforderlich)/i,
    /(?:mindestabnahme|mindestabnahmeverpflichtung)[^.!?\n]{0,220}?(?:ausgleich|pauschale|verg(?:ü|ue)tung)[^.!?\n]{0,140}?(?:nicht\s+abgenommen|nicht\s+in\s+anspruch|unabh(?:ä|ae)ngig)/i,
    /(?:reservierte|reservierten)\s+(?:kapazit(?:ä|ae)t|entwicklungskapazit(?:ä|ae)t)[^.!?\n]{0,200}?(?:vollst(?:ä|ae)ndig|unabh(?:ä|ae)ngig)[^.!?\n]{0,140}?(?:verg(?:ü|ue)tet|bezahlt)/i,
    /(?:bearbeitungsgeb(?:ü|ue)hr|geb(?:ü|ue)hr)[^.!?\n]{0,180}?(?:geltendmachung|durchsetzung)[^.!?\n]{0,120}?(?:anspr(?:ü|ue)che|rechte)/i,
  ],
  arbitration_access_barrier: [
    /(?:schlichtung|schiedsstelle|schiedsverfahren)[^.!?\n]{0,220}?(?:voraussetzung|zwingend|erst\s+nach|kostenpflichtig)[^.!?\n]{0,160}?(?:gericht|rechtsweg|klage)/i,
    /(?:jury|geschworenen)[^.!?\n]{0,180}?(?:verzicht|waive|waiver)/i,
    /(?:third[-\s]party\s+beneficiary)[^.!?\n]{0,180}?(?:excluded|no\s+right|not\s+entitled)/i,
  ],
  data_processing_deficit: [
    /(?:mit\s+der\s+nutzung|durch\s+die\s+nutzung)[^.!?\n]{0,180}?(?:einwilligung|einverstanden)[^.!?\n]{0,220}?(?:werbung|datenverarbeitung|weitergabe)/i,
    /(?:newsletter|werbe-e-?mails?)[^.!?\n]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,120}?(?:beendigung|k(?:ü|ue)ndigung|vertragsende)/i,
    /(?:widerspruch|abmeldung)[^.!?\n]{0,200}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?\n]{0,120}?(?:schriftlich|post)/i,
    /(?:datenweitergabe|daten(?:ü|ue)bermittlung)[^.!?\n]{0,220}?(?:widerspruch|opt-out)[^.!?\n]{0,140}?(?:frist|innerhalb|nur)/i,
  ],
  data_grant: [
    /(?:telefonwerbung|werbeanrufe)[^.!?\n]{0,200}?(?:partnerunternehmen|verbundene\s+unternehmen|dritte)[^.!?\n]{0,140}?(?:zul(?:ä|ae)ssig|erlaubt|einwilligung)/i,
    /(?:daten|nutzungsdaten|profildaten)[^.!?\n]{0,220}?(?:partnerunternehmen|werbepartner|dritte)[^.!?\n]{0,160}?(?:weitergegeben|(?:ü|ue)bermittelt|genutzt)/i,
  ],
  statute_of_limitations: [
    /(?:verfall|verj(?:ä|ae)hrung)[^.!?\n]{0,180}?(?:gutschein|bonus|punkte|anspr(?:ü|ue)che)[^.!?\n]{0,160}?(?:kurz|drei\s+monate|sechs\s+monate|ein\s+jahr|ausgeschlossen)/i,
    /(?:gutschein|bonus|punkte)[^.!?\n]{0,220}?(?:verfall|verf(?:ä|ae)llt|erl(?:ö|oe)scht|g(?:ü|ue)ltigkeit)[^.!?\n]{0,220}?(?:ersatzlos|ausgeschlossen|nicht\s+m(?:ö|oe)glich|nicht\s+vorgesehen)/i,
    /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che)[^.!?\n]{0,160}?(?:verwirkung|verfallen|erl(?:ö|oe)schen)[^.!?\n]{0,140}?(?:zwei\s+wochen|kurze\s+frist|sofort)/i,
  ],
  setoff_restriction: [
    /(?:aufrechnung|verrechnung)[^.!?\n]{0,180}?(?:ausgeschlossen|nicht\s+gestattet|untersagt)[^.!?\n]{0,160}?(?:unbestritten|rechtskr(?:ä|ae)ftig|anerkannt)/i,
    /(?:leistungsverweigerung|zur(?:ü|ue)ckbehaltung)[^.!?\n]{0,200}?(?:ausgeschlossen|nicht\s+gestattet|besteht\s+nicht)/i,
    /waives?[^.!?\n]{0,180}?(?:statutory\s+rights\s+of\s+set-?off|rights?\s+of\s+set-?off)[^.!?\n]{0,180}?(?:retention|suspension|termination)/i,
  ],
  service_suspension: [
    /(?:mehrfachnutzung|mehrfache\s+nutzung)[^.!?\n]{0,160}?(?:sperrung|sperren|blockiert|unterbrochen)/i,
  ],
  auto_renewal: [
    /(?:nichtnutzung|nicht\s+genutzt)[^.!?\n]{0,180}?(?:verl(?:ä|ae)ngert|erneuert)[^.!?\n]{0,120}?(?:vertrag|mitgliedschaft)/i,
  ],
  price_escalation: [
    /(?:jahresgeb(?:ü|ue)hr|jahresentgelt)[^.!?\n]{0,180}?(?:neu|r(?:ü|ue)ckwirkend|anteilig)[^.!?\n]{0,140}?(?:berechnet|erh(?:ö|oe)ht|angepasst)/i,
    /(?:finanzierungsgeb(?:ü|ue)hr|monatliche\s+geb(?:ü|ue)hr)[^.!?\n]{0,180}?(?:erhoben|berechnet|geschuldet)/i,
  ],
  notice_period: [
    /(?:angebot|bindung)[^.!?\n]{0,180}?(?:zw(?:ö|oe)lf\s+monate|ein\s+jahr|lang)[^.!?\n]{0,140}?(?:gebunden|bindet)/i,
    /(?:annahmefrist|leistungsfrist)[^.!?\n]{0,180}?(?:unbestimmt|angemessen|nach\s+ermessen|ohne\s+frist)/i,
  ],
  deemed_acceptance: [
    /(?:freigabe|abnahme)[^.!?\n]{0,180}?(?:gilt\s+als|schweigen|nicht\s+innerhalb)[^.!?\n]{0,140}?(?:freigegeben|abgenommen|genehmigt)/i,
    /(?:change\s+order|leistungs(?:ä|ae)nderung)[^.!?\n]{0,200}?(?:silence|schweigen|does\s+not\s+object|nicht\s+widerspricht)[^.!?\n]{0,160}?(?:accepted|genehmigt|verbindlich)/i,
  ],
  unilateral_change: [
    /(?:verhaltenskodex|code\s+of\s+conduct)[^.!?\n]{0,200}?(?:einseitig|jederzeit|(?:ä|ae)ndern|anpassen)/i,
    /(?:ermessen|billiges\s+ermessen)[^.!?\n]{0,180}?(?:ersetzt|bestimmt|festgelegt)[^.!?\n]{0,140}?(?:verwender|anbieter)/i,
    /may\s+(?:update|modify|amend)[^.!?\n]{0,220}?(?:posting|website)[^.!?;\n]{0,220}?;[^.!?\n]{0,220}?(?:continued\s+use|constitutes\s+acceptance)/i,
  ],
  exclusive_dealing: [
    /(?:gebietsschutz|exklusivit(?:ä|ae)t|ausschlie(?:ß|ss)lichkeit)[^.!?\n]{0,220}?(?:vertriebsverbot|wettbewerb|nicht\s+beliefern|nur\s+über)/i,
    /(?:reexport|wiederausfuhr|weiterverkauf)[^.!?\n]{0,200}?(?:verboten|untersagt|nicht\s+gestattet)/i,
  ],
  price_parity: [
    /(?:preisbindung|wiederverkaufspreis|endpreis)[^.!?\n]{0,220}?(?:vorgegeben|festgelegt|nicht\s+unterschreiten|bindung)/i,
  ],
  non_compete: [
    /(?:weltweit|worldwide)[^.!?\n]{0,180}?(?:wettbewerb|non[\s-]?compete|konkurrenz)[^.!?\n]{0,160}?(?:untersagt|verboten|nicht\s+gestattet)/i,
  ],
  liability: [
    /(?:grobe\s+fahrl(?:ä|ae)ssigkeit|vorsatz)[^.!?\n]{0,160}?(?:freigezeichnet|ausgeschlossen|nicht\s+gehaftet|haftung\s+ausgeschlossen)/i,
    /(?:gewinn|betriebsunterbrechung|entgangener\s+gewinn)[^.!?\n]{0,180}?(?:verzicht|ausgeschlossen|nicht\s+ersetzt|keine\s+haftung)/i,
    /(?:haftung|liability)[^.!?\n]{0,200}?(?:sechs\s+monatsgeb(?:ü|ue)hren|sechs\s+monate|monatsgeb(?:ü|ue)hren)[^.!?\n]{0,120}?(?:begrenzt|gedeckelt|capped)/i,
    /exclusions?[^.!?\n]{0,260}?(?:apply|extend)[^.!?\n]{0,220}?(?:gross\s+negligence|wilful\s+misconduct)/i,
    /liability[^.!?\n]{0,340}?(?:limited|cap|capped)[^.!?\n]{0,240}?(?:fees|payments)[^.!?\n]{0,200}?(?:six\s+months|twelve\s+months)/i,
  ],
  assignment_restriction: [
    /(?:abtretung|zession|assignment)[^.!?\n]{0,200}?(?:ausgeschlossen|nicht\s+gestattet|nur\s+mit\s+zustimmung|without\s+consent)/i,
  ],
  default_interest: [
    /(?:verzugszinsen|default\s+interest)[^.!?\n]{0,180}?(?:1[.,]5\s*%|eineinhalb\s+prozent)[^.!?\n]{0,120}?(?:monat|month)/i,
    /interest[^.!?\n]{0,180}?one\s+and\s+a\s+half\s+percent[^.!?\n]{0,120}?(?:per\s+month|monthly)/i,
  ],
  data_lockin: [
    /(?:l(?:ö|oe)schung|deletion)[^.!?\n]{0,200}?(?:erst|nur)[^.!?\n]{0,120}?(?:nach|upon)[^.!?\n]{0,100}?(?:rechnungsausgleich|payment|zahlung)/i,
    /(?:personenbezogene\s+daten|daten)[^.!?\n]{0,220}?erst\s+nach[^.!?\n]{0,160}?(?:begleichung|zahlung|rechnungsausgleich)[^.!?\n]{0,140}?(?:gel(?:ö|oe)scht|zur(?:ü|ue)ckgegeben)/i,
  ],
};

const COVERAGE_SUPPLEMENTS_2 = {
  employment_unwaivable_right: [
    /(?:mindestlohn)[^.!?\n]{0,240}?(?:dienstkleidung|verpflegung|fahrtkostenzuschuss|sachleistung)[^.!?\n]{0,200}?(?:angerechnet|verrechnet)/i,
    /(?:dienstkleidung|verpflegung|kantine)[^.!?\n]{0,220}?(?:mindestlohn)[^.!?\n]{0,180}?(?:angerechnet|verrechnet)/i,
    /(?:urlaubsanspruch|urlaub)[^.!?\n]{0,200}?(?:verf(?:ä|ae)llt|erl(?:ö|oe)scht)[^.!?\n]{0,200}?(?:hinweis|aufforderung|mitwirkung)[^.!?\n]{0,120}?(?:nicht\s+erforderlich|erfolgt\s+nicht|nicht)/i,
    /(?:arbeitgeber)[^.!?\n]{0,180}?(?:berechtigt)[^.!?\n]{0,180}?(?:andere|geringerwertige)[^.!?\n]{0,140}?(?:t(?:ä|ae)tigkeit|ort)[^.!?\n]{0,140}?(?:zuzuweisen|zuweisen)/i,
    /(?:untersagt|zustimmung)[^.!?\n]{0,200}?(?:weiteres\s+besch(?:ä|ae)ftigungsverh(?:ä|ae)ltnis|nebent(?:ä|ae)tigkeit)/i,
    /(?:anstelle|statt)[^.!?\n]{0,140}?(?:betrieblichen\s+altersversorgung|pensionszusage)[^.!?\n]{0,180}?(?:abfindung|einmalzahlung)/i,
    /(?:kunden|gesch(?:ä|ae)ftskontakte)[^.!?\n]{0,200}?(?:nach\s+beendigung|nach\s+dem\s+ende)[^.!?\n]{0,180}?(?:ausgleich|entsch(?:ä|ae)digung)[^.!?\n]{0,120}?(?:nicht|keine|ohne)/i,
    /(?:gratifikation|bonus|sonderzahlung)[^.!?\n]{0,200}?(?:zur(?:ü|ue)ckfordern|zur(?:ü|ue)ckgefordert|r(?:ü|ue)ckzahlung)[^.!?\n]{0,160}?(?:ausscheidet|k(?:ü|ue)ndigt|beendet|ohne\s+grund)/i,
    /(?:arbeitnehmer\s+haftet|haftung\s+des\s+arbeitnehmers)[^.!?\n]{0,200}?(?:auch\s+bei\s+leichter\s+fahrl(?:ä|ae)ssigkeit|voller\s+h(?:ö|oe)he|unbeschr(?:ä|ae)nkt)/i,
    /(?:arbeitsvertrag)[^.!?\n]{0,180}?(?:zw(?:ö|oe)lf\s+monate|befristet)[^.!?\n]{0,240}?(?:zweimal|wiederholt|verl(?:ä|ae)ngert|ohne\s+sachlichen\s+grund)/i,
    /(?:kosten\s+einer\s+weiterbildung|weiterbildungskosten)[^.!?\n]{0,240}?(?:vollst(?:ä|ae)ndig\s+zur(?:ü|ue)ckzuzahlen|zur(?:ü|ue)ckzuzahlen|r(?:ü|ue)ckzahlung)[^.!?\n]{0,180}?(?:innerhalb\s+von|drei\s+jahren|unabh(?:ä|ae)ngig)/i,
    /(?:überstunden|mehrarbeit)[^.!?\n]{0,240}?(?:mit\s+der\s+monatsverg(?:ü|ue)tung|mit\s+dem\s+grundgehalt)[^.!?\n]{0,140}?abgegolten/i,
    /(?:verzichtet)[^.!?\n]{0,180}?(?:qualifizierten\s+zeugnis|zeugnis)[^.!?\n]{0,140}?(?:einfache|einfaches)/i,
    /(?:arbeitszeit)[^.!?\n]{0,200}?(?:betrieblichen\s+bedarf|kurzfristig)[^.!?\n]{0,220}?(?:mindestarbeitszeit|ohne\s+dass|nach\s+unten\s+abweichen)/i,
    /(?:ausbildungszeiten|vorbesch(?:ä|ae)ftigung)[^.!?\n]{0,200}?(?:nicht\s+angerechnet|nicht\s+ber(?:ü|ue)cksichtigt|keine\s+anrechnung)/i,
    /(?:wochenarbeitszeit)[^.!?\n]{0,200}?(?:einseitig|verk(?:ü|ue)rzt|verl(?:ä|ae)ngert|abweichen)/i,
    /(?:aufhebungsvorbehalt|beendigungsvorbehalt)[^.!?\n]{0,200}?(?:einseitig|jederzeit|ohne\s+grund)/i,
    /(?:entgeltfortzahlung|krankheit)[^.!?\n]{0,200}?(?:erste\s+vier\s+tage|nicht|erst\s+nach|wartetage)/i,
    /(?:arbeitszeitkonto|zeitkonto)[^.!?\n]{0,180}?(?:verfall|verf(?:ä|ae)llt|erl(?:ö|oe)scht)[^.!?\n]{0,140}?(?:jahresende|ohne\s+ausgleich)/i,
  ],
  tenancy_deposit_repair: [
    /(?:mieter)[^.!?\n]{0,160}?(?:tr(?:ä|ae)gt)[^.!?\n]{0,140}?(?:kosten)[^.!?\n]{0,180}?(?:bis\s+zu|h(?:ö|oe)chstens)[^.!?\n]{0,100}?(?:je\s+einzelfall|einzelfall)/i,
    /(?:s(?:ä|ae)mtliche)[^.!?\n]{0,220}?(?:auf\s+seine\s+kosten)[^.!?\n]{0,140}?(?:entfernen|r(?:ü|ue)ckbau|wiederherstellen)/i,
    /(?:zuschlag)[^.!?\n]{0,180}?(?:nicht\s+gesondert\s+ausgewiesen|nicht\s+nach\s+dem\s+tats(?:ä|ae)chlichen\s+wert)/i,
    /(?:mieter)[^.!?\n]{0,160}?(?:nach\s+drei\s+jahren)[^.!?\n]{0,200}?(?:nach\s+f(?:ü|ue)nf\s+jahren)[^.!?\n]{0,160}?renovieren/i,
    /(?:überlassung|(?:ü|ue)bergabe)[^.!?\n]{0,180}?(?:erst\s+nach|nur\s+nach)[^.!?\n]{0,140}?(?:zus(?:ä|ae)tzlichen\s+sicherheit|kaution)/i,
    /(?:heizkosten|heiz-\s*und\s+warmwasserkosten)[^.!?\n]{0,200}?(?:sch(?:ä|ae)tzung\s+des\s+vermieters|gesch(?:ä|ae)tzt)[^.!?\n]{0,180}?(?:korrektur|zugunsten)[^.!?\n]{0,120}?ausgeschlossen/i,
    /(?:anteil\s+nach\s+dem\s+verh(?:ä|ae)ltnis)[^.!?\n]{0,180}?(?:mietzeit|nutzungsdauer)/i,
    /(?:instandhaltungen|instandsetzungen)[^.!?\n]{0,180}?obliegen[^.!?\n]{0,120}?ausschlie(?:ß|ss)lich\s+dem\s+mieter/i,
    /(?:bauliche\s+ver(?:ä|ae)nderungen|einbauten)[^.!?\n]{0,200}?(?:auf\s+kosten\s+des\s+mieters)[^.!?\n]{0,160}?(?:entfernen|wiederherzustellen)/i,
    /(?:erstattet\s+er\s+die\s+anzeige\s+nicht|m(?:ä|ae)ngel\s+unverz(?:ü|ue)glich)[^.!?\n]{0,220}?(?:kosten)[^.!?\n]{0,100}?(?:zu\s+seinen\s+lasten|mieter)/i,
    /(?:kaution)[^.!?\n]{0,200}?(?:abrechnung|abgerechnet)[^.!?\n]{0,140}?(?:sechs\s+monate|nach\s+auszug)/i,
    /(?:umsatzmiete)[^.!?\n]{0,200}?(?:einseitig|ermittlung|einwendungsfrist)/i,
  ],
  consumer_ordering_deficit: [
    /(?:aktionspreise|aktionsangebot)[^.!?\n]{0,220}?(?:restmenge|solange\s+der\s+vorrat\s+reicht)[^.!?\n]{0,180}?(?:nicht\s+verpflichtet|nachzuliefern)/i,
    /(?:aktionspreise|aktionsangebot)[^.!?\n]{0,240}?(?:restmenge|vorrat)[^.!?\n]{0,180}?nachlieferung[^.!?\n]{0,140}?(?:nicht\s+geschuldet|nicht\s+verpflichtet)/i,
    /(?:verg(?:ü|ue)tung)[^.!?\n]{0,180}?(?:vom\s+anbieter\s+festgelegten|gewichteten\s+faktoren|berechnungsschl(?:ü|ue)ssel)/i,
    /(?:kosten\s+der\s+vertragsanbahnung)[^.!?\n]{0,220}?(?:kunde|tr(?:ä|ae)gt)[^.!?\n]{0,160}?(?:vermittler|anbieter)[^.!?\n]{0,160}?nicht\s+erbringt/i,
    /(?:schaltfl(?:ä|ae)che)[^.!?\n]{0,220}?(?:keine\s+beschriftung|zahlungspflicht\s+nicht\s+erkennen|bewusst\s+farblich)/i,
    /(?:beendigung)[^.!?\n]{0,180}?(?:durch\s+den\s+kunden\s+nicht\s+m(?:ö|oe)glich|k(?:ü|ue)ndigungsbutton\s+wird\s+nicht)/i,
    /(?:kundenkonto)[^.!?\n]{0,200}?(?:inaktivit(?:ä|ae)t)[^.!?\n]{0,180}?(?:schlie(?:ß|ss)en|l(?:ö|oe)schen)[^.!?\n]{0,180}?(?:wiederherstellung)[^.!?\n]{0,100}?nicht\s+vorgesehen/i,
    /(?:kunde\s+verpflichtet\s+sich)[^.!?\n]{0,200}?(?:ausschlie(?:ß|ss)lich\s+positiv|unterhalb\s+von\s+vier\s+von\s+f(?:ü|ue)nf)/i,
    /(?:kosten\s+der\s+r(?:ü|ue)cksendung)[^.!?\n]{0,180}?(?:tr(?:ä|ae)gt\s+in\s+jedem\s+fall\s+der\s+kunde|bearbeitungspauschale)/i,
    /(?:widerrufsrecht)[^.!?\n]{0,200}?(?:auf\s+anfrage|rechtsfolgen\s+des\s+widerrufs)[^.!?\n]{0,140}?(?:informiert|mitgeteilt)/i,
  ],
  withdrawal_restriction: [
    /(?:widerrufsrecht)[^.!?\n]{0,220}?(?:auf\s+anfrage|nicht\s+vor\s+vertragsschluss|erst\s+nach\s+vertragsschluss)/i,
    /(?:kosten\s+der\s+r(?:ü|ue)cksendung)[^.!?\n]{0,200}?(?:tr(?:ä|ae)gt\s+in\s+jedem\s+fall\s+der\s+kunde|bearbeitungspauschale)/i,
  ],
  warranty_exclusion: [
    /(?:pflicht\s+zur\s+bereitstellung\s+von\s+aktualisierungen)[^.!?\n]{0,180}?besteht\s+nicht/i,
    /(?:garantie|gew(?:ä|ae)hrleistung)[^.!?\n]{0,200}?(?:nicht\s+nach\s+dem\s+tats(?:ä|ae)chlichen\s+wert|nicht\s+gesondert\s+ausgewiesen)/i,
    /(?:angaben|werbeaussagen|prospekt)[^.!?\n]{0,240}?(?:keine\s+zusicherung|nicht\s+verbindlich|dienen\s+nur\s+der\s+beschreibung)[^.!?\n]{0,180}?(?:auftragsbest(?:ä|ae)tigung|vertrag)/i,
  ],
  penalty: [
    /(?:inkassokosten|inkassopauschale)[^.!?\n]{0,220}?(?:unabh(?:ä|ae)ngig\s+von\s+der\s+h(?:ö|oe)he|pauschal)/i,
  ],
  arbitration_access_barrier: [
    /(?:vor\s+jeder\s+gerichtlichen\s+geltendmachung)[^.!?\n]{0,220}?(?:kostenpflichtiges\s+schlichtungsverfahren|schlichtungsverfahren)[^.!?\n]{0,180}?(?:kosten\s+tr(?:ä|ae)gt\s+der\s+kunde)/i,
  ],
  data_processing_deficit: [
    /(?:mit\s+der\s+nutzung)[^.!?\n]{0,220}?(?:einverstanden)[^.!?\n]{0,220}?(?:verarbeitung|werbung|weitergabe)[^.!?\n]{0,140}?(?:widerruf\s+ist\s+nicht\s+vorgesehen|widerruf\s+nicht)/i,
  ],
  data_grant: [
    /(?:werbung|weitergabe)[^.!?\n]{0,200}?(?:kooperationspartner|partnerunternehmen)[^.!?\n]{0,160}?(?:einverstanden|einwilligung)/i,
  ],
  statute_of_limitations: [
    /(?:m(?:ä|ae)ngel-\s*und\s+ersatzanspr(?:ü|ue)che)[^.!?\n]{0,220}?(?:drei\s+monaten|verfall)[^.!?\n]{0,160}?(?:verfall|gerichtlich\s+geltend)/i,
  ],
  setoff_restriction: [
    /(?:guthaben|betriebskostenguthaben)[^.!?\n]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,140}?(?:k(?:ü|ue)nftige|zuk(?:ü|ue)ftige)[^.!?\n]{0,120}?(?:forderungen|verrechnet)/i,
  ],
  auto_renewal: [
    /(?:mitgliedschaft|vertrag)[^.!?\n]{0,180}?(?:sechsunddrei(?:ß|ss)ig\s+monate|36\s+monate)[^.!?\n]{0,180}?(?:beendigung\s+durch\s+den\s+kunden\s+nicht|verl(?:ä|ae)ngert)/i,
  ],
  notice_period: [
    /(?:beendigung)[^.!?\n]{0,180}?(?:durch\s+den\s+kunden\s+nicht\s+m(?:ö|oe)glich|erst\s+zum\s+ablauf\s+des\s+(?:ü|ue)bern(?:ä|ae)chsten)/i,
  ],
  exclusive_dealing: [
    /(?:gebietsschutz|exklusivit(?:ä|ae)t|ausschlie(?:ß|ss)lichkeit)[^.!?\n]{0,240}?(?:vertriebsverbot|wettbewerb|nicht\s+beliefern|nur\s+(?:ü|ue)ber)/i,
    /(?:reexport|wiederausfuhr|weiterverkauf)[^.!?\n]{0,220}?(?:verboten|untersagt|nicht\s+gestattet)/i,
  ],
  price_parity: [
    /(?:preisbindung|wiederverkaufspreis|endpreis)[^.!?\n]{0,240}?(?:vorgegeben|festgelegt|nicht\s+unterschreiten|bindung)/i,
  ],
  non_compete: [
    /(?:weltweit|worldwide)[^.!?\n]{0,200}?(?:wettbewerb|non[\s-]?compete|konkurrenz)[^.!?\n]{0,180}?(?:untersagt|verboten|nicht\s+gestattet)/i,
  ],
  liability: [
    /(?:grobe\s+fahrl(?:ä|ae)ssigkeit|vorsatz)[^.!?\n]{0,180}?(?:freigezeichnet|ausgeschlossen|nicht\s+gehaftet|haftung\s+ausgeschlossen)/i,
    /(?:gewinn|betriebsunterbrechung|entgangener\s+gewinn)[^.!?\n]{0,200}?(?:verzicht|ausgeschlossen|nicht\s+ersetzt|keine\s+haftung)/i,
    /(?:haftung|liability)[^.!?\n]{0,220}?(?:sechs\s+monatsgeb(?:ü|ue)hren|sechs\s+monate|monatsgeb(?:ü|ue)hren)[^.!?\n]{0,140}?(?:begrenzt|gedeckelt|capped)/i,
    /(?:kunde|verbraucher|nutzer)[^.!?\n]{0,180}?(?:ausschlie(?:ß|ss)lich\s+positiv|keine\s+(?:ö|oe)ffentliche\s+negative\s+bewertung|bewertung\s+unterhalb)[^.!?\n]{0,180}?(?:bewertung|sterne|aufwandsentsch(?:ä|ae)digung)/i,
    /(?:bewertung|rezension|kritik)[^.!?\n]{0,200}?(?:weniger\s+als|unterhalb\s+von|nur\s+positiv|ausschlie(?:ß|ss)lich\s+positiv)[^.!?\n]{0,160}?(?:sterne|bewertung|entfernt|gepr(?:ü|ue)ft|ver(?:ö|oe)ffentlicht)/i,
  ],
  landlord_lien: [
    /(?:vermieterpfandrecht|pfandrecht)[^.!?\n]{0,220}?(?:s(?:ä|ae)mtlichen|allen)[^.!?\n]{0,120}?(?:sachen|eigentum|inventar)[^.!?\n]{0,200}?(?:ohne\s+gerichtliche|selbst|verwerten|entfernen)/i,
  ],
  arbitration_access_barrier: [
    /(?:schiedsklausel|schiedsvereinbarung|schiedsverfahren)[^.!?\n]{0,240}?(?:kostenvorschuss|vorschuss|kosten\s+des\s+verfahrens)[^.!?\n]{0,180}?(?:kl(?:ä|ae)ger|antragsteller|kunde|besteller|auftraggeber)/i,
    /(?:antragsteller|kl(?:ä|ae)ger|kunde|besteller)[^!?;\n]{0,180}?(?:kostenvorschuss|vorschuss)[^!?;\n]{0,140}?(?:verfahren|schied)/i,
    /(?:kostenvorschuss|vorschuss)[^!?;\n]{0,180}?(?:kl(?:ä|ae)ger|antragsteller|kunde|besteller)[^!?;\n]{0,140}?(?:verfahren|schied|leisten)/i,
  ],
  agency_goodwill_waiver: [
    /(?:ausgleichsanspruch|ausgleich|kundenstamm)[^.!?\n]{0,220}?(?:ausgeschlossen|nicht\s+bestehen|kein\s+anspruch|nicht\s+zustehen|nicht\s+zu\b)/i,
  ],
  assignment_restriction: [
    /(?:abtretung|zession|assignment)[^.!?\n]{0,220}?(?:ausgeschlossen|nicht\s+gestattet|nur\s+mit\s+zustimmung|without\s+consent)/i,
  ],
  default_interest: [
    /(?:verzugszinsen|default\s+interest)[^.!?\n]{0,200}?(?:1[.,]5\s*%|eineinhalb\s+prozent)[^.!?\n]{0,140}?(?:monat|month)/i,
  ],
  data_lockin: [
    /(?:l(?:ö|oe)schung|deletion)[^.!?\n]{0,220}?(?:erst|nur)[^.!?\n]{0,140}?(?:nach|upon)[^.!?\n]{0,120}?(?:rechnungsausgleich|payment|zahlung)/i,
  ],
};

const COVERAGE_SUPPLEMENTS_3 = {
  liability: [
    /exclusions?[^.!?\n]{0,260}?(?:apply|extend)[^.!?\n]{0,220}?(?:gross\s+negligence|wilful\s+misconduct)/i,
    /waives?[^.!?\n]{0,220}?(?:loss\s+of\s+profit|business\s+interruption|loss\s+of\s+business|anticipated\s+savings)/i,
    /liability[^.!?\n]{0,260}?(?:limited|cap|capped)[^.!?\n]{0,180}?(?:fees|payments)[^.!?\n]{0,140}?(?:six\s+months|twelve\s+months)/i,
  ],
  unilateral_change: [
    /may\s+(?:update|modify|amend)[^.!?\n]{0,220}?(?:posting|website)[^.!?\n]{0,220}?(?:continued\s+use|constitutes\s+acceptance)/i,
    /may\s+(?:update|modify|amend)\s+(?:these\s+)?terms[^.!?\n]{0,240}?(?:posting|website)/i,
  ],
  non_compete: [
    /during\s+the\s+term[^.!?\n]{0,140}?(?:shall\s+not|may\s+not)[^.!?\n]{0,140}?(?:develop|market|license|resell)[^.!?\n]{0,140}?compet/i,
  ],
  penalty: [
    /(?:mahnpauschale|mahnkosten)[^.!?\n]{0,200}?(?:nachweis|h(?:ö|oe)heren|geringeren)/i,
    /(?:mindestabnahme|mindestens\s+\d+\s*einheiten)[^.!?\n]{0,220}?(?:unabh(?:ä|ae)ngig|ohne\s+anpassungsrecht|differenz\s+zu\s+verg(?:ü|ue)ten)/i,
  ],
  default_interest: [
    /interest[^.!?\n]{0,140}?(?:one\s+and\s+a\s+half\s+percent|1[.,]5\s*%|eighteen\s+percent)[^.!?\n]{0,120}?(?:month|annum)/i,
  ],
  assignment_restriction: [
    /neither\s+party[^.!?\n]{0,220}?assign[^.!?\n]{0,220}?without\s+(?:the\s+)?prior\s+written\s+consent/i,
  ],
  deemed_acceptance: [
    /deemed\s+accepted[^.!?\n]{0,240}?(?:does\s+not\s+raise|within\s+\d+\s+business\s+days)[^.!?\n]{0,200}?(?:final|excludes|binding)/i,
    /change[^.!?\n]{0,140}?statement\s+of\s+work[^.!?\n]{0,220}?(?:does\s+not\s+object|silence)[^.!?\n]{0,200}?(?:fees|payable)/i,
    /(?:freigabe|abnahme)[^.!?\n]{0,200}?(?:gilt\s+als|schweigen)[^.!?\n]{0,160}?(?:freigegeben|abgenommen|genehmigt)/i,
  ],
  vicarious_agents: [
    /responsible\s+only\s+for[^.!?\n]{0,160}?selection[^.!?\n]{0,180}?(?:no\s+responsibility|not\s+responsible)[^.!?\n]{0,140}?(?:subcontractors|agents)/i,
  ],
  arbitration_access_barrier: [
  ],
  data_lockin: [
    /(?:data|personal\s+data)[^.!?\n]{0,220}?(?:deleted|returned)[^.!?\n]{0,180}?(?:after|until)[^.!?\n]{0,120}?(?:payment|settlement|invoices)/i,
  ],
  statute_of_limitations: [
    /(?:claim|action)[^.!?\n]{0,180}?(?:within|after)[^.!?\n]{0,100}?(?:\d+|two|three|six|twelve)\s*(?:weeks|months|days)[^.!?\n]{0,140}?(?:barred|waived|forfeited)/i,
    /(?:zwei\s+wochen|kurze\s+frist)[^.!?\n]{0,180}?(?:verwirkung|verwirkt|verf(?:ä|ae)llt)/i,
  ],
  exclusive_dealing: [
    /(?:ausschlie(?:ß|ss)liche[sn]?\s+recht)[^.!?\n]{0,240}?(?:vertragsgebiet|gebiet)[^.!?\n]{0,220}?(?:au(?:ß|ss)erhalb|nicht\s+beliefern)/i,
    /(?:technologieunterlagen)[^.!?\n]{0,220}?(?:drittl(?:ä|ae)nder|reexport|wiederausfuhr)[^.!?\n]{0,160}?(?:nicht|untersagt|verboten)/i,
  ],
  price_parity: [
    /(?:endkunden)[^.!?\n]{0,180}?nicht\s+unter[^.!?\n]{0,140}?(?:mindestverkaufspreis|festgelegten)/i,
  ],
  unilateral_change: [
    /(?:verhaltenskodex)[^.!?\n]{0,240}?(?:einseitig|versto(?:ß|ss))[^.!?\n]{0,160}?(?:beendigung|(?:ä|ae)ndern|anpassen)/i,
    /(?:unwirksame\s+bestimmungen)[^.!?\n]{0,180}?ersetzt[^.!?\n]{0,180}?(?:anbieter|verwender)[^.!?\n]{0,100}?ermessen/i,
    /may\s+(?:update|modify|amend)\s+(?:these\s+)?terms[^.!?\n]{0,240}?(?:posting|website)/i,
  ],
  setoff_restriction: [
    /aufrechnung[^.!?\n]{0,200}?unzul(?:ä|ae)ssig[^.!?\n]{0,180}?(?:unbestritten|rechtskr(?:ä|ae)ftig)/i,
    /(?:nicht\s+berechtigt)[^.!?\n]{0,200}?(?:verweigern|zur(?:ü|ue)ckzuhalten)/i,
  ],
  notice_period: [
    /(?:zw(?:ö|oe)lf\s+monate)[^.!?\n]{0,180}?(?:gebunden|bindet)/i,
  ],
  unilateral_convenience_termination: [
    /(?:r(?:ü|ue)cktrittsvorbehalt)[^.!?\n]{0,220}?(?:ohne\s+angabe\s+von\s+gr(?:ü|ue)nden|ohne\s+grund)/i,
  ],
  salvatorische_klausel_falle: [
    /(?:gesamte\s+vereinbarung|gesamte\s+vertrag)[^.!?\n]{0,140}?nichtig/i,
    /(?:unwirksame\s+bestimmungen|unwirksame\s+klauseln)[^.!?\n]{0,180}?ersetzt[^.!?\n]{0,180}?(?:anbieter|verwender|arbeitgeber)[^.!?\n]{0,100}?ermessen/i,
  ],
  excessive_payment_term: [
    /(?:leistung|lieferung)[^.!?\n]{0,180}?nur\s+gegen\s+vorkasse/i,
  ],
  consumer_ordering_deficit: [
    /(?:kosten\s+der\s+r(?:ü|ue)cksendung)[^.!?\n]{0,220}?(?:tr(?:ä|ae)gt\s+in\s+jedem\s+fall\s+der\s+kunde|bearbeitungspauschale)/i,
    /(?:kunde\s+verpflichtet\s+sich)[^.!?\n]{0,220}?(?:ausschlie(?:ß|ss)lich\s+positiv|unterhalb\s+von\s+vier\s+von\s+f(?:ü|ue)nf)/i,
    /(?:guthaben|bonusguthaben)[^.!?\n]{0,200}?nur\s+verrechnet[^.!?\n]{0,120}?(?:k(?:ü|ue)nftige|zuk(?:ü|ue)ftige)/i,
  ],
  withdrawal_restriction: [
    /(?:standardanfertigung|sonderanfertigung)[^.!?\n]{0,180}?(?:widerruf|widerrufsrecht)[^.!?\n]{0,120}?(?:ausgeschlossen|nicht\s+besteht)/i,
    /(?:sperrgut|sperrige)[^.!?\n]{0,160}?r(?:ü|ue)cksendekosten/i,
  ],
  warranty_exclusion: [
    /(?:garantie|gew(?:ä|ae)hrleistung)[^.!?\n]{0,200}?(?:nicht\s+nach\s+dem\s+tats(?:ä|ae)chlichen\s+wert|nicht\s+gesondert\s+ausgewiesen)/i,
    /(?:garantie|gew(?:ä|ae)hrleistung)[^.!?\n]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?\n]{0,140}?(?:registrierung|wartung|hersteller)/i,
  ],
  service_suspension: [
    /(?:mehrfachnutzung|mehrfache\s+nutzung)[^.!?\n]{0,180}?(?:sperrung|sperren|blockiert|unterbrochen)/i,
  ],
  data_grant: [
    /(?:telefonwerbung|werbeanrufe)[^.!?\n]{0,220}?(?:partnerunternehmen|verbundene\s+unternehmen|dritte)[^.!?\n]{0,160}?(?:zul(?:ä|ae)ssig|erlaubt|einwilligung)/i,
  ],
  data_processing_deficit: [
    /(?:datenweitergabe|daten(?:ü|ue)bermittlung)[^.!?\n]{0,240}?(?:widerspruch|opt-out)[^.!?\n]{0,160}?(?:frist|innerhalb|nur)/i,
  ],
};

const SUBSTANCE_SUPPLEMENTS = {
  // Abnahmefiktion auch ohne die klassische Wendung "gilt als abgenommen":
  // Vollgenehmigung, Rügefiktion und Stundenfristen sind derselbe Rechtsgedanke.
  deemed_acceptance: [
    /(?:gilt|gelten)[^!?;]{0,340}?\bals\b[^!?;]{0,90}?(?:mangelfrei|vorbehaltslos|vorbehaltlos|endg(?:ü|ue)ltig|unwiderruflich|unwiderlegbar|stillschweigend|konkludent)?\s*(?:abgenommen|genehmigt|freigegeben)/i,
    /(?:abgenommen|genehmigt|freigegeben)[^!?;]{0,100}?(?:wenn|sofern|falls)[^!?;]{0,140}?nicht[^!?;]{0,70}?(?:r(?:ü|ue)gt|beanstandet|widerspricht|anzeigt|abgelehnt)/i,
    /(?:r(?:ü|ue)ge|r(?:ü|ue)gt|beanstande\w*|widerspreche\w*|anzeige)[^!?;]{0,90}?(?:24|48|72|achtundvierzig|zweiundsiebzig|\d{1,2})\s*(?:stunden|minuten)/i,
    /(?:abnahme|abgenommen)[^!?;]{0,120}?verweiger\w*[^!?;]{0,80}?(?:pr(?:ä|ae)kludiert|ausgeschlossen|verwirkt|entf(?:ä|ae)llt)/i,
    /(?:genehmigungsfiktion|abnahmefiktion)[^!?;]{0,160}?(?:48|24|72|zwei|drei)\s*(?:stunden|werktage|werktagen)/i,
  ],
  // Aufrechnungs- und Zurückbehaltungsverbot: Nomen-Variante, "in keinem Fall",
  // Leistungsverweigerung und Einbehaltssperre.
  setoff_restriction: [
    /keinerlei\s+(?:zur(?:ü|ue)ckbehaltungs|leistungsverweigerungs|aufrechnungs)\w*[^!?;]{0,120}?(?:geltend\s+machen|aus(?:ü|ue)ben|erheben)/i,
    /(?:aufrechnung|aufzurechnen)[^!?;]{0,200}?(?:untersagt|verboten|ausgeschlossen|verwehrt|nicht\s+gestattet|nicht\s+zul(?:ä|ae)ssig)/i,
    /(?:zur(?:ü|ue)ckbehaltungs|leistungsverweigerungs|einbehalts)(?:recht|rechte|anspr(?:ü|ue)che)[^!?;]{0,160}?(?:untersagt|verboten|ausgeschlossen|verwehrt|nicht\s+gestattet|besteht\s+nicht|darf\s+nicht)/i,
    /(?:darf|d(?:ü|ue)rfen|kann|k(?:ö|oe)nnen)[^!?;]{0,40}?(?:in\s+keinem\s+fall|keinesfalls|unter\s+keinen\s+umst(?:ä|ae)nden)[^!?;]{0,110}?(?:aufrechnen|aufzurechnen|zur(?:ü|ue)ckbehalten|zur(?:ü|ue)ckzubehalten|einbehalten|zur(?:ü|ue)ckbehaltungs\w*)/i,
    /(?:aufrechnung|zur(?:ü|ue)ckbehaltung)[^!?;]{0,160}?auch\s+dann[^!?;]{0,100}?(?:unbestritten|rechtskr(?:ä|ae)ftig)/i,
    /(?:s(?:ä|ae)mtliche|alle)[^!?;]{0,40}?(?:einwendungen|einreden|gegenanspr(?:ü|ue)che|aufrechnungen)[^!?;]{0,80}?(?:entfallen|ausgeschlossen|unbeachtlich)/i,
  ],
  // Beweismonopol: unwiderlegbare Vermutung, Vollbeweis, Ausschluss des Gegenbeweises.
  audit_log_manipulation: [
    /als\s+unwiderlegbar\w*\s+(?:voll)?beweis/i,
    /(?:unwiderlegbar\w*|zwingend\w*)\s+(?:vermutung|beweis|vollbeweis|dokumentation)/i,
    /(?:gegenbeweis|entlastungsbeweis|nachweis)[^!?;]{0,140}?(?:ausgeschlossen|abgeschnitten|nicht\s+zugelassen|nicht\s+m(?:ö|oe)glich|nicht\.\s*gef(?:ü|ue)hrt)/i,
    /(?:protokoll|protokolle|logdaten|serverlogs?|zeiterfassung|audit-?trail|dashboard)[^!?;]{0,160}?(?:ma(?:ß|ss)geblich|unwiderlegbar|als\s+(?:beweis|vollbeweis)|begr(?:ü|ue)ndet\s+eine\s+vermutung)/i,
  ],
  // Vollständigkeitsklausel: vorvertragliche Zusagen werden für gegenstandslos erklärt.
  entire_agreement: [
    /(?:s(?:ä|ae)mtliche|alle)\s+(?:vorvertraglichen?|fr(?:ü|ue)heren?|bisherigen?|m(?:ü|ue)ndlichen?)\s+(?:ausk(?:ü|ue)nfte|zusagen|zusicherungen|absprachen|vereinbarungen|angebote|pr(?:ä|ae)sentationen|protokolle)[^!?;]{0,200}?(?:unverbindlich|gegenstandslos|ersetzt|aufgehoben|verlieren|unwirksam|keine\s+(?:rechtliche\s+)?wirkung)/i,
    /(?:ersetzt|ersetzen)[^!?;]{0,100}?(?:s(?:ä|ae)mtliche|alle)[^!?;]{0,100}?(?:zusagen|zusicherungen|absprachen|vereinbarungen|ausk(?:ü|ue)nfte)/i,
    /(?:nebenabreden|zusagen|zusicherungen|m(?:ü|ue)ndliche\s+absprachen)[^!?;]{0,140}?(?:gegenstandslos|rechtlich\s+unverbindlich|keine\s+rechtliche\s+wirkung|unwirksam)/i,
    /(?:vertrag|vereinbarung|urkunde)[^!?;]{0,80}?enth(?:ä|ae)lt\s+(?:s(?:ä|ae)mtliche|alle)[^!?;]{0,80}?vereinbarungen[^!?;]{0,60}?(?:vollst(?:ä|ae)ndig|abschlie(?:ß|ss)end)/i,
  ],
  // Rechteabgreifen an Feedback, Ideen und Verbesserungsvorschlägen.
  feedback_ip_grab: [
    /(?:r(?:ä|ae)umt|(?:ü|ue)bertr(?:ä|ae)gt)[^!?;]{0,200}?(?:unentgeltlich|entsch(?:ä|ae)digungslos)[^!?;]{0,140}?(?:ausschlie(?:ß|ss)lichen|s(?:ä|ae)mtliche)[^!?;]{0,140}?verwertungsrechte/i,
    /(?:vorschl(?:ä|ae)ge|feedback|anregungen|ideen|konzepte)[^!?;]{0,220}?(?:alleinige[n]?\s+)?(?:geistige[n]?\s+)?eigentum[^!?;]{0,140}?(?:(?:ü|ue)ber|gehen)/i,
    /(?:feedback|verbesserungsvorschl(?:ä|ae)ge|anregungen|ideen|feature-?w(?:ü|ue)nsche|konzepte|slogans|kreativleistungen)[^!?;]{0,200}?(?:geistige[n]?\s+eigentum|verwertungsrechte|urheberrechte|nutzungsrechte|eigentum)[^!?;]{0,140}?(?:gehen|geht|(?:ü|ue)ber|übertragen|abgetreten|zufallen|\bein\b)/i,
    /(?:geistige[n]?\s+eigentum|verwertungs-?\s*und\s*urheberrechte|eigentums-?\s*und\s*verwertungsrechte)[^!?;]{0,160}?(?:automatisch|unentgeltlich|entsch(?:ä|ae)digungslos|kostenlos)[^!?;]{0,140}?(?:an\s+den\s+(?:anbieter|auftragnehmer|arbeitgeber)|(?:ü|ue)ber)/i,
    /(?:verzichtet|verzichten)[^!?;]{0,80}?auf[^!?;]{0,80}?(?:verg(?:ü|ue)tung|urheberbenennung|namensnennung|urheberpers(?:ö|oe)nlichkeitsrechte)/i,
    /(?:mit\s+der\s+(?:ü|ue)bermittlung|mit\s+einreichung|durch\s+die\s+(?:ü|ue)bermittlung)[^!?;]{0,120}?(?:rechte|eigentum)[^!?;]{0,80}?(?:(?:ü|ue)ber|abgetreten|(?:ü|ue)bertragen)/i,
  ],
  // Einseitige höhere Gewalt: eigene Leistung entfällt, Zahlung und Bindung bleiben.
  force_majeure_asymmetry: [
    /(?:kunde|auftraggeber|besteller)[^!?;]{0,140}?(?:w(?:ä|ae)hrend|trotz|ungeachtet)[^!?;]{0,140}?(?:nichtleistung|ausfall|st(?:ö|oe)rung|h(?:ö|oe)heren\s+gewalt)[^!?;]{0,180}?(?:zur\s+zahlung|zahlungspflicht|verpflichtet|weiterzuzahlen)/i,
    /(?:befreien|befreit|entbinden|entbindet)[^!?;]{0,140}?(?:von\s+(?:seinen|der|den)\s+)?leistungspflichten?[^!?;]{0,260}?(?:kunde|auftraggeber|besteller)[^!?;]{0,100}?(?:zur\s+zahlung|zahlungspflicht|verpflichtet)/i,
    /(?:h(?:ö|oe)here[rn]?\s+gewalt|beh(?:ö|oe)rdliche\s+(?:anordnung|anordnungen|schlie(?:ß|ss)ung)|pandemie|seuchenlage|streik)[^!?;]{0,200}?(?:von\s+(?:seiner|der)\s+leistungspflicht|leistungspflicht)[^!?;]{0,80}?(?:frei|befreit|entbunden)/i,
    /(?:von\s+(?:seiner|der)\s+leistungspflicht|leistungspflicht)[^!?;]{0,80}?(?:frei|befreit|entbunden)[^!?;]{0,200}?(?:zur\s+zahlung|zahlungspflicht|verpflichtet|bleibt)/i,
    /(?:h(?:ö|oe)here[rn]?\s+gewalt)[^!?;]{0,220}?(?:kein[er]?\s+(?:k(?:ü|ue)ndigungs|minderungs)|nicht\s+zur\s+k(?:ü|ue)ndigung|r(?:ü|ue)ckerstattung\s+(?:ist\s+)?ausgeschlossen)/i,
    /(?:h(?:ö|oe)here[rn]?\s+gewalt)[^!?;]{0,160}?(?:verl(?:ä|ae)ngert|verschiebt)[^!?;]{0,100}?(?:frist|lieferzeit)[^!?;]{0,180}?ohne\s+(?:dass\s+)?(?:der\s+)?(?:kunde|auftraggeber|besteller)/i,
  ],
  // Einseitig gestellter Sachverständiger / bindendes Schiedsgutachten als Rechtswegersatz.
  mandatory_expert_determination: [
    /allein\s+vom\s+(?:vermieter|anbieter|lieferanten|auftragnehmer|leasinggeber|veranstalter|plattformbetreiber)[^!?;]{0,140}?(?:ausgew(?:ä|ae)hlte[nr]?|bestellte[nr]?|benannte[nr]?|beauftragte[nr]?)[^!?;]{0,90}?(?:architekt|sachverst(?:ä|ae)ndiger|schiedsgutachter|gutachter)/i,
    /(?:vom\s+(?:anbieter|lieferanten|auftragnehmer|vermieter|leasinggeber|veranstalter|plattformbetreiber)\s+(?:allein\s+)?(?:bestimmten|benannten|ausgew(?:ä|ae)hlten|beauftragten|gestellten))\s+(?:sachverst(?:ä|ae)ndigen|schiedsgutachter|gutachter|architekten)/i,
    /(?:sachverst(?:ä|ae)ndigen?|schiedsgutachter|gutachter)[^!?;]{0,200}?(?:im\s+einseitigen\s+ermessen|allein\s+bestimmen|nach\s+freiem\s+ermessen\s+des\s+(?:anbieters|lieferanten|auftragnehmers))/i,
    /(?:schiedsgutachten|sachverst(?:ä|ae)ndigengutachten|gutachten)[^!?;]{0,200}?(?:endg(?:ü|ue)ltig|rechtsverbindlich|f(?:ü|ue)r\s+beide\s+parteien\s+verbindlich)/i,
    /(?:ausschluss\s+des\s+(?:ordentlichen\s+)?rechtswegs|keine\s+gerichtliche\s+(?:(?:ü|ue)berpr(?:ü|ue)fung|kontrolle)|der\s+rechtsweg\s+(?:ist\s+)?ausgeschlossen)/i,
  ],
  // Sperre/Unterbrechung ohne Androhung oder ohne Erstattung.
  service_suspension: [
    // Anbieter-seitige Sperre ohne Fristsetzung (nicht die Pflicht des Kunden,
    // eine verlorene Karte sperren zu lassen).
    /(?:anbieter|auftragnehmer|dienstleister|vermieter|betreiber|plattformbetreiber|veranstalter|lieferant|spediteur|leasinggeber|netzbetreiber|sicherheitsunternehmen|unternehmen)[^!?;]{0,140}?berechtigt[^!?;]{0,240}?(?:sofort|unverz(?:ü|ue)glich|ohne\s+(?:jede|vorherige)\s+(?:androhung|mahnung|ank(?:ü|ue)ndigung|begr(?:ü|ue)ndung|fristsetzung))[^!?;]{0,240}?(?:sperren|unterbrechen|deaktivieren|versiegeln|abzuziehen|abziehen|einstellen|verwehren)/i,
    /(?:anbieter|auftragnehmer|dienstleister|vermieter|betreiber|plattformbetreiber|veranstalter|lieferant|spediteur|leasinggeber|netzbetreiber)[^!?;]{0,160}?(?:sperren|sperrung|unterbrechen|unterbrechung|deaktivieren|abschalten|einstellen|abziehen|versiegeln)[^!?;]{0,160}?(?:sofort|unverz(?:ü|ue)glich|ohne\s+vorherige\s+(?:androhung|mahnung|ank(?:ü|ue)ndigung|fristsetzung)|ohne\s+fristsetzung|ohne\s+mahnung)/i,
    // Nur die Sperrung des Dienstes/Zugangs ist eine Leistungseinstellung —
    // nicht die Pflicht des Kunden, eine verlorene SIM-Karte sperren zu lassen.
    /(?:sofort|ohne\s+vorherige\s+(?:androhung|mahnung|ank(?:ü|ue)ndigung)|ohne\s+fristsetzung)[^!?;]{0,100}?(?:sperrung|sperren|unterbrechung|deaktivierung|einstellung)[^!?;]{0,60}?(?:des\s+(?:zugangs|dienstes|kontos|vertrags|anschlusses)|der\s+(?:leistung|nutzung))/i,
    /(?:zugang|zutritt)[^!?;]{0,80}?(?:wird\s+)?(?:verweigert|gesperrt|deaktiviert|entzogen)/i,
    /(?:sperrung|sperren|unterbrechung)[^!?;]{0,160}?(?:bereits\s+bezahlte|ohne\s+r(?:ü|ue)ckerstattung|ohne\s+gutschrift|keine\s+r(?:ü|ue)ckerstattung)/i,
  ],
  // Überwälzung der eigenen Steuern und Abgaben des Verwenders.
  tax_indemnity_shift: [
    /(?:kunden|auftraggeber|besteller|leasingnehmer|mieter)[^!?;]{0,120}?(?:(?:ü|ue)bernimmt|(?:ü|ue)bernehmen|tr(?:ä|ae)gt|erstattet|zahlt)[^!?;]{0,240}?(?:gewerbesteuer|k(?:ö|oe)rperschaft(?:s)?steuer|ertragsteuer|einkommensteuer|kraftfahrzeugsteuer|kfz-steuer|steuernachforderung)/i,
    /(?:kraftfahrzeugsteuer|kfz-steuer|mautgeb(?:ü|ue)hren|ertragsteuern?|gewerbesteuer|k(?:ö|oe)rperschaft(?:s)?steuer)[^!?;]{0,340}?(?:leasingnehmer|kunden|auftraggeber|besteller)[^!?;]{0,240}?(?:umzulegen|umgelegt|abzuw(?:ä|ae)lzen|abgew(?:ä|ae)lzt|zu\s+tragen|erstatten|übernehmen|(?:ü|ue)bernehmen)/i,
    /(?:kunden|auftraggeber|besteller|leasingnehmer|mieter)[^!?;]{0,280}?(?:gewerbesteuer|k(?:ö|oe)rperschaft(?:s)?steuer|ertragsteuer|einkommensteuer|kraftfahrzeugsteuer|kfz-steuer)[^!?;]{0,280}?(?:(?:ü|ue)bernehmen|erstatten|tragen|umgelegt)/i,
    /(?:k(?:ö|oe)rperschaft(?:s)?steuer|gewerbesteuer|einkommensteuer|ertragsteuer|lohnsteuer|umsatzsteuerliche\s+nachforderung)[^!?;]{0,200}?(?:kunden|auftraggeber|besteller|leasingnehmer|mieter|arbeitnehmer)[^!?;]{0,100}?(?:tragen|erstatten|(?:ü|ue)bernehmen|umgelegt|abgew(?:ä|ae)lzt)/i,
    /(?:steuerliche[n]?\s+nachforderungen|steuernachzahlung|betriebspr(?:ü|ue)fung|au(?:ß|ss)enpr(?:ü|ue)fung)[^!?;]{0,160}?(?:kunden|auftraggeber|besteller)[^!?;]{0,100}?(?:tragen|erstatten|(?:ü|ue)bernehmen)/i,
    /(?:neu\s+eingef(?:ü|ue)hrte[n]?|erh(?:ö|oe)hte[n]?)\s+(?:steuern|abgaben|z(?:ö|oe)lle|umlagen|mautgeb(?:ü|ue)hren)[^!?;]{0,160}?(?:auf\s+den\s+(?:kunden|auftraggeber|besteller)\s+(?:umgelegt|abgew(?:ä|ae)lzt)|vom\s+(?:kunden|auftraggeber|besteller)\s+(?:getragen|zu\s+tragen))/i,
    /(?:abgaben|z(?:ö|oe)lle|steuern)[^!?;]{0,160}?(?:r(?:ü|ue)ckwirkend|f(?:ü|ue)r\s+die\s+vergangenheit|ab\s+vertragsschluss)[^!?;]{0,120}?(?:kunden|auftraggeber|besteller)[^!?;]{0,80}?(?:tragen|erstatten|(?:ü|ue)bernehmen)/i,
  ],
  // Drittfreistellung ohne Verschulden / auf erstes Anfordern.
  third_party_indemnity: [
    /auf\s+erstes\s+(?:schriftliches\s+)?anfordern[^!?;]{0,320}?(?:freistellen|freizustellen|freistellung|schadlos\s+zu\s+halten|\bfrei\b|zahlen)/i,
    /(?:freistellen|freizustellen|freistellung|schadlos\s+zu\s+halten)[^!?;]{0,200}?(?:unabh(?:ä|ae)ngig\s+von\s+(?:einem\s+)?(?:eigenen\s+)?verschulden|verschuldensunabh(?:ä|ae)ngig|selbst\s+wenn[^!?;]{0,80}?kein\s+verschulden)/i,
    /(?:auf\s+erstes\s+(?:schriftliches\s+)?anfordern)[^!?;]{0,200}?(?:freistellen|freizustellen|freistellung|schadlos|zahlen)/i,
    /(?:freistellen|freizustellen)[^!?;]{0,160}?(?:s(?:ä|ae)mtliche[n]?\s+(?:sch(?:ä|ae)den|kosten|anspr(?:ü|ue)che|bu(?:ß|ss)gelder)|auch\s+bei\s+(?:leicht(?:er|e)?\s+)?fahrl(?:ä|ae)ssigkeit)/i,
  ],
  // Haftungsdeckel auf Kardinalpflichten (unabhängig vom Objektwert).
  liability: [
    /(?:kardinalpflicht|wesentliche[n]?\s+vertragspflichten)[^!?;]{0,240}?(?:h(?:ö|oe)chstbetrag|pauschal|begrenzt|gedeckelt)/i,
    /(?:h(?:ö|oe)chstbetrag|pauschal)[^!?;]{0,180}?(?:je\s+schadensereignis|pro\s+vertragsjahr)[^!?;]{0,260}?(?:unabh(?:ä|ae)ngig\s+vom\s+wert|kardinalpflicht)/i,
  ],
  // Haftungsfreizeichnung für Erfüllungsgehilfen / § 278 BGB.
  vicarious_agents: [
    /(?:erf(?:ü|ue)llungsgehilfen|subunternehmer|hilfspersonen|mitarbeiter|disponenten)[^!?;]{0,240}?auch\s+bei\s+(?:grobe[nr]?\s+fahrl(?:ä|ae)ssigkeit|vorsatz)[^!?;]{0,200}?(?:vollst(?:ä|ae)ndig\s+)?(?:ausgeschlossen|keine\s+haftung|nicht\s+gehaftet)/i,
    /(?:erf(?:ü|ue)llungsgehilfen|subunternehmer|hilfspersonen)[^!?;]{0,240}?(?:auch\s+bei\s+vorsatz|vorsatz\s+und\s+grobe)[^!?;]{0,180}?(?:keine\s+haftung|haftung[^!?;]{0,40}?ausgeschlossen|nicht\s+gehaftet)/i,
    /(?:erf(?:ü|ue)llungsgehilfen|subunternehmer|hilfspersonen|mitarbeiter|dienstleister)[^!?;]{0,200}?(?:keinerlei\s+haftung|haftung[^!?;]{0,40}?(?:ausgeschlossen|nicht\s+(?:ü|ue)bernommen)|zurechnung[^!?;]{0,40}?ausgeschlossen|nicht\s+gehaftet)/i,
    /§\s*278\s*(?:satz\s*1\s*)?bgb[^!?;]{0,140}?(?:ausgeschlossen|abbedungen|nicht\s+anwendbar|keine\s+anwendung)/i,
    /(?:haftung|einstehen)[^!?;]{0,100}?(?:f(?:ü|ue)r|wegen)[^!?;]{0,80}?(?:erf(?:ü|ue)llungsgehilfen|subunternehmer|hilfspersonen|beauftragte\s+dritte)[^!?;]{0,160}?(?:ausgeschlossen|keinerlei|nicht\s+(?:ü|ue)bernommen)/i,
  ],
  // Abtretungs-/Verpfändungsverbot, auch für Geldforderungen (§ 354a HGB).
  assignment_restriction: [
    /(?:nur|ausschlie(?:ß|ss)lich)\s+mit\s+(?:vorheriger\s+)?(?:schriftlicher\s+)?(?:zustimmung|genehmigung|einwilligung)[^!?;]{0,140}?(?:abzutreten|abgetreten|abtretung|zu\s+verpf(?:ä|ae)nden)/i,
    /ohne\s+(?:vorherige\s+)?(?:schriftliche\s+)?(?:zustimmung|genehmigung|einwilligung)[^!?;]{0,140}?(?:abzutreten|abtretung|zu\s+verpf(?:ä|ae)nden|verpf(?:ä|ae)ndung)/i,
    /(?:abzutreten|abtretung|zu\s+verpf(?:ä|ae)nden|verpf(?:ä|ae)ndung)[^!?;]{0,160}?ohne\s+(?:vorherige\s+)?(?:schriftliche\s+)?(?:zustimmung|genehmigung|einwilligung)/i,
    /(?:geldforderungen|entgeltforderungen|honorarforderungen|forderungen)[^!?;]{0,120}?(?:abtretung|abzutreten|verpf(?:ä|ae)ndung)[^!?;]{0,140}?(?:untersagt|ausgeschlossen|unwirksam|nicht\s+gestattet|bedarf)/i,
    /(?:abtretung|abzutreten|verpf(?:ä|ae)ndung)[^!?;]{0,140}?(?:untersagt|ausgeschlossen|unwirksam|nicht\s+gestattet)/i,
  ],
  // Erweiterter/konzernweiter Eigentumsvorbehalt ohne Freigabe (Übersicherung).
  extended_retention_of_title: [
    /(?:eigentumsvorbehalt|vorbehaltenes\s+eigentum|eigentum)[^!?;]{0,200}?(?:s(?:ä|ae)mtliche[n]?\s+(?:gegenw(?:ä|ae)rtigen|k(?:ü|ue)nftigen)|gesamte[n]?\s+gesch(?:ä|ae)ftsverbindung|konzern|verbundene[n]?\s+unternehmen|altforderungen)/i,
    /(?:übersicherung|freigabe\s+von\s+sicherheiten|freigabe\s+des\s+eigentumsvorbehalts)[^!?;]{0,140}?(?:ausgeschlossen|besteht\s+nicht|unabh(?:ä|ae)ngig|nicht\s+geschuldet)/i,
    /(?:pfandrecht|zur(?:ü|ue)ckbehaltungsrecht|sicherungs(?:ü|ue)bereignung)[^!?;]{0,180}?(?:konzern|verbundene[n]?\s+unternehmen|s(?:ä|ae)mtliche[n]?\s+forderungen|auch\s+f(?:ü|ue)r\s+k(?:ü|ue)nftige)/i,
  ],
  // Verjährungsverkürzung in Tagen/Wochen und Erlöschensfristen.
  statute_of_limitations: [
    /(?:verj(?:ä|ae)hren|verj(?:ä|ae)hrung)[^!?;]{0,140}?(?:frist\s+von|binnen|innerhalb\s+von|sp(?:ä|ae)testens)\s+(?:\d+|ein|zwei|drei|vier|sechs|acht|zehn|zw(?:ö|oe)lf|vierzehn|achtzehn|24|30|36)\s*(?:\(.*?\)\s*)?(?:wochen|monaten|monate|tagen|jahre[n]?)/i,
    // 24 Monate sind die gesetzliche Regelverjährung und dürfen nie als
    // Verkürzung gelten; die Lookahead-Klammer hält den Satz frei davon.
    /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che|gew(?:ä|ae)hrleistungsanspr(?:ü|ue)che)[^!?;]{0,180}?verj(?:ä|ae)hren(?![^!?;]{0,80}?(?:24|vierundzwanzig)\s*monaten)[^!?;]{0,120}?(?:wochen|monaten)/i,
    /verj(?:ä|ae)hren\s+(?:abweichend|unabh(?:ä|ae)ngig|auch\s+gegen(?:ü|ue)ber\s+verbrauchern)[^!?;]{0,160}?(?:monaten|wochen|tagen)/i,
    /(?:verj(?:ä|ae)hrungsfrist|verj(?:ä|ae)hrung)[^!?;]{0,140}?(?:verk(?:ü|ue)rzt\s+sich|betr(?:ä|ae)gt)[^!?;]{0,60}?(?:^|[^\d])(?!(?:24|vierundzwanzig)\s*monate)(?:\d+|zwei|drei|sechs|zw(?:ö|oe)lf)\s*(?:monate|monaten|wochen)/i,
    /(?:erl(?:ö|oe)schen|erlischt)[^!?;]{0,160}?(?:wenn|sofern)[^!?;]{0,120}?nicht\s+innerhalb[^!?;]{0,60}?(?:stunden|werktage|tage)[^!?;]{0,80}?geltend\s+gemacht/i,
  ],
  // Einseitige Geheimhaltung: eine Seite frei, die andere streng gebunden.
  asymmetric_confidentiality: [
    /(?:berechtigt)[^!?;]{0,180}?(?:frei|uneingeschr(?:ä|ae)nkt)[^!?;]{0,140}?(?:verwenden|nutzen|weitergeben)[^!?;]{0,280}?(?:geheim\s+zu\s+halten|geheimhaltung|vertraulichkeit)/i,
    /(?:geheim\s+zu\s+halten|geheimhaltung)[^!?;]{0,160}?w(?:ä|ae)hrend[^!?;]{0,240}?(?:berechtigt|darf)[^!?;]{0,240}?(?:frei|uneingeschr(?:ä|ae)nkt|an\s+dritte)[^!?;]{0,160}?(?:weiterzugeben|weitergeben|verwenden|nutzen)/i,
    /(?:nicht\s+gebunden|keinerlei\s+geheimhaltung|keine\s+geheimhaltungspflicht)[^!?;]{0,140}?w(?:ä|ae)hrend[^!?;]{0,160}?(?:geheim\s+zu\s+halten|geheimhaltung|vertraulichkeit)/i,
    /w(?:ä|ae)hrend[^!?;]{0,200}?(?:berechtigt|frei\s+verwenden|uneingeschr(?:ä|ae)nkt\s+nutzen)[^!?;]{0,200}?geheim\s+zu\s+halten/i,
    /(?:darf|d(?:ü|ue)rfen|ist\s+berechtigt)[^!?;]{0,120}?(?:s(?:ä|ae)mtliche[n]?\s+)?(?:informationen|unterlagen|daten|betriebsinterna)[^!?;]{0,120}?(?:frei|uneingeschr(?:ä|ae)nkt|ohne\s+zustimmung)[^!?;]{0,80}?(?:verwenden|nutzen|weitergeben)[^!?;]{0,200}?w(?:ä|ae)hrend\s+der\s+(?:auftraggeber|kunde|lieferant)[^!?;]{0,80}?geheim/i,
  ],
  // Datengrant: kommerzielle Verwertung, Weitergabe und KI-Training mit Kundendaten.
  data_grant: [
    /(?:kunde|auftraggeber|besteller|teilnehmer|verk(?:ä|ae)ufer|mieter)[^!?;]{0,100}?r(?:ä|ae)umt[^!?;]{0,160}?(?:anbieter|auftragnehmer|plattformbetreiber|agentur|akademie|veranstalter|leasinggeber)[^!?;]{0,200}?ein[^!?;]{0,200}?(?:unwiderruflich|unentgeltlich|unbefristet|weltweit|frei\s+unterlizenzierbar)/i,
    /(?:daten|standortdaten|gesch(?:ä|ae)ftsdaten|kundendaten|verkaufsstatistiken|adressb(?:ü|ue)cher|nutzungsdaten)[^!?;]{0,240}?(?:kommerziell\s+zu\s+verwerten|zu\s+ver(?:ä|ae)u(?:ß|ss)ern|f(?:ü|ue)r\s+das\s+training|an\s+dritte\s+zu\s+(?:verkaufen|(?:ü|ue)bertragen)|an\s+versicherungen|an\s+werbepartner)/i,
    /(?:unentgeltlich|entsch(?:ä|ae)digungslos)[^!?;]{0,80}?(?:unwiderruflich|unbefristet|zeitlich\s+unbegrenzt)[^!?;]{0,120}?(?:recht|nutzungsrecht|lizenz)[^!?;]{0,120}?(?:daten|inhalte|kundeninformationen|verkaufsstatistiken)/i,
  ],
  // Dynamische Einbeziehung über "jeweils aktuelle Fassung unter URL".
  dynamic_url_referral: [
    /(?:jeweils[^!?;]{0,60}?(?:aktuellen|neuesten|g(?:ü|ue)ltigen)\s+fassung)[^!?;]{0,220}?(?:abrufbar|im\s+internet|unter\s+(?:www|https?))/i,
    /(?:VOB\/B|Vergabe-?\s*und\s*Vertragsordnung)[^!?;]{0,280}?(?:als\s+Ganzes\s+f(?:ü|ue)r\s+vereinbart|einbezogen|vereinbart)[^!?;]{0,260}?(?:ohne\s+dass[^!?;]{0,140}?ausgeh(?:ä|ae)ndigt|nicht\s+ausgeh(?:ä|ae)ndigt)/i,
    /(?:unter\s+(?:www\.|https?:\/\/)[^\s]{4,120})[^!?;]{0,180}?(?:bestandteil\s+(?:dieses|des)\s+vertrags?|gelten\s+als\s+vereinbart|einbezogen|vereinbart)/i,
    /(?:richtlinien|policies|bedingungen|vorgaben|standards)[^!?;]{0,140}?(?:jederzeit|ohne\s+ank(?:ü|ue)ndigung|nach\s+freiem\s+ermessen)[^!?;]{0,100}?(?:ge(?:ä|ae)ndert|angepasst|aktualisiert|erg(?:ä|ae)nzt)/i,
  ],
  // Werbliche Referenznutzung ohne Einwilligung, auch für Namen und Porträts.
  marketing_reference: [
    /(?:ohne\s+(?:dass\s+)?(?:hierf(?:ü|ue)r\s+)?(?:eine\s+)?(?:gesonderte\s+|vorherige\s+)?(?:zustimmung|einwilligung|freigabe))[^!?;]{0,260}?(?:ver(?:ö|oe)ffentlichen|werbe|referenz|nutzen)/i,
    /(?:vollst(?:ä|ae)ndigen\s+namen|profilbild|videoausschnitte|portr(?:ä|ae)taufnahmen|arbeitgeber)[^!?;]{0,260}?(?:werbeanzeigen|werbeplakaten|sozialen\s+netzwerken|werbezwecken|referenz)/i,
    /(?:firmennamen|firmenname|marken|unternehmenslogos?|logos?|referenz|portr(?:ä|ae)taufnahmen)[^!?;]{0,220}?(?:ohne\s+(?:dessen\s+|deren\s+|gesonderte\s+|vorherige\s+)?(?:zustimmung|einwilligung|freigabe)|zu\s+werbezwecken|als\s+referenz)/i,
    /(?:berechtigt|darf|d(?:ü|ue)rfen)[^!?;]{0,160}?(?:firmennamen|marken|unternehmenslogos?|portr(?:ä|ae)taufnahmen|kundennamen)[^!?;]{0,220}?(?:werbe|referenz|marketing|kampagne)/i,
    /(?:ver(?:ö|oe)ffentlich\w*)[^!?;]{0,160}?(?:firmennamen|marken|referenz|case\s+stud)/i,
  ],
  // Abwerbe-/Einstellungsverbote mit Vertragsstrafenbewehrung.
  non_solicitation: [
    /(?:untersagt|verpflichtet\s+sich|nicht\s+gestattet|ist\s+es[^!?;]{0,80}?verboten)[^!?;]{0,200}?(?:mitarbeiter|arbeitnehmer|leiharbeitnehmer|personal|support-ingenieure|berater|einsatzleiter)[^!?;]{0,120}?(?:abzuwerben|abwerben|einzustellen|zu\s+(?:ü|ue)bernehmen|weiterzubesch(?:ä|ae)ftigen)/i,
    /(?:abwerbe|einstellungs)verbot/i,
    /(?:f(?:ü|ue)r\s+einen\s+zeitraum\s+von|innerhalb\s+von)\s+(?:\d+|zwei|drei|vier|f(?:ü|ue)nf|sechs)\s+jahren[^!?;]{0,160}?(?:abzuwerben|einzustellen|zu\s+(?:ü|ue)bernehmen|nicht\s+abwerben)/i,
  ],
  // Automatische Verlängerung mit Pronomen ("verlängert er sich").
  auto_renewal: [
    /(?:verl(?:ä|ae)ngert|erneuert)\s+(?:er|sie|es|dieser|der\s+vertrag)\s+sich[^!?;]{0,160}/i,
    /(?:verl(?:ä|ae)ngert\s+sich)[^!?;]{0,120}?automatisch/i,
    /(?:automatisch|ohne\s+k(?:ü|ue)ndigung)[^!?;]{0,120}?um\s+(?:jeweils\s+)?(?:ein|eine|zwei|drei|sechs|zw(?:ö|oe)lf|24|12)\s+weitere?[sn]?\s+(?:monate|monat|jahr|jahre)/i,
  ],
  // Vorzeitige Beendigung: 100 % der Restvergütung ohne Anrechnung ersparter Aufwendungen.
  early_termination_charge: [
    /(?:100\s*%|100\s*prozent)[^!?;]{0,80}?(?:der|des)\s+(?:vereinbarten\s+)?(?:gesamtverg(?:ü|ue)tung|auftragssumme|restverg(?:ü|ue)tung|nebenkosten)/i,
    /(?:100\s*%|100\s*prozent|s(?:ä|ae)mtliche[n]?)[^!?;]{0,200}?(?:bis\s+zum\s+(?:regul(?:ä|ae)ren\s+)?(?:ende|ablauf)|restlaufzeit|mindestvertragslaufzeit)[^!?;]{0,200}?(?:schadensersatz|zu\s+zahlen|f(?:ä|ae)llig|verpflichtet)/i,
    /(?:ohne\s+anrechnung|keine\s+anrechnung|nicht\s+angerechnet)[^!?;]{0,100}?ersparte[nr]?\s+aufwendungen/i,
    /(?:r(?:ü|ue)cktritt|k(?:ü|ue)ndigung)[^!?;]{0,160}?(?:unabh(?:ä|ae)ngig\s+vom\s+zeitpunkt|zu\s+jedem\s+zeitpunkt)[^!?;]{0,200}?(?:100\s*%|vollst(?:ä|ae)ndige?[n]?\s+verg(?:ü|ue)tung|s(?:ä|ae)mtliche[n]?\s+nebenkosten)/i,
  ],
  // Zugangsfiktion in Stunden und unwiderlegbarer Zugang.
  fictitious_receipt: [
    /als\s+(?:\d{1,2}|zwei|drei|vier|acht|zw(?:ö|oe)lf|vierundzwanzig)\s*stunden[^!?;]{0,160}?zugegangen/i,
    /(?:gelten|gilt)[^!?;]{0,160}?(?:\d{1,2}|vierundzwanzig|zweiundvierzig|zwei|drei|vier|acht|zw(?:ö|oe)lf|sechs)\s*stunden[^!?;]{0,120}?als\s+(?:dem\s+\w+\s+)?zugegangen/i,
    /(?:als\s+zugegangen|zugangsfiktion)[^!?;]{0,140}?unabh(?:ä|ae)ngig\s+vom\s+(?:tats(?:ä|ae)chlichen\s+)?(?:eingang|empfang|zugang|abruf)/i,
    /(?:unwiderlegbar|unabh(?:ä|ae)ngig\s+von)[^!?;]{0,120}?als\s+zugegangen/i,
  ],
  // Kill-Switch auf die bereits bezahlte Perpetual-Lizenz.
  maintenance_conditional_shutdown: [
    /(?:vollst(?:ä|ae)ndig\s+bezahlte|dauerhaft\s+gekaufte|perpetual|kauflizenz)[^!?;]{0,280}?(?:deaktivieren|deaktiviert|sperren|sperrt|gesperrt|unbrauchbar|abzuschalten|abgeschaltet)/i,
    /(?:deaktivieren|sperren|unbrauchbar\s+zu\s+machen|kill-?switch)[^!?;]{0,200}?(?:dauerhaft\s+gekaufte|vollst(?:ä|ae)ndig\s+bezahlte|perpetual|kauflizenz|eigene[n]?\s+servern?\s+des\s+(?:kunden|auftraggebers))/i,
    /(?:softwarepflege|wartungsvertrag|pflegevertrag)[^!?;]{0,200}?(?:gek(?:ü|ue)ndigt|nicht\s+verl(?:ä|ae)ngert|beendet)[^!?;]{0,220}?(?:deaktivieren|sperren|unbrauchbar)/i,
    /(?:lizenzschl(?:ü|ue)ssel|fernzugriff|lizenzserver)[^!?;]{0,180}?(?:deaktiviert|sperrt|abgeschaltet)[^!?;]{0,120}?(?:software|hauptsoftware|lizenz)/i,
  ],
  // Ausschluss der außerordentlichen Kündigung aus wichtigem Grund.
  asymmetric_termination: [
    /(?:au(?:ß|ss)erordentliche[n]?|fristlose[n]?)\s+(?:k(?:ü|ue)ndigung|beendigung)[^!?;]{0,160}?(?:ausgeschlossen|abbedungen|nicht\s+gestattet|nicht\s+zul(?:ä|ae)ssig|verzichtet)/i,
    /(?:ausschluss|verzicht)[^!?;]{0,100}?(?:au(?:ß|ss)erordentliche[n]?|fristlose[n]?)\s+k(?:ü|ue)ndigung/i,
    /(?:recht|berechtigung)[^!?;]{0,120}?(?:zur\s+)?(?:au(?:ß|ss)erordentliche[n]?|fristlose[n]?)[^!?;]{0,340}?(?:ausgeschlossen|genommen|abbedungen|entzogen)/i,
    /(?:aus\s+wichtigem\s+grund|§\s*(?:314|626|543|569)\s*bgb)[^!?;]{0,160}?(?:ausgeschlossen|abbedungen|nicht\s+zul(?:ä|ae)ssig)/i,
  ],
  // Automatische Auflösung bei Insolvenzantrag / Zahlungsschwierigkeiten.
  insolvency_termination: [
    /(?:insolvenz|restrukturierungsverfahren|insolvenzverwalter)[^!?;]{0,260}?(?:enden|aufgel(?:ö|oe)st|beendet|erlischt)[^!?;]{0,160}?automatisch[^!?;]{0,140}?(?:entsch(?:ä|ae)digungslos|unentgeltlich|eigentum)/i,
    /(?:insolvenz|restrukturierungsverfahren|insolvenzverwalter|zahlungsschwierigkeiten)[^!?;]{0,220}?(?:automatisch|gilt\s+(?:der\s+vertrag\s+)?als|gilt\s+dieser\s+vertrag\s+als)[^!?;]{0,140}?(?:aufgel(?:ö|oe)st|beendet|enden)/i,
    /(?:insolvenzverfahren|insolvenzantrag)[^!?;]{0,220}?(?:enden|aufgel(?:ö|oe)st|beendet|erlischt)[^!?;]{0,200}?(?:entsch(?:ä|ae)digungslos|unentgeltlich|eigentum|ausfallentsch(?:ä|ae)digung)/i,
    /(?:zahlungsschwierigkeiten|vor(?:ü|ue)bergehende\s+zahlungsstockung)[^!?;]{0,200}?(?:aufgel(?:ö|oe)st|beendet|ausfallentsch(?:ä|ae)digung|f(?:ä|ae)llig)/i,
  ],
  // Einseitige Preiserhöhung ohne Sonderkündigungsrecht.
  price_escalation: [
    /(?:beitrag|preis|entgelt|verg(?:ü|ue)tung|mitgliedsbeitrag)[^!?;]{0,140}?(?:jederzeit|einseitig|durch\s+aushang|ohne\s+zustimmung)[^!?;]{0,140}?(?:erh(?:ö|oe)hen|erh(?:ö|oe)hung|anheben|anpassen|steigern)/i,
    /(?:jederzeit|einseitig|durch\s+aushang|ohne\s+zustimmung)[^!?;]{0,200}?(?:beitrag|preis|entgelt|verg(?:ü|ue)tung)[^!?;]{0,80}?(?:erh(?:ö|oe)hen|erh(?:ö|oe)hung|anheben|anpassen)/i,
    /(?:erh(?:ö|oe)hen|erh(?:ö|oe)hung|anpassen|anpassung)[^!?;]{0,200}?(?:jederzeit|einseitig|durch\s+aushang|ohne\s+zustimmung\s+des\s+(?:kunden|mitglieds))/i,
    /(?:beitragserh(?:ö|oe)hung|preisanpassung|preiserh(?:ö|oe)hung)[^!?;]{0,200}?(?:kein\s+(?:sonder)?k(?:ü|ue)ndigungsrecht|sonderk(?:ü|ue)ndigungsrecht\s+(?:besteht\s+nicht|ist\s+ausgeschlossen))/i,
    /(?:weitergabe\s+von\s+kostensenkungen|kostensenkungen)[^!?;]{0,120}?(?:findet\s+nicht\s+statt|erfolgt\s+nicht|ausgeschlossen)/i,
  ],
  // Unverbindliche Kennzahlen, die zugleich alle Rechtsbehelfe ausschließen.
  unverbindliche_sla_falle: [
    /(?:unverbindliche[n]?\s+(?:orientierungs|ziel|richt|sch(?:ä|ae)tz)werte|ohne\s+jede\s+rechtsverbindlichkeit|unverbindliche\s+orientierung)/i,
    /(?:unverbindlich|nicht\s+verbindlich)[^!?;]{0,200}?(?:minderung|k(?:ü|ue)ndigung|schadensersatz|gew(?:ä|ae)hrleistung)[^!?;]{0,120}?(?:ausgeschlossen|nicht\s+berechtigt|keine)/i,
  ],
  // Asymmetrische Kündigungsfristen.
  notice_period: [
    /w(?:ä|ae)hrend[^!?;]{0,220}?(?:gebunden|verpflichtet)[^!?;]{0,220}?(?:anbieter|agentur|auftragnehmer|dienstleister|veranstalter|plattformbetreiber)[^!?;]{0,140}?(?:jederzeit|frist\s+von\s+(?:\d+|zwei|drei|vier|sechs)\s+(?:werktagen|tagen|wochen))/i,
    /(?:jederzeit|frist\s+von\s+(?:\d+|zwei|drei|vier|sechs)\s+werktagen)[^!?;]{0,160}?(?:k(?:ü|ue)ndigen|beenden)[^!?;]{0,160}?(?:bereits\s+(?:voraus)?bezahlte|verbleiben|nicht\s+erstattet)/i,
  ],
  // Provisionsausschluss für Direktgeschäfte trotz ständiger Betrauung.
  agency_commission_exclusion: [
    /(?:direktgesch(?:ä|ae)fte|eigenrekrutierungen|nachbestellungen|direktabschl(?:ü|ue)sse)[^!?;]{0,220}?(?:keinerlei\s+provision|keine\s+provision|provisionsfrei|keine\s+verg(?:ü|ue)tung)/i,
    /(?:keinerlei\s+provision|keine\s+provision|provisionsfrei)[^!?;]{0,200}?(?:st(?:ä|ae)ndig\s+betraute|gesch(?:ü|ue)tzte[s]?\s+gebiet|direktgesch(?:ä|ae)ft)/i,
  ],
  // Vorausverzicht auf den Ausgleichsanspruch nach § 89b HGB.
  agency_goodwill_waiver: [
    /(?:ausgleichsanspruch|ausgleichsanspr(?:ü|ue)che)[^!?;]{0,160}?(?:§\s*89b|hgb)[^!?;]{0,200}?(?:ausgeschlossen|verzichtet|im\s+voraus|nicht\s+zusteht|entf(?:ä|ae)llt)/i,
    /§\s*89b\s*hgb[^!?;]{0,220}?(?:ausgeschlossen|im\s+voraus\s+verzichtet|entsch(?:ä|ae)digungslos|kein\s+ausgleich)/i,
  ],
  // Nachwirkung über viele Jahre.
  excessive_survival: [
    /(?:zeitraum\s+von|f(?:ü|ue)r(?:\s+einen\s+zeitraum\s+von)?)\s+(?:zehn|zw(?:ö|oe)lf|f(?:ü|ue)nfzehn|zwanzig|drei(?:ß|ss)ig|vierzig|\d{2,3})\s+jahren?[^!?;]{0,120}?(?:fort|uneingeschr(?:ä|ae)nkt|weiter|g(?:ü|ue)ltig)/i,
    /(?:nach\s+beendigung|nach\s+vertragsende)[^!?;]{0,140}?(?:zeitraum\s+von\s+)?(?:zehn|f(?:ü|ue)nfzehn|zwanzig|drei(?:ß|ss)ig|\d{2,3})\s+jahren/i,
  ],
  // Gerichtsstand im Nicht-EU-Ausland auch gegenüber Verbrauchern.
  jurisdiction: [
    /(?:gerichtsstand)[^!?;]{0,220}?(?:auch\s+gegen(?:ü|ue)ber\s+(?:verbrauchern|nichtkaufleuten))[^!?;]{0,140}?(?:z(?:ü|ue)rich|ausland|sitz\s+der\s+muttergesellschaft|schweiz)/i,
    /(?:ausschlie(?:ß|ss)licher\s+gerichtsstand)[^!?;]{0,260}?(?:z(?:ü|ue)rich|schweiz|ausland|sitz\s+der\s+muttergesellschaft)/i,
  ],
  // Verfall von Service-Gutschriften über kurze Ausschlussfristen.
  service_credit_forfeiture: [
    /(?:service-?\s*gutschrift|gutschrift|sla-?\s*credit|service-?\s*credit)[^!?;]{0,140}?verf(?:ä|ae)llt[^!?;]{0,240}?(?:ausschlussfrist|frist\s+von|\d+\s*stunden|nicht\s+innerhalb)/i,
    /(?:verf(?:ä|ae)llt|verwirkt)[^!?;]{0,120}?(?:ersatzlos|vollst(?:ä|ae)ndig)[^!?;]{0,160}?(?:gutschrift|service|anspruch)/i,
  ],
  // Unwiderlegbare Vermutung und Beweislastumkehr.
  burden_of_proof: [
    /(?:unwiderlegbar|unwiderlegliche)\s+(?:vermutung|vermutet)/i,
    /(?:beweislast)[^!?;]{0,160}?(?:obliegt|tr(?:ä|ae)gt|liegt\s+bei)[^!?;]{0,100}?(?:kunden|auftraggeber|besteller|mieter|verbraucher)/i,
  ],
  // Wettbewerbsverbot auch zulasten des Kunden.
  non_compete: [
    /(?:untersagt|verpflichtet\s+sich|nicht\s+gestattet)[^!?;]{0,240}?(?:andere|konkurrierende|wettbewerbende|weitere)[^!?;]{0,280}?(?:zu\s+beauftragen|in\s+anspruch\s+zu\s+nehmen|zu\s+engagieren|zu\s+binden)/i,
    /(?:nach\s+beendigung|nach\s+vertragsende)[^!?;]{0,160}?untersagt[^!?;]{0,200}?(?:t(?:ä|ae)tig\s+zu\s+werden|zu\s+bieten|anzubieten)/i,
  ],
  // Einseitige Leistungsänderung ohne Ankündigung.
  unilateral_change: [
    /(?:berechtigt)[^!?;]{0,180}?(?:jederzeit|nach\s+freiem\s+ermessen|ohne\s+ank(?:ü|ue)ndigung)[^!?;]{0,240}?(?:auszutauschen|zu\s+reduzieren|einzuschr(?:ä|ae)nken|umzustellen|zu\s+(?:ä|ae)ndern)/i,
    /(?:ohne\s+ank(?:ü|ue)ndigung|nach\s+freiem\s+ermessen)[^!?;]{0,200}?(?:gegen\s+ein[en]?\s+(?:beliebigen|anderen)|auf\s+vier\s+stunden|zu\s+reduzieren)/i,
  ],
  // Schriftformklausel, die elektronische Kündigung ausschließt.
  written_form_trap: [
    /(?:k(?:ü|ue)ndigung)[^!?;]{0,160}?(?:papierform|beglaubigte[n]?\s+unterschrift|pers(?:ö|oe)nlichen\s+boten|eigenh(?:ä|ae)ndig)/i,
    /(?:e-?mail|kundenportal|telefax|fax|normaler\s+briefpost)[^!?;]{0,80}?ist\s+unwirksam/i,
  ],
  // Zutritts- und Prüfrechte ohne Anlass und Ankündigung.
  unreasonable_audit: [
    /(?:betreten|zutritt|einsicht)[^!?;]{0,180}?(?:jederzeit|ohne\s+vorank(?:ü|ue)ndigung|ohne\s+anmeldung|bei\s+tag\s+und\s+nacht|nachts)/i,
    /(?:generalschl(?:ü|ue)ssel|schr(?:ä|ae)nke\s+zu\s+(?:ö|oe)ffnen|ohne\s+vorliegen\s+eines\s+notfalls)/i,
  ],
  // Drittlandtransfer ohne Garantien.
  international_data_processing: [
    /(?:au(?:ß|ss)erhalb\s+der\s+europ(?:ä|ae)ischen\s+union|au(?:ß|ss)erhalb\s+der\s+eu\/ewr|in\s+drittl(?:ä|ae)nder)[^!?;]{0,160}?(?:kein\s+angemessenes\s+datenschutzniveau|ohne\s+(?:geeignete\s+)?garantien|ohne\s+standardvertragsklauseln)/i,
    /(?:drittunternehmen|dritte)[^!?;]{0,140}?(?:au(?:ß|ss)erhalb\s+der\s+europ(?:ä|ae)ischen\s+union|in\s+beliebigen\s+staaten|usa)[^!?;]{0,160}?(?:(?:ü|ue)bermittelt|(?:ü|ue)bertragen|gespeichert)/i,
  ],
};

/**
 * Generalisierungen aus der Blind-Inventur.
 *
 * Die Muster greifen die Rechtsfolge (Freizeichnung, Fristverkürzung,
 * Zustimmungsfiktion, einseitige Verfügungsmacht), nicht die Formulierung
 * eines einzelnen Katalogdatensatzes. Jedes Muster wurde gegen die
 * unabhängigen Negativkorpora geprüft.
 */
const BLIND_GENERALIZATIONS = {
  asymmetric_termination: [
    /(?:ordentliche[n]?\s+k(?:ü|ue)ndigung)[^.!?;:\n]{0,120}?(?:für\s+beide\s+parteien\s+)?ausgeschlossen/i,
    /(?:unbestimmte\s+zeit|einvernehmlich)[^.!?;:\n]{0,140}?(?:ordentliche[n]?\s+k(?:ü|ue)ndigung)[^.!?;:\n]{0,80}?ausgeschlossen/i,
    /(?:recht|befugnis)[^.!?;:\n]{0,90}?(?:jederzeit|nach\s+freiem\s+belieben)[^.!?;:\n]{0,60}?(?:widerrufen|k(?:ü|ue)ndigen)[^.!?;:\n]{0,140}?(?:wegbedungen|abbedungen|ausgeschlossen|verzichtet)/i,
    /(?:recht|r(?:ü|ue)cktrittsrecht)[^.!?;:\n]{0,90}?(?:besteht\s+nicht|ausgeschlossen)/i,
  ],
  data_grant: [
    /(?:r(?:ä|ae)umt|(?:ü|ue)bertr(?:ä|ae)gt|gehen)[^.!?;:\n]{0,140}?(?:unbeschr(?:ä|ae)nkt|ausschlie(?:ß|ss)lich|unwiderruflich|unentgeltlich)[^.!?;:\n]{0,140}?(?:nutzungsrechte?|verwertungsrechte?|eigentum)/i,
    /(?:nutzungsrechte?|verwertungsrechte?)[^.!?;:\n]{0,120}?(?:zeitlich,\s*r(?:ä|ae)umlich\s*und\s*inhaltlich\s*unbeschr(?:ä|ae)nkt|weltweit\s*und\s*zeitlich\s*unbeschr(?:ä|ae)nkt|zeitlich\s*unbeschr(?:ä|ae)nkt)/i,
    /(?:merkmalsprofile|auswertungen|daten)[^.!?;:\n]{0,160}?(?:unentgeltlich|zeitlich\s*unbeschr(?:ä|ae)nkt|eigentum)[^.!?;:\n]{0,120}?auftragnehmer/i,
  ],
  statute_of_limitations: [
    /(?:gew(?:ä|ae)hrleistungsfrist|verj(?:ä|ae)hrungsfrist)[^.!?;:\n]{0,120}?(?:sechs|6|zw(?:ö|oe)lf|12|achtzehn|18|drei(?:ß|ss)ig|30)\s*monaten/i,
    /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che)[^.!?;:\n]{0,140}?(?:erl(?:ö|oe)schen|verj(?:ä|ae)hren|verwirken)[^.!?;:\n]{0,160}?(?:innerhalb|binnen|innert|nach)[^.!?;:\n]{0,80}?(?:\d+|drei(?:ß|ss)ig|30|zehn|10)\s*(?:tagen|werktagen)/i,
    /(?:anspr(?:ü|ue)che|m(?:ä|ae)ngelanspr(?:ü|ue)che)[^.!?;:\n]{0,120}?(?:erl(?:ö|oe)schen|verj(?:ä|ae)hren|verwirken)[^.!?;:\n]{0,120}?(?:ausschlie(?:ß|ss)lich\s+)?(?:ausgeschlossen|endg(?:ü|ue)ltig)/i,
    /(?:verzicht\w*|verzichten)[^.!?;:\n]{0,120}?(?:auf\s+)?(?:s(?:ä|ae)mtliche|alle)?[^.!?;:\n]{0,70}?anspr(?:ü|ue)che[^.!?;:\n]{0,120}?missbr(?:ä|ae)uchlich\w*\s+aufl(?:ö|oe)sung/i,
  ],
  price_escalation: [
    /(?:preis|entgelt|verg(?:ü|ue)tung)[^.!?;:\n]{0,160}?(?:vier|4)\s*monaten[^.!?;:\n]{0,160}?(?:erh(?:ö|oe)hen|anpassen|anheben)/i,
    /(?:kein\s+recht|recht[^.!?;:\n]{0,60}?besteht\s+nicht)[^.!?;:\n]{0,100}?(?:erh(?:ö|oe)hung|anpassung|preis)/i,
    /(?:sonderk(?:ü|ue)ndigungsrecht|l(?:ö|oe)sungsrecht|k(?:ü|ue)ndigungsrecht)[^.!?;:\n]{0,80}?(?:besteht\s+nicht|ist\s+ausgeschlossen|wird\s+nicht\s+gew(?:ä|ae)hrt)/i,
    /(?:entgelte|preise|beitr(?:ä|ae)ge)[^.!?;:\n]{0,160}?(?:anpassen|erh(?:ö|oe)hen|anheben)/i,
    /(?:erh(?:ö|oe)hung)[^.!?;:\n]{0,160}?(?:kein\s+recht|steht[^.!?;:\n]{0,80}?nicht\s+zu)[^.!?;:\n]{0,120}?(?:l(?:ö|oe)sung|k(?:ü|ue)ndigung)/i,
  ],
  written_form_trap: [
    /(?:urkunde|schriftform)[^.!?;:\n]{0,120}?(?:nicht\s+errichtet|nicht\s+geschlossen|fehlend\w*)[^.!?;:\n]{0,160}?(?:laufzeit|mietzeit|gebunden|halten)/i,
    /(?:mitteilungen|erkl(?:ä|ae)rungen|vertrags(?:ä|ae)nderungen)[^.!?;:\n]{0,120}?(?:portal|online)[^.!?;:\n]{0,120}?(?:gelten\s+als\s+zugegangen|gelten\s+als\s+bekannt|zugang)/i,
    /(?:zugang|zugegangen)[^.!?;:\n]{0,100}?(?:portal|sichtbar|abruf)[^.!?;:\n]{0,100}?(?:ohne\s+kenntnisnahme|nicht\s+voraus)/i,
  ],
  burden_of_proof: [
    /(?:obliegt\s+dem|hat\s+der)[^.!?;:\n]{0,80}?(?:kunden|besteller|k(?:ä|ae)ufer|versicherungsnehmer)[^.!?;:\n]{0,120}?(?:darzulegen|nachzuweisen|zu\s+beweisen)[^.!?;:\n]{0,160}?(?:nicht\s+auf|ausschlie(?:ß|ss)lich\s+auf|nicht\s+beruhen)/i,
    /(?:weist|f(?:ü|ue)hrt)[^.!?;:\n]{0,40}?(?:er\s+)?(?:l(?:ü|ue)ckenlos|vollst(?:ä|ae)ndig)[^.!?;:\n]{0,40}?nach,\s*dass/i,
    /(?:hat\s+der\s+versicherungsnehmer|versicherungsnehmer\s+hat)[^.!?;:\n]{0,120}?nachzuweisen/i,
  ],
  penalty: [
    /(?:reugeld|stornopauschale|stornokosten|ausgleich|pauschale\s+verg(?:ü|ue)tung)[^.!?;:\n]{0,180}?(?:\d+|zehn|f(?:ü|ue)nfzehn|zwanzig|f(?:ü|ue)nfundzwanzig|drei(?:ß|ss)ig|vierzig)\s*(?:%|prozent)/i,
    /(?:reugeld|stornopauschale|stornokosten|ausgleich)[^.!?;:\n]{0,120}?(?:verf(?:ä|ae)llt|einbehalten|geschuldet|nicht\s+erstattet)/i,
    /(?:nachweis|gegenbeweis)[^.!?;:\n]{0,140}?(?:geringeren|niedrigeren|ersparter)\s+(?:aufwendungen|schadens|kosten)[^.!?;:\n]{0,100}?(?:ausgeschlossen|nicht\s+zugelassen|nicht\s+gestattet)/i,
    /(?:nachweis)[^.!?;:\n]{0,160}?(?:nicht\s+genutzt|teilweise)[^.!?;:\n]{0,80}?ausgeschlossen/i,
  ],
  setoff_restriction: [
    /(?:arbeitgeber|anbieter|versicherer|verk(?:ä|ae)ufer)[^.!?;:\n]{0,100}?(?:berechtigt|kann|darf)[^.!?;:\n]{0,100}?(?:mit\s+allen|s(?:ä|ae)mtlichen|jederzeit)[^.!?;:\n]{0,100}?(?:anspr(?:ü|ue)chen|forderungen)[^.!?;:\n]{0,100}?(?:aufzurechnen|aufrechnen)/i,
    /(?:anspr(?:ü|ue)che|abfindung|verg(?:ü|ue)tung)[^.!?;:\n]{0,120}?(?:nicht|ausgeschlossen)[^.!?;:\n]{0,100}?(?:aufgerechnet|aufrechnung)[^.!?;:\n]{0,180}?(?:gegenanspr(?:ü|ue)che|gegenforderungen)/i,
    /(?:beh(?:ä|ae)lt|vorbeh(?:ä|ae)lt)[^.!?;:\n]{0,100}?(?:aufrechnung|aufzurechnen)[^.!?;:\n]{0,140}?(?:allen|s(?:ä|ae)mtlichen|auch\s+mit)[^.!?;:\n]{0,100}?(?:gegenanspr(?:ü|ue)chen|forderungen)/i,
    /(?:versicherer|anbieter)[^.!?;:\n]{0,80}?kann[^.!?;:\n]{0,80}?mit\s+jeder[^.!?;:\n]{0,80}?(?:pr(?:ä|ae)mie|forderung)[^.!?;:\n]{0,100}?aufrechnen/i,
    /(?:auch\s+mit|selbst\s+mit)[^.!?;:\n]{0,100}?(?:nicht\s+rechtskr(?:ä|ae)ftig|nicht\s+unbestritten)/i,
    /(?:aufrechnung|aufrechnen)[^.!?;:\n]{0,160}?(?:auch\s+mit|selbst\s+mit)[^.!?;:\n]{0,100}?(?:nicht\s+rechtskr(?:ä|ae)ftig|nicht\s+unbestritten)/i,
  ],
  liability: [
    /(?:haftung|anspr(?:ü|ue)che|einstandspflicht)[^.!?;:\n]{0,120}?(?:leben|k(?:ö|oe)rper|gesundheit)[^.!?;:\n]{0,140}?(?:begrenzt|beschr(?:ä|ae)nkt|h(?:ö|oe)chstbetrag)/i,
    /(?:haftung|einstandspflicht)[^.!?;:\n]{0,100}?besteht[^.!?;:\n]{0,80}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?;:\n]{0,50}?vorsatz/i,
    /(?:haftung|einstandspflicht)[^.!?;:\n]{0,160}?(?:ausk(?:ü|ue)nfte|empfehlungen|beratungs?|aufkl(?:ä|ae)rung)[^.!?;:\n]{0,180}?(?:beschr(?:ä|ae)nkt|ausgeschlossen)/i,
    /(?:ausk(?:ü|ue)nfte|empfehlungen|beratungs?)[^.!?;:\n]{0,120}?(?:auf\s+vorsatz|beschr(?:ä|ae)nkt|ausgeschlossen)/i,
    /(?:st(?:ö|oe)rungen|belieferung|versorgung|ausfall)[^.!?;:\n]{0,140}?haftet[^.!?;:\n]{0,100}?nicht/i,
    /(?:haftet|haftung)[^.!?;:\n]{0,160}?(?:st(?:ö|oe)rungen|belieferung|versorgung|ausfall)[^.!?;:\n]{0,100}?nicht/i,
    /(?:haftung|haftet)[^.!?;:\n]{0,120}?(?:st(?:ö|oe)rungen|belieferung|versorgung|ausfall)[^.!?;:\n]{0,140}?(?:nicht|ausgeschlossen)/i,
    /(?:gutschrift|ausfallgutschrift)[^.!?;:\n]{0,120}?(?:einziger|ausschlie(?:ß|ss)licher)[^.!?;:\n]{0,50}?(?:rechtsbehelf|anspruch)|weitergehende\s+anspr(?:ü|ue)che[^.!?;:\n]{0,140}?ausgeschlossen/i,
  ],
  vicarious_agents: [
    /(?:haftet|haftung)[^.!?;:\n]{0,140}?(?:erf(?:ü|ue)llungsgehilfen|unterauftragnehmer|hilfspersonen|unterakkordanten)[^.!?;:\n]{0,160}?nur\s+bei[^.!?;:\n]{0,100}?auswahl[^.!?;:\n]{0,120}?nicht[^.!?;:\n]{0,80}?(?:fehlverhalten|einzelfall)/i,
    /(?:haftung|haftet|verantwortung)[^.!?;:\n]{0,140}?(?:erf(?:ü|ue)llungsgehilfen|unterauftragnehmer|hilfspersonen|unterakkordanten|dritte)[^.!?;:\n]{0,160}?(?:nur\s+bei|nicht\s+f(?:ü|ue)r|keine[rn]?|keinerlei)\s*(?:verantwortung|einstandspflicht|haftung)/i,
    /(?:f(?:ü|ue)r\s+handlungen|handlungen\s+und\s+unterlassungen)[^.!?;:\n]{0,140}?(?:hilfspersonen|unterakkordanten|unterauftragnehmer)[^.!?;:\n]{0,160}?(?:keine[rn]?|keinerlei)\s*(?:verantwortung|einstandspflicht|haftung)|(?:ü|ue)bernimmt[^.!?;:\n]{0,80}?keine[rn]?\s+verantwortung/i,
  ],
  unilateral_change: [
    /(?:schweigen|keine\s+reaktion|nicht\s+widerspricht)[^.!?;:\n]{0,120}?(?:zustimmung|genehmigt|vereinbart)[^.!?;:\n]{0,120}?(?:anpassung|(?:ä|ae)nderung|mitteilung)/i,
    /(?:einseitig|jederzeit)[^.!?;:\n]{0,100}?(?:entgelte|leistungsbeschreibung|bedingungen|tarif)[^.!?;:\n]{0,100}?(?:neu\s+fassen|(?:ä|ae)ndern|anpassen)[^.!?;:\n]{0,140}?(?:gilt\s+als\s+vereinbart|zustimmung)/i,
    /(?:neue\s+fassung|ge(?:ä|ae)nderte\s+bedingungen)[^.!?;:\n]{0,100}?gilt\s+als\s+vereinbart[^.!?;:\n]{0,120}?widerspricht/i,
  ],
  jurisdiction: [
    /(?:schiedsgericht|schiedsklausel)[^.!?;:\n]{0,140}?(?:sitz|sitzes)[^.!?;:\n]{0,100}?(?:anbieter|veranstalter|unternehmenssitz)[^.!?;:\n]{0,160}?(?:ausschlie(?:ß|ss)lich|ausgeschlossen|ordentliche\s+rechtsweg)/i,
    /(?:recht\s+des\s+staates\s+delaware|delaware)/i,
    /(?:verzicht)[^.!?;:\n]{0,140}?(?:schutzvorschriften|sitzstaat|zwingenden\s+vorschriften)/i,
  ],
  insolvency_termination: [
    /(?:vertrag|vertragsverh(?:ä|ae)ltnis)[^.!?;:\n]{0,100}?endet[^.!?;:\n]{0,120}?(?:konkurs|insolvenz)/i,
    /(?:konkurs|insolvenz|insolvenzverfahren)[^.!?;:\n]{0,120}?(?:endet|beendet|erlischt|k(?:ü|ue)ndigung)/i,
    /(?:vermieter|anbieter)[^.!?;:\n]{0,140}?(?:k(?:ü|ue)ndigung|k(?:ü|ue)ndigen)[^.!?;:\n]{0,140}?(?:insolvenz|konkurs)/i,
  ],
  service_suspension: [
    /(?:abschalt|sperr|einstell|unterbrech)[^.!?;:\n]{0,120}?(?:grundgeb(?:ü|ue)hr|entgelt|verg(?:ü|ue)tung)[^.!?;:\n]{0,120}?(?:weiter|unver(?:ä|ae)ndert|geschuldet)/i,
    /(?:behandlung|leistung)[^.!?;:\n]{0,100}?(?:eingestellt|unterbrochen)/i,
    /(?:behandlung|leistung)[^.!?;:\n]{0,100}?(?:eingestellt|unterbrochen)[^.!?;:\n]{0,120}?(?:zahlung|ausgleich|verzug)/i,
  ],
  unilateral_convenience_termination: [
    /(?:vermieter|anbieter)[^.!?;:\n]{0,140}?(?:ohne\s+angabe\s+von\s+gr(?:ü|ue)nden)[^.!?;:\n]{0,120}?(?:aufl(?:ö|oe)sen|k(?:ü|ue)ndigen)/i,
    /(?:ersatz|anspruch)[^.!?;:\n]{0,120}?(?:aufl(?:ö|oe)sung\s+zur\s+unzeit|entgangenen\s+gewinn)[^.!?;:\n]{0,100}?(?:nicht|ausgeschlossen|besteht\s+nicht)/i,
  ],
  third_party_indemnity: [
    /(?:freistellen|freizustellen|freistellung)[^.!?;:\n]{0,160}?(?:bu(?:ß|ss)gelder|bu(?:ß|ss)geld|geldbu(?:ß|ss)en)/i,
    /(?:bu(?:ß|ss)gelder|bu(?:ß|ss)geld|geldbu(?:ß|ss)en)[^.!?;:\n]{0,160}?(?:freistellen|freizustellen|freistellung)/i,
    /(?:eigenes\s+verschulden|verschulden\s+des\s+kunden)[^.!?;:\n]{0,80}?nicht\s+erforderlich/i,
  ],
  tax_indemnity_shift: [
    /(?:stellt|stellen)[^.!?;:\n]{0,120}?(?:von\s+allen\s+)?(?:steuern|steuer)[^.!?;:\n]{0,80}?frei/i,
    /(?:steuern|steuer)[^.!?;:\n]{0,140}?(?:übertragungsstichtag|vollzug)[^.!?;:\n]{0,140}?(?:unabh(?:ä|ae)ngig|bereits\s+ber(?:ü|ue)cksichtigt)/i,
  ],
  non_compete: [
    /(?:karenzentsch(?:ä|ae)digung|entsch(?:ä|ae)digung)[^.!?;:\n]{0,120}?(?:billigem\s+ermessen|freiem\s+ermessen|einseitig)/i,
  ],
  non_solicitation: [
    /(?:abwerbeverbot|abwerbung|kundenabwerbung)[^.!?;:\n]{0,140}?(?:drei\s+jahren|3\s+jahre)/i,
    /(?:drei\s+jahre(?:n)?|3\s+jahre)[^.!?;:\n]{0,140}?keine\s+besch(?:ä|ae)ftigten[^.!?;:\n]{0,100}?abwerben/i,
    /(?:drei\s+jahren|3\s+jahre)[^.!?;:\n]{0,120}?(?:besch(?:ä|ae)ftigten|mitarbeiter)[^.!?;:\n]{0,100}?abwerben/i,
  ],
  as_is_software_disclaimer: [
    /(?:sachm(?:ä|ae)ngelhaftung|m(?:ä|ae)ngelhaftung|gew(?:ä|ae)hrleistung)[^.!?;:\n]{0,120}?(?:vollst(?:ä|ae)ndig|g(?:ä|ae)nzlich|umfassend)[^.!?;:\n]{0,80}?(?:ausgeschlossen|abbedungen)/i,
  ],
  default_interest: [
    /(?:verzugszinsen|verzugszins)[^.!?;:\n]{0,160}?(?:nicht\s+gezahlt|ausgeschlossen|keine|entf(?:ä|ae)llt|nicht\s+geschuldet)/i,
    /(?:verzugszinsen|verzugszins)[^.!?;:\n]{0,100}?nicht\s+gezahlt/i,
    /(?:verzugszinsen|verzugszins)[^.!?;:\n]{0,160}?gesetzliche[nr]?\s+anspruch[^.!?;:\n]{0,80}?ausgeschlossen/i,
  ],
  asymmetric_confidentiality: [
    /(?:auftraggeber|kunde)[^.!?;:\n]{0,100}?(?:vertraulich|verschwiegenheit)[^.!?;:\n]{0,140}?(?:auftragnehmer|anbieter)[^.!?;:\n]{0,100}?(?:weitergabe|offenlegen|berechtigt)/i,
  ],
  assignment_restriction: [
    /(?:(?:ü|ue)bertragung|abtretung)[^.!?;:\n]{0,140}?(?:rechte|pflichten)[^.!?;:\n]{0,140}?(?:ausgeschlossen|nicht\s+zul(?:ä|ae)ssig)/i,
  ],
};

/**
 * Liest die Zahlungsfrist (in Tagen) aus einem Satz. Gibt null zurück, wenn
 * keine Frist an eine Zahlungspflicht geknüpft ist — "Lieferzeit 60 Tage" ist
 * damit ausdrücklich keine überlange Zahlungsfrist (klassischer Fehlalarm).
 */
function paymentTermDays(sentence) {
  const s = String(sentence || "").toLowerCase();
  const NUMBERS = {
    "zehn": 10, "elf": 11, "zwölf": 12, "zwanzig": 20, "einundzwanzig": 21,
    "dreißig": 30, "einunddreißig": 31, "fünfunddreißig": 35, "vierzig": 40,
    "fünfundvierzig": 45, "fünfzig": 50, "sechzig": 60, "siebzig": 70,
    "achtzig": 80, "neunzig": 90, "hundertzwanzig": 120,
  };
  const UNIT = "(?:kalender)?(?:tage|tagen|werktage|werktagen)";
  const toDays = (raw) => {
    if (/^\d+$/.test(raw)) return parseInt(raw, 10);
    return NUMBERS[raw] ?? null;
  };
  const keywordFirst = new RegExp(
          "(?:zahlbar|zahlung|zahlungsziel|zahlungsfrist|entgelt|verg(?:ü|ue)tung|rechnung|honorar|netto|f(?:ä|ae)llig|guthaben|r(?:ü|ue)ckzahlung|auszahlung|provision|provisionen)" +
      "[^!?;]{0,80}?(?:innerhalb|binnen|nach|erst\\s+nach|sp(?:ä|ae)testens)?[^!?;]{0,40}?" +
      "(\\d{1,3}|zehn|elf|zw(?:ö|oe)lf|zwanzig|einundzwanzig|drei(?:ß|ss)ig|einunddrei(?:ß|ss)ig|f(?:ü|ue)nfunddrei(?:ß|ss)ig|vierzig|f(?:ü|ue)nfundvierzig|f(?:ü|ue)nfzig|sechzig|siebzig|achtzig|neunzig|hundertzwanzig)\\s*" +
      UNIT,
    "i"
  );
  const numberFirst = new RegExp(
    "(\\d{1,3}|zehn|elf|zw(?:ö|oe)lf|zwanzig|einundzwanzig|drei(?:ß|ss)ig|einunddrei(?:ß|ss)ig|vierzig|f(?:ü|ue)nfzig|sechzig|neunzig)\\s*" +
      UNIT +
      "[^!?;]{0,40}?(?:netto|zahlbar|nach\\s+rechnungszugang|ab\\s+rechnungsdatum|f(?:ä|ae)llig)",
    "i"
  );
  const m = s.match(keywordFirst) || s.match(numberFirst);
  if (!m) return null;
  return toDays(m[1]);
}

for (const rule of RULES) {
  const extra = (PATTERN_SUPPLEMENTS[rule.type] || [])
    .concat(COVERAGE_SUPPLEMENTS[rule.type] || [])
    .concat(COVERAGE_SUPPLEMENTS_2[rule.type] || [])
    .concat(COVERAGE_SUPPLEMENTS_3[rule.type] || [])
    .concat(MINED_SUPPLEMENTS[rule.type] || [])
    .concat(SUBSTANCE_SUPPLEMENTS[rule.type] || [])
    .concat(BLIND_GENERALIZATIONS[rule.type] || [])
    .concat(TIER8_SUPPLEMENTS[rule.type] || [])
    .concat(TIER9_SUPPLEMENTS[rule.type] || [])
    .concat(TIER10_SUPPLEMENTS[rule.type] || [])
    .concat(TIER12_SUPPLEMENTS[rule.type] || [])
    .concat(TIER13_SUPPLEMENTS[rule.type] || []);
  if (extra.length) rule.patterns = (rule.patterns || []).concat(extra);
  const tier12FastTest = TIER12_FAST_TEST_EXTENSIONS[rule.type];
  if (tier12FastTest && rule.fastTest) {
    rule.fastTest = new RegExp(`${rule.fastTest.source}|${tier12FastTest.source}`, "i");
  }
  const tier13FastTest = TIER13_FAST_TEST_EXTENSIONS[rule.type];
  if (tier13FastTest && rule.fastTest) {
    rule.fastTest = new RegExp(`${rule.fastTest.source}|${tier13FastTest.source}`, "i");
  }
  if (!rule.citation && STATUTORY_CITATIONS[rule.type]) {
    rule.citation = STATUTORY_CITATIONS[rule.type];
  }
}

function buildSummary(findings, counts, riskScore, riskLevel) {
  const n = findings.length;
  if (n === 0) {
    return "Keine auff\u00e4lligen Klauseln gefunden. Gesamtrisiko: niedrig (0/100).";
  }
  const head = `${n} ${n === 1 ? "Befund" : "Befunde"}: ${counts.hoch} \u00d7 hoch, ${counts.mittel} \u00d7 mittel, ${counts.niedrig} \u00d7 niedrig. Gesamtrisiko: ${riskLevel} (${riskScore}/100).`;
  const tail =
    counts.hoch > 0
      ? "Empfehlung: Diese Stellen vor Unterschrift dringend nachverhandeln und idealerweise anwaltlich pr\u00fcfen lassen."
      : "Empfehlung: Gehen Sie den kleineren Punkten nach, bevor Sie unterschreiben.";
  return `${head} ${tail}`;
}

/**
 * Analysiert einen Vertragstext (Deutsch) und liefert
 * { schemaVersion, findings, riskScore, riskLevel, counts, summary }.
 */
export function analyzeContract(text, options = {}) {
  if (typeof text !== "string") {
    throw new TypeError("analyzeContract erwartet einen String");
  }
  text = normalizeText(text);

  const config = options.config || mergeConfig(options.userConfig, options.profile);
  const activeWeights = config.weights || SEVERITY_WEIGHT;
  const activeThresholds = config.thresholds || { hoch: 70, mittel: 35 };

  let activeRules = [...RULES];
  if (Array.isArray(config.activeDetectors) && config.activeDetectors.length > 0) {
    const activeSet = new Set(config.activeDetectors);
    activeRules = activeRules.filter((r) => activeSet.has(r.type));
  }
  if (Array.isArray(config.customRules) && config.customRules.length > 0) {
    activeRules = activeRules.concat(config.customRules);
  }

  const sentences = segmentSentences(text);
  attachContinuations(sentences, text);
  attachCrossRefs(sentences, text);
  const lineStarts = lineStartsOf(text);

  // 5-Achsen-Kontext: Dokumentkontext aus dem gesamten Text, je Klausel nur
  // dort verfeinert, wo die Klausel selbst einen eindeutigen Hinweis trägt.
  const explicitContext = normalizeContext({
    ...(config.context || {}),
    ...(options.context || {}),
  });
  const analysisContext = buildAnalysisContext(text, explicitContext);
  const clauseContexts = sentences.map((sentence) =>
    contextForClause(analysisContext, sentence.text)
  );
  const addCandidate = (rule, hit) => {
    const sentence = sentences[hit.i];
    if (!sentence) return;
    const clauseContext = clauseContexts[hit.i] || analysisContext;
    if (!contextAllows(rule, clauseContext)) return;
    let severity = hit.severity;
    if (typeof rule.contextSeverity === "function") {
      severity = rule.contextSeverity(severity, sentence.text, clauseContext, hit.note, explicitContext);
    }
    if (!severity) return;
    candidates.push({
      rule,
      sentence,
      severity,
      note: hit.note || null,
      context: clauseContext,
    });
  };

  // 1) Kandidaten sammeln (eine Regel max. einmal je Satz)
  const candidates = [];
  for (const rule of activeRules) {
    if (rule.fastTest && !rule.fastTest.test(text)) continue;
    const hits = rule.collect ? rule.collect(sentences, text) : collectPerSentence(rule, sentences);
    for (const hit of hits) addCandidate(rule, hit);
  }

  // Aufgeloeste Anlagenverweise werden erst geprueft, wenn der verweisende Satz
  // selbst keinen Treffer hat; so entstehen keine Doppelmeldungen.
  const uncoveredRefs = sentences.filter(
    (s) => s.crossRefText && !candidates.some((c) => c.sentence === s)
  );
  if (uncoveredRefs.length) {
    const only = new Set(uncoveredRefs);
    const extra = new Map(uncoveredRefs.map((s) => [s, s.crossRefText]));
    for (const rule of activeRules) {
      if (rule.fastTest && !rule.fastTest.test(text)) continue;
      const hits = rule.collect
        ? rule.collect(sentences, text, extra)
        : collectPerSentence(rule, sentences, only, extra);
      for (const hit of hits) {
        const sentence = sentences[hit.i];
        // Collect-Regeln sehen alle Saetze; hier zaehlt nur der verweisende Satz.
        if (rule.collect && !only.has(sentence)) continue;
        addCandidate(rule, hit);
      }
    }
  }

  // 2) Dedup: gleichartige Treffer im selben Absatz zusammenfassen
  const byType = new Map();
  for (const cand of candidates) {
    if (!byType.has(cand.rule.type)) byType.set(cand.rule.type, []);
    byType.get(cand.rule.type).push(cand);
  }

  const groups = [];
  for (const list of byType.values()) {
    list.sort((a, b) => a.sentence.start - b.sentence.start);
    let current = [list[0]];
    for (let k = 1; k < list.length; k++) {
      const last = current[current.length - 1];
      const between = text.slice(last.sentence.end, list[k].sentence.start);
      if (!/\r?\n[ \t]*\r?\n/.test(between)) {
        current.push(list[k]); // gleicher Absatz -> zusammenfassen
      } else {
        groups.push(current);
        current = [list[k]];
      }
    }
    groups.push(current);
  }

  // 3) Befunde bauen
  const findings = groups.map((items) => {
    const first = items[0];
    const last = items[items.length - 1];
    const rule = first.rule;
    const severity = items.reduce(
      (acc, it) => (RANK[it.severity] > RANK[acc] ? it.severity : acc),
      "niedrig"
    );
    let excerpt = items.map((it) => it.sentence.text).join(" ").replace(/\s+/g, " ").trim();
    if (excerpt.length > 420) excerpt = `${excerpt.slice(0, 417)}\u2026`;
    const ctx = {
      sentence: first.sentence.text,
      severity,
      note: first.note,
      context: first.context || analysisContext,
      items,
    };
    const why = typeof rule.why === "function" ? rule.why(ctx) : rule.why;
    const title = typeof rule.title === "function" ? rule.title(ctx) : rule.title;
    const titlePlainGerman = typeof rule.titlePlainGerman === "function"
      ? rule.titlePlainGerman(ctx)
      : (rule.titlePlainGerman || title);
    const suggestion = typeof rule.suggestion === "function" ? rule.suggestion(ctx) : rule.suggestion;
    const citation = typeof rule.citation === "function"
      ? rule.citation(ctx)
      : (rule.citation || STATUTORY_CITATIONS[rule.type] || "§ 307 Abs. 1 BGB");
    const lineNumbers = [
      lineOf(lineStarts, first.sentence.start),
      lineOf(lineStarts, Math.max(first.sentence.start, last.sentence.end - 1)),
    ];
    const id = `cl-${rule.type}-${lineNumbers[0]}-${lineNumbers[1]}`;
    const confidence = rule.isCustom ? 0.9 : severity === "hoch" ? 0.98 : 0.92;
    const tags = Array.isArray(rule.tags) ? [...rule.tags] : [rule.type];

    return {
      id,
      type: rule.type,
      title,
      titlePlainGerman,
      severity,
      confidence,
      citation,
      excerpt,
      lineNumbers,
      context: first.context || analysisContext,
      why,
      suggestion,
      tags,
    };
  });

  findings.sort(
    (a, b) =>
      RANK[b.severity] - RANK[a.severity] || a.lineNumbers[0] - b.lineNumbers[0]
  );

  const counts = { hoch: 0, mittel: 0, niedrig: 0 };
  for (const f of findings) counts[f.severity]++;
  // ADR-04: the old `min(100, sum)` is replaced by a 4-pillar profile whose
  // triage index is bounded and strictly monotonic above the calibrated band.
  // An explicit playbook adds the fourth pillar and the missing-clause checks.
  let playbookEvaluation = null;
  const playbookInput = options.playbook || config.playbook;
  if (playbookInput) {
    const validated = validatePlaybook(playbookInput);
    playbookEvaluation = evaluatePlaybook({
      text,
      result: { findings },
      playbook: validated,
    });
  }

  const riskProfile = buildRiskProfile({
    findings,
    weights: activeWeights,
    detectorWeights: config.detectorWeights || null,
    playbookEvaluation,
    checklistResults: playbookEvaluation ? playbookEvaluation.checklists : [],
  });
  const riskScore = riskProfile.triageIndex;
  const riskLevel =
    riskScore >= activeThresholds.hoch
      ? "hoch"
      : riskScore >= activeThresholds.mittel
      ? "mittel"
      : "niedrig";
  const summary = buildSummary(findings, counts, riskScore, riskLevel);

  return {
    schemaVersion: "1.1.0",
    context: analysisContext,
    riskScore,
    riskLevel,
    riskProfile,
    playbook: playbookEvaluation,
    counts,
    summary,
    // RDG: the JSON artifact carries the same notice as the printed reports, so
    // a downstream dashboard cannot present the score as legal advice.
    disclaimer: RDG_DISCLAIMER,
    findings,
  };
}
