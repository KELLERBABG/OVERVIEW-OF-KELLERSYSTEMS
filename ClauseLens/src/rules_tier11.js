"use strict";

/**
 * Tier 11 detector families.
 *
 * These rules close the remaining catalogue gaps in insurance, staffing (AÜG),
 * medical/care, Bauspar, insolvency/restructuring, construction/Bauträger,
 * share deals, corporate governance, software licensing, B2B unilateral
 * privileges, commercial agency/commission and tenancy use restrictions.
 *
 * Every pattern binds a concrete clause trigger to the legal consequence or
 * remedy that makes the clause objectionable. Bare topic words are not enough:
 * the second half of each expression is the statutory or doctrinal effect
 * (forfeiture, exclusion, one-sided determination, missing protection).
 */

export const TIER11_RULES = [
  // 112. Versicherungsschutz oder Leistung einseitig entzogen
  {
    type: "insurance_coverage_forfeiture",
    title: "Versicherungsschutz oder Leistung einseitig entzogen",
    tags: ["vvg", "versicherung", "obliegenheit", "leistungsfreiheit", "gefahrerhoehung", "schadenmeldung", "wartezeit", "doppelversicherung", "auskunft", "versicherungsnehmer"],
    citation: "§ 6 VVG, § 19 VVG, § 21 VVG, § 23 VVG, § 26 VVG, § 28 VVG, § 30 VVG, § 61 VVG, § 78 VVG, § 81 VVG, § 82 VVG, § 86 VVG, § 307 BGB",
    fastTest: /versicher|leistung|schaden|pr(?:ä|ae)mie|beitrag|police|obliegenheit|gefahr|wartezeit/i,
    patterns: [
      /(?:Obliegenheit|Pflichtverletzung)[\s\S]{0,220}?(?:vollst(?:ä|ae)ndig\s+frei|Leistungsfreiheit|von\s+der\s+Leistung\s+frei)[\s\S]{0,180}?(?:Kausalit(?:ä|ae)t|urs(?:ä|ae)chlich)[\s\S]{0,140}?(?:verzichtet|nicht\s+nachgewiesen|nicht\s+erforderlich)/i,
      /(?:Versicherungsschutz|Leistung)[^.!?\n]{0,140}?(?:beginnt|entsteht|erst)[^.!?\n]{0,120}?(?:Eingang|Zahlung|Pr(?:ä|ae)mie|Beitrag)[^.!?\n]{0,180}?(?:keine\s+Leistung|nicht\s+erstattet)/i,
      /(?:Schadenmeldung|Anzeige|Meldung)[\s\S]{0,180}?(?:Frist|Werktage|Tage)[\s\S]{0,180}?(?:ausgeschlossen|erl(?:ö|oe)schen|Anspruch\s+entf(?:ä|ae)llt|keine\s+Leistung)/i,
      /(?:Gefahrerh(?:ö|oe)hung)[\s\S]{0,200}?(?:r(?:ü|ue)ckwirkend|endet|entf(?:ä|ae)llt)[\s\S]{0,160}?(?:Versicherungsschutz|Zeitpunkt)/i,
      /(?:Übertragung|Ver(?:ä|ae)u(?:ß|ss)erung)[\s\S]{0,200}?(?:ausgeschlossen|endet)[\s\S]{0,180}?(?:Pr(?:ä|ae)mienanteile|Anspr(?:ü|ue)che|Versicherungsjahr)/i,
      /(?:Doppelversicherung|weitere\s+Versicherung)[\s\S]{0,200}?(?:Pr(?:ä|ae)mienanteile|nicht\s+erstattet|zur(?:ü|ue)ckzugew(?:ä|ae)hren)/i,
      /(?:Sicherheiten)[\s\S]{0,200}?(?:vollst(?:ä|ae)ndig\s+verwertet|zuvor)[\s\S]{0,160}?(?:Leistung|Versicherung|Abschlagszahlung)/i,
      /(?:Ausk(?:ü|ue)nfte|Mitarbeiter|Vermittler)[\s\S]{0,200}?(?:keine\s+Anspr(?:ü|ue)che|nicht\s+verbindlich|(?:ä|ae)ndern\s+den\s+Inhalt)/i,
      /(?:R(?:ü|ue)cktritt|R(?:ü|ue)cktrittsrecht)[\s\S]{0,220}?(?:unrichtig|unzutreffend|Anzeige)[\s\S]{0,180}?(?:Pr(?:ä|ae)mie|verbleibt)/i,
      /(?:Wartezeit)[\s\S]{0,200}?(?:Ursache|vor\s+Ablauf)[\s\S]{0,160}?(?:ausgeschlossen)/i,
      /(?:Versicherungsschutz|Leistung)[\s\S]{0,200}?(?:R(?:ü|ue)ckwirkung|r(?:ü|ue)ckwirkend)[\s\S]{0,160}?(?:ausgeschlossen|entf(?:ä|ae)llt|endet)/i,
      /(?:Anspruch|Leistung)[\s\S]{0,160}?(?:ohne\s+Pr(?:ü|ue)fung|ohne\s+Einzelfallpr(?:ü|ue)fung)[\s\S]{0,120}?(?:ausgeschlossen|erl(?:ö|oe)scht)/i,
    ],
    severity: "hoch",
    why: "Die Klausel entzieht Versicherungsschutz oder Leistung pauschal, ohne den gesetzlichen Maßstab der Kausalität, der Prüfung des Einzelfalls oder der gesetzlichen Anzeige- und Wartefristen einzuhalten. §§ 6, 19, 21, 23, 26, 28, 30, 61, 78, 81, 82 und 86 VVG sowie § 307 BGB verlangen eine verhältnismäßige, transparente und an den konkreten Versicherungsfall gebundene Leistungsprüfung.",
    suggestion: "Leistungsfreiheit nur bei kausaler, schuldhafter Obliegenheitsverletzung nach § 28 VVG vorsehen; Wartezeiten und Rückwirkungsausschlüsse auf die gesetzlichen Grenzen begrenzen; Rückkauf, Doppelversicherung und Auskünfte transparent und gesetzeskonform regeln.",
  },

  // 113. Arbeitnehmerüberlassung: Equal Pay, Arbeitsbedingungen und Erlaubnis abbedungen
  {
    type: "staffing_terms_deficit",
    title: "Arbeitnehmerüberlassung: Equal Pay, Arbeitsbedingungen und Erlaubnis abbedungen",
    tags: ["aueg", "leiharbeit", "leiharbeitnehmer", "equal-pay", "ueberlassung", "erlaubnis", "scheinwerkvertrag", "unterkunft", "schutzausruestung", "entleiher", "verleiher"],
    citation: "§ 1 AÜG, § 3 AÜG, § 8 AÜG, § 9 AÜG, § 10 AÜG, § 11 AÜG, § 12 AÜG, § 13 AÜG, § 17 AÜG, § 611a BGB, § 307 BGB",
    fastTest: /leiharbeit|leiharbeiter|überlassung|ueberlassung|verleih|entleiher|a(?:ü|ue)g|personalgestellung/i,
    patterns: [
      /(?:Leiharbeitnehmer|Leiharbeiter)[\s\S]{0,200}?(?:Haustarifvertrag|Tarifvertrag\s+des\s+Verleihers)[\s\S]{0,160}?(?:kein\s+Anspruch|Entgelt\s+vergleichbarer|Equal\s+Pay)/i,
      /(?:Einsatz|Überlassung|Ueberlassung)[\s\S]{0,180}?(?:achtzehn\s+Monate|18\s+Monate)[\s\S]{0,180}?(?:fortgesetzt|verl(?:ä|ae)ngert|best(?:ä|ae)tigt)/i,
      /(?:Bauarbeiten|Bauhauptgewerbe|Baustelle)[\s\S]{0,220}?(?:Leiharbeitnehmer|Arbeitnehmer)[\s\S]{0,200}?(?:Erlaubnis|A(?:Ü|UE|U)G|Tarifbindung)/i,
      /(?:Schwestergesellschaft|Konzern|verbundene[n]?\s+Unternehmen)[\s\S]{0,220}?(?:Überlassung|Ueberlassung|Arbeitnehmer)[\s\S]{0,200}?(?:Erlaubnis\s+nicht|keine\s+Erlaubnis|A(?:Ü|UE|U)G)/i,
      /(?:Austausch|ausgetauscht)[\s\S]{0,200}?(?:Leiharbeitnehmer|jederzeit)[\s\S]{0,180}?(?:ohne\s+Pr(?:ü|ue)fung|hat\s+dem\s+Verlangen\s+zu\s+entsprechen|Kosten\s+des\s+Wechsels)/i,
      /(?:Zusch(?:ü|ue)sse|Eingliederungsbeihilfe|Eingliederungszusch(?:ü|ue)sse)[\s\S]{0,200}?(?:angerechnet|verrechnet)[\s\S]{0,160}?(?:Arbeitsentgelt|Leiharbeitnehmer)/i,
      /(?:Mehrarbeit)[\s\S]{0,200}?(?:Grundstundenlohn|abgegolten)[\s\S]{0,160}?(?:Zuschl(?:ä|ae)ge\s+nicht|keine\s+Zuschl(?:ä|ae)ge|nicht\s+gezahlt)/i,
      /(?:Sonn-?\s*und\s*Feiertagsarbeit|Feiertagsarbeit)[\s\S]{0,200}?(?:abgegolten)[\s\S]{0,160}?(?:Zuschl(?:ä|ae)ge|Freizeitausgleich)[\s\S]{0,100}?(?:nicht|keine)/i,
      /(?:Unterkunft)[\s\S]{0,200}?(?:einbehalten|abgezogen)[\s\S]{0,180}?(?:Mietvertrag\s+wird\s+nicht|R(?:ü|ue)ckreise)/i,
      /(?:absagen|abgesagt)[\s\S]{0,200}?(?:Einsatz|Verg(?:ü|ue)tung)[\s\S]{0,180}?(?:ersparte\s+Aufwendungen|anderweitiger\s+Verdienst)[\s\S]{0,100}?(?:nicht\s+angerechnet)/i,
      /(?:Personalgestellung)[\s\S]{0,200}?(?:nicht\s+als\s+Arbeitnehmer(?:ü|ue)berlassung|nicht\s+ausdr(?:ü|ue)cklich)[\s\S]{0,180}?(?:bezeichnet|konkretisiert)/i,
      /(?:Schutzausr(?:ü|ue)stung|Arbeitskleidung|Sicherheitsschuhe)[\s\S]{0,200}?(?:selbst|Leiharbeitnehmer)[\s\S]{0,160}?(?:Kosten|verrechnet|120\s*EUR)/i,
      /(?:Verwaltungskostenanteil|Abzug)[\s\S]{0,180}?(?:Entgelt|Abrechnung)[\s\S]{0,140}?(?:Prozent|nicht\s+ausgewiesen)/i,
      /(?:Schulung|Pflichtschulung)[\s\S]{0,200}?(?:Kosten|erstatten|zur(?:ü|ue)ck)[\s\S]{0,180}?(?:beendet|einbehalten|zw(?:ö|oe)lf\s+Monaten)/i,
      /(?:Werkvertrag)[\s\S]{0,220}?(?:Bauleiter|Arbeitsanweisungen|eingegliedert)/i,
      /(?:Sonderzahlungen|Jubil(?:ä|ae)umszuwendungen|Zuschl(?:ä|ae)ge)[\s\S]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[\s\S]{0,140}?(?:Stammarbeitnehmer|Stammbelegschaft)/i,
    ],
    severity: "hoch",
    why: "Die Klausel hebelt Equal Pay, Höchstüberlassungsdauer, die Erlaubnispflicht, die Arbeitsbedingungen oder die Kostentragung des Verleihers zulasten des Leiharbeitnehmers aus. §§ 1, 3, 8 bis 13 und 17 AÜG, § 611a BGB und § 307 BGB verlangen gleiches Entgelt, eine transparente Überlassung und die vollständige Tragung der Arbeitgeberkosten durch den Verleiher.",
    suggestion: "Equal Pay nach § 8 AÜG sicherstellen, Überlassungsdauer und Erlaubnis prüfen, Scheinwerkverträge vermeiden, Unterkunft und Schutzausrüstung nicht auf das Entgelt abwälzen und Sonderzahlungen auch Leiharbeitnehmern gewähren.",
  },

  // 114. Behandlung und Pflege: Aufklärung, Dokumentation, Honorar und Heimvertrag einseitig
  {
    type: "medical_care_terms_deficit",
    title: "Behandlung und Pflege: Aufklärung, Dokumentation, Honorar und Heimvertrag einseitig",
    tags: ["patientenrechte", "aufklaerung", "dokumentation", "schweigepflicht", "honorar", "heimvertrag", "pflege", "gutachter", "patientenakte", "einwilligung"],
    citation: "§ 630a BGB, § 630c BGB, § 630d BGB, § 630e BGB, § 630f BGB, § 630g BGB, § 823 BGB, § 307 BGB, § 13 WTG, § 16 WTG",
    fastTest: /patient|behandl|aufkl(?:ä|ae)r|pflege|heim|klinik|(?:ä|ae)rzt|honorar|akte|einwilligung/i,
    patterns: [
      /(?:Aufkl(?:ä|ae)rung)[\s\S]{0,200}?(?:ausschlie(?:ß|ss)lich|nur)[\s\S]{0,160}?(?:Brosch(?:ü|ue)re|Informationsblatt|Merkblatt)[\s\S]{0,140}?(?:pers(?:ö|oe)nliches\s+Aufkl(?:ä|ae)rungsgespr(?:ä|ae)ch|Gespr(?:ä|ae)ch\s+nicht)/i,
      /(?:Dokumentation|Patientenakte)[\s\S]{0,200}?(?:ausschlie(?:ß|ss)lich|nur)[\s\S]{0,140}?(?:abgerechnete|Abrechnung)[\s\S]{0,160}?(?:Diagnosen|Befunde|Verl(?:ä|ae)ufe)[\s\S]{0,120}?(?:nur|soweit)/i,
      /(?:Akteneinsicht|Einsichtnahme)[\s\S]{0,200}?(?:nur\s+gegen|Kosten|Kopierkosten|1,50)[\s\S]{0,160}?(?:kein\s+Anspruch|ohne\s+Kostenerstattung)/i,
      /(?:Schweigepflicht|Entbindung)[\s\S]{0,220}?(?:Ehegatten|Angeh(?:ö|oe)rigen|Arbeitgebern|Versicherern|Beh(?:ö|oe)rden)[\s\S]{0,180}?(?:fr(?:ü|ue)heren\s+Behandlungen|s(?:ä|ae)mtliche\s+Daten)/i,
      /(?:Honorar|Verg(?:ü|ue)tung)[\s\S]{0,200}?(?:vollst(?:ä|ae)ndig|vor)[\s\S]{0,140}?(?:ersten\s+Termin|Behandlungsbeginn)[\s\S]{0,160}?(?:ohne\s+Zahlungseingang|Termin\s+nicht\s+wahrgenommen)/i,
      /(?:Wahlleistung|wahl(?:ä|ae)rztliche)[\s\S]{0,200}?(?:Pauschale)[\s\S]{0,160}?(?:unabh(?:ä|ae)ngig|welche\s+Leistungen\s+tats(?:ä|ae)chlich)/i,
      /(?:Belegarzt|An(?:ä|ae)sthesie|hinzugezogenen\s+Fach(?:ä|ae)rzte)[\s\S]{0,220}?(?:verwiesen)[\s\S]{0,160}?(?:Anspr(?:ü|ue)che\s+gegen\s+den\s+Behandelnden|bestehen\s+insoweit\s+nicht)/i,
      /(?:Einwilligung)[\s\S]{0,200}?(?:nur|ausschlie(?:ß|ss)lich)[\s\S]{0,140}?(?:Formular|Unterzeichnung)[\s\S]{0,160}?(?:m(?:ü|ue)ndlich|konkludent)[\s\S]{0,100}?(?:nicht\s+anerkannt|nicht)/i,
      /(?:Angeh(?:ö|oe)rige|Vertrauenspersonen)[\s\S]{0,200}?(?:nicht\s+zugelassen|ausgeschlossen)[\s\S]{0,160}?(?:Ausnahmen|Ermessen)/i,
      /(?:Ausfallhonorar|Termin)[\s\S]{0,200}?(?:nicht\s+mindestens|72\s+Stunden|abgesagt)[\s\S]{0,180}?(?:80\s*EUR|Krankheit|unabh(?:ä|ae)ngig)/i,
      /(?:Gutachter|Sachverst(?:ä|ae)ndiger)[\s\S]{0,220}?(?:endg(?:ü|ue)ltig|bindend)[\s\S]{0,160}?(?:Gerichte|Schlichtungsstellen)[\s\S]{0,140}?(?:Kosten\s+des\s+Verfahrens|tr(?:ä|ae)gt\s+der\s+Patient)/i,
      /(?:Heimvertrag)[\s\S]{0,200}?(?:zwei\s+Wochen|2\s+Wochen)[\s\S]{0,160}?(?:Umzugskosten|Ersatz)[\s\S]{0,100}?(?:ausgeschlossen|nicht)/i,
      /(?:Teilnahme|Betreuungsangebote)[\s\S]{0,200}?(?:Nichtteilnahme|gek(?:ü|ue)rzt)[\s\S]{0,160}?(?:Betreuungsleistungen|Heimordnung)/i,
      /(?:Kaution)[\s\S]{0,200}?(?:drei\s+Monatsentgelten|3\s+Monatsentgelten)[\s\S]{0,160}?(?:Verzinsung|getrennte\s+Anlage)[\s\S]{0,120}?(?:nicht\s+geschuldet|nicht)/i,
      /(?:Leistungskatalog|Pflege-?\s*und\s*Betreuungsleistungen)[\s\S]{0,220}?(?:Heimleitung|Anbieter)[\s\S]{0,160}?(?:ändern|einseitig)[\s\S]{0,140}?(?:weitergehende\s+Leistungen|nicht\s+geschuldet)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verkürzt Aufklärung, Dokumentation, Akteneinsicht, Einwilligung, Honorar oder Heimvertrag einseitig und ohne den gesetzlichen Schutz des Patienten oder Bewohners. §§ 630a bis 630g BGB, § 823 BGB, § 307 BGB sowie §§ 13 und 16 WTG verlangen persönliche Aufklärung, vollständige Dokumentation, freie Einwilligung und transparente, verhältnismäßige Vergütung.",
    suggestion: "Persönliche Aufklärung und dokumentierte Einwilligung sicherstellen, die Patientenakte vollständig führen und Einsicht ohne unzulässige Hürden gewähren, Honorare nur für tatsächlich erbrachte Leistungen berechnen und Heimverträge mit gesetzlicher Kündigungsfrist und verzinslicher Kaution ausgestalten.",
  },

  // 115. Bausparvertrag: Zuteilung, Zinsen, Kosten und Kündigung einseitig
  {
    type: "bauspar_terms_deficit",
    title: "Bausparvertrag: Zuteilung, Zinsen, Kosten und Kündigung einseitig",
    tags: ["bauspar", "bausparkasse", "sparer", "zuteilung", "sparzins", "abschlag", "bausparguthaben", "bausparsumme", "sparrate", "treuebonus"],
    citation: "§ 488 BGB, § 489 BGB, § 307 BGB, § 308 BGB, § 309 BGB, Bausparkassengesetz",
    fastTest: /bauspar|bausparkasse|sparer|zuteilung|bausparguthaben|bausparsumme|sparrate/i,
    patterns: [
      /(?:Tarifwechsel|Wechsel\s+in\s+einen\s+anderen\s+Tarif)[\s\S]{0,200}?(?:Abschlag|Abzug)[\s\S]{0,160}?(?:Prozent|pauschal)[\s\S]{0,140}?(?:Nachweis|Kosten)[\s\S]{0,100}?(?:nicht|kein)/i,
      /(?:Zuteilung)[\s\S]{0,220}?(?:Einsch(?:ä|ae)tzung|Ermessen)[\s\S]{0,160}?(?:Anspruch\s+auf\s+Zuteilung|bestimmten\s+Zeitpunkt)[\s\S]{0,100}?(?:nicht|kein)/i,
      /(?:K(?:ü|ue)ndigung|K(?:ü|ue)ndigt)[\s\S]{0,220}?(?:Abschlagszahlung|Guthaben)[\s\S]{0,160}?(?:sechs\s+Monate|6\s+Monate|verz(?:ö|oe)gert)[\s\S]{0,140}?(?:ohne\s+Verzinsung|nicht\s+verzinst)/i,
      /(?:Zweckbindung|wohnungswirtschaftliche)[\s\S]{0,220}?(?:drei\s+Monaten|3\s+Monaten)[\s\S]{0,160}?(?:Rechnungen|Nachweis)[\s\S]{0,140}?(?:ohne\s+Zuteilung|abgerechnet)/i,
      /(?:Übersparbetrag|über\s+die\s+vereinbarte\s+Bausparsumme)[\s\S]{0,220}?(?:unverzinslich|ohne\s+Zins)[\s\S]{0,160}?(?:Nebenkonto|Zuteilung)/i,
      /(?:Kontof(?:ü|ue)hrungsentgelt|Entgelt\s+f(?:ü|ue)r\s+die\s+F(?:ü|ue)hrung)[\s\S]{0,220}?(?:auch\s+wenn|keine\s+Ein-?\s*oder\s*Auszahlung|Gesch(?:ä|ae)ftsvorfall)/i,
      /(?:Sparzins|Verzinsung)[\s\S]{0,220}?(?:Anpassung|Zinsentwicklung)[\s\S]{0,160}?(?:ausgeschlossen|nicht)[\s\S]{0,140}?(?:vor\s+der\s+Zuteilung|nicht\s+beenden)/i,
      /(?:Pr(?:ä|ae)mien|Boni)[\s\S]{0,220}?(?:vor\s+der\s+Zuteilung|aufgel(?:ö|oe)st)[\s\S]{0,160}?(?:unabh(?:ä|ae)ngig\s+von\s+der\s+Ursache|voll(?:st(?:ä|ae)ndig)?\s+zur(?:ü|ue)ck)/i,
      /(?:Bausparkasse)[\s\S]{0,220}?(?:k(?:ü|ue)ndigen|K(?:ü|ue)ndigung)[\s\S]{0,160}?(?:Sparraten|Sparr(?:ü|ue)ckstand)[\s\S]{0,120}?(?:nicht\s+vollst(?:ä|ae)ndig|geleistet)/i,
      /(?:vorzeitige\s+R(?:ü|ue)ckzahlung|Sondertilgung)[\s\S]{0,220}?(?:ausgeschlossen)[\s\S]{0,160}?(?:Sonderkonto|Zinsvorteil|ohne)/i,
      /(?:Übertragung)[\s\S]{0,220}?(?:Bausparvertrag)[\s\S]{0,160}?(?:schriftliche\s+Zustimmung|freiem\s+Ermessen)/i,
      /(?:Treuebonus)[\s\S]{0,220}?(?:Zuteilung|Darlehen)[\s\S]{0,160}?(?:nur\s+dann|tats(?:ä|ae)chlich\s+in\s+Anspruch)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verschiebt Zuteilung, Zins, Kosten oder Kündigungsfolgen des Bausparvertrags einseitig zulasten des Sparers, ohne die gesetzliche Treuepflicht und die transparente Berechnung zu wahren. §§ 488, 489 und 307 bis 309 BGB sowie das Bausparkassengesetz verlangen nachvollziehbare Zuteilungsmaßstäbe, angemessene Verzinsung und keine pauschalen Nachteile ohne Rechtsgrund.",
    suggestion: "Zuteilung nach transparenten, objektiven Kriterien regeln; Abschläge nur gegen nachgewiesene Kosten; Guthaben, Übersparbeträge und Abschlagszahlungen verzinsen; Kündigung und Übertragung an die gesetzlichen Voraussetzungen binden.",
  },

  // 116. Insolvenz- und Restrukturierungsplan: Forderungen, Sicherheiten und Planbindung einseitig
  {
    type: "insolvency_plan_deficit",
    title: "Insolvenz- und Restrukturierungsplan: Forderungen, Sicherheiten und Planbindung einseitig",
    tags: ["inso", "starug", "insolvenz", "restrukturierung", "anfechtung", "rangruecktritt", "sicherheit", "plan", "glaeubiger", "forderung"],
    citation: "§ 129 InsO, § 133 InsO, § 39 InsO, § 50 InsO, § 51 InsO, § 217 InsO, § 223 InsO, § 254 InsO, § 15b InsO, §§ 4 ff. StaRUG, § 307 BGB",
    fastTest: /insolvenz|restrukturier|plan|anfechtung|rangr(?:ü|ue)cktritt|sicherheit|gl(?:ä|ae)ubiger|forderung/i,
    patterns: [
      /(?:Rangr(?:ü|ue)cktritt|im\s+Rang\s+hinter)[\s\S]{0,220}?(?:R(?:ü|ue)ckzahlung)[\s\S]{0,160}?(?:ausgeschlossen|auch\s+dann)[\s\S]{0,140}?(?:Gewinne|Besserung)/i,
      /(?:Auszahlungen|Zahlungen\s+an\s+die\s+Gesellschafter)[\s\S]{0,220}?(?:untersagt|verboten)[\s\S]{0,180}?(?:Gesch(?:ä|ae)ftsf(?:ü|ue)hrung|Zahlungsf(?:ä|ae)higkeit)[\s\S]{0,140}?(?:zw(?:ö|oe)lf\s+Monate|best(?:ä|ae)tigt)/i,
      /(?:Verzicht|verzichten)[\s\S]{0,200}?(?:Anfechtungsanspr(?:ü|ue)che|§§\s*129\s*ff\.?\s*InsO)[\s\S]{0,180}?(?:Insolvenzverwalter|k(?:ü|ue)nftigen)/i,
      /(?:Abtretung|tritt\s+seine)[\s\S]{0,200}?(?:Anfechtungsanspr(?:ü|ue)che)[\s\S]{0,180}?(?:Investor|Dritten|eigenen\s+Namen)/i,
      /(?:Forderungsverzicht)[\s\S]{0,220}?(?:Steuern|Sanierungsgewinn)[\s\S]{0,180}?(?:r(?:ü|ue)ckwirkend|wieder\s+auf|leben)/i,
      /(?:Besserungsschein|gestundete\s+Forderung)[\s\S]{0,220}?(?:eigener\s+Einsch(?:ä|ae)tzung|Gesellschafterversammlung)[\s\S]{0,160}?(?:entscheidet|abschlie(?:ß|ss)end)/i,
      /(?:Globalzession|alle\s+gegenw(?:ä|ae)rtigen\s+und\s+k(?:ü|ue)nftigen\s+Forderungen)[\s\S]{0,220}?(?:Bank|abgetreten)[\s\S]{0,160}?(?:Freigabe|Abtretung\s+an\s+Dritte\s+ausgeschlossen)/i,
      /(?:Gl(?:ä|ae)ubiger)[\s\S]{0,220}?(?:verzichten)[\s\S]{0,180}?(?:Vergleichsrechnung|Planunterlagen|Einsicht)/i,
      /(?:Planbest(?:ä|ae)tigung|Restrukturierungsplan)[\s\S]{0,220}?(?:Nachzahlung|nachzuzahlen)[\s\S]{0,180}?(?:voll\s+in\s+der\s+H(?:ö|oe)he|Sicherheit)/i,
      /(?:Sicherheiten)[\s\S]{0,220}?(?:frei)[\s\S]{0,160}?(?:Schuldner|Sanierungserfolg)[\s\S]{0,140}?(?:beurteilt\s+der\s+Schuldner|allein)/i,
      /(?:Verwertung\s+der\s+Sicherheit|Sicherheit)[\s\S]{0,220}?(?:nach\s+Wahl|freih(?:ä|ae)ndigen)[\s\S]{0,160}?(?:kein\s+Recht|Mindestpreis|Versteigerung)/i,
      /(?:Verzicht)[\s\S]{0,200}?(?:Aussonderung|Absonderung)[\s\S]{0,180}?(?:Eigentumsvorbehalt|Insolvenzverfahren)/i,
      /(?:Streitigkeiten)[\s\S]{0,200}?(?:Restrukturierungsplan)[\s\S]{0,180}?(?:Schiedsgericht|endg(?:ü|ue)ltig|ICC)/i,
      /(?:fristlos|ohne\s+Frist)[\s\S]{0,200}?(?:Kredit|k(?:ü|ue)ndigen)[\s\S]{0,180}?(?:Insolvenzantrag|Zahlungsunf(?:ä|ae)higkeit)[\s\S]{0,140}?(?:keine\s+Frist|Heilung|Sicherheit\s+nicht)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verkürzt im Insolvenz- oder Restrukturierungsfall gesetzliche Gläubigerrechte, Anfechtungsansprüche, Sicherheiten oder die Planbindung einseitig. §§ 39, 50, 51, 129, 133, 217, 223 und 254 InsO, §§ 4 ff. StaRUG sowie § 307 BGB verlangen Gleichbehandlung, transparente Planunterlagen und die gesetzliche Sicherheitenordnung.",
    suggestion: "Rangrücktritt und Besserungsschein nachvollziehbar ausgestalten, Anfechtungsrechte nicht abbedingen, Sicherheiten nur nach gesetzlicher Ordnung verwerten und Planunterlagen vollständig zugänglich machen.",
  },

  // 117. Bau- und Werkvertrag: Risiko, Kündigung, Mängel und Abnahme einseitig verlagert
  {
    type: "construction_terms_deficit",
    title: "Bau- und Werkvertrag: Risiko, Verzug, Kündigung, Mängel und Abnahme einseitig verlagert",
    tags: ["bauvertrag", "werkvertrag", "bautraeger", "maengel", "abnahme", "kuendigung", "sicherheit", "erschliessung", "besteller", "erwerber", "verzug", "entschaedigung", "obergrenze"],
    citation: "§ 634a BGB, § 637 BGB, § 640 BGB, § 641 BGB, § 648 BGB, § 648a BGB, § 307 BGB, § 309 Nr. 8 BGB, § 377 HGB",
    fastTest: /bau|werkvertrag|bautr(?:ä|ae)ger|besteller|erwerber|m(?:ä|ae)ngel|abnahme|erschlie(?:ß|ss)ung|vorauskasse/i,
    patterns: [
      /(?:R(?:ü|ue)ckgriff|Aufwendungsersatz)[\s\S]{0,220}?(?:ausgeschlossen|nicht\s+weiterreichen)[\s\S]{0,180}?(?:Vorlieferant|Wiederverk(?:ä|ae)ufer|selbst\s+tragen)/i,
      /(?:Verzicht)[\s\S]{0,180}?(?:K(?:ü|ue)ndigung|§\s*648)[\s\S]{0,180}?(?:volle\s+vereinbarte\s+Verg(?:ü|ue)tung|nur\s+gegen\s+Zahlung)/i,
      /(?:Zahlungsziel|Zahlungsfrist)[\s\S]{0,220}?(?:einseitig|nach\s+freiem\s+Ermessen)[\s\S]{0,180}?(?:verl(?:ä|ae)ngern|Best(?:ä|ae)tigung\s+nicht\s+erforderlich)/i,
      /(?:Anzahlung|Vorauskasse)[\s\S]{0,220}?(?:60\s*%|sechzig\s+Prozent)[\s\S]{0,180}?(?:nicht\s+verzinslich|erst\s+nach\s+Abwicklung)/i,
      /(?:Skonto)[\s\S]{0,220}?(?:entf(?:ä|ae)llt|r(?:ü|ue)ckwirkend)[\s\S]{0,180}?(?:s(?:ä|ae)mtliche\s+Rechnungen|nachgefordert)/i,
      /(?:Werkzeuge|Modelle|Formen|Vorrichtungen)[\s\S]{0,220}?(?:Eigentum\s+des\s+Lieferanten|gehen\s+.*\s+Eigentum)[\s\S]{0,180}?(?:Herausgabe|Aufbewahrungs-?\s*und\s+Instandhaltungskosten)/i,
      /(?:R(?:ü|ue)gefrist|M(?:ä|ae)ngel)[\s\S]{0,200}?(?:sieben\s+Kalendertagen|7\s+Kalendertagen)[\s\S]{0,180}?(?:ausgeschlossen|danach)/i,
      /(?:Verzugsentsch(?:ä|ae)digung|Entsch(?:ä|ae)digung)[\s\S]{0,220}?(?:150\s*EUR|einhundertf(?:ü|ue)nfzig)[\s\S]{0,180}?(?:weitergehende\s+Anspr(?:ü|ue)che|Obergrenze)[\s\S]{0,120}?(?:bestehen\s+nicht|ausgeschlossen)/i,
      /(?:R(?:ü|ue)cktritt|zur(?:ü|ue)ckgetreten)[\s\S]{0,220}?(?:Weiterverkauf|erst\s+nach)[\s\S]{0,180}?(?:ohne\s+Zinsen|Nutzungsersatz)/i,
      /(?:Ersatzwohnung|gleichwertige\s+Wohnung)[\s\S]{0,220}?(?:verweist|Wahlrecht)[\s\S]{0,180}?(?:abzulehnen|besteht\s+nicht|kein\s+Recht)/i,
      /(?:Instandhaltungsvertrag)[\s\S]{0,220}?(?:f(?:ü|ue)nf\s+Jahre|5\s+Jahre)[\s\S]{0,180}?(?:K(?:ü|ue)ndigung)[\s\S]{0,120}?(?:ausgeschlossen|nicht)/i,
      /(?:ausf(?:ü|ue)hrenden\s+Gewerke|Ausf(?:ü|ue)hrung)[\s\S]{0,220}?(?:haftet\s+er\s+nicht|Haftung\s+ausgeschlossen)[\s\S]{0,180}?(?:fehlerhafte\s+Auswahl|Termine)/i,
      /(?:Erschlie(?:ß|ss)ungsbeitr(?:ä|ae)ge|Anliegerbeitr(?:ä|ae)ge|Anschlusskosten)[\s\S]{0,220}?(?:Erwerber|tr(?:ä|ae)gt)[\s\S]{0,180}?(?:Nachweis|Angemessenheit)[\s\S]{0,120}?(?:nicht|kein)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verlagert Bau- und Werkrisiken, Kündigungsfolgen, Mängelrechte oder Abnahmepflichten einseitig auf Besteller oder Erwerber. §§ 634a, 637, 640, 641 und 648 BGB, § 309 Nr. 8 BGB sowie § 307 BGB verlangen eine gesetzmäßige Mängelhaftung, faire Abrechnung und die gesetzlichen Kündigungs- und Sicherungsrechte.",
    suggestion: "Rückgriffsrechte in der Lieferkette erhalten, § 648 BGB nicht abbedingen, Zahlungsziele nicht einseitig verlängern, Vorauskasse besichern und Mängelrechte sowie Abnahme und Erschließungskosten transparent regeln.",
  },

  // 118. Unternehmenskauf: Vollzug, Kaufpreis und Rechtsbehelfe einseitig
  {
    type: "transaction_protection_deficit",
    title: "Unternehmenskauf: Vollzug, Kaufpreis und Rechtsbehelfe einseitig",
    tags: ["unternehmenskauf", "spa", "garantie", "kaufpreis", "treuhand", "vollzug", "kartell", "ruecktritt", "geschaeftsanteil"],
    citation: "§ 311b BGB, § 433 BGB, § 444 BGB, § 307 BGB, § 320 BGB, Art. 101 AEUV, § 41 GWB",
    fastTest: /kaufpreis|garantie|vollzug|kartell|treuhand|gesch(?:ä|ae)ftsanteil|ver(?:ä|ae)u(?:ß|ss)erer|k(?:ä|ae)ufer/i,
    patterns: [
      /(?:Kaufpreis|Kaufpreisteil)[\s\S]{0,220}?(?:Treuhandkonto|hinterlegt)[\s\S]{0,180}?(?:zw(?:ö|oe)lf\s+Monaten|12\s+Monaten)[\s\S]{0,160}?(?:verl(?:ä|ae)ngert|Verwahrung)[\s\S]{0,120}?(?:achtzehn|18)/i,
      /(?:Vollzug|Freigabe)[\s\S]{0,220}?Kartell(?:beh(?:ö|oe)rden|freigabe)[\s\S]{0,180}?(?:Frist|Dezember)[\s\S]{0,160}?(?:zur(?:ü|ue)cktreten|R(?:ü|ue)cktritt)/i,
      /(?:Ver(?:ä|ae)u(?:ß|ss)erer)[\s\S]{0,220}?(?:Auflagen|Kosten)[\s\S]{0,160}?(?:Kartellbeh(?:ö|oe)rden)[\s\S]{0,180}?(?:Gesch(?:ä|ae)ftsbereiche|ver(?:ä|ae)u(?:ß|ss)ern)/i,
      /(?:unwiderrufliche\s+Vollmacht|unwiderrufliche\s+Übertragungsvollmacht)[\s\S]{0,240}?(?:Übertragung|Gesch(?:ä|ae)ftsanteile)[\s\S]{0,180}?(?:Beendigung\s+dieses\s+Vertrages|darüber\s+hinaus)/i,
      /(?:K(?:ä|ae)ufer)[\s\S]{0,220}?(?:ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden|Pr(?:ü|ue)fung\s+nicht\s+zusagen)[\s\S]{0,180}?(?:zur(?:ü|ue)cktreten|R(?:ü|ue)cktritt)[\s\S]{0,140}?(?:Aufwendungsersatz|Anspr(?:ü|ue)che)[\s\S]{0,100}?(?:bestehen\s+nicht|ausgeschlossen)/i,
    ],
    severity: "hoch",
    why: "Die Klausel gibt Vollzug, Kaufpreisverwahrung, Kartellauflagen oder Rechtsbehelfe im Unternehmenskauf einseitig einer Partei. §§ 311b, 433, 444 und 307 BGB sowie Art. 101 AEUV und § 41 GWB verlangen eine ausgewogene Transaktion mit klaren Vollzugsvoraussetzungen und gesetzlichen Rechtsbehelfen.",
    suggestion: "Treuhand- und Vollzugsfristen symmetrisch und mit klarer Freigabelogik regeln, Kartellauflagen nicht einseitig dem Veräußerer zuweisen, Vollmachten auf den Übertragungszweck begrenzen und Rücktritt sowie Aufrechnung an gesetzliche Voraussetzungen binden.",
  },

  // 119. Gesellschaftsvertrag: Bestellung, Vergütung und Abgeltung einseitig
  {
    type: "corporate_governance_deficit",
    title: "Gesellschaftsvertrag: Bestellung, Vergütung und Abgeltung einseitig",
    tags: ["gesellschaftsvertrag", "geschaeftsfuehrer", "bestellung", "abfindung", "ausgleichsquittung", "rueckwirkung", "portal", "gesellschafter"],
    citation: "§ 38 GmbHG, § 46 GmbHG, § 47 GmbHG, § 53 GmbHG, § 611a BGB, § 307 BGB, § 738 BGB",
    fastTest: /gesellschafter|gesch(?:ä|ae)ftsf(?:ü|ue)hrer|bestellung|abfindung|ausgleichsquittung|r(?:ü|ue)ckwirkend|portal/i,
    patterns: [
      /(?:Bestellung)[\s\S]{0,220}?(?:jederzeit\s+widerruflich|Widerruf)[\s\S]{0,180}?(?:Anstellungsvertrag)[\s\S]{0,160}?(?:ohne\s+Einhaltung\s+einer\s+Frist|endet)[\s\S]{0,140}?(?:Abfindung|Entsch(?:ä|ae)digung|Ausgleich)[\s\S]{0,120}?(?:nicht\s+gew(?:ä|ae)hrt|ausgeschlossen)/i,
      /(?:Vorab|vor\s+der\s+Gewinnverteilung)[\s\S]{0,220}?(?:T(?:ä|ae)tigkeitsverg(?:ü|ue)tung|Verg(?:ü|ue)tung)[\s\S]{0,160}?(?:Jahres(?:ü|ue)berschuss|Prozent)[\s\S]{0,140}?(?:Stammeinlagen|Gewinnverteilung)/i,
      /(?:Abfindung|Zahlung)[\s\S]{0,220}?(?:alle\s+Anspr(?:ü|ue)che)[\s\S]{0,160}?(?:abgegolten|Ausgleichsquittung)[\s\S]{0,140}?(?:Verzicht|weitergehende\s+Anspr(?:ü|ue)che)/i,
      /(?:r(?:ü|ue)ckwirkend)[\s\S]{0,200}?(?:in\s+Kraft|Vertragsbeginn)[\s\S]{0,180}?(?:Kosten)[\s\S]{0,140}?(?:Gesellschafter\s+tragen|als\s+w(?:ä|ae)re\s+der\s+Vertrag)/i,
      /(?:Erkl(?:ä|ae)rungen)[\s\S]{0,220}?(?:nur|ausschlie(?:ß|ss)lich)[\s\S]{0,160}?(?:Portal)[\s\S]{0,160}?(?:andere\s+Form|nicht\s+zugegangen)/i,
    ],
    severity: "hoch",
    why: "Die Klausel entzieht dem Geschäftsführer oder Gesellschafter Bestandsschutz, Vergütung, Abfindung oder den Zugang zu Erklärungen ohne gesellschaftsrechtliche Grundlage. §§ 38, 46, 47 und 53 GmbHG, § 611a BGB, § 738 BGB und § 307 BGB verlangen eine transparente, gleichbehandelnde und rechtlich zugängliche Governance.",
    suggestion: "Widerruf der Bestellung und Beendigung des Anstellungsvertrags entkoppeln und Abfindungen fair regeln, Vorabvergütung transparent an der Gesamtvergütung ausrichten, Ausgleichsquittungen auf individualvertragliche Ansprüche begrenzen und Gesellschaftererklärungen in gesetzlicher Form ermöglichen.",
  },

  // 120. Softwarelizenz und SaaS: Nutzung, Support, Änderungen und Rechtsbehelfe einseitig
  {
    type: "software_license_terms_deficit",
    title: "Softwarelizenz und SaaS: Nutzung, Support, Änderungen und Rechtsbehelfe einseitig",
    tags: ["software", "lizenz", "saas", "benchmark", "nutzungsrecht", "nachlizenzierung", "support", "automatisierte-entscheidung", "benachrichtigungsportal", "nacherfuellung"],
    citation: "§ 305 Abs. 2 BGB, § 307 BGB, § 309 Nr. 8 BGB, § 31 UrhG, § 69d UrhG, Art. 22 DSGVO, Art. 5 DSGVO",
    fastTest: /software|lizenz|saas|nutzungsrecht|benchmark|support|wartung|version|benachrichtigungsportal|automatisiert/i,
    patterns: [
      /(?:Residual|allgemeine\s+Kenntnisse|Konzepte|Techniken)[\s\S]{0,220}?(?:ohne\s+jede\s+Einschr(?:ä|ae)nkung|unbeschr(?:ä|ae)nkt)[\s\S]{0,180}?(?:verwerten|Anspr(?:ü|ue)che)[\s\S]{0,120}?(?:ausgeschlossen)/i,
      /(?:Meistbeg(?:ü|ue)nstigung|g(?:ü|ue)nstigsten\s+Konditionen)[\s\S]{0,220}?(?:jederzeit|einseitig)[\s\S]{0,160}?(?:widerruflich|widerrufen)/i,
      /(?:Benchmark|Benchmarking|Testergebnisse)[\s\S]{0,220}?(?:ver(?:ö|oe)ffentlichen|Ver(?:ö|oe)ffentlichung)[\s\S]{0,180}?(?:Kundendaten|Kunden\s+daten|Zustimmung|untersagt)/i,
      /(?:Nutzungsrechte|Nutzung)[\s\S]{0,220}?(?:ausschlie(?:ß|ss)lich|nur)[\s\S]{0,160}?(?:interne\s+Verwendung|bezeichnete)[\s\S]{0,180}?(?:verbundene\s+Unternehmen|Dritten)[\s\S]{0,140}?(?:nicht\s+gestattet|gesonderte\s+entgeltliche)/i,
      /(?:Überschreitung|überschreitet)[\s\S]{0,220}?(?:Nachlizenzierung|Listenpreisen)[\s\S]{0,180}?(?:automatisch|Anpassung\s+des\s+Nutzungsumfangs\s+ausgeschlossen)/i,
      /(?:Beteiligung)[\s\S]{0,220}?(?:h(?:ö|oe)chstens\s+f(?:ü|ue)nf\s+Prozent|5\s+Prozent)[\s\S]{0,180}?(?:Missproportion|weitergehende\s+Anspr(?:ü|ue)che)[\s\S]{0,120}?(?:ausgeschlossen)/i,
      /(?:Ausfuhr|Weitergabe|Lieferung)[\s\S]{0,220}?(?:Genehmigung\s+des\s+Anbieters|vorherige\s+Genehmigung)[\s\S]{0,180}?(?:Kosten\s+und\s+Risiken|Verweigerung)/i,
      /(?:automatisierte\s+Entscheidungen|Profiling)[\s\S]{0,240}?(?:erhebliche\s+nachteilige\s+Wirkung)[\s\S]{0,180}?(?:menschliche\s+Überpr(?:ü|ue)fung)[\s\S]{0,120}?(?:besteht\s+nicht|kein\s+Anspruch)/i,
      /(?:Wartung|Fehlerbehebung|Support)[\s\S]{0,220}?(?:ausschlie(?:ß|ss)lich|nur)[\s\S]{0,160}?(?:neueste|aktuelle)\s+(?:Produkt)?version[\s\S]{0,160}?(?:ältere|kein\s+Anspruch|Sicherheitsupdates)/i,
      /(?:Nacherf(?:ü|ue)llung)[\s\S]{0,220}?(?:vollst(?:ä|ae)ndig\s+beglichen|gesamte\s+vereinbarte\s+Laufzeit)[\s\S]{0,180}?(?:M(?:ä|ae)ngelrechte\s+ruhen|bis\s+dahin)/i,
      /(?:Nutzungsbedingungen|Bedingungen)[\s\S]{0,220}?(?:erst\s+mit|nach\s+Vertragsschluss)[\s\S]{0,180}?(?:Auftragsbest(?:ä|ae)tigung|Bereitstellung)[\s\S]{0,140}?(?:Vertragsinhalt|nicht\s+zur\s+Kenntnis)/i,
      /(?:Mindestumfang|Leistung)[\s\S]{0,220}?(?:zur(?:ü|ue)ckf(?:ü|ue)hren|reduzieren)[\s\S]{0,180}?(?:Verg(?:ü|ue)tung\s+unver(?:ä|ae)ndert|ohne\s+Entgeltanpassung)/i,
      /(?:Erkl(?:ä|ae)rungen\s+des\s+Anbieters)[\s\S]{0,220}?(?:Benachrichtigungsportal|eingestellt)[\s\S]{0,180}?(?:tats(?:ä|ae)chlichen\s+Abruf|kommt\s+es\s+nicht\s+an)/i,
      /(?:Zur(?:ü|ue)ckbehaltungsrecht)[\s\S]{0,220}?(?:ausschlie(?:ß|ss)lich|nur)[\s\S]{0,160}?(?:selben\s+Abrechnungszeitraum|Abrechnungszeitraum)/i,
    ],
    severity: "hoch",
    why: "Die Klausel beschneidet Nutzungsumfang, Benchmarktransparenz, Support, Nacherfüllung, Änderungsmechanik oder automatisierte Entscheidungen einseitig. §§ 305 Abs. 2, 307 und 309 Nr. 8 BGB, § 31 und § 69d UrhG sowie Art. 5 und 22 DSGVO verlangen klare Lizenzgrenzen, wirksame Einbeziehung, gesetzliche Mängelrechte und menschliche Kontrolle.",
    suggestion: "Nutzungsumfang und Nachlizenzierung transparent regeln, Benchmarks nur anonymisiert und mit Zustimmung veröffentlichen, Support für sicherheitskritische Versionen sichern, Nacherfüllung nicht von der Vollzahlung abhängig machen und automatisierte Entscheidungen menschlich überprüfbar halten.",
  },

  // 121. B2B-Klauseln: Annahme, Rücktritt, Leistungsbestimmung und Mahnung einseitig
  {
    type: "commercial_unilateral_privilege_deficit",
    title: "B2B-Klauseln: Annahme, Rücktritt, Leistungsbestimmung und Mahnung einseitig",
    tags: ["bgb-308", "bgb-309", "annahmefrist", "ruecktritt", "leistungsbestimmung", "mahnung", "freigabefiktion", "b2b"],
    citation: "§ 308 Nr. 1 BGB, § 308 Nr. 3 BGB, § 308 Nr. 4 BGB, § 308 Nr. 5 BGB, § 309 Nr. 4 BGB, § 307 BGB",
    fastTest: /angebot|annahme|r(?:ü|ue)cktritt|leistung|mahnung|frist|freigabe|bestellung/i,
    patterns: [
      /(?:Angebot|Bestellung)[\s\S]{0,220}?(?:zw(?:ö|oe)lf\s+Monate|12\s+Monate|zw(?:ö|oe)lf\s+Monaten)[\s\S]{0,180}?(?:gebunden|annehmen\s+oder\s+verwerfen|ohne\s+Anspr(?:ü|ue)che)/i,
      /(?:R(?:ü|ue)cktritt|von\s+der\s+Leistung\s+l(?:ö|oe)sen)[\s\S]{0,220}?(?:ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden|ohne\s+sachlichen\s+Grund)[\s\S]{0,180}?(?:Kosten|Entsch(?:ä|ae)digung|ausgeschlossen)/i,
      /(?:R(?:ü|ue)cktritt)[\s\S]{0,220}?(?:ohne\s+sachlichen\s+Grund|ohne\s+im\s+Vertrag\s+angegebenen\s+Grund)[\s\S]{0,180}?(?:Entsch(?:ä|ae)digung\s+des\s+Kunden|ausgeschlossen)/i,
      /(?:Einzelheiten\s+der\s+Leistung|Leistungserbringung)[\s\S]{0,220}?(?:eigenem\s+billigem\s+Ermessen|nach\s+Ermessen)[\s\S]{0,180}?(?:keinen\s+Anspruch|bestimmte\s+Ausgestaltung)/i,
      /(?:Bestellungen)[\s\S]{0,220}?(?:gelten\s+als\s+verbindlich\s+angenommen|Freigabefiktion)[\s\S]{0,180}?(?:nicht\s+innerhalb|ablehnt|Werktagen)/i,
      /(?:Annahme|entscheidet\s+(?:über|ueber)\s+die\s+Annahme)[\s\S]{0,220}?(?:Frist,\s+die\s+er\s+selbst\s+festlegt|selbst\s+festlegt)[\s\S]{0,180}?(?:keinen\s+Anspruch|angemessener\s+Zeit|verbindlichen\s+Termin)/i,
      /(?:Schadensersatz\s+wegen\s+Verzugs|Beendigung\s+aus\s+wichtigem\s+Grund)[\s\S]{0,220}?(?:ohne\s+den\s+Kunden\s+zuvor\s+zu\s+mahnen|ohne\s+Mahnung)[\s\S]{0,180}?(?:Frist|Nacherf(?:ü|ue)llung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel verschafft dem Verwender eine gesetzlich missbilligte einseitige Annahme-, Rücktritts-, Leistungsbestimmungs- oder Durchsetzungsbefugnis. §§ 308 Nr. 1, 3, 4 und 5 sowie 309 Nr. 4 BGB und § 307 BGB verlangen bestimmte Fristen, einen sachlichen Rücktrittsgrund, eine nachvollziehbare Leistungsbestimmung und die gesetzliche Mahnung und Fristsetzung.",
    suggestion: "Annahme- und Leistungsfristen bestimmt und angemessen fassen, Rücktritt an einen sachlichen Grund binden, Leistungsdetails objektiv bestimmen und Mahnung sowie Fristsetzung nicht formularmäßig abbedingen.",
  },

  // 122. Handelsvertreter und Kommission: Ausgleich, Provision und Risiko einseitig
  {
    type: "commercial_commission_and_agency_deficit",
    title: "Handelsvertreter und Kommission: Ausgleich, Provision und Risiko einseitig",
    tags: ["handelsvertreter", "kommission", "provision", "ausgleich", "selbsteintritt", "bonitaet", "verzinsung", "wettbewerbsverbot"],
    citation: "§§ 87, 87a, 89b HGB, § 354 HGB, § 383 HGB, § 384 HGB, § 400 HGB, § 307 BGB",
    fastTest: /handelsvertreter|kommission|kommission(?:ä|ae)r|provision|ausgleich|selbsteintritt|bonit(?:ä|ae)t|verzinsung|wettbewerbsverbot/i,
    patterns: [
      /(?:Ausgleichsanspruch|Ausgleich)[\s\S]{0,220}?(?:entf(?:ä|ae)llt|vollst(?:ä|ae)ndig)[\s\S]{0,180}?(?:vertragswidrige|erhebliche\s+Vertragsverletzung|K(?:ü|ue)ndigung\s+veranlasst)/i,
      /(?:Wettbewerbsverbot|gleichartige\s+Produkte)[\s\S]{0,220}?(?:Vertragslaufzeit|w(?:ä|ae)hrend)[\s\S]{0,180}?(?:auch\s+wenn|nicht\s+in\s+Wettbewerb|Zustimmung\s+des\s+Unternehmers)/i,
      /(?:Kommission(?:ä|ae)r)[\s\S]{0,220}?(?:ausschlie(?:ß|ss)lich|nur)[\s\S]{0,160}?(?:schriftliche\s+Weisung|Weisung)[\s\S]{0,160}?(?:nicht\s+berechtigt|g(?:ü|ue)nstiger\s+Abschluss)/i,
      /(?:Selbsteintritt|Eigenh(?:ä|ae)ndler)[\s\S]{0,220}?(?:Eintrittspreis|Preis)[\s\S]{0,160}?(?:billigem\s+Ermessen|nach\s+Ermessen)[\s\S]{0,160}?(?:Rechte\s+des\s+Kommittenten|hinter\s+dieser\s+Preisbestimmung)/i,
      /(?:Zahlungsunf(?:ä|ae)higkeit|Ausfallrisiko)[\s\S]{0,220}?(?:Kommittent|haftet)[\s\S]{0,180}?(?:Bonit(?:ä|ae)t|einwandfrei|gepr(?:ü|ue)ft)/i,
      /(?:Auslagen|verauslagte\s+Betr(?:ä|ae)ge)[\s\S]{0,220}?(?:Zinsen|Verzinsung)[\s\S]{0,180}?(?:Basiszinssatz|neun\s+Prozent|9\s+Prozent)[\s\S]{0,140}?(?:unabh(?:ä|ae)ngig|Verauslagung)/i,
    ],
    severity: "hoch",
    why: "Die Klausel entzieht dem Handelsvertreter den gesetzlichen Ausgleich, beschränkt ihn über die gesetzlichen Grenzen hinaus oder verschiebt Provision, Selbsteintritt und Ausfallrisiko einseitig. §§ 87, 87a und 89b HGB, §§ 383, 384 und 400 HGB sowie § 307 BGB verlangen eine faire Risikoverteilung und den gesetzlichen Ausgleich.",
    suggestion: "Ausgleich auch bei vom Unternehmer veranlasster Kündigung prüfen, Wettbewerbsverbote auf die gesetzlichen Grenzen begrenzen, Selbsteintritt transparent abrechnen und Bonitäts- sowie Ausfallrisiken nicht pauschal auf den Kommittenten verlagern.",
  },

  // 123. Leasing: zufälliger Untergang und Restwertrisiko einseitig
  {
    type: "leasing_risk_deficit",
    title: "Leasing: zufälliger Untergang und Restwertrisiko einseitig auf den Leasingnehmer",
    tags: ["leasing", "leasingnehmer", "zufaelliger-untergang", "restwert", "leasingraten", "gefahr"],
    citation: "§ 307 BGB, § 535 BGB, § 598 BGB, § 446 BGB",
    fastTest: /leasing|leasingnehmer|leasingraten|leasingobjekt|restwert/i,
    patterns: [
      /(?:zuf(?:ä|ae)llige[n]?\s+Untergang|Besch(?:ä|ae)digung|Verlust)[\s\S]{0,220}?(?:Leasingnehmer|tr(?:ä|ae)gt)[\s\S]{0,180}?(?:Leasingraten|weiter)[\s\S]{0,160}?(?:ohne\s+sein\s+Verschulden|unbrauchbar)/i,
      /(?:Leasingnehmer)[\s\S]{0,220}?(?:Risiko)[\s\S]{0,160}?(?:Untergang|Besch(?:ä|ae)digung|Verlust)[\s\S]{0,160}?(?:Leasingraten\s+weiter|auch\s+dann)/i,
    ],
    severity: "hoch",
    why: "Die Klausel wälzt den zufälligen Untergang und das Sachrisiko vollständig auf den Leasingnehmer ab, obwohl dieser die Sache nicht eigentümergleich nutzen kann. § 307 BGB sowie die Wertungen der §§ 446, 535 und 598 BGB verlangen eine ausgewogene Risikoverteilung.",
    suggestion: "Zufälligen Untergang und Sachrisiko beim Leasinggeber belassen oder durch eine versicherbare, transparente Regelung mit angemessener Risikoprämie abbilden.",
  },

  // 124. Wohnraumnutzung: Kurzzeitvermietung, Gewerbe und bauliche Änderungen einseitig
  {
    type: "tenancy_use_restriction_deficit",
    title: "Wohnraumnutzung: Kurzzeitvermietung, Gewerbe und bauliche Änderungen einseitig",
    tags: ["mietvertrag", "wohnraum", "kurzzeitvermietung", "gewerbliche-nutzung", "werbeanlagen", "ladeeinrichtung", "untervermietung", "kuendigung"],
    citation: "§ 535 BGB, § 553 BGB, § 554 BGB, § 573 BGB, § 573c BGB, § 307 BGB",
    fastTest: /wohnung|mieter|vermieter|kurzzeit|gewerb|werbeanlage|ladeeinrichtung|untervermiet|bewohnt|k(?:ü|ue)ndigen/i,
    patterns: [
      /(?:kurzfristige[n]?\s+Vermietung|Kurzzeitvermietung)[\s\S]{0,220}?(?:ausgeschlossen|nicht\s+gestattet)[\s\S]{0,180}?(?:Reisende|übrigen\s+Räume|selbst\s+bewohnt)/i,
      /(?:berufliche|gewerbliche\s+Nutzung)[\s\S]{0,220}?(?:ohne\s+gesonderte|nur\s+mit)[\s\S]{0,160}?(?:schriftliche\s+Zustimmung|Zustimmung\s+des\s+Vermieters)[\s\S]{0,160}?(?:Bürotätigkeit|Kundenverkehr)/i,
      /(?:Werbeanlagen|Schilder|Warenautomaten)[\s\S]{0,220}?(?:Zustimmung\s+des\s+Vermieters)[\s\S]{0,160}?(?:jederzeit|ohne\s+Angabe\s+von\s+Gr(?:ü|ue)nden)[\s\S]{0,120}?(?:widerruflich)/i,
      /(?:Ladeeinrichtung|Elektrofahrzeuge)[\s\S]{0,220}?(?:Zustimmung\s+des\s+Vermieters)[\s\S]{0,160}?(?:Kosten\s+des\s+Mieters|vollst(?:ä|ae)ndig\s+zu\s+entfernen)/i,
      /(?:Wohnung)[\s\S]{0,200}?(?:nur\s+vom\s+Mieter|Angeh(?:ö|oe)rigen)[\s\S]{0,180}?(?:Pflege-?\s*und\s+Betreuungskr(?:ä|ae)fte|Pflegegrad)[\s\S]{0,120}?(?:nicht\s+dauerhaft|nicht)/i,
      /(?:Vermieter)[\s\S]{0,220}?(?:Frist\s+von\s+zwei\s+Wochen|2\s+Wochen)[\s\S]{0,180}?(?:anderweitig\s+verwerten|H(?:ä|ae)rtefallwiderspruch)[\s\S]{0,120}?(?:ausgeschlossen|nicht)/i,
    ],
    severity: "hoch",
    why: "Die Klausel beschränkt die Wohnraumnutzung, bauliche Anpassungen oder die Kündigung über die gesetzlichen Grenzen hinaus und nimmt berechtigte Mieterinteressen nicht auf. §§ 535, 553, 554, 573 und 573c BGB sowie § 307 BGB verlangen eine interessengerechte, verhältnismäßige Regelung mit gesetzlicher Abwägung.",
    suggestion: "Kurzzeitvermietung und Gewerbenutzung nach den gesetzlichen Maßstäben prüfen, Zustimmungen nur aus sachlichem Grund widerrufen, Ladeinfrastruktur nach § 554 BGB ermöglichen und Kündigungen an die gesetzlichen Fristen und die Härtefallabwägung binden.",
  },
];
