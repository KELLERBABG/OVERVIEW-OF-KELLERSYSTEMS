/**
 * Versioned legal knowledge base (ADR-05).
 *
 * Single source of truth for norms, dockets and drafting positions. Every entry
 * carries an explicit review status. Nothing is marked `volljurist_signed_off`
 * without a date and a named reviewer; the LLM grounding gate refuses citations
 * that are not present here.
 */

export const KB_VERSION = "0.3.0-draft";

const norm = (id, citation, title, instrument, extra = {}) => ({
  id,
  citation,
  title,
  instrument,
  status: "in_force",
  reviewStatus: "pending_volljurist",
  signoffDate: null,
  ...extra,
});

export const NORMS = Object.freeze([
  norm("bgb_305", "§ 305 BGB", "Einbeziehung Allgemeiner Geschäftsbedingungen", "BGB"),
  norm("bgb_305b", "§ 305b BGB", "Vorrang der Individualabrede", "BGB"),
  norm("bgb_305c", "§ 305c BGB", "Überraschende und mehrdeutige Klauseln", "BGB"),
  norm("bgb_306", "§ 306 BGB", "Rechtsfolgen unwirksamer Klauseln", "BGB"),
  norm("bgb_307", "§ 307 BGB", "Inhaltskontrolle", "BGB"),
  norm("bgb_308", "§ 308 BGB", "Klauselverbote mit Wertungsmöglichkeit", "BGB"),
  norm("bgb_309", "§ 309 BGB", "Klauselverbote ohne Wertungsmöglichkeit", "BGB"),
  norm("bgb_309_7", "§ 309 Nr. 7 BGB", "Freizeichnung von der Haftung", "BGB"),
  norm("bgb_309_9b", "§ 309 Nr. 9 lit. b BGB", "Laufzeit und automatische Verlängerung", "BGB"),
  norm("bgb_288", "§ 288 BGB", "Verzugszinsen", "BGB"),
  norm("bgb_271a", "§ 271a BGB", "Vereinbarung über Zahlungsfristen", "BGB"),
  norm("bgb_438", "§ 438 BGB", "Verjährung von Mängelansprüchen (Kauf)", "BGB"),
  norm("bgb_634a", "§ 634a BGB", "Verjährung von Mängelansprüchen (Werk)", "BGB"),
  norm("bgb_640", "§ 640 BGB", "Abnahme", "BGB"),
  norm("zpo_38", "§ 38 ZPO", "Gerichtsstandsvereinbarung", "ZPO"),
  norm("hgb_74", "§§ 74 ff. HGB", "Wettbewerbsverbot", "HGB"),
  norm("hgb_89b", "§ 89b HGB", "Ausgleichsanspruch des Handelsvertreters", "HGB"),
  norm("inso_119", "§ 119 InsO", "Unwirksame Vereinbarungen in der Insolvenz", "InsO"),
  norm("dsgvo_28", "Art. 28 DSGVO", "Auftragsverarbeiter", "DSGVO"),
  norm("dsgvo_28_3", "Art. 28 Abs. 3 DSGVO", "Pflichtinhalte der Auftragsverarbeitung", "DSGVO"),
  norm("dsgvo_32", "Art. 32 DSGVO", "Sicherheit der Verarbeitung", "DSGVO"),
  norm("dsgvo_33", "Art. 33 DSGVO", "Meldung von Verletzungen", "DSGVO"),
  norm("dora_30", "Art. 30 VO (EU) 2022/2554", "Vertragliche Regelungen für IKT-Dienstleistungen (DORA)", "DORA"),
  norm("dora_29", "Art. 29 VO (EU) 2022/2554", "Konzentrationsrisiko (DORA)", "DORA"),
  norm("data_act_25", "Art. 25 VO (EU) 2023/2854", "Wechsel zwischen Datenverarbeitungsdiensten (EU Data Act)", "EU Data Act"),
  norm("data_act_23_31", "Art. 23–31 VO (EU) 2023/2854", "Wechsel- und Interoperabilitätsregeln (EU Data Act)", "EU Data Act"),
  norm("ai_act_50", "Art. 50 VO (EU) 2024/1689", "Transparenzpflichten für KI-Systeme (EU AI Act)", "EU AI Act"),
  norm("nis2_23", "Art. 23 RL (EU) 2022/2555", "Melde- und Berichtspflichten (NIS2)", "NIS2"),
  norm("tzbfg_12", "§ 12 TzBfG", "Arbeit auf Abruf", "TzBfG"),
  norm("aueg_1", "§ 1 AÜG", "Arbeitnehmerüberlassung", "AÜG"),
  norm("prkg_1", "§ 1 PrKG", "Preisklauseln", "PrKG"),
]);

export const DOCKETS = Object.freeze([
  {
    id: "bgh_ix_zr_169_11",
    court: "BGH",
    docket: "IX ZR 169/11",
    date: null,
    holdingSummary: null,
    reviewStatus: "pending_volljurist",
    note: "Citation reserved for review; no Leitsatz is published until a Volljurist signs it off.",
  },
  {
    id: "bgh_ix_zr_213_21",
    court: "BGH",
    docket: "IX ZR 213/21",
    date: null,
    holdingSummary: null,
    reviewStatus: "pending_volljurist",
    note: "Citation reserved for review; no Leitsatz is published until a Volljurist signs it off.",
  },
]);

const clauses = [
  {
    id: "liability_cap_balanced",
    knowledgeBaseId: "bgb_307",
    language: "de",
    preferred: "Unbeschränkte Haftung für Vorsatz, grobe Fahrlässigkeit und Personenschäden; im Übrigen Begrenzung auf den vertragstypischen, vorhersehbaren Schaden und die Jahresvergütung.",
    fallback: "Haftung für einfache Fahrlässigkeit nur bei Verletzung wesentlicher Vertragspflichten, begrenzt auf den vertragstypischen, vorhersehbaren Schaden.",
    walkAway: "Keine Freizeichnung von Vorsatz, grober Fahrlässigkeit oder Personenschäden.",
  },
  {
    id: "data_portability_eu",
    knowledgeBaseId: "data_act_23_31",
    language: "de",
    preferred: "Jederzeitiger vollständiger Export in einem maschinenlesbaren offenen Format; kostenfreie Wechselunterstützung für mindestens 30 Tage.",
    fallback: "Export innerhalb von 30 Tagen in einem dokumentierten Standardformat gegen transparent ausgewiesene, angemessene Gebühr.",
    walkAway: "Kein Ausschluss des Datenexports und keine wirtschaftlich prohibitive Wechselgebühr.",
  },
  {
    id: "audit_rights_avv",
    knowledgeBaseId: "dsgvo_28_3",
    language: "de",
    preferred: "Prüfungsrecht des Verantwortlichen nach Ankündigung, bei regulatorischem Anlass auch ohne Vorlauf.",
    fallback: "Jährliches Audit nach 30 Tagen Ankündigung oder Vorlage eines aktuellen unabhängigen Prüfungsberichts.",
    walkAway: "Kein vollständiger Ausschluss von Nachweis- und Prüfungsrechten.",
  },
];

export const DRAFTING_CLAUSES = Object.freeze(clauses.map((c) => Object.freeze({
  ...c,
  reviewStatus: "draft_pending_volljurist",
})));

const normById = new Map(NORMS.map((n) => [n.id, n]));

export function findNorm(id) {
  return normById.get(id) || null;
}

export function assertKnownNorm(id) {
  const entry = findNorm(id);
  if (!entry) {
    const error = new Error(`Unbekannte Knowledge-Base-ID: ${id}`);
    error.code = "KB_UNKNOWN_NORM";
    throw error;
  }
  return entry;
}

export function citationFor(id) {
  return findNorm(id)?.citation || null;
}

export function searchNorms(query) {
  const needle = String(query || "").toLowerCase().trim();
  if (!needle) return [...NORMS];
  return NORMS.filter((entry) =>
    `${entry.id} ${entry.citation} ${entry.title} ${entry.instrument}`.toLowerCase().includes(needle)
  );
}

export function findDocket(docket) {
  return DOCKETS.find((d) => d.docket === docket || d.id === docket) || null;
}

export function isKnownCitation(citation) {
  if (!citation) return false;
  const needle = String(citation).toLowerCase();
  return NORMS.some((n) => needle.includes(n.citation.toLowerCase())) ||
    DOCKETS.some((d) => needle.includes(d.docket.toLowerCase()));
}

export function kbStats() {
  return {
    version: KB_VERSION,
    norms: NORMS.length,
    dockets: DOCKETS.length,
    draftingClauses: DRAFTING_CLAUSES.length,
    signedOff: [...NORMS, ...DOCKETS].filter((e) => e.reviewStatus === "volljurist_signed_off").length,
    pendingReview: [...NORMS, ...DOCKETS].filter((e) => e.reviewStatus !== "volljurist_signed_off").length,
  };
}
