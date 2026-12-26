"use strict";

/**
 * Tier 12: close the remaining catalogue gaps without widening existing
 * families beyond their doctrine.
 *
 * Three genuinely distinct families are added:
 *   - evasion of AGB control by declaring §§ 305–309 BGB inapplicable;
 *   - language-control clauses that make the German text non-binding;
 *   - consumer clauses on payment timing, contract formation, interpretation
 *     and ancillary duties that are one-sided under § 307 BGB.
 *
 * Everything else is a supplement for the family that already owns the
 * doctrine (construction, software, staffing, insurance, Bauspar, medical,
 * commercial agency, transaction, employment, consumer ordering).
 */

export const TIER12_RULES = [
  {
    type: "agb_control_evasion",
    title: "AGB-Kontrolle durch Abbedingung der §§ 305–309 BGB ausgehebelt",
    tags: ["agb", "klauselverbote", "bgb-305", "bgb-307", "bgb-310", "unternehmer", "abbedingung"],
    citation: "§ 307 BGB, § 310 Abs. 1 BGB, § 305 BGB",
    fastTest: /305|306|307|308|309|klauselverbot|abbeding|keine\s+anwendung|agb/i,
    patterns: [
      /(?:§§?\s*305\s*(?:bis|-)\s*309|§§?\s*305\s*ff\.?)\s*(?:BGB)?[^.!?\n]{0,120}?(?:keine\s+Anwendung|nicht\s+anwendbar|abbedungen|ausgeschlossen)/i,
      /(?:Klauselverbote|Vorschriften\s+der\s+§§?\s*305\s*(?:bis|-)\s*309)[^.!?\n]{0,160}?(?:keine\s+Anwendung|nicht\s+anwendbar|abbedungen|ausgeschlossen)/i,
      /(?:AGB|allgemeine\s+Gesch(?:ä|ae)ftsbedingungen)[^.!?\n]{0,180}?(?:keiner\s+Inhaltskontrolle|nicht\s+der\s+Inhaltskontrolle|Kontrolle\s+entzogen)/i,
    ],
    severity: "hoch",
    why: "Die Klausel erklärt die gesetzliche AGB-Kontrolle der §§ 305 bis 309 BGB für unanwendbar. Auch gegenüber Unternehmern sind die zwingenden Wertungen des § 307 BGB und die Bereichsausnahmen des § 310 Abs. 1 BGB nicht dispositiv; eine pauschale Abbedingung ist unwirksam.",
    suggestion: "Die gesetzliche Inhaltskontrolle ausdrücklich stehen lassen und allenfalls die engen Bereichsausnahmen des § 310 Abs. 1 BGB ausdrücklich und gegenstandsbezogen regeln.",
  },
  {
    type: "language_control_deficit",
    title: "Sprachklausel macht die deutsche Fassung einseitig unverbindlich",
    tags: ["sprachklausel", "language", "controlling-language", "deutsch", "englisch", "translation", "verbindlich"],
    citation: "§ 305c Abs. 2 BGB, § 307 BGB, Art. 5 Abs. 1 GG, Art. 101 AEUV",
    fastTest: /sprach|language|deutsche?\s+fassung|english\s+version|translation|verbindlich|authoritative/i,
    patterns: [
      /(?:deutsche?\s+Fassung|deutsche?\s+Version|German\s+(?:version|translation))[^.!?\n]{0,180}?(?:Informationszwecken|convenience\s+only|nicht\s+verbindlich|not\s+binding|shall\s+not\s+be\s+binding)/i,
      /(?:English\s+(?:language\s+)?version|englische?\s+Fassung)[^.!?\n]{0,180}?(?:sole\s+authoritative|prevails|maßgeblich|verbindlich|geht\s+vor)/i,
      /(?:Übersetzung|translation)[^.!?\n]{0,140}?(?:ausschlie(?:ß|ss)lich\s+Informationszwecken|convenience\s+only|nicht\s+verbindlich)/i,
    ],
    severity: "mittel",
    why: "Die Klausel entzieht der deutschen Fassung pauschal die rechtliche Verbindlichkeit und weist die Auslegung allein der englischen Fassung zu. Bei Verbrauchern und bei Verträgen mit deutschem Erfüllungsort verletzt das das Transparenzgebot und die Unklarheitenregel des § 305c Abs. 2 BGB.",
    suggestion: "Beide Fassungen gleich verbindlich stellen oder die verbindliche Sprache nur für klar bezeichnete Regelungsbereiche und mit angemessener Übergangs- und Prüfmöglichkeit festlegen.",
  },
  {
    type: "consumer_terms_transparency_deficit",
    title: "Verbraucherklausel: Zahlung, Vertragsschluss, Auslegung oder Nebenpflicht einseitig",
    tags: ["verbraucher", "bgb-307", "bgb-309", "sepa", "lieferung", "rufnummer", "abrechnung", "auslegung", "bewertung", "garantie"],
    citation: "§ 307 BGB, § 309 Nr. 11 BGB, § 312j BGB, § 305c Abs. 2 BGB, § 433 BGB, § 355 BGB",
    fastTest: /verbraucher|kunde|k(?:ä|ae)ufer|ware|lieferung|versand|sepa|lastschrift|rufnummer|abrechnung|auslegung|bewertung|garantie|bauteil|servicepaket/i,
    patterns: [
      /(?:Ware|Lieferung)[^.!?\n]{0,160}?(?:erst\s+nach\s+vollst(?:ä|ae)ndiger\s+(?:Bezahlung|Zahlung))[^.!?\n]{0,180}?(?:Lieferung\s+auf\s+Rechnung|Kauf\s+auf\s+Rechnung)[^.!?\n]{0,100}?(?:ausgeschlossen|nicht\s+m(?:ö|oe)glich)/i,
      /(?:SEPA|Lastschrift|Einzugserm(?:ä|ae)chtigung)[^.!?\n]{0,200}?(?:Jahresbeitrag|Beitrag|Entgelt)[^.!?\n]{0,160}?(?:vor\s+F(?:ä|ae)lligkeit|vierzehn\s+Tage\s+vor)[^.!?\n]{0,180}?(?:Leistung|Erbringung)[^.!?\n]{0,100}?(?:noch\s+nicht\s+erbracht|nicht\s+erbracht)/i,
      /(?:Vertrag|Vertragsschluss)[^.!?\n]{0,180}?(?:erst\s+mit\s+der\s+Auslieferung|erst\s+bei\s+Auslieferung)[^.!?\n]{0,200}?(?:Anbieter|Verk(?:ä|ae)ufer)[^.!?\n]{0,160}?(?:ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden|nach\s+freiem\s+Ermessen)[^.!?\n]{0,100}?(?:ablehnen|zur(?:ü|ue)cktreten)/i,
      /(?:Rufnummernmitnahme|Mitnahme\s+der\s+bisherigen\s+Rufnummer)[^.!?\n]{0,200}?(?:Entgelt|Geb(?:ü|ue)hr)[^.!?\n]{0,180}?(?:unabh(?:ä|ae)ngig\s+vom\s+Erfolg|unabh(?:ä|ae)ngig\s+von\s+der\s+Mitnahme)/i,
      /(?:Jahresabrechnung|Abrechnung)[^.!?\n]{0,180}?(?:zw(?:ö|oe)lf\s+Monaten|12\s+Monaten)[^.!?\n]{0,200}?(?:Nachforderungen|Nachzahlung)[^.!?\n]{0,180}?(?:nach\s+Ablauf|auch\s+nach)[^.!?\n]{0,120}?(?:geltend\s+machen|erheben|fordern)/i,
      /(?:kostenlose\s+)?Erstberatung[^.!?\n]{0,180}?(?:Abnahme\s+von\s+mindestens|mindestens\s+(?:drei|3)\s+Servicepaketen)[^.!?\n]{0,200}?(?:Preise|Entgelt)[^.!?\n]{0,120}?(?:Anbieter|bei\s+Vertragsbeginn)\s+festlegt/i,
      /(?:Begriffe|Bedingungen)[^.!?\n]{0,180}?(?:Auslegung|auszulegen)[^.!?\n]{0,160}?(?:Anbieter|Verwender)[^.!?\n]{0,140}?(?:im\s+Zweifel|ma(?:ß|ss)geblich|zugrunde\s+legt)/i,
      /(?:Haftung\s+des\s+Abschlussvertreters|Abschlussvertreter)[^.!?\n]{0,200}?(?:auf\s+vors(?:ä|ae)tzlich|Vorsatz)[^.!?\n]{0,160}?(?:beschr(?:ä|ae)nkt|begrenzt)[^.!?\n]{0,180}?(?:Einstandspflicht|Haftung)[^.!?\n]{0,100}?(?:abgelehnt|ausgeschlossen)/i,
    /(?:Kosten\s+der\s+Vertragsanbahnung|Anbahnungskosten)[^.!?\n]{0,240}?(?:Vermittler|Abschlussvertreter|f(?:ü|ue)r\s+den\s+Anbieter\s+handelnd)[^.!?\n]{0,220}?(?:Leistung\s+nicht\s+erbringt|nicht\s+erf(?:ü|ue)llt|Vertrag\s+nicht\s+zustande)/i,
    /(?:Rufnummernmitnahme|Mitnahme\s+der\s+bisherigen\s+Rufnummer)[^.!?\n]{0,220}?(?:Entgelt|Geb(?:ü|ue)hr)[^.!?\n]{0,200}?(?:unabh(?:ä|ae)ngig\s+vom\s+Erfolg|unabh(?:ä|ae)ngig\s+von\s+der\s+Mitnahme)/i,
      /(?:öffentliche\s+Äu(?:ß|ss)erungen|Bewertungen)[^.!?\n]{0,180}?(?:unterlassen|untersagt|nicht\s+gestattet)[^.!?\n]{0,180}?(?:Ruf|Ansehen)[^.!?\n]{0,100}?(?:beeintr(?:ä|ae)chtigen|sch(?:ä|ae)digen)/i,
      /(?:Garantie|Gew(?:ä|ae)hrleistung)[^.!?\n]{0,180}?(?:endet|erl(?:ö|oe)scht|entf(?:ä|ae)llt)[^.!?\n]{0,180}?(?:nicht\s+freigegebene|nicht\s+vom\s+Anbieter\s+freigegebene)[^.!?\n]{0,120}?(?:Bauteile|Software)[^.!?\n]{0,160}?(?:unabh(?:ä|ae)ngig|urs(?:ä|ae)chlich)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verschiebt Zahlungs-, Liefer-, Auslegungs- oder Nebenpflichten einseitig zulasten des Verbrauchers. § 307 BGB, § 309 Nr. 11 BGB, § 312j BGB und § 305c Abs. 2 BGB verlangen klare, gesetzmäßige und für den Verbraucher vorhersehbare Bedingungen.",
    suggestion: "Zahlung erst nach Leistungserbringung oder mit klarer Sicherung regeln, Vertragsschluss und Ablehnungsrechte transparent fassen, gesetzliche Auslegungsregeln stehen lassen und Bewertungen sowie Garantien nicht pauschal beschneiden.",
  },
];

/**
 * Patterns for existing families. Each one binds a concrete trigger to the
 * statutory consequence already named in that family's citation.
 */
export const TIER12_FAST_TEST_EXTENSIONS = {
  software_license_terms_deficit: /residual|kenntnisse|konzepte|meistbeg|g(?:ü|ue)nstigsten\s+konditionen|nutzungsdaten|auswertungen|leistungsvergleich|testergebnisse|zur(?:ü|ue)ckbehaltung|beteiligung|auftragsbest(?:ä|ae)tigung|nachlizenzierung|mindestumfang|support/i,
  staffing_terms_deficit: /mehrarbeit|sonn|feiertag|schulung|werkvertrag|bauarbeiten|bauhauptgewerbe|konzern|schwestergesellschaft|abgesagter\s+einsatz|einsatz/i,
  insurance_coverage_forfeiture: /r(?:ü|ue)ckkauf|storno|gutachter|sachverst(?:ä|ae)ndig|schadenminderung|aufwendungen|versicherungsschutz|schadenmeldung|jahrespr(?:ä|ae)mie|anzeige/i,
  bauspar_terms_deficit: /kontof(?:ü|ue)hrung|guthaben|sparzins|pr(?:ä|ae)mien|übertragung|zustimmung/i,
  medical_care_terms_deficit: /schweigepflicht|entbindung|patient|kaution|bewohner/i,
  construction_terms_deficit: /r(?:ü|ue)ckgriff|skonto|zahlungsziel|zahlungsfrist|aufrechnung|ersatzwohnung|generalunternehmer|ausf(?:ü|ue)hrende\s+gewerke/i,
  transaction_protection_deficit: /r(?:ü|ue)cktritt|aufrechnung/i,
  employment_unwaivable_right: /schweigen|aufhebungsvertrag|beirat|erledigung|aufhebung|entgeltumwandlung|sonderzahlung|tarifvertr(?:ä|ae)ge|tarifbindung/i,
  penalty: /mahnpauschale|mahngeb(?:ü|ue)hr|zahlungserinnerung/i,
  insolvency_plan_deficit: /zahlungsf(?:ä|ae)higkeit|auszahlungen\s+an\s+die\s+gesellschafter|verwertung|sicherungsgeber|sicherheit/i,
  transaction_protection_deficit: /r(?:ü|ue)cktritt|aufwendungsersatz/i,
  consumer_terms_transparency_deficit: /servicepaket|abschlussvertreter|vertragsanbahnung|rufnummernmitnahme/i,
};

export const TIER12_SUPPLEMENTS = {
  construction_terms_deficit: [
    /(?:R(?:ü|ue)ckgriff|Aufwendungsersatz)[^.!?\n]{0,220}?(?:Vorlieferant|Lieferkette|Wiederverk(?:ä|ae)ufer)[^.!?\n]{0,200}?(?:ausgeschlossen|nicht\s+weiterreichen|selbst\s+tragen)/i,
    /(?:Zahlungsfrist|Zahlungsziel|f(?:ü|ue)r\s+die\s+Zahlung\s+vorgesehene\s+Frist)[^.!?\n]{0,200}?(?:nach\s+freiem\s+Ermessen|einseitig)[^.!?\n]{0,180}?(?:verl(?:ä|ae)nger|Erkl(?:ä|ae)rung)[^.!?\n]{0,180}?(?:Best(?:ä|ae)tigung|Zustimmung)[^.!?\n]{0,100}?(?:nicht\s+erforderlich|entbehrlich)/i,
    /(?:Skonto|Skonti)[^.!?\n]{0,220}?(?:entf(?:ä|ae)llt|nachgefordert|zur(?:ü|ue)ckgefordert)[^.!?\n]{0,200}?(?:r(?:ü|ue)ckwirkend|s(?:ä|ae)mtliche\s+Rechnungen)/i,
    /(?:Besteller|Auftraggeber|K(?:ä|ae)ufer)[^.!?\n]{0,180}?(?:nur\s+aufrechnen|Aufrechnung)[^.!?\n]{0,180}?(?:rechtskr(?:ä|ae)ftig\s+festgestellt|tituliert)[^.!?\n]{0,200}?(?:Verg(?:ü|ue)tung|Zahlung)[^.!?\n]{0,120}?ohne\s+Abzug/i,
    /(?:Bautr(?:ä|ae)ger|Unternehmer)[^.!?\n]{0,200}?(?:R(?:ü|ue)cktritt|zur(?:ü|ue)ckgetreten|zur(?:ü|ue)ck)[^.!?\n]{0,220}?(?:erst\s+nach\s+dem\s+Weiterverkauf|nach\s+Weiterverkauf)[^.!?\n]{0,180}?(?:ohne\s+Zinsen|kein\s+Nutzungsersatz)/i,
    /(?:Ersatzwohnung|Ersatzwohnraum)[^.!?\n]{0,240}?(?:kein\s+Recht|nicht\s+berechtigt|ausgeschlossen)[^.!?\n]{0,160}?(?:ablehnen|Ablehnung|Wahlrecht)/i,
    /(?:Recht|Wahlrecht)[^.!?\n]{0,180}?(?:Ersatzwohnung|Ersatzwohnraum)[^.!?\n]{0,160}?(?:abzulehnen|ablehnen)[^.!?\n]{0,140}?(?:besteht\s+nicht|ausgeschlossen)/i,
    /(?:Bautr(?:ä|ae)ger|Generalunternehmer)[^.!?\n]{0,240}?(?:ausf(?:ü|ue)hrende\s+Gewerke|Ausf(?:ü|ue)hrung)[^.!?\n]{0,240}?(?:haftet\s+(?:er\s+)?(?:auch\s+)?(?:bei|f(?:ü|ue)r)[^.!?\n]{0,100}?nicht|Haftung[^.!?\n]{0,100}?ausgeschlossen)/i,
    /(?:Bautr(?:ä|ae)ger|Generalunternehmer)[^.!?\n]{0,180}?haftet\s+(?:er\s+)?nicht[^.!?\n]{0,140}?f(?:ü|ue)r[^.!?\n]{0,140}?ausf(?:ü|ue)hrende[n]?\s+Gewerke/i,
    /(?:Bautr(?:ä|ae)ger|Generalunternehmer)[^.!?\n]{0,180}?haftet\s+(?:er\s+)?nicht[^.!?\n]{0,140}?f(?:ü|ue)r[^.!?\n]{0,140}?(?:ausf(?:ü|ue)hrende\s+Gewerke|Ausf(?:ü|ue)hrung)/i,
  ],
  commercial_unilateral_privilege_deficit: [
    /(?:Anbieter|Unternehmer)[^.!?\n]{0,220}?(?:bis\s+zum\s+Beginn\s+der\s+Ausf(?:ü|ue)hrung|jederzeit)[^.!?\n]{0,180}?(?:ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden|ohne\s+sachlichen\s+Grund)[^.!?\n]{0,120}?(?:l(?:ö|oe)sen|zur(?:ü|ue)cktreten|beenden)/i,
  ],
  commercial_commission_and_agency_deficit: [
    /(?:Wettbewerbsverbot|gleichartige[n]?\s+Produkte)[^.!?\n]{0,240}?(?:Vertragslaufzeit|w(?:ä|ae)hrend\s+der\s+Vertragslaufzeit)[^.!?\n]{0,200}?(?:auch\s+wenn|nicht\s+in\s+Wettbewerb)[^.!?\n]{0,160}?(?:Zustimmung\s+des\s+Unternehmers|vorherige\s+Zustimmung)/i,
    /(?:w(?:ä|ae)hrend\s+der\s+Vertragslaufzeit|Vertragslaufzeit)[^.!?\n]{0,220}?(?:gleichartige[n]?\s+Produkte|Wettbewerbsverbot)[^.!?\n]{0,200}?(?:auch\s+wenn|nicht\s+in\s+Wettbewerb)[^.!?\n]{0,160}?(?:Zustimmung\s+des\s+Unternehmers|vorherige\s+Zustimmung)/i,
    /(?:Auslagen|verauslagte[n]?\s+Betr(?:ä|ae)ge)[^.!?\n]{0,240}?(?:Zinsen|Verzinsung)[^.!?\n]{0,180}?(?:Basiszinssatz|neun\s+Prozent|9\s+Prozent)[^.!?\n]{0,160}?(?:unabh(?:ä|ae)ngig|Verauslagung)/i,
    /(?:Provision|Innenprovision)[^.!?\n]{0,240}?(?:H(?:ö|oe)he|Empf(?:ä|ae)nger)[^.!?\n]{0,160}?(?:nicht\s+mitgeteilt|nicht\s+offengelegt|verschwiegen)/i,
  ],
  penalty: [
    /(?:Mahnpauschale|Mahngeb(?:ü|ue)hr|Zahlungserinnerung)[\s\S]{0,260}?(?:Nachweis|Gegenbeweis)[\s\S]{0,180}?(?:ausgenommen|ausgeschlossen|nicht\s+zugelassen)/i,
    /(?:Mahnpauschale|Mahngeb(?:ü|ue)hr)[^.!?\n]{0,180}?(?:EUR|Euro|\d+)[^.!?\n]{0,200}?(?:Nachweis|Gegenbeweis)[^.!?\n]{0,140}?(?:ausgenommen|ausgeschlossen|nicht\s+zugelassen)/i,
  ],
  software_license_terms_deficit: [
    /(?:Residualinformationen|allgemeine\s+Kenntnisse|Konzepte,?\s+Techniken)[^.!?\n]{0,240}?(?:ohne\s+jede\s+Einschr(?:ä|ae)nkung|unbeschr(?:ä|ae)nkt)[^.!?\n]{0,200}?(?:Anspr(?:ü|ue)che|Verwertung)[^.!?\n]{0,120}?(?:ausgeschlossen|nicht\s+bestehen)/i,
    /(?:Meistbeg(?:ü|ue)nstigung|g(?:ü|ue)nstigsten\s+Konditionen)[^.!?\n]{0,220}?(?:jederzeit|einseitig)[^.!?\n]{0,140}?(?:widerruflich|widerrufen|beendigen)/i,
    /(?:benchmark|benchmarking)[^.!?\n]{0,220}?(?:publish|share|ver(?:ö|oe)ffentlichen)[^.!?\n]{0,200}?(?:Customer\s+data|Kundendaten|Nutzungsstatistiken)/i,
    /(?:Überschreitung|überschreitet)[^.!?\n]{0,200}?(?:automatisch|automatische)[^.!?\n]{0,160}?(?:Nachlizenzierung|Nachlizenz)[^.!?\n]{0,180}?(?:Listenpreis|Preisliste)[^.!?\n]{0,160}?(?:Anpassung[^.!?\n]{0,40}ausgeschlossen|nicht\s+m(?:ö|oe)glich)/i,
    /(?:Verwertung\s+von\s+Nutzungsdaten|Erstellung\s+von\s+Auswertungen)[^.!?\n]{0,180}?(?:Anlage|Anhang)[^.!?\n]{0,120}?(?:Datenanalyse|Nutzungsdaten)/i,
    /(?:Wartung|Fehlerbehebung|Support)[^.!?\n]{0,200}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?\n]{0,140}?(?:neueste|letzte)[^.!?\n]{0,100}?(?:Version|Produktversion)[^.!?\n]{0,200}?(?:ältere|fr(?:ü|ue)here)[^.!?\n]{0,120}?(?:kein\s+Anspruch|nicht\s+gew(?:ä|ae)hrt|ausgeschlossen)/i,
    /(?:Überschreitung|überschreitet)[^.!?\n]{0,220}?(?:automatisch|automatische)[^.!?\n]{0,180}?(?:Nachlizenzierung|Nachlizenz)[^.!?\n]{0,200}?(?:Listenpreis(?:e|en)?|Preisliste)[^.!?\n]{0,180}?(?:Anpassung[^.!?\n]{0,60}?ausgeschlossen|nicht\s+m(?:ö|oe)glich)/i,
    /(?:Leistung|Leistungsumfang)[^.!?\n]{0,220}?(?:Mindestumfang|Mindestleistung)[^.!?\n]{0,200}?(?:Verg(?:ü|ue)tung|Entgelt)[^.!?\n]{0,140}?(?:unver(?:ä|ae)ndert|nicht\s+anpasst|ohne\s+Anpassung|(?:ä|ae)ndert\s+sich\s+nicht|nicht\s+(?:ä|ae)ndert)/i,
    /(?:Ver(?:ö|oe)ffentlichung|Verbreitung)[^.!?\n]{0,180}?(?:Leistungsvergleiche|Leistungsvergleichen|Benchmark|Testergebnisse|Testergebnissen)[^.!?\n]{0,180}?(?:ohne\s+(?:vorherige\s+)?Zustimmung|nicht\s+gestattet|untersagt)/i,
    /(?:Nutzungsbedingungen|Bedingungen)[^.!?\n]{0,200}?(?:erst\s+mit\s+der\s+Auftragsbest(?:ä|ae)tigung|nach\s+Vertragsschluss)[^.!?\n]{0,200}?(?:Vertragsinhalt|einbezogen)[^.!?\n]{0,180}?(?:ohne\s+dass|nicht\s+zur\s+Kenntnis)/i,
    /(?:Leistung|Leistungsumfang)[^.!?\n]{0,200}?(?:dauerhaft|jederzeit)[^.!?\n]{0,160}?(?:Mindestumfang|Mindestleistung)[^.!?\n]{0,180}?(?:Verg(?:ü|ue)tung|Entgelt)[^.!?\n]{0,100}?(?:unver(?:ä|ae)ndert|nicht\s+anpasst|ohne\s+Anpassung)/i,
    /(?:Leistungsvergleiche|Benchmark|Testergebnisse)[^.!?\n]{0,200}?(?:untersagt|verboten|nicht\s+gestattet)[^.!?\n]{0,160}?(?:Zustimmung|vorherige\s+Zustimmung)/i,
    /(?:Zur(?:ü|ue)ckbehaltungsrecht|Zur(?:ü|ue)ckbehaltung)[^.!?\n]{0,200}?(?:ausschlie(?:ß|ss)lich|nur)[^.!?\n]{0,160}?(?:selben\s+Abrechnungszeitraum|gleichen\s+Abrechnungszeitraum)/i,
    /(?:Beteiligung|Verg(?:ü|ue)tung)[^.!?\n]{0,200}?(?:h(?:ö|oe)chstens\s+f(?:ü|ue)nf\s+Prozent|maximal\s+5\s*%)[^.!?\n]{0,180}?(?:Missproportion|weitergehende\s+Anspr(?:ü|ue)che)[^.!?\n]{0,100}?(?:ausgeschlossen|nicht\s+bestehen)/i,
  ],
  staffing_terms_deficit: [
    /(?:Verleiher|Überlassung)[^.!?\n]{0,240}?(?:Leiharbeitnehmer)[^.!?\n]{0,220}?(?:Bauarbeiten|Bauhauptgewerbe)[^.!?\n]{0,240}?(?:Eintragung|Erlaubnis)[^.!?\n]{0,180}?(?:zul(?:ä|ae)ssig|beruft\s+sich)/i,
    /(?:Sonn-?\s*und\s*Feiertag(?:en|sarbeit)?|Feiertagsarbeit)[^.!?\n]{0,240}?(?:Stundenlohn|Grundverg(?:ü|ue)tung)[^.!?\n]{0,200}?(?:abgegolten|enthalten)[^.!?\n]{0,200}?(?:Zuschl(?:ä|ae)ge|Freizeitausgleich)[^.!?\n]{0,140}?(?:nicht\s+gew(?:ä|ae)hrt|nicht\s+vorgesehen|entfallen)/i,
    /(?:Einsatz|Verleih)[^.!?\n]{0,200}?(?:abgesagt|Absage)[^.!?\n]{0,240}?(?:Verg(?:ü|ue)tung|Entgelt)[^.!?\n]{0,180}?(?:geschuldet|weiterzuzahlen)[^.!?\n]{0,240}?(?:ersparte\s+Aufwendungen|anderweitiger\s+Verdienst)[^.!?\n]{0,160}?(?:nicht\s+angerechnet|unber(?:ü|ue)cksichtigt)/i,
    /(?:Pflichtschulung|Schulung)[^.!?\n]{0,240}?(?:Kosten|Aufwendungen)[^.!?\n]{0,200}?(?:erstattet|zur(?:ü|ue)ckzuzahlen|einbehalten)[^.!?\n]{0,240}?(?:innerhalb\s+von\s+zw(?:ö|oe)lf\s+Monaten|12\s+Monaten|letzten\s+Abrechnung)/i,
    /(?:Bauarbeiten|Bauhauptgewerbe)[^.!?\n]{0,260}?(?:Leiharbeitnehmer|Überlassung)[^.!?\n]{0,220}?(?:Eintragung\s+als\s+Bauunternehmen|Erlaubnis\s+nach\s+dem\s+A(?:Ü|UE)G)[^.!?\n]{0,160}?(?:zul(?:ä|ae)ssig|beruft\s+sich)/i,
    /(?:Schwestergesellschaft|Konzern)[^.!?\n]{0,260}?(?:Erlaubnis|A(?:Ü|UE)G)[^.!?\n]{0,200}?(?:nicht\s+eingeholt|keine\s+Erlaubnis|nicht\s+erforderlich)[^.!?\n]{0,180}?(?:vor(?:ü|ue)bergehend|Konzern|verbunden)/i,
    /(?:Mehrarbeit|Überstunden)[^.!?\n]{0,220}?(?:Grundstundenlohn|Grundverg(?:ü|ue)tung|Stundenlohn)[^.!?\n]{0,180}?(?:abgegolten|enthalten)[^.!?\n]{0,180}?(?:Zuschl(?:ä|ae)ge|Verg(?:ü|ue)tung)[^.!?\n]{0,100}?(?:nicht\s+gezahlt|nicht\s+gew(?:ä|ae)hrt|entfallen)/i,
    /(?:Sonn-?\s*und\s*Feiertagsarbeit|Feiertagsarbeit)[^.!?\n]{0,220}?(?:Stundenlohn|Grundverg(?:ü|ue)tung)[^.!?\n]{0,180}?(?:abgegolten|enthalten)[^.!?\n]{0,180}?(?:Zuschl(?:ä|ae)ge|Freizeitausgleich)[^.!?\n]{0,120}?(?:nicht\s+gew(?:ä|ae)hrt|nicht\s+vorgesehen|entfallen)/i,
    /(?:Einsatz|Verleih)[^.!?\n]{0,180}?(?:abgesagt|Absage)[^.!?\n]{0,200}?(?:Verg(?:ü|ue)tung|Entgelt)[^.!?\n]{0,160}?(?:geschuldet|weiterzuzahlen)[^.!?\n]{0,180}?(?:ersparte\s+Aufwendungen|anderweitiger\s+Verdienst)[^.!?\n]{0,120}?(?:nicht\s+angerechnet|unber(?:ü|ue)cksichtigt)/i,
    /(?:Pflichtschulung|Schulung)[^.!?\n]{0,220}?(?:Kosten|Aufwendungen)[^.!?\n]{0,180}?(?:erstattet|zur(?:ü|ue)ckzuzahlen|einbehalten)[^.!?\n]{0,200}?(?:innerhalb\s+von\s+zw(?:ö|oe)lf\s+Monaten|12\s+Monaten|letzten\s+Abrechnung)/i,
    /(?:Werkvertrag)[^.!?\n]{0,260}?(?:Fachkr(?:ä|ae)fte|Arbeitnehmer)[^.!?\n]{0,220}?(?:Einweisung|Arbeitsanweisungen)[^.!?\n]{0,180}?(?:Bauleiter|Auftraggeber)[^.!?\n]{0,160}?(?:eingegliedert|Betrieb\s+des\s+Auftraggebers)/i,
  ],
  insurance_coverage_forfeiture: [
    /(?:Versicherungsfall|Schadenmeldung)[^.!?\n]{0,220}?(?:Frist|Werktage|Tage)[^.!?\n]{0,220}?(?:ausgeschlossen|Anspruch[^.!?\n]{0,60}?erlischt|keine\s+Leistung)[^.!?\n]{0,220}?(?:ohne\s+(?:weitere\s+)?Pr(?:ü|ue)fung|ohne\s+Einzelfallpr(?:ü|ue)fung)/i,
    /(?:Sachverst(?:ä|ae)ndiger|Gutachter)[^.!?\n]{0,260}?(?:Spruch|Gutachten)[^.!?\n]{0,200}?(?:bindet|verbindlich)[^.!?\n]{0,220}?(?:gerichtliche|Gericht)[^.!?\n]{0,180}?(?:Kosten)[^.!?\n]{0,120}?(?:Versicherungsnehmer|unabh(?:ä|ae)ngig)/i,
    /(?:Versicherungsschutz|Leistung)[^.!?\n]{0,240}?(?:beginnt\s+erst|erst\s+mit)[^.!?\n]{0,180}?(?:Eingang|Zahlung)[^.!?\n]{0,180}?(?:Jahrespr(?:ä|ae)mie|Beitrag)[^.!?\n]{0,220}?(?:keine\s+Leistung|nicht\s+erstattet)/i,
    /(?:Schadenminderung|Aufwendungen)[^.!?\n]{0,260}?(?:Kosten|Aufwendungen)[^.!?\n]{0,220}?(?:eintausend|1\.?000|1\.000)[^.!?\n]{0,200}?(?:selbst\s+tragen|selbst\s+tr(?:ä|ae)gt)[^.!?\n]{0,240}?(?:Zustimmung\s+des\s+Versicherers|schriftliche\s+Zustimmung)/i,
    /(?:Angabe|Anzeige)[^.!?\n]{0,220}?(?:unzutreffend|unrichtig|unvollst(?:ä|ae)ndig)[^.!?\n]{0,200}?(?:R(?:ü|ue)cktritt|R(?:ü|ue)cktrittsrecht)[^.!?\n]{0,180}?(?:Pr(?:ä|ae)mie|Beitrag)[^.!?\n]{0,100}?(?:verbleibt|einbehalten)/i,
    /(?:Schadenmeldung|Anzeige\s+des\s+Versicherungsfalls)[^.!?\n]{0,220}?(?:Frist|Werktage|Tage)[^.!?\n]{0,200}?(?:ausgeschlossen|Anspruch[^.!?\n]{0,60}?erlischt|keine\s+Leistung)[^.!?\n]{0,180}?(?:ohne\s+Pr(?:ü|ue)fung|ohne\s+Einzelfallpr(?:ü|ue)fung)/i,
    /(?:Sachverst(?:ä|ae)ndiger|Gutachter)[^.!?\n]{0,240}?(?:Spruch|Gutachten)[^.!?\n]{0,180}?(?:bindet|verbindlich)[^.!?\n]{0,180}?(?:gerichtliche|Gericht)[^.!?\n]{0,120}?(?:Kosten)[^.!?\n]{0,100}?(?:Versicherungsnehmer|unabh(?:ä|ae)ngig)/i,
    /(?:R(?:ü|ue)ckkaufswert|Stornoabzug)[\s\S]{0,260}?(?:f(?:ü|ue)nfzehn\s+Prozent|15\s*%)[\s\S]{0,240}?(?:Berechnung|H(?:ö|oe)he)[\s\S]{0,200}?(?:nicht\s+mit|Nachweis)[\s\S]{0,160}?(?:nicht|ausgeschlossen)/i,
    /(?:Versicherungsschutz|Leistung)[^.!?\n]{0,220}?(?:beginnt\s+erst|erst\s+mit)[^.!?\n]{0,160}?(?:Eingang|Zahlung)[^.!?\n]{0,140}?(?:Jahrespr(?:ä|ae)mie|Beitrag)[^.!?\n]{0,200}?(?:keine\s+Leistung|nicht\s+erstattet)/i,
    /(?:Schadenminderung|Aufwendungen)[^.!?\n]{0,240}?(?:Kosten|Aufwendungen)[^.!?\n]{0,180}?(?:eintausend|1\.?000|1\.000)[^.!?\n]{0,160}?(?:selbst\s+tragen|selbst\s+tr(?:ä|ae)gt)[^.!?\n]{0,180}?(?:Zustimmung\s+des\s+Versicherers|schriftliche\s+Zustimmung)/i,
  ],
  bauspar_terms_deficit: [
    /(?:Kontof(?:ü|ue)hrung|F(?:ü|ue)hrung\s+des\s+Bausparvertrags)[^.!?\n]{0,240}?(?:Entgelt|Geb(?:ü|ue)hr)[^.!?\n]{0,220}?(?:auch\s+dann[^.!?\n]{0,40}?wenn|auch\s+wenn|ohne\s+dass)[^.!?\n]{0,180}?(?:keine|ohne)\s+(?:einzige\s+)?Ein-?\s*oder\s+Auszahlung|kein\s+Gesch(?:ä|ae)ftsvorfall/i,
    /(?:Übertragung|übertragen)[^.!?\n]{0,240}?(?:nur\s+mit\s+schriftlicher\s+Zustimmung|Zustimmung\s+der\s+Bausparkasse)[^.!?\n]{0,220}?(?:nach\s+freiem\s+Ermessen|freies\s+Ermessen|entscheidet\s+die\s+Bausparkasse)/i,
    /(?:Kontof(?:ü|ue)hrung|F(?:ü|ue)hrung\s+des\s+Bausparvertrags)[^.!?\n]{0,220}?(?:Entgelt|Geb(?:ü|ue)hr)[^.!?\n]{0,200}?(?:auch\s+dann[^.!?\n]{0,40}?wenn|auch\s+wenn|ohne\s+dass)[^.!?\n]{0,160}?(?:keine\s+Ein-?\s*oder\s+Auszahlung|kein\s+Gesch(?:ä|ae)ftsvorfall)/i,
    /(?:Guthaben|Sparzins)[^.!?\n]{0,220}?(?:0,1\s*Prozent|null\s+Komma\s+eins)[^.!?\n]{0,200}?(?:Anpassung|Zinsentwicklung)[^.!?\n]{0,160}?(?:ausgeschlossen|nicht\s+erfolgt)[^.!?\n]{0,200}?(?:vor\s+der\s+Zuteilung|nicht\s+beenden)/i,
    /(?:Bausparvertrag|Vertrag)[^.!?\n]{0,200}?(?:vor\s+der\s+Zuteilung\s+aufgel(?:ö|oe)st|aufgel(?:ö|oe)st)[^.!?\n]{0,200}?(?:Pr(?:ä|ae)mien|Boni)[^.!?\n]{0,180}?(?:unabh(?:ä|ae)ngig\s+von\s+der\s+Ursache|in\s+voller\s+H(?:ö|oe)he)[^.!?\n]{0,120}?(?:zur(?:ü|ue)ckzuzahlen|zur(?:ü|ue)ckgefordert)/i,
    /(?:Übertragung|übertragen)[^.!?\n]{0,200}?(?:nur\s+mit\s+schriftlicher\s+Zustimmung|Zustimmung\s+der\s+Bausparkasse)[^.!?\n]{0,180}?(?:nach\s+freiem\s+Ermessen|freies\s+Ermessen|entscheidet\s+die\s+Bausparkasse)/i,
  ],
  medical_care_terms_deficit: [
    /(?:Patient|Bewohner)[^.!?\n]{0,200}?(?:entbindet|Entbindung)[^.!?\n]{0,200}?(?:Schweigepflicht)[^.!?\n]{0,240}?(?:Ehegatten|Angeh(?:ö|oe)rigen|Arbeitgebern|Versicherern|Beh(?:ö|oe)rden)[^.!?\n]{0,200}?(?:s(?:ä|ae)mtliche[nr]?\s+Daten|fr(?:ü|ue)heren\s+Behandlungen)/i,
    /(?:Patient|Bewohner)[^.!?\n]{0,200}?(?:entbindet|Entbindung)[^.!?\n]{0,180}?(?:Schweigepflicht)[^.!?\n]{0,220}?(?:Ehegatten|Angeh(?:ö|oe)rigen|Arbeitgebern|Versicherern|Beh(?:ö|oe)rden)[^.!?\n]{0,160}?(?:s(?:ä|ae)mtliche[nr]?\s+Daten|fr(?:ü|ue)heren\s+Behandlungen)/i,
    /(?:Kaution|Sicherheit)[^.!?\n]{0,200}?(?:drei\s+Monatsentgelten|3\s+Monatsentgelten)[^.!?\n]{0,200}?(?:Verzinsung|getrennte\s+Anlage)[^.!?\n]{0,120}?(?:nicht\s+geschuldet|nicht\s+erfolgt|ausgeschlossen)/i,
  ],
  insolvency_plan_deficit: [
    /(?:Auszahlungen|Zahlungen)\s+an\s+die\s+Gesellschafter[^.!?\n]{0,240}?(?:untersagt|verboten)[^.!?\n]{0,220}?(?:Zahlungsf(?:ä|ae)higkeit|Fortbestehensprognose)[^.!?\n]{0,200}?(?:best(?:ä|ae)tigt|nachgewiesen)/i,
    /(?:Verwertung|verwerten)[^.!?\n]{0,240}?(?:nach\s+Wahl|freih(?:ä|ae)ndig)[^.!?\n]{0,240}?(?:Sicherungsgeber|Schuldner)[^.!?\n]{0,200}?(?:kein\s+Recht|ausgeschlossen|besteht\s+nicht)[^.!?\n]{0,180}?(?:Mindestpreis|Versteigerung)/i,
  ],
  transaction_protection_deficit: [
    /(?:K(?:ä|ae)ufer)[^.!?\n]{0,260}?(?:ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden|Pr(?:ü|ue)fung\s+nicht\s+zusagen)[^.!?\n]{0,240}?(?:zur(?:ü|ue)cktreten|R(?:ü|ue)cktritt)[^.!?\n]{0,240}?(?:Aufwendungsersatz|Anspr(?:ü|ue)che\s+des\s+Verk(?:ä|ae)ufers)[^.!?\n]{0,140}?(?:bestehen\s+nicht|ausgeschlossen)/i,
    /(?:K(?:ä|ae)ufer)[^.!?\n]{0,220}?(?:ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden|nach\s+freiem\s+Ermessen)[^.!?\n]{0,180}?(?:zur(?:ü|ue)cktreten|R(?:ü|ue)cktritt)[^.!?\n]{0,200}?(?:Aufwendungsersatz|Anspr(?:ü|ue)che\s+des\s+Verk(?:ä|ae)ufers)[^.!?\n]{0,120}?(?:bestehen\s+nicht|ausgeschlossen)/i,
    /(?:Verk(?:ä|ae)ufer|K(?:ä|ae)ufer)[^.!?\n]{0,220}?(?:nur\s+mit\s+unbestrittenen|nur\s+mit\s+rechtskr(?:ä|ae)ftig)[^.!?\n]{0,200}?(?:Gegenforderungen|Forderungen)[^.!?\n]{0,180}?(?:anderen\s+Vertr(?:ä|ae)gen|auch\s+f(?:ü|ue)r\s+Forderungen)/i,
  ],
  employment_unwaivable_right: [
    /(?:Beiratsverg(?:ü|ue)tung|Verg(?:ü|ue)tung\s+f(?:ü|ue)r\s+seine\s+T(?:ä|ae)tigkeit\s+im\s+Beirat)[^.!?\n]{0,260}?(?:Abfindung|pauschal)[^.!?\n]{0,180}?(?:abgegolten|enthalten)/i,
    /(?:Erledigungsklausel|s(?:ä|ae)mtliche\s+wechselseitigen\s+Forderungen|alle\s+gegenseitigen\s+Anspr(?:ü|ue)che)[^.!?\n]{0,260}?(?:abschlie(?:ß|ss)end\s+erledigt|abgegolten|erlassen)[^.!?\n]{0,180}?(?:Vorsatz|vors(?:ä|ae)tzlich)[^.!?\n]{0,100}?(?:ausgenommen|ausgeschlossen)/i,
    /(?:Entgeltumwandlung|Bruttoentgelt)[^.!?\n]{0,240}?(?:umgewandelt|umwandelt|umwandeln)[^.!?\n]{0,200}?(?:Zustimmung|Auswahlm(?:ö|oe)glichkeit)[^.!?\n]{0,180}?(?:nicht\s+erforderlich|nicht\s+vorgesehen|bedarf\s+nicht)/i,
    /(?:Sonderzahlung|Gratifikation)[^.!?\n]{0,220}?(?:keine\s+k(?:ü|ue)nftige|zu\s+keiner\s+k(?:ü|ue)nftigen|keiner\s+k(?:ü|ue)nftigen)[^.!?\n]{0,180}?(?:fr(?:ü|ue)heren\s+Zahlungen|Zukunft)[^.!?\n]{0,140}?(?:nichts\s+herleiten|kein\s+Anspruch)/i,
    /(?:Aufhebung\s+des\s+Arbeitsverh(?:ä|ae)ltnisses|einvernehmliche\s+Aufhebung)[^.!?\n]{0,220}?(?:jederzeit\s+verlangen|einseitig)[^.!?\n]{0,200}?(?:Anspruch\s+auf\s+Fortsetzung|Fortsetzung\s+des\s+Arbeitsverh(?:ä|ae)ltnisses)[^.!?\n]{0,140}?(?:besteht\s+nicht|ausgeschlossen)/i,
    /(?:Tarifvertr(?:ä|ae)ge|Tarifbindung)[^.!?\n]{0,260}?(?:Arbeitgeber\s+bestimmt|einseitig)[^.!?\n]{0,240}?(?:K(?:ü|ue)nftige\s+Tarifabschl(?:ü|ue)sse|Zustimmung)[^.!?\n]{0,200}?(?:nach\s+billigem\s+Ermessen|nur\s+ber(?:ü|ue)cksichtigt)/i,
    /(?:Übertragung\s+des\s+Betriebs|Betriebs(?:ü|ue)bergang)[^.!?\n]{0,240}?(?:verzichtet|Verzicht)[^.!?\n]{0,200}?(?:Widerspruchsrecht|Widerspruch)[^.!?\n]{0,200}?(?:Freistellung|Anspr(?:ü|ue)che)/i,
    /(?:Schweigen|Schweigen\s+des\s+Arbeitnehmers)[^.!?\n]{0,220}?(?:Änderungen\s+der\s+Arbeitsbedingungen|Mitteilung\s+des\s+Arbeitgebers)[^.!?\n]{0,200}?(?:gilt\s+als\s+Annahme|Zustimmung|einverstanden)/i,
    /(?:Aufhebungsvertrag|Vereinbarung)[^.!?\n]{0,220}?(?:Rechtsnachfolge|Betriebserwerber|Erwerber\s+des\s+Betriebs)[^.!?\n]{0,200}?(?:übertragen|Anspr(?:ü|ue)che)[^.!?\n]{0,160}?(?:ausschlie(?:ß|ss)lich\s+gegen\s+den\s+Erwerber|gegen\s+den\s+Erwerber)/i,
    /(?:Beiratsverg(?:ü|ue)tung|Verg(?:ü|ue)tung\s+f(?:ü|ue)r\s+seine\s+T(?:ä|ae)tigkeit\s+im\s+Beirat)[^.!?\n]{0,220}?(?:Abfindung|pauschal)[^.!?\n]{0,180}?(?:abgegolten|enthalten)[^.!?\n]{0,160}?(?:Sitzungsgelder|Auslagenersatz)[^.!?\n]{0,120}?(?:bestehen\s+nicht|ausgeschlossen)/i,
    /(?:Entgeltumwandlung|betriebliche\s+Altersversorgung)[^.!?\n]{0,240}?(?:ohne\s+Zustimmung|ohne\s+Auswahlm(?:ö|oe)glichkeit|einseitig)[^.!?\n]{0,160}?(?:Arbeitgeber|umwandelt|nicht\s+erforderlich)/i,
    /(?:Sonderzahlung|Gratifikation)[^.!?\n]{0,220}?(?:keine\s+k(?:ü|ue)nftige|zu\s+keiner\s+k(?:ü|ue)nftigen)[^.!?\n]{0,180}?(?:fr(?:ü|ue)heren\s+Zahlungen|Zukunft)[^.!?\n]{0,120}?(?:nichts\s+herleiten|kein\s+Anspruch)/i,
    /(?:Aufhebung\s+des\s+Arbeitsverh(?:ä|ae)ltnisses|einvernehmliche\s+Aufhebung)[^.!?\n]{0,220}?(?:jederzeit\s+verlangen|einseitig)[^.!?\n]{0,180}?(?:Anspruch\s+auf\s+Fortsetzung|Fortsetzung\s+des\s+Arbeitsverh(?:ä|ae)ltnisses)[^.!?\n]{0,120}?(?:besteht\s+nicht|ausgeschlossen)/i,
    /(?:Tarifvertr(?:ä|ae)ge|Tarifbindung)[^.!?\n]{0,240}?(?:Arbeitgeber\s+bestimmt|einseitig)[^.!?\n]{0,200}?(?:K(?:ü|ue)nftige\s+Tarifabschl(?:ü|ue)sse|Zustimmung)[^.!?\n]{0,180}?(?:nach\s+billigem\s+Ermessen|nur\s+ber(?:ü|ue)cksichtigt)/i,
  ],
};
