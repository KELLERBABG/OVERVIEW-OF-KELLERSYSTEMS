import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { loadDatabase } from "../src/clausedb.js";

/**
 * Clause-catalogue scope ledger.
 *
 * Every one of the 1,365 catalogue records gets exactly one legal cluster and
 * one scope state. The ledger exists so an "open gap" is a measured, reviewable
 * record with a reason — not an unexplained residual in a README table.
 *
 * States:
 *   covered       — a shipped detector covers the clause AND fires on this text
 *   detector_blind— a detector covers the type but does not fire on this wording
 *   open_gap      — a substantive trap family for which no detector is shipped
 *   out_of_scope  — neutral boilerplate or a jurisdiction-specific curiosity
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");

const NEUTRAL =
  /(?:begriffsbestimmung|definition|anwendungsbereich|salvator|schriftform|bekanntgabe|informationspflicht|vollständigkeit|vertragssprache|datenschutzhinweis|bezeichnung der vertragsparteien|vertragsgegenstand|anlagenverzeichnis|kostenregelung|zahlungsmodalität)/i;
const JURISDICTION =
  /(?:jury|delaware|U\.S\.|third[- ]party beneficiary|MRG|Art\.\s*\d+\s*OR|schweizer|österreich|englische[rn]?\s+fassung|englischsprachig|US-amerikanisch)/i;

// Explicit audit reasons for records demoted after the detector-subject review.
// Kept here, not in the clause records, so the generated scope ledger explains
// every demotion without changing the record contract.
const DEMOTION_REASONS = new Map([
  [
    "miet-029",
    "Eigenbedarfskündigung ist eine Beendigungs- und Bedarfsprüfung; tenancy_deposit_repair betrifft nur Kaution, Erhaltung und Betriebskosten.",
  ],
  [
    "miet-043",
    "Duldung einer Photovoltaikanlage betrifft Gebrauchsüberlassung und Leitungsführung; kein Kaution-, Erhaltungs- oder Betriebskostensachverhalt.",
  ],
  [
    "sweep-556d-mietpreisbremse-verzicht-01",
    "Verzicht auf Einwände gegen die Miete betrifft Miethöhenkontrolle und Rückforderung; tenancy_deposit_repair deckt keine Mietpreisbremse.",
  ],
  [
    "sweep308-029",
    "Zustimmungsfiktion für Modernisierungsmaßnahmen betrifft Zustimmung und Verfahren; kein Kaution-, Erhaltungs- oder Betriebskostensachverhalt.",
  ],
  [
    "miet2-001",
    "Staffelmiete mit einseitiger Erhöhung betrifft Miethöhe und Preisrisiko; kein Kaution-, Erhaltungs- oder Betriebskostensachverhalt.",
  ],
  [
    "miet2-039",
    "Nutzungsentschädigung bei verspäteter Rückgabe betrifft Schadensersatz und Nutzung; kein Kaution-, Erhaltungs- oder Betriebskostensachverhalt.",
  ],
  [
    "enlaw-025",
    "Mindestabnahme mit Ausgleichszahlung ist eine Abnahme- und Mindestmengenpflicht, keine Vertragsstrafe oder pauschalierter Schadensersatz.",
  ],
  [
    "enlaw-046",
    "Vergütung reservierter Kapazität ist eine Take-or-pay- und Bereitstellungspflicht, keine Vertragsstrafe oder pauschalierter Schadensersatz.",
  ],
  [
    "lsa-051",
    "Die begrenzte Beteiligung des Urhebers an der Verwertung betrifft Urheber- und Vergütungsrecht; die nur beiläufig ausgelöste liability-Familie prüft Haftungsausschlüsse, nicht die Beteiligung am Verwertungserlös.",
  ],
  [
    "aufh-042",
    "Der Widerspruchsverzicht beim Betriebsübergang folgt § 613a Abs. 6 BGB; die beiläufig ausgelöste liability-Familie betrifft Schadensersatz, nicht den Fortbestand der Arbeitsverhältnisse.",
  ],
  [
    "aufh-052",
    "Die pauschale Abgeltung der Beiratsvergütung betrifft Organ- und Beiratsvergütung; commercial_agent_commission_territory_deficit setzt Handelsvertreterprovision und Ausgleichsanspruch voraus.",
  ],
  [
    "sweep309-069",
    "Die nicht offengelegte Innenprovision betrifft Offenlegung und Doppeltätigkeit des Vermittlers; consumer_ordering_deficit prüft Bestell- und Vertragsschlussmechanik, nicht die Provision.",
  ],
  [
    "arb2-044",
    "Die jederzeitige Entbindung von der Arbeitspflicht ist eine Freistellungsfrage; unilateral_convenience_termination betrifft die einseitige Beendigung, nicht die Aufrechterhaltung des Arbeitsverhältnisses.",
  ],
  [
    "agbb2b-073",
    "Die Weitergabe exportkontrollrechtlicher Genehmigungspflichten ist eine zulässige Risiko- und Compliance-Zuweisung; § 307 BGB missbilligt sie nicht als unangemessene Benachteiligung.",
  ],
  [
    "aufh-024",
    "Die dynamische Fortgeltung von Arbeitsanweisungen und Betriebsvereinbarungen ist eine zulässige Bezugnahme auf das bestehende Regelwerk; sie enthält keinen einseitigen Änderungsvorbehalt.",
  ],
  [
    "enlaw-020",
    "Der Ausschluss von Gewinn-, Betriebsunterbrechungs- und Folgeschäden ist im englischen Handelsvertrag eine zulässige Risikoverteilung; die deutsche § 307 BGB-Kontrolle greift nicht auf diesen echten commercial-loss carve-out durch.",
  ],
  [
    "sweep-138-abs2-zwangslage-01",
    "§ 138 Abs. 2 BGB setzt ein auffälliges Missverhältnis und dessen Ausnutzung voraus; die Klausel nennt keine Höhe und kein Missverhältnis, sodass allein die zusätzliche Provision den Tatbestand nicht trägt.",
  ],
  [
    "nodet-062",
    "Die Vertragsstrafe für die Offenlegung vertraulicher Inhalte ist nicht allein wegen ihrer Höhe sittenwidrig; ohne Verschulden, Missverhältnis oder B2C-Bezug ist § 309 Nr. 6 BGB nicht eröffnet.",
  ],
  [
    "sweep309-068",
    "Die Käuferprovision für den Nachweis der Kaufgelegenheit ist nach § 656a BGB formgebunden, aber nicht generell unwirksam; die Klausel beseitigt die Textform nicht.",
  ],
  [
    "lsd-032",
    "Die Kündigung wegen nachhaltiger Verschlechterung der Vermögensverhältnisse ist in § 490 BGB angelegt; die Klausel wiederholt das gesetzliche Recht und schließt die Zumutbarkeitsprüfung nicht aus.",
  ],
  [
    "hvf-021",
    "Das Wettbewerbsverbot für die Vertragslaufzeit betrifft § 74 HGB und die Interessenkollision; distribution_restriction_deficit prüft Gebiets- und Bezugsbindungen, nicht das laufzeitbezogene Wettbewerbsverbot.",
  ],
  [
    "vsr-010",
    "Der pauschale Stornoabzug beim Rückkaufswert folgt § 169 VVG; asymmetric_termination betrifft Kündigungsfristen und -rechte, nicht die Rückkaufswertberechnung.",
  ],
  [
    "isb-016",
    "Die Verwertung der Sicherheit nach Wahl des Gläubigers betrifft Sicherheitenverwertung und Absonderung; asymmetric_termination prüft Beendigungsrechte, nicht die Verwertungsreihenfolge.",
  ],
  [
    "isb-032",
    "Die Verweisung auf Ersatzwohnraum ohne Wahlrecht betrifft die Ersatzbeschaffung; asymmetric_termination prüft Kündigungs- und Beendigungsmechanik, nicht das Wahlrecht des Erwerbers.",
  ],
]);

function legalCluster(record) {
  const text = `${record.clauseType} ${record.why}`;
  if (JURISDICTION.test(text)) return "jurisdiction_specific";
  if (NEUTRAL.test(text)) return "neutral_boilerplate";
  if (record.docFamily === "arbeitsvertrag" || record.docFamily === "aufhebungs_abfindung") {
    return "employment";
  }
  if (record.docFamily === "mietvertrag") return "tenancy";
  if (
    record.docFamily === "b2c_agb" ||
    record.docFamily === "reisevertrag" ||
    record.docFamily === "darlehen_verbraucherkredit" ||
    record.docFamily === "energieliefervertrag" ||
    record.docFamily === "telekommunikationsvertrag"
  ) {
    return "consumer";
  }
  if (
    record.docFamily === "werkvertrag_kaufvertrag" ||
    record.docFamily === "bautraegervertrag"
  ) {
    return "construction_delivery";
  }
  if (
    record.docFamily === "gesellschaftsvertrag" ||
    record.docFamily === "anteilskauf_spa" ||
    record.docFamily === "insolvenzplan_starug"
  ) {
    return "corporate";
  }
  if (
    record.docFamily === "b2b_agb" ||
    record.docFamily === "handelsvertretervertrag" ||
    record.docFamily === "franchisevertrag" ||
    record.docFamily === "leasingvertrag" ||
    record.docFamily === "kommission" ||
    record.docFamily === "spedition_lager"
  ) {
    return "commercial";
  }
  if (record.docFamily === "versicherungsvertrag") return "insurance";
  if (record.docFamily === "lizenz_saas_nda") return "software_licensing";
  if (record.docFamily === "en_law_msa_sow_dpa") return "english_law_commercial";
  if (record.docFamily === "dach_varianten") return "dach_specific";
  if (record.docFamily === "pflege_behandlungsvertrag") return "healthcare";
  if (record.docFamily === "arbeitnehmerueberlassung") return "staffing";
  if (record.docFamily === "bausparvertrag") return "consumer_finance";
  return "other";
}

function classify(record) {
  const cluster = legalCluster(record);
  if (record.detectorStatus === "mapped") {
    return {
      cluster,
      scopeStatus: "covered",
      reason: `detector "${record.detector}" fires on this wording`,
    };
  }
  if (record.detectorStatus === "mapped_blind") {
    return {
      cluster,
      scopeStatus: "detector_blind",
      reason: `detector "${record.detector}" covers the type but does not fire on this wording; measured blind`,
    };
  }
  // Swiss waiver of statutory claims for abusive dismissal: the only firing
  // detector is a limitation rule, but the clause's subject is a substantive
  // waiver under the Swiss Code of Obligations. That regime is outside the
  // German BGB AGB engine, so it is a jurisdiction-specific out-of-scope item,
  // not covered by statute_of_limitations.
  if (
    /(?:missbr(?:ä|ae)uchliche[nr]?\s+aufl(?:ö|oe)sung|art\.\s*337c\s+or)/i.test(
      `${record.clauseType} ${record.clauseText}`
    ) &&
    /(?:verzicht|obl(?:i|\u00e4)gal?tionenrecht|OR)/i.test(record.clauseText)
  ) {
    return {
      cluster,
      scopeStatus: "out_of_scope",
      reason:
        "Swiss-law waiver of claims for abusive dismissal (Art. 336a/337c OR); the only firing detector is a limitation rule, so the clause is outside the German BGB AGB engine rather than covered",
    };
  }
  // A ban on transferring the entire insurance contract is not an assignment
  // restriction on monetary claims. Keep it as an explicit gap, because the
  // assignment detector's subject does not match.
  if (
    /(?:ü|ue)bertragung\s+der\s+rechte\s+und\s+pflichten\s+aus\s+diesem\s+vertrag/i.test(
      record.clauseText
    ) &&
    /versicherungsvertrag|versicherungsnehmer|versicherer/i.test(record.clauseText)
  ) {
    return {
      cluster,
      scopeStatus: "open_gap",
      reason:
        "restriction on transferring the whole insurance contract, not on assigning monetary claims; assignment_restriction does not match the clause's subject",
    };
  }
  if (cluster === "neutral_boilerplate") {
    return {
      cluster,
      scopeStatus: "out_of_scope",
      reason: "neutral or administrative boilerplate; no unfairness signal for a BGB AGB detector",
    };
  }
  if (
    /(?:jury[- ]trial|trial\s+by\s+jury)/i.test(
      `${record.clauseType} ${record.clauseText}`
    ) &&
    /\bUS\b|U\.S\.|Cal\./i.test(`${record.jurisdiction} ${record.otherStatutes?.join(" ") || ""}`)
  ) {
    return {
      cluster,
      scopeStatus: "out_of_scope",
      reason:
        "US jury-trial waiver is a US procedural remedy outside the German BGB AGB engine; no German detector subject matches it",
    };
  }
  if (cluster === "jurisdiction_specific" || cluster === "dach_specific") {
    return {
      cluster,
      scopeStatus: "out_of_scope",
      reason:
        cluster === "dach_specific"
          ? "Austrian/Swiss variant: the German BGB AGB engine does not adjudicate this statutory regime"
          : "jurisdiction-specific clause or remedy outside the German BGB AGB detector scope",
    };
  }
  // A set-off restriction that binds only the seller/provider is a customer
  // protection, not an unfair term; the reciprocal case is a real trap.
  if (
    /(?:verk(?:ä|ae)ufer|anbieter|lieferant|auftragnehmer|dienstleister)[^.!?;:\n]{0,140}?(?:kann|darf)[^.!?;:\n]{0,100}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?;:\n]{0,120}?(?:unbestritten|rechtskr(?:ä|ae)ftig)[^.!?;:\n]{0,120}?aufrechnen/i.test(
      record.clauseText
    ) &&
    !/(?:k(?:ä|ae)ufer|kunde|besteller|auftraggeber)[^.!?;:\n]{0,140}?(?:kann|darf)[^.!?;:\n]{0,100}?(?:nur|ausschlie(?:ß|ss)lich)[^.!?;:\n]{0,120}?aufrechnen/i.test(
      record.clauseText
    )
  ) {
    return {
      cluster,
      scopeStatus: "out_of_scope",
      reason:
        "one-sided set-off restriction binds only the seller/provider and therefore benefits the customer; no unfairness signal against the customer",
    };
  }
  return {
    cluster,
    scopeStatus: "open_gap",
    reason:
      DEMOTION_REASONS.get(record.id) ||
      `${record.clauseType}: no general detector shipped for this doctrine; the wording is transaction-specific, so the record remains an explicit open gap rather than being forced into an adjacent family`,
  };
}

const db = loadDatabase();
if (db.errors.length) throw new Error(db.errors.join("\n"));

const records = db.records.map((record) => {
  const c = classify(record);
  return {
    id: record.id,
    docFamily: record.docFamily,
    clauseType: record.clauseType,
    detector: record.detector,
    detectorStatus: record.detectorStatus,
    cluster: c.cluster,
    scopeStatus: c.scopeStatus,
    reason: c.reason,
  };
});

const clusters = new Map();
const statuses = { covered: 0, detector_blind: 0, open_gap: 0, out_of_scope: 0 };
for (const r of records) {
  statuses[r.scopeStatus]++;
  const row = clusters.get(r.cluster) || {
    cluster: r.cluster,
    covered: 0,
    detector_blind: 0,
    open_gap: 0,
    out_of_scope: 0,
    total: 0,
  };
  row[r.scopeStatus]++;
  row.total++;
  clusters.set(r.cluster, row);
}
const rows = [...clusters.values()].sort((a, b) => b.total - a.total || a.cluster.localeCompare(b.cluster));

const scope = {
  schemaVersion: 1,
  total: records.length,
  statuses,
  clusters: rows,
  records,
};
mkdirSync(path.join(ROOT, "data", "export"), { recursive: true });
writeFileSync(path.join(ROOT, "data", "export", "scope.json"), JSON.stringify(scope, null, 2), "utf8");

const md = [
  "# Clause Catalogue Scope",
  "",
  "Generated by `node tools/clause_scope.mjs` from `data/clauses/*.jsonl`. Every record has one cluster and one measured scope state.",
  "",
  `- Total records: **${records.length}**`,
  `- Covered (detector fires): **${statuses.covered}**`,
  `- Detector blind (type covered, wording not): **${statuses.detector_blind}**`,
  `- Open gaps (substantive, no detector shipped): **${statuses.open_gap}**`,
  `- Out of scope (neutral or jurisdiction-specific): **${statuses.out_of_scope}**`,
  "",
  "## Per-cluster ledger",
  "",
  "| Cluster | Total | Covered | Detector blind | Open gaps | Out of scope |",
  "|---|---:|---:|---:|---:|---:|",
  ...rows.map(
    (r) =>
      `| ${r.cluster} | ${r.total} | ${r.covered} | ${r.detector_blind} | ${r.open_gap} | ${r.out_of_scope} |`
  ),
  "",
  "The per-record ledger, including an explicit reason for every open gap and every out-of-scope record, is in `data/export/scope.json`.",
  "",
  "## Open gaps and doctrinal reasons",
  "",
  "Each remaining gap is left open because the clause does not state the doctrine the nearest family would require, or because the clause is lawful on its face. None is forced into an adjacent family.",
  "",
  "**Re-audit after Workstream D.** The eight records open before Workstream D were re-run against the cross-sentence, split-liability and paragraph-scope engine. Seven remain unsupported: export-control allocation and the English commercial-loss carve-out are lawful risk allocation; the dynamic works-rule reference contains no unilateral change power; § 138 Abs. 2 BGB lacks the required conspicuous disproportion and exploitation; the confidentiality payment is not invalid merely because of its amount; the buyer broker commission is in text form and not per se void; and paid release from work is not termination. `lsd-032` is now correctly mapped: a four-week lender termination on a mere unfavourable internal assessment deviates from § 490 Abs. 2 S. 2 BGB (material deterioration, three months' notice) and is high under § 307 Abs. 1 S. 1 BGB. The generic “jederzeit und ohne Angabe von Gründen” pattern formerly fired on the lawful paid release (`arb2-044`); it is now suppressed by § 106 GewO and § 611a BGB, so the record stays an open gap without a false positive.",
  "",
  "| Clause | Subject | Doctrinal reason |",
  "|---|---|---|",
  ...records
    .filter((r) => r.scopeStatus === "open_gap")
    .map((r) => `| \`${r.id}\` | ${r.clauseType.replace(/\|/g, "\\|")} | ${r.reason.replace(/\|/g, "\\|")} |`),
  "",
];
writeFileSync(path.join(ROOT, "docs", "CLAUSE_SCOPE.md"), md.join("\n"), "utf8");

console.log(
  `Scope: total=${records.length} covered=${statuses.covered} detector_blind=${statuses.detector_blind} open_gap=${statuses.open_gap} out_of_scope=${statuses.out_of_scope}`
);
