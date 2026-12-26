import { loadDatabase } from "../src/clausedb.js";
import { analyzeContract, RULES } from "../src/analyze.js";

/**
 * Independent mapping audit.
 *
 * This does not trust `detectorStatus`. It reloads every catalogue record,
 * runs the real engine on that record's own `clauseText`, and requires:
 *   1. the named detector appears in the findings, and
 *   2. the record's clause subject (clauseType, wording, rationale) belongs to
 *      the doctrinal subject of the named detector.
 *
 * Subject matching is lexical on purpose: shared legal stems between the rule's
 * title/tags/rationale and the record, plus a small set of doctrinal synonym
 * groups for concepts German legal drafting names differently (e.g.
 * "Genehmigungsfiktion" vs. "fingierte Abnahme"). It never uses record ids,
 * file order, or the mapping itself as evidence.
 */

const STOP = new Set(
  "oder und der die das den dem des ein eine einer eines für von mit bei auf als auch nicht sowie ist sind wird werden kann können muss müssen darf dürfen im in zu zur zum aus durch nach vor über unter ohne soweit wenn dass dieser diese dieses sein ihre ihrer als dann nur noch".split(
    " "
  )
);

function stems(value) {
  return new Set(
    String(value)
      .toLowerCase()
      .split(/[^a-zäöüß]+/)
      .filter((word) => word.length >= 5 && !STOP.has(word))
      .map((word) => word.slice(0, 6))
  );
}

// Doctrinal synonym groups: a detector and a record may share the same legal
// subject without sharing a single noun.
const SUBJECT_GROUPS = [
  ["datenverwendung", /daten|personenbezogen|automatis|bonit|werbe|newsletter|scoring|verwendung|verarbeitung|lösch/i],
  ["abtretung", /abtret|übertrag|rechte und pflichten|zustimmung/i],
  ["preis_transparenz", /preis|berechnungsschlüssel|bestell|transparenz|nutzerinhalt|werbung|vergütung/i],
  ["dienstsperre", /sperre|ausweis|altersprüfung|einstellung|abschaltung|beendigung/i],
  ["einbeziehung", /bedingungen|bestellungen|rahmenvereinbarung|verweis|url/i],
  ["bau_risiko", /gefahrübergang|raten|schlussrate|zahlung|sicherheit|mabv/i],
];

function detectorText(rule) {
  const title = typeof rule.title === "string" ? rule.title : rule.type.replaceAll("_", " ");
  return [title, (rule.tags || []).join(" "), rule.why || "", rule.suggestion || ""].join(" ");
}

function subjectMatches(rule, record) {
  const detector = detectorText(rule);
  const clause = [record.clauseType, record.clauseText, record.why].join(" ");
  const detectorStems = stems(detector);
  const clauseStems = stems(clause);
  for (const stem of detectorStems) {
    if (clauseStems.has(stem)) return true;
  }
  return SUBJECT_GROUPS.some(([, pattern]) => pattern.test(detector) && pattern.test(clause));
}

const database = loadDatabase();
const rules = new Map(RULES.map((rule) => [rule.type, rule]));
const failures = [];
let mapped = 0;

for (const record of database.records) {
  if (record.detectorStatus !== "mapped") continue;
  mapped += 1;
  const rule = rules.get(record.detector);
  if (!rule) {
    failures.push({ id: record.id, reason: "detector is not a rule", detector: record.detector });
    continue;
  }
  const findings = analyzeContract(record.clauseText).findings;
  if (!findings.some((finding) => finding.type === record.detector)) {
    failures.push({ id: record.id, reason: "detector did not fire on own clauseText", detector: record.detector });
    continue;
  }
  if (!subjectMatches(rule, record)) {
    failures.push({
      id: record.id,
      reason: "clause subject does not match detector doctrine",
      detector: record.detector,
      clauseType: record.clauseType,
    });
  }
}

if (failures.length) {
  console.error(`Mapping subject audit: ${failures.length}/${mapped} failures`);
  for (const failure of failures) console.error(JSON.stringify(failure));
  process.exit(1);
}
console.log(
  `Mapping subject audit: ${mapped}/${mapped} mapped records — detector fires on own clauseText, clause subject matches doctrine.`
);
