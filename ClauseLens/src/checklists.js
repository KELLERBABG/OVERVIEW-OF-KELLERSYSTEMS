"use strict";

/**
 * Missing-Clause Checklists (MASTER_PLAN § 7, M3.2).
 *
 * These are deterministic presence checks, not a legal sufficiency opinion.
 * Every item names the norm it operationalises and the textual signal that a
 * clause family exists somewhere in the document. A "missing" result means
 * only that no signal matched — it never states that the contract is invalid.
 */

export const CHECKLISTS = Object.freeze({
  dsgvo_art28_avv: Object.freeze({
    id: "dsgvo_art28_avv",
    title: "Auftragsverarbeitung — Pflichtinhalte Art. 28 Abs. 3 DSGVO",
    norm: "Art. 28 Abs. 3 DSGVO",
    jurisdiction: "DE/EU",
    reviewStatus: "structural_placeholder_pending_volljurist",
    items: Object.freeze([
      {
        id: "gegenstand_dauer_art_zweck",
        label: "Gegenstand, Dauer, Art und Zweck der Verarbeitung",
        signal: [/\bGegenstand\b[^.]{0,120}\bVerarbeitung/i, /\bArt und Umfang\b[^.]{0,120}\bVerarbeitung/i],
      },
      {
        id: "weisungsbindung",
        label: "Verarbeitung nur auf dokumentierte Weisung",
        signal: [/\bweisungsgebunden\b/i, /\bnach\s+Weisung(?:en)?\b/i, /\bWeisungen des Verantwortlichen\b/i],
      },
      {
        id: "vertraulichkeit",
        label: "Vertraulichkeitspflicht der eingesetzten Personen",
        signal: [/\bVertraulichkeit\b/i, /\bvertraulich\b/i, /\bVerschwiegenheit\b/i],
      },
      {
        id: "tom_art32",
        label: "Technische und organisatorische Maßnahmen (Art. 32 DSGVO)",
        signal: [/\bArt\.?\s*32\b/i, /\btechnische und organisatorische Ma(?:ß|ss)nahmen\b/i, /\bTOM\b/],
      },
      {
        id: "unterauftragnehmer",
        label: "Genehmigung und Weitergabe an Unterauftragnehmer",
        signal: [/\bUnterauftrag\w*/i, /\bSubunternehmer\w*/i, /\bSub-?Processors?\b/i],
      },
      {
        id: "betroffenenrechte",
        label: "Unterstützung bei Betroffenenrechten",
        signal: [/\bBetroffenenrechte\b/i, /\bAuskunfts?recht\b/i, /\bBerichtigung\b/i, /\bL(?:ö|oe)schung\b/i],
      },
      {
        id: "loeschung_rueckgabe",
        label: "Löschung oder Rückgabe nach Vertragsende",
        signal: [/\bL(?:ö|oe)schung\b/i, /\bR(?:ü|ue)ckgabe\b/i, /\bvernichten\b/i],
      },
      {
        id: "audit",
        label: "Prüfungs- und Kontrollrechte des Verantwortlichen",
        signal: [/\bAudit\b/i, /\bPr(?:ü|ue)fungsrecht\b/i, /\bKontrollrecht\b/i, /\b(?:ü|ue)berpr(?:ü|ue)fen\b/i],
      },
      {
        id: "meldepflicht",
        label: "Meldung von Datenschutzverletzungen",
        signal: [/\bVerletzung des Schutzes personenbezogener Daten\b/i, /\bDatenschutzvorfall\b/i, /\bMeldepflicht\b/i],
      },
    ]),
  }),

  dora_art30_ict: Object.freeze({
    id: "dora_art30_ict",
    title: "IKT-Drittparteienvereinbarung — Pflichtinhalte Art. 30 DORA",
    norm: "Art. 30 VO (EU) 2022/2554 (DORA)",
    jurisdiction: "EU",
    reviewStatus: "structural_placeholder_pending_volljurist",
    items: Object.freeze([
      {
        id: "leistungsbeschreibung",
        label: "Klare und vollständige Beschreibung der IKT-Leistung",
        signal: [/\bLeistungsbeschreibung\b/i, /\nBeschreibung der (?:IKT-)?Dienstleistung/i, /\bServicebeschreibung\b/i],
      },
      {
        id: "datenstandorte",
        label: "Standorte der Datenverarbeitung und Datenspeicherung",
        signal: [/\bStandort\b/i, /\bDatenspeicher(?:ung|ort)?\b/i, /\bVerarbeitungsort\b/i, /\bRechenzentrum\b/i],
      },
      {
        id: "verfuegbarkeit_integritaet",
        label: "Verfügbarkeit, Integrität und Wiederherstellung",
        signal: [/\bVerf(?:ü|ue)gbarkeit\b/i, /\bIntegrit(?:ä|ae)t\b/i, /\bWiederherstellung\b/i],
      },
      {
        id: "zugriff_rueckgabe",
        label: "Zugriff, Rückgabe und Rückführung von Daten",
        signal: [/\bZugriff\b/i, /\bR(?:ü|ue)ckgabe\b/i, /\bR(?:ü|ue)ckf(?:ü|ue)hrung\b/i, /\bExport\b/i],
      },
      {
        id: "sla",
        label: "Service-Level und Leistungsmessung",
        signal: [/\bService[-\s]?Level\b/i, /\bSLA\b/i, /\bReaktionszeit\b/i, /\bVerf(?:ü|ue)gbarkeitsquote\b/i],
      },
      {
        id: "audit_ueberwachung",
        label: "Überwachungs- und Auditrechte des Finanzunternehmens",
        signal: [/\bAudit\b/i, /\bPr(?:ü|ue)fungsrecht\b/i, /\b(?:Ü|Ue)berwachung\b/i, /\bEinsichtsrecht\b/i],
      },
      {
        id: "exit_strategie",
        label: "Ausstiegsstrategie und Beendigungsunterstützung",
        signal: [/\bAusstieg(?:sstrategie)?\b/i, /\bExit\b/i, /\bBeendigungsunterst(?:ü|ue)tzung\b/i, /\bTransition\b/i],
      },
      {
        id: "aufsicht_mitwirkung",
        label: "Mitwirkung an aufsichtsrechtlichen Vorgaben",
        signal: [/\bAufsicht\b/i, /\bBaFin\b/i, /\bzust(?:ä|ae)ndige Beh(?:ö|oe)rde\b/i],
      },
      {
        id: "kuendigungsrechte",
        label: "Kündigungs- und Beendigungsrechte",
        signal: [/\bK(?:ü|ue)ndigung\b/i, /\bau(?:ß|ss)erordentlich\b/i, /\bBeendigung\b/i],
      },
      {
        id: "sub_outsourcing",
        label: "Steuerung der Sub-Outsourcing-Kette",
        signal: [/\bUnterauftrag\b/i, /\bSub-?Outsourcing\b/i, /\bLieferkette\b/i],
      },
    ]),
  }),

  eu_data_act_art25_switching: Object.freeze({
    id: "eu_data_act_art25_switching",
    title: "Cloud-Wechsel — Pflichtsignale Art. 23–31 EU Data Act",
    norm: "VO (EU) 2023/2854 (EU Data Act), Art. 23–31",
    jurisdiction: "EU",
    reviewStatus: "structural_placeholder_pending_volljurist",
    items: Object.freeze([
      {
        id: "wechselrecht",
        label: "Recht zum Wechsel des Datenverarbeitungsdienstes",
        signal: [/\bWechsel\b/i, /\bPortierung\b/i, /\bMigration\b/i],
      },
      {
        id: "uebergangsfrist",
        label: "Übergangsfrist von mindestens 30 Tagen",
        signal: [/\b30\s*(?:Tage|Kalendertage)\b/i, /\bdrei(?:ß|ss)ig\s*Tage\b/i, /\b(?:Ü|Ue)bergangsfrist\b/i],
      },
      {
        id: "keine_egress_gebuehren",
        label: "Keine oder transparente Ausgangsgebühren",
        signal: [/\bAusgangsgeb(?:ü|ue)hr/i, /\bEgress\b/i, /\bDaten(?:ü|ue)bertragungskosten\b/i, /\bkostenfrei(?:e|er)?\s+(?:Daten)?(?:export|(?:ü|ue)bertragung)\b/i],
      },
      {
        id: "exportformat",
        label: "Export in maschinenlesbarem, offenem Format",
        signal: [/\bmaschinenlesbar\b/i, /\boffenes? Format\b/i, /\bJSON\b/i, /\bCSV\b/i],
      },
      {
        id: "interoperabilitaet",
        label: "Interoperabilität und dokumentierte Schnittstellen",
        signal: [/\bInteroperabilit(?:ä|ae)t\b/i, /\bSchnittstelle\b/i, /\bAPI\b/i],
      },
      {
        id: "aenderungsankuendigung",
        label: "Vorlaufzeit bei Änderungen der Leistung",
        signal: [/\bAnk(?:ü|ue)ndigung\b/i, /\bVorlauf(?:zeit)?\b/i, /\b(?:Ä|Ae)nderung(?:en)?\b[^.]{0,60}\b(?:Frist|Tage|Monate)\b/i],
      },
    ]),
  }),
});

function compileSignals(item) {
  return item.signal.map((pattern) =>
    pattern instanceof RegExp ? pattern : new RegExp(pattern, "i")
  );
}

/**
 * Evaluates one checklist against the document text.
 * Returns present/missing item ids with the matched excerpt for evidence.
 */
export function evaluateChecklist(text, checklistId) {
  const checklist = CHECKLISTS[checklistId];
  if (!checklist) throw new Error(`Unbekannte Missing-Clause-Checkliste: ${checklistId}`);
  const source = String(text || "");
  const present = [];
  const missing = [];

  for (const item of checklist.items) {
    const patterns = compileSignals(item);
    let excerpt = null;
    for (const pattern of patterns) {
      const match = source.match(pattern);
      if (match) {
        excerpt = source
          .slice(Math.max(0, match.index - 40), Math.min(source.length, match.index + match[0].length + 80))
          .replace(/\s+/g, " ")
          .trim();
        break;
      }
    }
    if (excerpt) present.push({ id: item.id, label: item.label, excerpt });
    else missing.push({ id: item.id, label: item.label });
  }

  return {
    id: checklist.id,
    title: checklist.title,
    norm: checklist.norm,
    jurisdiction: checklist.jurisdiction,
    reviewStatus: checklist.reviewStatus,
    total: checklist.items.length,
    present,
    missing,
    complete: missing.length === 0,
  };
}

export function evaluateChecklists(text, checklistIds = []) {
  return checklistIds.map((id) => evaluateChecklist(text, id));
}

export function listChecklists() {
  return Object.values(CHECKLISTS).map((c) => ({
    id: c.id,
    title: c.title,
    norm: c.norm,
    items: c.items.length,
    reviewStatus: c.reviewStatus,
  }));
}
