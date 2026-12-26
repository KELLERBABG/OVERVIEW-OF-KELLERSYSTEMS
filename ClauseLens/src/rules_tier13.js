"use strict";

/**
 * Tier 13: complete legal propositions that span a semicolon or a short
 * second sentence.
 *
 * The catalogue contains clauses whose trigger is in the first sentence and
 * whose consequence is in the second ("... ist ausgeschlossen; Ansprüche
 * erlöschen ..."). Sentence-local matching sees only half the proposition.
 * These supplements are evaluated in the existing bounded paragraph window,
 * so the two halves are joined without allowing a cue to migrate into an
 * unrelated paragraph. Each expression still names a concrete trigger and a
 * concrete legal consequence; none is a topic keyword.
 */

export const TIER13_SUPPLEMENTS = {
  employment_unwaivable_right: [
    /(?:Beiratsverg(?:ü|ue)tung|Verg(?:ü|ue)tung\s+f(?:ü|ue)r\s+seine\s+T(?:ä|ae)tigkeit\s+im\s+Beirat)[\s\S]{0,260}?(?:Abfindung|pauschal)[\s\S]{0,180}?(?:abgegolten|enthalten)/i,
    /(?:s(?:ä|ae)mtliche\s+wechselseitigen\s+Forderungen|alle\s+gegenseitigen\s+Anspr(?:ü|ue)che)[\s\S]{0,260}?(?:abschlie(?:ß|ss)end\s+erledigt|abgegolten|erlassen)/i,
    /(?:Bruttoentgelt)[\s\S]{0,240}?(?:betriebliche\s+Altersversorgung)[\s\S]{0,260}?(?:Zustimmung|Auswahlm(?:ö|oe)glichkeit)[\s\S]{0,180}?(?:nicht\s+erforderlich|nicht\s+vorgesehen|bedarf\s+nicht)/i,
    /(?:keiner\s+k(?:ü|ue)nftigen\s+Sonderzahlung|keine\s+k(?:ü|ue)nftige\s+Sonderzahlung)[\s\S]{0,280}?(?:fr(?:ü|ue)heren\s+Zahlungen)[\s\S]{0,180}?(?:nichts\s+herleiten|kein\s+Anspruch)/i,
    /(?:Aufhebung\s+des\s+Arbeitsverh(?:ä|ae)ltnisses|einvernehmliche\s+Aufhebung)[\s\S]{0,260}?(?:jederzeit\s+verlangen|einseitig)[\s\S]{0,240}?(?:Fortsetzung\s+des\s+Arbeitsverh(?:ä|ae)ltnisses|Anspruch\s+auf\s+Fortsetzung)[\s\S]{0,160}?besteht[\s\S]{0,40}?nicht/i,
    /(?:Arbeitgeber\s+bestimmt)[\s\S]{0,200}?(?:Tarifvertr(?:ä|ae)ge)[\s\S]{0,320}?(?:zustimmt|Zustimmung)[\s\S]{0,240}?(?:billigem\s+Ermessen)/i,
  ],
  insurance_coverage_forfeiture: [
    /(?:Schadenmeldung|Anzeige\s+des\s+Versicherungsfalls)[\s\S]{0,240}?(?:ausgeschlossen|Anspruch[^.!?\n]{0,60}?erlischt|keine\s+Leistung)[\s\S]{0,240}?(?:ohne\s+(?:weitere\s+)?Pr(?:ü|ue)fung|ohne\s+Einzelfallpr(?:ü|ue)fung)/i,
    /(?:Spruch\s+bindet|Gutachten\s+bindet)[\s\S]{0,260}?(?:gerichtlichen\s+Bewertung|Gericht)[\s\S]{0,240}?(?:Kosten)[\s\S]{0,180}?(?:unabh(?:ä|ae)ngig\s+vom\s+Ergebnis|tr(?:ä|ae)gt\s+der\s+Versicherungsnehmer)/i,
    /(?:Versicherungsschutz\s+beginnt\s+erst|Versicherungsschutz\s+erst)[\s\S]{0,240}?(?:Jahrespr(?:ä|ae)mie|Beitrag)[\s\S]{0,280}?(?:keine\s+Leistung|nicht\s+erstattet)/i,
    /(?:Schadenminderung)[\s\S]{0,280}?(?:Kosten)[\s\S]{0,240}?(?:eintausend|1\.?000|1\.000)[\s\S]{0,260}?(?:Zustimmung\s+des\s+Versicherers|schriftliche\s+Zustimmung)/i,
  ],
  staffing_terms_deficit: [
    /(?:Verleiher\s+überlässt|Überlassung)[\s\S]{0,260}?(?:Bauarbeiten|Bauhauptgewerbe)[\s\S]{0,320}?(?:Eintragung|Erlaubnis)[\s\S]{0,220}?(?:zul(?:ä|ae)ssig|beruft\s+sich)/i,
    /(?:Verleiher|Überlassung)[\s\S]{0,300}?beruft\s+sich[\s\S]{0,260}?(?:Eintragung|Erlaubnis)[\s\S]{0,220}?(?:zul(?:ä|ae)ssig|Bauunternehmen)/i,
    /(?:Sonn-?\s*und\s*Feiertag(?:en|sarbeit)?|Feiertagsarbeit)[\s\S]{0,260}?(?:Stundenlohn|Grundverg(?:ü|ue)tung)[\s\S]{0,220}?(?:abgegolten|enthalten)/i,
    /(?:Einsatz\s+abgesagt|abgesagter\s+Einsatz|Absage\s+des\s+Einsatzes|Sagt[\s\S]{0,80}?Einsatz\s+ab)[\s\S]{0,280}?(?:Verg(?:ü|ue)tung|Entgelt)[\s\S]{0,240}?(?:geschuldet|weiterzuzahlen)[\s\S]{0,280}?(?:nicht\s+angerechnet|unber(?:ü|ue)cksichtigt)/i,
    /(?:Pflichtschulung|Schulung)[\s\S]{0,260}?(?:Kosten|Aufwendungen)[\s\S]{0,260}?(?:erstattet|zur(?:ü|ue)ckzuzahlen|einbehalten)[\s\S]{0,280}?(?:zw(?:ö|oe)lf\s+Monaten|12\s+Monaten|letzten\s+Abrechnung)/i,
    /(?:Kosten|Aufwendungen)[\s\S]{0,220}?(?:Pflichtschulung|Schulung)[\s\S]{0,280}?(?:erstattet|zur(?:ü|ue)ckzuzahlen|einbehalten)[\s\S]{0,260}?(?:zw(?:ö|oe)lf\s+Monaten|12\s+Monaten|letzten\s+Abrechnung)/i,
    /(?:Leiharbeitnehmer|Arbeitnehmer)[\s\S]{0,180}?erstattet[\s\S]{0,160}?Kosten[\s\S]{0,180}?(?:Pflichtschulung|Schulung)[\s\S]{0,260}?(?:zw(?:ö|oe)lf\s+Monaten|12\s+Monaten)/i,
  ],
  bauspar_terms_deficit: [
    /(?:Kontof(?:ü|ue)hrung|F(?:ü|ue)hrung\s+des\s+Bausparvertrags)[\s\S]{0,260}?(?:Entgelt|Geb(?:ü|ue)hr)[\s\S]{0,260}?(?:keine|ohne)\s+(?:einzige\s+)?Ein-?\s*oder\s+Auszahlung/i,
    /(?:Bausparvertrag|Übertragung)[\s\S]{0,260}?(?:schriftlicher\s+Zustimmung|Zustimmung\s+der\s+Bausparkasse)[\s\S]{0,260}?(?:freiem\s+Ermessen|entscheidet\s+die\s+Bausparkasse)/i,
  ],
  medical_care_terms_deficit: [
    /(?:Patient\s+entbindet|Patienten\s+entbindet|Entbindung\s+des\s+Patienten)[\s\S]{0,280}?(?:Schweigepflicht)[\s\S]{0,320}?(?:s(?:ä|ae)mtliche\s+Daten|fr(?:ü|ue)here\s+Behandlungen)/i,
    /(?:Kaution|Sicherheit)[\s\S]{0,240}?(?:drei\s+Monatsentgelten|3\s+Monatsentgelten)[\s\S]{0,260}?(?:Verzinsung|getrennte\s+Anlage)[\s\S]{0,180}?(?:nicht\s+geschuldet|nicht\s+erfolgt|ausgeschlossen)/i,
  ],
  transaction_protection_deficit: [
    /(?:K(?:ä|ae)ufer)[\s\S]{0,280}?(?:ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden|Pr(?:ü|ue)fung\s+nicht\s+zusagen)[\s\S]{0,260}?(?:zur(?:ü|ue)cktreten|R(?:ü|ue)cktritt)[\s\S]{0,280}?(?:Aufwendungsersatz|Anspr(?:ü|ue)che\s+des\s+Verk(?:ä|ae)ufers)[\s\S]{0,220}?bestehen[\s\S]{0,40}?nicht/i,
  ],
  penalty: [
    /(?:Mahnpauschale|Mahngeb(?:ü|ue)hr|Zahlungserinnerung)[\s\S]{0,280}?(?:Nachweis|Gegenbeweis)[\s\S]{0,200}?(?:ausgenommen|ausgeschlossen|nicht\s+zugelassen)/i,
  ],
  insolvency_plan_deficit: [
    /(?:Auszahlungen|Zahlungen)\s+an\s+die\s+Gesellschafter[\s\S]{0,260}?(?:untersagt|verboten)[\s\S]{0,280}?(?:Zahlungsf(?:ä|ae)higkeit|Fortbestehensprognose)[\s\S]{0,240}?(?:best(?:ä|ae)tigt|nachgewiesen)/i,
    /(?:Verwertung|verwerten)[\s\S]{0,240}?(?:nach\s+Wahl|freih(?:ä|ae)ndig)[\s\S]{0,260}?(?:Sicherungsgeber|Schuldner)[\s\S]{0,240}?(?:Mindestpreis|Versteigerung)[\s\S]{0,180}?(?:besteht\s+nicht|ausgeschlossen|kein\s+Recht)/i,
  ],
  consumer_terms_transparency_deficit: [
    /(?:Kosten\s+der\s+Vertragsanbahnung|Anbahnungskosten)[\s\S]{0,280}?(?:Vermittler|Abschlussvertreter)[\s\S]{0,280}?(?:Leistung\s+nicht\s+erbringt|nicht\s+erf(?:ü|ue)llt|Vertrag\s+nicht\s+zustande)/i,
    /(?:Rufnummernmitnahme|Mitnahme\s+der\s+bisherigen\s+Rufnummer)[\s\S]{0,260}?(?:Entgelt|Geb(?:ü|ue)hr)[\s\S]{0,240}?(?:unabh(?:ä|ae)ngig\s+vom\s+Erfolg|unabh(?:ä|ae)ngig\s+von\s+der\s+Mitnahme)/i,
  ],
  software_license_terms_deficit: [
    /(?:Lizenz|Nutzung)[\s\S]{0,260}?(?:Überschreitung|überschreitet)[\s\S]{0,240}?(?:Nachlizenzierung|Nachlizenz)[\s\S]{0,240}?(?:Listenpreis(?:e|en)?|Preisliste)[\s\S]{0,260}?(?:Anpassung[^.!?\n]{0,80}?(?:ausgeschlossen|schlie(?:ß|ss)t[^.!?\n]{0,40}?aus)|schlie(?:ß|ss)t\s+eine\s+Anpassung[^.!?\n]{0,100}?aus|nicht\s+m(?:ö|oe)glich)/i,
    /(?:Leistung|Leistungsumfang)[\s\S]{0,260}?(?:Mindestumfang|Mindestleistung)[\s\S]{0,260}?(?:unver(?:ä|ae)ndert|nicht\s+anpasst|ohne\s+Anpassung|(?:ä|ae)ndert\s+sich\s+nicht|sich\s+die\s+Verg(?:ü|ue)tung\s+(?:ä|ae)ndert|nicht\s+(?:ä|ae)ndert|(?:ä|ae)ndert)/i,
    /(?:Ver(?:ö|oe)ffentlichung|Verbreitung)[\s\S]{0,220}?(?:Leistungsvergleiche|Leistungsvergleichen|Benchmark|Testergebnisse|Testergebnissen)[\s\S]{0,220}?(?:ohne\s+(?:vorherige\s+)?Zustimmung|nicht\s+gestattet|untersagt)/i,
  ],
};

export const TIER13_FAST_TEST_EXTENSIONS = {
  employment_unwaivable_right: /beirat|erledigung|sonderzahlung|aufhebung|tarifvertr(?:ä|ae)ge/i,
  insurance_coverage_forfeiture: /schadenmeldung|gutachter|jahrespr(?:ä|ae)mie|schadenminderung/i,
  staffing_terms_deficit: /bauarbeiten|bauhauptgewerbe|feiertag|einsatz|schulung/i,
  bauspar_terms_deficit: /kontof(?:ü|ue)hrung|übertragung/i,
  medical_care_terms_deficit: /schweigepflicht|patient/i,
  transaction_protection_deficit: /r(?:ü|ue)cktritt|aufwendungsersatz/i,
  penalty: /mahnpauschale|mahngeb(?:ü|ue)hr|zahlungserinnerung/i,
  insolvency_plan_deficit: /zahlungsf(?:ä|ae)higkeit|verwertung|sicherungsgeber/i,
  consumer_terms_transparency_deficit: /vertragsanbahnung|rufnummernmitnahme/i,
  software_license_terms_deficit: /nachlizenzierung|mindestumfang|leistungsvergleich/i,
};
