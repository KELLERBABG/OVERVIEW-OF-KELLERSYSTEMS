"use strict";

/**
 * High-value practice packs (MASTER_PLAN § 8.2).
 *
 * Deterministic, additive detectors for the clause families that boutique and
 * Tier-1 practices bill on. They do not replace the BGB core engine; a pack is
 * selected explicitly (`--ast-pack` covers the AST rules, `evaluatePracticePack`
 * covers these text detectors).
 */

const pack = (id, title, jurisdiction) => ({ id, title, jurisdiction });

export const PRACTICE_PACKS = Object.freeze({
  ma_spa: pack("ma_spa", "M&A / Share Purchase Agreement", "DE/EN"),
  dora: pack("dora", "DORA — IKT-Drittparteienverträge", "EU"),
  ai_act: pack("ai_act", "EU AI Act — KI-Vertragsklauseln", "EU"),
  employment: pack("employment", "Arbeitsrecht — BAG-AGB-Kontrolle", "DE"),
  en_law_msa_sow_dpa: pack("en_law_msa_sow_dpa", "English-law MSA / SOW / DPA", "EN"),
});

const RULES = [
  // ------------------------------------------------------------------ M&A SPA
  {
    packs: ["ma_spa"],
    type: "spa_basket_undefined",
    title: "Basket ohne Tipping-/Deductible-Klarstellung",
    citation: "§ 307 BGB; §§ 305c, 307 BGB analog",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    pattern: /\b(?:Basket|Freibetrag|De-?minimis)\b/i,
    guard: /\b(?:Tipping|Deductible|Anrechnung|(?:ü|ue)bersteigt\s+erst)\b/i,
    why: "Der Basket nennt nicht, ob er als Freibetrag (deductible) oder als Anrechnungsgrenze (tipping) wirkt; das verändert den Schadensersatz sprunghaft.",
    suggestion: "Basket-Mechanik ausdrücklich als Tipping oder Deductible definieren und mit einem Rechenbeispiel versehen.",
  },
  {
    packs: ["ma_spa"],
    type: "spa_cap_missing",
    title: "Haftungsobergrenze ohne ausdrücklichen Cap",
    citation: "§ 307 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "hoch",
    pattern: /\b(?:Kaufpreis|Escrow|Freistellung|Indemnity)\b/i,
    guard: /\b(?:Haftungsobergrenze|Liability Cap|(?:ü|ue)bersteigt\s+nicht|Aggregat)\b/i,
    why: "Freistellungs- und Kaufpreisklauseln ohne ausdrückliche Obergrenze können wirtschaftlich unbegrenzt wirken.",
    suggestion: "Aggregatobergrenze, Verjährungsfrist und Anrechnungsreihenfolge (Escrow, W&I, Verkäufer) ausdrücklich regeln.",
  },
  {
    packs: ["ma_spa"],
    type: "spa_knowledge_undefined",
    title: "Wissensqualifikation ohne Wissensbegriff",
    citation: "§ 307 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    pattern: /\b(?:nach\s+bestem\s+Wissen|Knowledge\s+Qualifier|Wissensqualifikation)\b/i,
    guard: /\b(?:Wissensbegriff|Wissenskreis|Organe|Schl(?:ü|ue)sselpersonen)\b/i,
    why: "Die Wissensqualifikation ist nicht definiert; unklar bleibt, wessen Kenntnis und welcher Zeitpunkt maßgeblich sind.",
    suggestion: "Wissensbegriff, Wissenskreis und maßgeblichen Zeitpunkt definieren.",
  },
  {
    packs: ["ma_spa"],
    type: "spa_no_reliance",
    title: "No-Reliance-Klausel ohne Fraud-Carve-out",
    citation: "§ 123 BGB; § 307 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "hoch",
    pattern: /\b(?:No[-\s]?Reliance|keine\s+Berufung\s+auf|Berufung[^.]{0,60}ausgeschlossen|ausschlie(?:ß|ss)liche\s+Garantien)\b/i,
    guard: /\b(?:arglistige\s+T(?:ä|ae)uschung|Betrug|fraud|vors(?:ä|ae)tzlich)\b/i,
    why: "Ein vollständiger Ausschluss der Berufung auf außervertragliche Zusicherungen erfasst auch arglistige Täuschung.",
    suggestion: "Arglistige Täuschung und Betrug ausdrücklich vom No-Reliance-Vorbehalt ausnehmen.",
  },
  {
    packs: ["ma_spa"],
    type: "spa_earnout_no_controls",
    title: "Earn-out ohne Manipulationsschutz",
    citation: "§ 307 BGB; § 242 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    pattern: /\b(?:Earn[-\s]?out|Erfolgsabh(?:ä|ae)ngige\s+Zahlung)\b/i,
    guard: /\b(?:Informationsrecht|Einsichtsrecht|Buchhaltung|Manipulation|Zielverfehlung)\b/i,
    why: "Die Earn-out-Bemessung gewährt dem Verkäufer keine Informations- oder Kontrollrechte gegenüber dem Käufer.",
    suggestion: "Informations-, Einsichts- und Anpassungsrechte sowie einen Manipulationsvorbehalt aufnehmen.",
  },

  // -------------------------------------------------------------------- DORA
  {
    packs: ["dora"],
    type: "dora_exit_missing",
    title: "Keine Ausstiegsstrategie in der IKT-Vereinbarung",
    citation: "Art. 30 Abs. 3 lit. f VO (EU) 2022/2554",
    knowledgeBaseId: "dora_30",
    severity: "hoch",
    pattern: /\b(?:IKT|Cloud|Rechenzentrum|IT-?Dienstleistung)\b/i,
    guard: /\b(?:Ausstieg|Exit|Beendigungsunterst(?:ü|ue)tzung|Transition)\b/i,
    why: "DORA verlangt eine dokumentierte Ausstiegsstrategie; die Vereinbarung enthält keine.",
    suggestion: "Ausstiegsstrategie, Datenrückgabe und Übergangsfrist ausdrücklich regeln.",
  },
  {
    packs: ["dora"],
    type: "dora_audit_missing",
    title: "Kein Audit- oder Einsichtsrecht",
    citation: "Art. 30 Abs. 3 lit. e VO (EU) 2022/2554",
    knowledgeBaseId: "dora_30",
    severity: "hoch",
    pattern: /\b(?:IKT|Cloud|Rechenzentrum|IT-?Dienstleistung)\b/i,
    guard: /\b(?:Audit|Pr(?:ü|ue)fungsrecht|Einsichtsrecht|(?:Ü|Ue)berwachung)\b/i,
    why: "Ohne Audit- und Einsichtsrecht kann das Finanzunternehmen seine aufsichtsrechtlichen Pflichten nicht erfüllen.",
    suggestion: "Audit-, Einsichts- und Überwachungsrechte einschließlich der Sub-Outsourcing-Kette vorsehen.",
  },
  {
    packs: ["dora"],
    type: "dora_incident_sla_missing",
    title: "Keine Meldefrist für IKT-Vorfälle",
    citation: "Art. 30 Abs. 3 lit. c VO (EU) 2022/2554",
    knowledgeBaseId: "dora_30",
    severity: "mittel",
    pattern: /\b(?:IKT|Cloud|Rechenzentrum|IT-?Dienstleistung)\b/i,
    guard: /\b(?:Vorf(?:ä|ae)lle?|Incidents?|St(?:ö|oe)rungen?)\b[^.]{0,80}\b(?:Stunden|unverz(?:ü|ue)glich|Meldefrist)\b/i,
    why: "Die Vereinbarung enthält keine Meldefrist für IKT-Vorfälle.",
    suggestion: "Meldefristen (z. B. 4 Stunden für kritische Vorfälle) und Berichtspflichten ausdrücklich regeln.",
  },

  // ------------------------------------------------------------------ AI Act
  {
    packs: ["ai_act"],
    type: "ai_transparency_missing",
    title: "Keine Transparenzpflicht für KI-System",
    citation: "Art. 50 VO (EU) 2024/1689",
    knowledgeBaseId: "ai_act_50",
    severity: "mittel",
    pattern: /\b(?:KI-System|AI-System|Chatbot|generativ)\b/i,
    guard: /\b(?:Transparenz|Kennzeichnung|Offenlegung|Hinweis\s+auf\s+KI)\b/i,
    why: "Für das KI-System fehlt eine Transparenz- oder Kennzeichnungspflicht.",
    suggestion: "Transparenzhinweis und Kennzeichnung KI-generierter Inhalte ausdrücklich regeln.",
  },
  {
    packs: ["ai_act"],
    type: "ai_training_data_missing",
    title: "Keine Rechtezusicherung für Trainingsdaten",
    citation: "Art. 50 VO (EU) 2024/1689; § 307 BGB",
    knowledgeBaseId: "ai_act_50",
    severity: "hoch",
    pattern: /\b(?:Trainingsdaten|Modelltraining|Fine-?Tuning)\b/i,
    guard: /\b(?:Rechtefreiheit|Freigabe|Lizenz|Gew(?:ä|ae)hrleistung|unbedenklich)\b/i,
    why: "Trainingsdaten werden genannt, aber keine Rechtezusicherung oder Freigabe erteilt.",
    suggestion: "Zusicherung aufnehmen, dass Trainingsdaten rechtmäßig genutzt werden und keine Rechte Dritter verletzen.",
  },
  {
    packs: ["ai_act"],
    type: "ai_oversight_missing",
    title: "Keine menschliche Aufsicht bei Hochrisiko-KI",
    citation: "Art. 14 VO (EU) 2024/1689",
    knowledgeBaseId: "ai_act_50",
    severity: "hoch",
    pattern: /\b(?:Hochrisiko|High[-\s]?Risk|automatisierte\s+Entscheidung)\b/i,
    guard: /\b(?:menschliche\s+Aufsicht|Human[-\s]?in[-\s]?the[-\s]?Loop|Freigabe\s+durch)\b/i,
    why: "Bei Hochrisiko- oder automatisierten Entscheidungen fehlt eine menschliche Aufsicht.",
    suggestion: "Menschliche Aufsicht, Freigabeschritte und Widerspruchsrechte vertraglich absichern.",
  },

  // --------------------------------------------------------------- Employment
  {
    packs: ["employment"],
    type: "employment_fixed_term_chain",
    title: "Kettenbefristung ohne Sachgrund",
    citation: "§ 14 Abs. 2 TzBfG",
    knowledgeBaseId: "tzbfg_12",
    severity: "hoch",
    pattern: /\b(?:befristet|Befristung)\b/i,
    guard: /\b(?:Sachgrund|sachliche[rn]?\s+Grund|Zweckbefristung)\b/i,
    why: "Die Befristung nennt keinen Sachgrund; bei Kettenbefristungen ist das regelmäßig unwirksam.",
    suggestion: "Sachgrund ausdrücklich benennen oder die Befristung auf die gesetzlichen Grenzen stützen.",
  },
  {
    packs: ["employment"],
    type: "employment_forfeiture_short",
    title: "Ausschlussfrist unter drei Monaten",
    citation: "§ 307 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "hoch",
    pattern: /\b(?:Ausschlussfrist|Verfallfrist)\b/i,
    guard: /\b(?:drei\s+Monate|3\s+Monate|Mindestlohn|Vorsatz)\b/i,
    why: "Die Ausschlussfrist ist zu kurz oder erfasst zwingende Ansprüche.",
    suggestion: "Mindestens drei Monate vorsehen und Vorsatz sowie Mindestlohnansprüche ausnehmen.",
  },
  {
    packs: ["employment"],
    type: "employment_overtime_blanket",
    title: "Pauschale Überstundenabgeltung ohne Obergrenze",
    citation: "§ 307 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    pattern: /\b(?:Ü|Ue)berstunden\b/i,
    guard: /\b(?:h(?:ö|oe)chstens|maximal)\s+\d+\s*(?:Stunden|pro\s+Monat)\b/i,
    why: "Alle Überstunden werden pauschal abgegolten, ohne Obergrenze.",
    suggestion: "Pauschale auf ein konkretes monatliches Volumen begrenzen; darüber hinaus gesondert vergüten.",
  },

  // --------------------------------------------------------- EN MSA/SOW/DPA
  {
    packs: ["en_law_msa_sow_dpa"],
    type: "en_indemnity_uncapped",
    title: "Uncapped indemnity outside the liability cap",
    citation: "English law: UCTA 1977 reasonableness; § 307 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "hoch",
    pattern: /\bindemnif/i,
    guard: /\b(?:subject\s+to\s+the\s+(?:liability\s+)?cap|shall\s+not\s+exceed|aggregate\s+cap)\b/i,
    why: "The indemnity is not brought under the liability cap and can expose one party without limit.",
    suggestion: "Bring the indemnity under an aggregate cap, or carve out only third-party IP infringement with reciprocal protection.",
  },
  {
    packs: ["en_law_msa_sow_dpa"],
    type: "en_dpa_missing",
    title: "Processing of personal data without a DPA",
    citation: "Art. 28 GDPR",
    knowledgeBaseId: "dsgvo_28",
    severity: "hoch",
    pattern: /\b(?:personal\s+data|personenbezogene\s+Daten)\b/i,
    guard: /\b(?:data\s+processing\s+agreement|DPA|Art(?:icle)?\.?\s*28|Auftragsverarbeitung)\b/i,
    why: "Personal data is processed but no data-processing agreement or Article 28 reference is present.",
    suggestion: "Attach a DPA that satisfies Article 28 GDPR and incorporate it by reference.",
  },
  {
    packs: ["en_law_msa_sow_dpa"],
    type: "en_exclusive_remedy",
    title: "Exclusive remedy without fraud carve-out",
    citation: "English law: UCTA 1977; § 307 BGB",
    knowledgeBaseId: "bgb_307",
    severity: "mittel",
    pattern: /exclusive\s+remedy/i,
    guard: /\b(?:fraud|wilful\s+misconduct|death|personal\s+injury|gross\s+negligence)\b/i,
    why: "The exclusive remedy leaves no room for fraud or statutory claims.",
    suggestion: "Carve out fraud, wilful misconduct, death/personal injury and gross negligence.",
  },
];

export function listPracticePacks() {
  return Object.values(PRACTICE_PACKS).map((p) => ({
    ...p,
    rules: RULES.filter((rule) => rule.packs.includes(p.id)).length,
  }));
}

function lineOf(text, index) {
  return text.slice(0, index).split("\n").length;
}

export function evaluatePracticePack(text, packId) {
  if (!PRACTICE_PACKS[packId]) {
    throw new Error(`Unbekanntes Praxis-Pack: ${packId}`);
  }
  const source = String(text || "");
  const findings = [];
  for (const rule of RULES.filter((r) => r.packs.includes(packId))) {
    const match = source.match(rule.pattern);
    if (!match) continue;
    if (rule.guard && rule.guard.test(source)) continue;
    const line = lineOf(source, match.index);
    findings.push({
      id: `pack-${packId}-${rule.type}-${line}`,
      type: rule.type,
      title: rule.title,
      titlePlainGerman: rule.title,
      severity: rule.severity,
      citation: rule.citation,
      knowledgeBaseId: rule.knowledgeBaseId,
      excerpt: source.slice(match.index, Math.min(source.length, match.index + 400)).split("\n")[0],
      lineNumbers: [line, line],
      why: rule.why,
      suggestion: rule.suggestion,
      engine: `practice-pack:${packId}`,
      reviewStatus: "pending_volljurist",
    });
  }
  return { pack: packId, title: PRACTICE_PACKS[packId].title, findings };
}
