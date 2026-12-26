# ClauseLens — Detector Catalog (128 Specialized Legal Detectors)

All 128 detectors shipped in ClauseLens (`src/analyze.js` plus `src/rules_tier11.js`, `src/rules_tier12.js`, `RULES` array).
Severity values: `niedrig` (weight 2), `mittel` (7), `hoch` (15).

Every finding carries a plain-German `why` and a negotiation-ready `suggestion`.

---

## 1. `auto_renewal` — Automatische Vertragsverlängerung (§ 307 BGB)
Trigger: "verlängert sich …", "stillschweigende Verlängerung", "automatische Verlängerung", Fortsetzungssynonyme ("setzt sich … fort", "erneuert sich jeweils um …").

## 2. `notice_period` — Lange/ungleiche Kündigungsfristen (§ 307 BGB)
Custom Collector: Ermittelt Kündigungsfristen numerisch. Fristen > 3 Monate oder asymmetrische Fristen (Verhältnis ≥ 2.5) werden markiert. Als Kündigungsbezug genügt das Wort "Kündigung"; synonyme Umschreibungen ("Vorlaufzeit", "Periodenende", "Vertragsende", "Loslösung") werden ebenfalls erfasst, reine Laufzeitangaben ("Laufzeit von zwölf Monaten") dagegen bewusst nicht.

## 3. `liability` — Weitgehender Haftungsausschluss & Sole Remedy (§ 309 Nr. 7, § 307 BGB)
Trigger: Haftungsausschluss, Begrenzung auf letzte 2 Monate, unzumutbare manuelle Vollsicherung, Service Credits als einzige Abhilfe (*Sole Remedy*). Seit dem MDR-Audit zusätzlich: ausdrücklicher Verzicht auf Ersatzansprüche sowie lang gestreckte Kategorie-Ausschlüsse (Lösegeld, DSGVO-Bußgelder, Reputationsschäden). Seit dem B2B-Audit weiterhin: abschwächende Umschreibungen ("sieht von Ansprüchen ab", "wird nicht übernommen", "keine Zusage").

## 4. `penalty` — Vertragsstrafe & verdeckte Pauschalen (§ 309 Nr. 5/6 BGB)
Trigger: "Vertragsstrafe", "Pönale", pauschalierte Bereitstellungsvergütungen mit Ausschluss des Gegenbeweises ("überhaupt kein Aufwand"), Pauschalen unabhängig vom Schadensnachweis ("unabhängig davon, ob ein Schaden entstanden ist", "der Nachweis eines geringeren Schadens ist nicht zulässig").

## 5. `jurisdiction` — Gerichtsstand beim Anbieter oder im Ausland (§ 38 ZPO, § 305c BGB)
Trigger: Ausschließlicher Gerichtsstand am Sitz des Anbieters oder im Ausland (Delaware, Schweiz, UK etc.); erfasst werden auch Auftragnehmer, Lieferanten und Systemzentralen als Begünstigte.

## 6. `non_compete` — Wettbewerbsverbot ohne Karenz (§ 74 HGB, § 138 BGB)
Trigger: Nachvertragliche Tätigkeitsverbote ohne gesetzliche Karenzentschädigung, synonyme Umschreibungen ("betreibt … kein System", "enthält sich jeder Wettbewerbstätigkeit") sowie Bindungsfristen, die das Wort Kündigung vermeiden.

## 7. `data_grant` — Exzessive Rechte an Kundendaten & IP-Transfer (§ 31 UrhG, GeschGehG)
Trigger: Unbeschränkte Übertragung von Rechten, dauerhafte Verwertung von KI-Gewichtungen/Parametern, Kontokorrentvorbehalte.

## 8. `default_interest` — Überhöhte Verzugszinsen (§ 288 BGB)
Trigger: Zinssätze > 9 % über Basiszinssatz oder monatliche Zinsberechnungen.

## 9. `unilateral_change` — Einseitiges Änderungsrecht & Zustimmungsfiktion (§ 307, § 308 Nr. 4/5 BGB)
Trigger: Einseitige Funktionsentkernung ohne Minderung, Zustimmungsfiktion durch Weiternutzung/Schweigen (BGH XI ZR 26/20), Kostenfreigabe-Fiktionen, erzwungene Zustimmung zu Notfall-/Mehrstundenabrechnung ("gilt der Kunde als einverstanden").

## 10. `setoff_restriction` — Aufrechnungs- und Zurückbehaltungsverbot (§ 309 Nr. 2/3 BGB)
Trigger: Ausschluss der Aufrechnung mit unbestrittenen Forderungen, Einschränkung von Zurückbehaltungsrechten auf dieselbe Monatsrechnung, Lizenz-Kill-Switches.

## 11. `deemed_acceptance` — Fingierte Abnahme & Rügefristfalle (§ 308 Nr. 5, § 640 Abs. 2 S. 2 BGB)
Trigger: Ultrakurze Rügefristen, Abnahmefiktion bei Einbindung in Vorsysteme ohne gesetzliche Belehrung.

## 12. `statute_of_limitations` — Pauschale Verjährungsverkürzung (§ 309 Nr. 7 BGB)
Trigger: Verjährung < 12 Monate oder Verfall ohne Ausnahme für Körperschäden und grobes Verschulden sowie sämtliche Verfalls- und Ausschlussfristen mit Monats-, Wochen- oder Jahresfrist ("Ansprüche verfallen sechs Wochen nach Fälligkeit", "erlöschen neun Monate nach der Inbetriebnahme").

## 13. `written_form_trap` — Formfalle & Kündigungserschwernis (§ 309 Nr. 13, § 305b BGB)
Trigger: Doppelte Schriftformklauseln, Ausschluss der Textform (E-Mail), Pflicht zu eigenhändiger Unterschrift / Einschreiben mit Rückschein, notarielle Beurkundung oder öffentliche Beglaubigung als Formvoraussetzung.

## 14. `burden_of_proof` — Beweislastumkehr & Negativbeweis (§ 309 Nr. 12 BGB)
Trigger: Vorab-Bestätigung der Mangelfreiheit, Zugangsfiktionen, Pflicht des Kunden zum Negativbeweis fremder Systemursachen, ausdrücklich beim Kunden liegende Beweislast ("Der Kunde trägt die Beweislast dafür, dass ...").

## 15. `dynamic_url_referral` — Dynamischer Online-AGB-Verweis (BGH III ZR 59/24)
Trigger: Verweise auf "jeweils aktuelle AGB unter www..." ohne unveränderlichen Versionsstand.

## 16. `vicarious_agents` — Haftungsausschluss für Erfüllungsgehilfen (§ 278, § 307 BGB)
Trigger: Beschränkung auf bloßes Auswahlverschulden bei Subunternehmern und Gehilfen.

## 17. `unreasonable_audit` — Übergriffiges Audit- und Kontrollrecht (§ 307 BGB)
Trigger: Unangekündigte Audits, jederzeitiges Zutrittsrecht, pauschale Kostenabwälzung auf den Kunden.

## 18. `data_lockin` — Daten-Lock-in & Herausgabeentgelte (§ 307 BGB, Art. 23–31 VO (EU) 2023/2854)
Trigger: Kostenpflichtiger Datenexport, Verweigerung offener maschinenlesbarer Standardformate, Pauschalen für Sichtung/Herausgabe/Wiederherstellung des Datenbestands. Eine Pauschale ohne Datenbezug im Satz (Mahngebühr, Rücksendekosten) bleibt bewusst unbeanstandet. Rechtsgrundlage für B2B-Unternehmensdaten sind die Wechsel- und Portabilitätspflichten des EU Data Act (Art. 23–31) sowie § 307 Abs. 1, Abs. 2 Nr. 2 BGB; Art. 20 DSGVO schützt nur personenbezogene Daten natürlicher Personen und wird deshalb nicht mehr als tragende Norm zitiert. Für Auftragsverarbeitungsdaten gilt zusätzlich Art. 28 Abs. 3 lit. g DSGVO.

## 19. `third_party_indemnity` — Verschuldensunabhängige Drittfreistellung (§ 307 BGB)
Trigger: Freistellung des Anbieters von Drittansprüchen ohne eigenes Verschulden des Kunden.

## 20. `asymmetric_termination` — Ausschluss der außerordentlichen Kündigung (§ 314 BGB)
Trigger: Ausschluss oder Verzicht auf das Recht zur fristlosen Kündigung aus wichtigem Grund, verneintes Sonder- bzw. außerordentliches Kündigungsrecht ("kein außerordentliches Sonderkündigungsrecht zu").

## 21. `assignment_restriction` — Abtretungsverbot von Geldforderungen (§ 354a HGB, § 307 BGB)
Trigger: Formularmäßiges Abtretungsverbot für Geldforderungen oder Entgeltansprüche; behindert Factoring und Finanzierung.

## 22. `force_majeure_asymmetry` — Einseitige Force-Majeure-Klausel (§ 307 BGB)
Trigger: Suspendierung nur der Pflichten des Anbieters, während die Zahlungspflicht des Kunden bei höherer Gewalt uneingeschränkt fortbesteht.

## 23. `non_solicitation` — Unangemessenes Abwerbe- & Einstellungsverbot (§ 307 BGB, § 75f HGB)
Trigger: Pauschales Verbot, Mitarbeiter des Anbieters einzustellen oder abzuwerben, oft kombiniert mit hohen Vertragsstrafen; synonyme Fassungen ("keine Fachkräfte abwerben, die für die andere Seite tätig waren") werden ebenfalls erkannt.

## 24. `unilateral_convenience_termination` — Einseitiges ordentliches Kündigungsrecht (§ 307 BGB)
Trigger: Ordentliche Kündigung steht formularmäßig nur dem Anbieter zu, während der Kunde fest gebunden bleibt.

## 25. `excessive_survival` — Exzessive fortwirkende Pflichten / Survival (§ 307 BGB)
Trigger: Pflichten und Bindungen, die nach Vertragsende zeitlich unbegrenzt oder auf unbestimmte Zeit fortbestehen.

## 26. `price_escalation` — Einseitige Preiserhöhungsautomatik (§ 307 BGB, PrKG)
Trigger: Automatische Preiserhöhungen ohne Kopplung an beidseitige Kostenänderungen und ohne Sonderkündigungsrecht, Notfall-/Mehrstundensätze ohne Budgetobergrenze.

## 27. `salvatorische_klausel_falle` — Geltungserhaltende Reduktion (§ 306 BGB)
Trigger: Automatische Ersetzung unwirksamer Bestimmungen nach billigem Ermessen des Verwenders statt Geltung des gesetzlichen BGB-Rechts.

## 28. `extended_retention_of_title` — Übersichernder Kontokorrent-Eigentumsvorbehalt (§ 449 BGB)
Trigger: Eigentumsvorbehalt erstreckt sich auf alle offenen Forderungen aus der gesamten Geschäftsbeziehung statt auf den konkreten Kaufpreis.

## 29. `subcontractor_uncontrolled` — Unkontrollierter Subunternehmereinsatz (Art. 28 DSGVO, § 307 BGB)
Trigger: Berechtigung zur Weiterdelegierung an Subunternehmer ohne vorherige Benachrichtigung und ohne Widerspruchsrecht.

## 30. `audit_log_manipulation` — Beweismonopol durch Anbieterprotokolle (§ 309 Nr. 12 BGB)
Trigger: System- und Serverlogs des Verwenders werden als unwiderlegbarer Vollbeweis für Fehlerfreiheit oder Abrechnung festgeschrieben.

## 31. `service_suspension` — Unverhältnismäßige Dienstsperre (§ 307, § 320 BGB)
Trigger: Sofortige Leistungsabschaltung ohne Mahnung und Fristsetzung bei fortlaufender Vergütungspflicht; auch die Unterbrechung der Leistungserbringung ohne vorherige Ankündigung.

## 32. `insolvency_termination` — Insolvenzabhängige Lösungsklausel (§ 119 InsO)
Trigger: Automatisches Vertragsende oder Kündigungsrecht bei bloßem Insolvenzantrag (nach BGH IX ZR 169/11 unwirksam).

## 33. `tax_indemnity_shift` — Einseitige Steuer- und Nachforderungsabwälzung (§ 307 BGB)
Trigger: Rückwirkende Abwälzung von Umsatz- oder Quellensteuernachforderungen ohne Verschulden des Kunden.

## 34. `asymmetric_confidentiality` — Einseitige Geheimhaltungspflicht (§ 307 BGB, GeschGehG)
Trigger: Nur der Kunde wird zur Geheimhaltung verpflichtet, während der Anbieter Kundendaten ungeschützt verwerten darf. Seit dem MDR-Audit zusätzlich: einseitige Durchbrechung der Vertraulichkeit (Threat-Intel-Sharing, Behördenherausgabe ohne vorherige Information des Kunden).

## 35. `as_is_software_disclaimer` — Vollständiger Gewährleistungsausschluss / As-Is (§ 309 Nr. 8 BGB)
Trigger: Überlassung von Standardleistungen und Software "wie gesehen" unter vollständigem Ausschluss der Sachmängelhaftung, Ausschluss von Funktions- und Erkennungsgarantien in Dienstleistungsverträgen ("garantiert daher weder ... noch", "begründet keinen Mangel der Dienstleistung").

## 36. `entire_agreement` — Vollständigkeitsklausel & Ausschluss mündlicher Zusagen (§ 305b BGB)
Trigger: "Mündliche Nebenabreden bestehen nicht", frühere Absprachen, Verhandlungen oder Leistungsbeschreibungen verlieren ihre Gültigkeit (Verstoß gegen Vorrang der Individualabrede).

## 37. `marketing_reference` — Ungefragte Referenznennung & Markennutzung (§ 307 BGB, MarkenG)
Trigger: Berechtigung des Anbieters, den Kunden ohne gesonderte Zustimmung als Referenzkunden zu benennen und das Logo zu Werbezwecken zu nutzen; erfasst werden auch Nennung und Verwendung von Zeichen ohne Zustimmungserfordernis.

## 38. `feedback_ip_grab` — Kostenlose Abtretung von Kundenideen & Feedback (§ 307 BGB, UrhG)
Trigger: Vorschläge, Anregungen und Feature-Requests des Kunden gehen automatisch und unentgeltlich in das ausschließliche Eigentum des Anbieters über.

## 39. `fictitious_receipt` — Fingierter Zugang von Erklärungen & Rechnungen (§ 308 Nr. 6 BGB)
Trigger: Zugangsfiktion, wonach Rechnungen oder Erklärungen wenige Tage nach Absendung als zugegangen gelten.

## 40. `unverbindliche_sla_falle` — Scheingarantie & unverbindliche Service-Levels (§ 307 BGB)
Trigger: Verfügbarkeitszusagen (z. B. 99,9 %) werden im Kleingedruckten als unverbindliche Zielgrößen ohne Minderungs- oder Kündigungsrechte entkernt.

## 41. `agency_commission_exclusion` — Ausschluss von Provisionen auf Direktgeschäfte (§ 87 Abs. 2 HGB)
Trigger: Ausschluss von Provisionen für Direktaufträge oder Direktverkäufe im zugewiesenen Gebiet/Kundenkreis. Ein expliziter Ausschluss nur für Geschäfte außerhalb des zugewiesenen Bereichs bleibt unbeanstandet. Die tatsächliche Anspruchsberechtigung ist einzelfallabhängig.

## 42. `agency_goodwill_waiver` — Ausschluss des Handelsvertreterausgleichs (§ 89b HGB)
Trigger: Ausschluss eines Ausgleichsanspruchs für den aufgebauten Kundenstamm oder die Kundschaft nach Vertragsende. Die Anspruchsvoraussetzungen hängen vom Einzelfall ab; ein vorab vereinbarter Ausschluss ist ein Prüfhinweis.

## 43. `international_data_processing` — Datenverarbeitung außerhalb EU/EWR (Art. 44–49 DSGVO)
Trigger: Personenbezogene, Kunden-, Mess- oder Nutzungsdaten werden außerhalb der EU/des EWR verarbeitet oder einem Drittland zugänglich gemacht. Ein Drittlandtransfer ist nicht automatisch rechtswidrig; Transfergrundlage, Empfänger und Garantien sind zu prüfen.

## 44. `mandatory_expert_determination` — Sachverständigenverfahren als Rechtswegvoraussetzung
Trigger: Ein Sachverständigenverfahren muss vor Klage/Rechtsweg abgeschlossen werden, besonders wenn der Kunde es vorfinanzieren muss. Die Klausel löst einen Review-Hinweis aus, kein Urteil über die Zulässigkeit eines gestuften Verfahrens.

## 45. `service_credit_forfeiture` — Verfall von Service-Gutschriften wegen Update-Frist
Trigger: Versäumte kritische Updates/Sicherheitspatches führen zum Verfall von Service-Gutschriften. Prüfen, welche Gutschriften betroffen sind und ob Frist, Verantwortlichkeit und Nachfrist angemessen geregelt sind.

## 46. `early_termination_charge` — Pauschale Zahlung bei vorzeitiger Beendigung
Trigger: Bei vorzeitiger Beendigung wird eine pauschale Abstandszahlung oder ein Beendigungsentgelt verlangt. Das ist ein Prüfhinweis auf Schadenshöhe, ersparte Aufwendungen und mögliche Doppelkompensation, keine automatische Wirksamkeitsbewertung.

## 47. `maintenance_conditional_shutdown` — Abschaltung bei fehlendem Wartungsvertrag
Trigger: Anlage, System oder Dienst kann abgeschaltet werden, weil kein Wartungsvertrag besteht. Zu prüfen sind Vorankündigung, Sicherheitsgrund, Verhältnismäßigkeit und Daten-/Übergangszugriff.

## 48. `excessive_payment_term` — Überlange Zahlungs- oder Prüfungsfrist
Trigger: Eine Zahlungsfrist von mehr als 30 Tagen (`mittel`) bzw. mehr als 60 Tagen (`hoch`) ab Empfang der Gegenleistung oder Rechnungszugang; ebenso eine überlange Rechnungsprüfungsfrist.

Rechtlicher Maßstab: § 308 Nr. 1 lit. a BGB (mehr als 30 Tage sind im unternehmerischen Verkehr „im Zweifel“ unangemessen), § 271a Abs. 1 BGB (absolute Grenze von 60 Tagen; längere Fristen nur ausdrücklich vereinbart und nicht grob unbillig), § 271a Abs. 2 BGB (30 Tage gegenüber öffentlichen Auftraggebern). § 271a BGB gilt nicht, wenn ein Verbraucher die Vergütung schuldet (§ 271a Abs. 5 Nr. 2 BGB); dort bleibt die AGB-Kontrolle nach § 307 BGB maßgeblich. Eine Lieferfrist ist ausdrücklich keine Zahlungsfrist und löst den Detektor nicht aus.

## 49. `unilateral_instruction` — Einseitiges Weisungs- und Konkretisierungsrecht
Trigger: Der Auftraggeber darf jederzeit Weisungen erteilen, den Leistungsumfang durch einseitige Anweisung erweitern, Einsatzort und Einsatzzeiten neu zuweisen oder zusätzliche Aufgaben ohne eigene Vergütung übertragen. Ebenso erfasst: Der Anbieter bestimmt Reihenfolge und Umfang der Leistung nach eigenem Ermessen und erklärt abweichende Weisungen des Kunden für unverbindlich.

Rechtlicher Maßstab: § 315 Abs. 1, Abs. 2 BGB (Leistungsbestimmung nach billigem Ermessen) und § 307 Abs. 1 BGB. Ein Weisungsrecht innerhalb der vereinbarten Leistungsbeschreibung und in Textform ist das gesetzliche Normalmaß (§ 665 BGB, § 106 GewO) und löst den Detektor nicht aus; zusätzliche Aufgaben gegen gesonderte Vergütung ebenfalls nicht.

## 50. `warranty_exclusion` — Gewährleistungsausschluss oder Verengung auf Nachbesserung
Trigger: „Die Gewährleistung wird ausgeschlossen“, „wie besehen“, Beschränkung der gesetzlichen Mängelrechte auf Nachbesserung bei Ausschluss von Minderung, Rücktritt und Schadensersatz, Nachbesserung ausschließlich nach Wahl des Anbieters oder Ausschluss der Mängelhaftung für die Mietsache.

Rechtlicher Maßstab: § 309 Nr. 8 lit. b BGB (Ausschluss und Beschränkung der Mängelrechte bei neuen Sachen und Werkleistungen), § 307 Abs. 1, Abs. 2 Nr. 1 BGB, für Miet- und Softwareüberlassung §§ 536, 536a, 536d BGB. Eine Klausel, die die gesetzliche Mängelhaftung ausdrücklich unberührt lässt, wird nicht gemeldet.

## 51. `data_processing_deficit` — Defizitäre Auftragsverarbeitung (Art. 28 DSGVO)
Trigger: „Ein Auftragsverarbeitungsvertrag ist nicht erforderlich“, Ausschluss der Pflichten nach Art. 28 DSGVO, Unterauftragsverarbeiter ohne Zustimmung, Verwendung personenbezogener Daten für eigene Zwecke, Ablehnung von Löschungs- und Berichtigungsweisungen sowie Drittlandübermittlung ohne geeignete Garantien.

Rechtlicher Maßstab: Art. 28 Abs. 2, Abs. 3, Abs. 10 DSGVO (Weisungsbindung, Unterauftragsverarbeiter, Verantwortlichkeit), Art. 44 ff. DSGVO (Drittlandtransfer), § 307 Abs. 1 BGB. Ein abgeschlossener AVV, die Zustimmungslösung für Unterauftragsverarbeiter und die Löschung nach Weisung sind das Schutzmodell und lösen keinen Befund aus.

## 52. `contract_transfer_without_consent` — Vertragsübernahme ohne Zustimmung (§ 309 Nr. 10 BGB)
Trigger: Übertragung sämtlicher Rechte und Pflichten auf einen nicht benannten Dritten ohne Zustimmung des Kunden und ohne Kündigungs- oder Rücktrittsrecht.

Rechtlicher Maßstab: § 309 Nr. 10 BGB, § 307 Abs. 1 BGB, § 415 BGB. Eine Übernahme mit vorheriger ausdrücklicher Zustimmung und Lösungsrecht ist das Schutzmodell.

## 53. `handover_fee` — Entgelt für gesetzlich geschuldete Herausgabe
Trigger: Herausgabe oder Freigabe von Quellcode, AuthInfo, Administratorrechten oder Konten nur gegen zusätzliche Zahlung, Ablösegebühr oder Ablösesumme.

Rechtlicher Maßstab: § 307 Abs. 1, Abs. 2 Nr. 1 BGB; bei Geschäftsbesorgung §§ 667, 675 BGB. Die Nebenpflicht darf nicht von einem Prestigeentgelt abhängen.

## 54. `withdrawal_restriction` — Entwertung des Verbraucherwiderrufs
Trigger: Widerruf nur gegen Pauschale, Abzug, Einbehalt, Originalverpackung oder eine zusätzliche Rückgabebedingung.

Rechtlicher Maßstab: §§ 355, 357, 361 BGB, § 307 Abs. 1 BGB. Gesetzliche Rücksendekosten bleiben zulässig; eine Bearbeitungs- oder Storno-pauschale nicht.

## 55. `renovation_obligation` — Bedingungslose Endrenovierung
Trigger: Mieter muss unabhängig von Abnutzung und tatsächlichem Bedarf sämtliche Mieträume neu streichen, tapezieren oder Boden und Fenster erneuern.

Rechtlicher Maßstab: § 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 535 Abs. 2 BGB; BGH-Rechtsprechung zu Schönheitsreparaturen. Nur ein wirksamer, bedarfsbezogener Renovierungsplan ist zulässig.

## 56. `third_party_use_ban` — Nutzungsverbot für nahe Angehörige
Trigger: Leasingfahrzeug darf nicht durch Ehegatten, Lebenspartner oder Familienangehörige geführt werden, verbunden mit einer Strafgebühr.

Rechtlicher Maßstab: § 307 Abs. 1, Abs. 2 Nr. 2 BGB. Nutzung mit Zustimmung des Leasingnehmers und verhältnismäßige Missbrauchsregelung sind das Schutzmodell.

## 57. `waiver_fiction` — Verzichts- oder Präklusionsfiktion
Trigger: Einmaliges Nichtgeltendmachen eines Rechts soll als endgültiger Rechtsverzicht für alle künftigen Fälle gelten.

Rechtlicher Maßstab: § 307 Abs. 1 BGB, § 305c Abs. 1 BGB. Ein konkludenter Verzicht darf nicht formularmäßig unterstellt werden.

## 58. `abandoned_property_forfeiture` — Verfall zurückgelassener Sachen
Trigger: Zurückgelassene Gegenstände gehen sofort und entschädigungslos in das Eigentum des Verwenders über, der sie verwerten oder vernichten darf.

Rechtlicher Maßstab: § 138 Abs. 1 BGB, § 307 Abs. 1 BGB, § 903 BGB. Ankündigung, angemessene Aufbewahrung und Kostenerstattung sind erforderlich.

## 59. `success_fee_without_causation` — Erfolgsvergütung ohne Kausalität
Trigger: Erfolgsprovision, Erfolgshonorar oder Gewinnbeteiligung unabhängig von einem ursächlichen Beitrag, auch auf künftige Umsätze oder zugesandte Bewerberprofile.

Rechtlicher Maßstab: § 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 652 Abs. 1 BGB. Die Vergütung muss an einen nachweislich verursachten Erfolg anknüpfen.

## 60. `price_parity` — Preisparität über alle Kanäle
Trigger: Händler darf seine Waren auf eigenen Shops, Ladengeschäften oder anderen Plattformen nicht günstiger anbieten; teils verbunden mit einseitigem Preiseingriff.

Rechtlicher Maßstab: Art. 101 AEUV, § 1 GWB, § 307 Abs. 1 BGB. Weite Bestpreisklauseln sind kartell- und AGB-rechtlich angreifbar.

## 61. `exclusive_dealing` — Langfristige Alleinbindung
Trigger: Sämtliche künftigen Standorte, Betriebsstätten oder Gesellschaften müssen für einen langen Zeitraum ausschließlich beim Verwender bezogen oder von ihm bewacht werden.

Rechtlicher Maßstab: § 138 Abs. 1 BGB, § 307 Abs. 1 BGB, Art. 101 AEUV. Ohne Gegenleistung, Laufzeitbegrenzung und Ausstiegsrecht ist die Knebelung unwirksam.

## 62. `landlord_lien` — Pfandrecht an nicht übergebenen Sachen
Trigger: Pfand- oder Verwertungsrecht an Inventar, Waren, Fahrzeugen oder Dritteigentum, das nicht in den Besitz des Verwenders gelangt ist, mit Selbsthilfe ohne gerichtlichen Titel.

Rechtlicher Maßstab: § 307 Abs. 1, Abs. 2 BGB, § 647 BGB, § 858 BGB. Das gesetzliche Pfandrecht setzt Besitz und Fälligkeit voraus; Dritteigentum ist geschützt.

## 63. `litigation_cost_shift` — Einseitige Prozesskostenverlagerung
Trigger: Kunde trägt unabhängig vom Ausgang sämtliche Anwalts-, Gutachter- und Verfahrenskosten beider Parteien.

Rechtlicher Maßstab: § 91 ZPO, § 307 Abs. 2 Nr. 1 BGB. Die Kostenfolge muss am Obsiegen und Unterliegen ausgerichtet bleiben.

## 64. `employment_unwaivable_right` — Unabdingbares Arbeitnehmerrecht entzogen
Trigger: Elternzeit von Arbeitgeberzustimmung, sachgrundlose Kettenbefristung, Rückzahlung von Fortbildungskosten unabhängig vom Grund, pauschale Überstundenabgeltung, verschobene Entgeltfortzahlung, Urlaubsverfall ohne Mitwirkung, Zeugnisverzicht, beschränkte Personalakteneinsicht, Gratifikationsrückforderung, zustimmungsbedürftige Nebentätigkeit ohne Begründung, Abrufarbeit ohne Mindestzeit oder Kundenschutz ohne Ausgleich.

Rechtlicher Maßstab: § 307 Abs. 1 BGB, § 14 TzBfG, § 3 EFZG, § 7 BUrlG, § 109 GewO. Zwingende Arbeitnehmerrechte dürfen nicht formularmäßig abbedungen oder an ungeschriebene Zustimmungen geknüpft werden.

## 65. `tenancy_deposit_repair` — Mietkaution und Erhaltungspflichten verlagert
Trigger: Kaution über drei Nettokaltmieten oder ohne Verzinsung, Kleinreparatur ohne Einzel- und Jahresgrenze, starre Renovierungsintervalle, generelles Untervermietungs- oder Tierhaltungsverbot, Indexmiete ohne Kostensenkung, Verzicht auf die Mietpreisbremse, Betriebskostennachforderung außerhalb der Frist oder unbeschränkte Rückbaupflicht.

Rechtlicher Maßstab: § 307 Abs. 1 BGB, § 535 Abs. 1, Abs. 2 BGB, § 551 BGB, § 556 BGB. Kaution, Erhaltung und Abrechnung müssen gesetzlich begrenzt, verzinst und verursachungsgerecht bleiben.

## 66. `consumer_ordering_deficit` — Bestellprozess oder Preistransparenz ausgehebelt
Trigger: Bestellbutton ohne Zahlungspflicht/Beschriftung, Vertragsschluss durch Untätigkeit oder vorausgewählte Zustimmung, verkürzte Widerrufsfrist, fehlender Grund- oder Endpreis, Kartenzahlungszuschlag, Bonus-/Gutscheinverfall ohne Hinweis, Kopplung von Kredit und Versicherung, automatisierte Bonitätsentscheidung ohne Erläuterung, Werbeeinwilligung durch Bestellung, intransparente Vorfälligkeitsentschädigung oder werbliche Nutzung von Nutzerinhalten ohne Urhebernennung.

Rechtlicher Maßstab: § 312j BGB, §§ 355, 357 BGB, § 307 Abs. 1 BGB, PAngV. Verbraucher müssen vor Abgabe der Bestellung klar erkennen können, was sie zahlen, wofür sie zustimmen und wie sie widerrufen.

## 67. `arbitration_access_barrier` — Zugang zum Recht faktisch versperrt
Trigger: Schiedsverfahren mit Kostenvorschuss oder Anbietersitz, Jury-Trial-Waiver oder Ausschluss des ordentlichen Rechtswegs zugunsten eines einseitigen Forums.

Rechtlicher Maßstab: § 307 Abs. 1 BGB, § 1031 ZPO, Art. 6 Abs. 1 EMRK. Ein Schieds- oder Juryverfahren darf den gesetzlichen Rechtsschutz nicht faktisch unerreichbar machen.

## 68. `tenancy_termination_imbalance` — Pauschale Eigenbedarfs- oder Beendigungsklausel
Trigger: Vermieter darf jederzeit oder ohne Angabe von Gründen beenden/kündigen, Eigenbedarf ohne konkreten Nutzungswunsch, Ausschluss von Härtewiderspruch. Citation: § 573 BGB, § 574 BGB, § 307 BGB.

## 69. `tenancy_use_restriction` — Unzulässige Beschränkung oder Duldungspflicht beim Mietgebrauch
Trigger: generelles Untervermietungsverbot ohne gesetzliche Versagungsgründe, unterschiedsloses Tierhaltungsverbot, Photovoltaik-Duldung ohne Ausgleich. Citation: § 535 Abs. 1 S. 2 BGB, § 553 BGB, § 307 BGB.

## 70. `rent_escalation_asymmetry` — Einseitige Mietpreis-, Staffel- oder Indexanpassung
Trigger: Staffel-/Indexmiete ohne Kostensenkung, einseitige Mieterhöhung ohne Begründung oder Zustimmungsfiktion, Umsatzmiete mit alleiniger Vermieterermittlung. Citation: § 557a BGB, § 557b BGB, § 307 BGB.

## 71. `rent_control_waiver` — Verzicht auf Miethöhenkontrolle oder Rückforderung
Trigger: Verzicht auf Mietpreisbremse, Rüge oder Rückforderung, Verzicht auf Einwendungen gegen die Anfangs-/Vergleichsmiete. Citation: § 556d BGB, § 812 BGB, § 307 BGB.

## 72. `modernization_consent_deficit` — Modernisierungszustimmung oder Duldung ohne Verfahren und Ausgleich
Trigger: Zustimmungsfiktion durch Schweigen, verkürzte Modernisierungsankündigung, Duldung ohne Minderung oder Aufwendungsersatz. Citation: § 555b BGB, § 555d BGB, § 307 BGB.

## 73. `holdover_compensation` — Nutzungsentschädigung oder Mietzins ohne Rückgabemöglichkeit
Trigger: pauschale Nutzungsentschädigung mit Vorbehalt höheren Schadens, voller Mietzins bis zur Schlüsselrückgabe, Mängel ohne Minderung. Citation: § 546a BGB, § 309 Nr. 5 BGB, § 307 BGB.

## 74. `minimum_volume_commitment` — Mindestabnahme- oder Take-or-pay-Verpflichtung
Trigger: starre Mindestabnahme mit Differenzzahlung, Mindestmenge ohne Anpassungsrecht, reservierte Kapazität unabhängig von Nutzung. Citation: § 307 BGB, § 309 Nr. 5 BGB.

## 75. `cancellation_channel_restriction` — Kündigungs- oder Widerrufskanal unzulässig beschränkt
Trigger: Kündigung/Widerruf ausschließlich per Telefon, Hotline, Post oder Schriftform. Citation: § 312k BGB, § 309 Nr. 13 BGB, § 307 BGB.

## 76. `tenancy_operating_cost_transparency` — Betriebskosten- oder Umlageausweis unzulässig beschränkt
Trigger: Zuschlag ohne gesonderten Ausweis oder tatsächliche Wertbemessung, Ausschluss der Einsicht in Abrechnungsunterlagen. Citation: § 556 BGB, § 307 BGB.

## 77. `commercial_agent_settlement_deficit` — Handelsvertreter- oder Kommissionsabrechnung einseitig belastet
Trigger: Provision erlischt trotz Vermittlung, Stornoreserve oder Rückbelastung ohne Ausgleich, Delkredere ohne Vergütung, einseitige Provisionssatzänderung, verkürzter Buchauszug, Aufwendungen ohne Ersatz. Citation: §§ 87, 87a, 87c, 89b HGB, § 307 BGB.

## 78. `franchise_system_dependency` — Franchise-System einseitig vom Franchisegeber beherrscht
Trigger: einseitiger Nutzungsumfang, kein Gebietsschutz, ausschließlicher Warenbezug ohne Marktvorbehalt, Preisbindung, erzwungene Ladenerneuerung, unangekündigte Kontrollen, Werbefonds ohne Rechenschaft, fristlose Beendigung wegen einmaliger Beanstandung. Citation: § 307 BGB, § 305c BGB, Art. 101 AEUV.

## 79. `logistics_custody_deficit` — Lager-, Speditions- oder Kommissionsgut einseitig belastet
Trigger: Wertdeklaration nur vorab, pauschaler Frachtaufschlag ohne Beleg, Inventar des Lagerhalters als Maßstab, Pfandrecht auf die gesamte Geschäftsverbindung, Zugriff nur mit Anmeldung, Standgeld ohne Nachweis, Umlagerung nach Wahl, Versicherung auf Kosten des Einlagerers, Freigabeschein, Haftungsverweis auf den Vorunternehmer. Citation: §§ 407 ff. HGB, §§ 416 ff. HGB, § 307 BGB.

## 80. `consumer_credit_cost_transparency` — Verbraucherkredit ohne transparente Kosten und Schutzrechte
Trigger: fehlende Pflichtangaben, effektiver Jahreszins ohne Nebenkosten, verspätete Widerrufsbelehrung, einbehaltene Bearbeitungs- oder Vermittlungskosten, Restschuldversicherung als Auszahlungsvoraussetzung, ausgeschlossene Sondertilgung, Zinsänderung ohne Mitteilung, Fremdwährungsrisiko ohne Aufklärung, Widerrufsverzicht gegen Rabatt, ausgeschlossener Einwendungsdurchgriff. Citation: §§ 491, 492, 495, 499, 502 BGB, § 307 BGB.

## 81. `travel_terms_imbalance` — Reisevertragliche Risiken und Erstattungen einseitig verlagert
Trigger: Restzahlung vor Sicherungsschein, Mängelanzeige nur am Urlaubsort, Haftungsausschluss für Fremdleistungen, Erstattung erst nach acht Wochen oder Insolvenzverfahren, Einreisedokumente allein beim Reisenden, Flugverspätung allein der Airline zugewiesen, einseitige Streichung von Zusatzoptionen. Citation: §§ 651a, 651c, 651d, 651e, 651m BGB, § 307 BGB.

## 82. `leasing_risk_allocation_deficit` — Leasingrisiko einseitig auf den Leasingnehmer verlagert
Trigger: Restwertgarantie oder Mehrerlös ohne Auskehr, zufälliger Untergang und laufende Raten, Instandhaltung ohne Verschulden, asymmetrischer Kilometersatz, Sicherungsübereignung ohne Mitteilung, vorzeitige Beendigung mit allen Restraten, einseitige Steueranpassung, Verwertung nach Ermessen ohne Auskunft, verpflichtendes Servicepaket. Citation: § 307 BGB, § 535 BGB, § 488 BGB.

## 83. `consumer_marketing_consent_deficit` — Werbe- und Datenverarbeitungseinwilligung im Verbrauchervertrag ausgehebelt
Trigger: Einwilligung durch Vertragsschluss oder Nutzung, Erstreckung auf verbundene Unternehmen und Partner, Telefonwerbung im Kleingedruckten, Einwilligungsfiktion, Datenweitergabe mit Widerspruchsfrist, Widerruf nur schriftlich oder nur für die Zukunft. Citation: Art. 6 DSGVO, Art. 7 DSGVO, § 7 UWG, § 307 BGB.

## 84. `consumer_ancillary_fee_deficit` — Verbrauchernebenentgelt ohne belastbaren Anlass
Trigger: Mahnpauschale neben höherem Verzugsschaden, Inkassokosten unabhängig von der Hauptforderung, kostenpflichtige Schlichtung auch bei Obsiegen, Gebühr als Voraussetzung der Anspruchsbearbeitung, Reaktivierungsentgelt bei Anbieterfehler, kostenpflichtige Auskunft, SMS-Kosten. Citation: § 307 BGB, § 309 Nr. 5 BGB, § 312a BGB.

## 85. `employment_severance_settlement_deficit` — Abfindung oder Aufhebungsvereinbarung einseitig an Bedingungen geknüpft
Trigger: Abfindung nur gegen Klageverzicht oder Ausgleichsquittung, Verfall bei öffentlicher Äußerung, Rückzahlung bei Klage, Kürzung wegen Arbeitslosengeld oder Transfergesellschaft, Aufrechnung mit bestrittenen Forderungen, unverzinsliche Raten mit Verfall. Citation: § 307 Abs. 1 BGB, § 4 KSchG, § 17 KSchG, § 779 BGB.

## 86. `employment_variable_pay_clawback_deficit` — Variable Vergütung oder Sonderzahlung einseitig zurückgefordert
Trigger: Weihnachtsgeld, Bonus, Provision oder Sonderzahlung unter Rückzahlungs- oder Freiwilligkeitsvorbehalt, nachträglicher Wegfall trotz erdienter Leistung, einseitig festgesetzte Bonusziele ohne Mindestanspruch. Citation: § 307 Abs. 1 BGB, § 611a BGB, § 812 BGB.

## 87. `employment_working_time_flexibility_deficit` — Arbeitszeit, Abruf oder Überstunden einseitig verschoben
Trigger: Arbeit auf Abruf ohne Ankündigungsfrist oder Mindestumfang, einseitige Verkürzung der Wochenarbeitszeit, Rückkehr in Vollzeit nur mit Zustimmung, Vertrauensarbeitszeit ohne Erfassung, Überstundenpauschale ohne Nachweis oder Obergrenze. Citation: § 307 Abs. 1 BGB, § 12 TzBfG, § 3 ArbZG.

## 88. `employment_fixed_term_deficit` — Befristung ohne Sachgrund oder einseitig verlängert
Trigger: Kettenbefristung ohne Sachgrund, Arbeitsvertrag über die gesetzliche Höchstdauer hinaus, einseitige Verschiebung des Befristungsendes, Ausschluss von Entfristungs- oder Weiterbeschäftigungsansprüchen. Citation: § 307 Abs. 1 BGB, § 14 TzBfG, § 16 TzBfG.

## 89. `corporate_shareholder_exit_deficit` — Gesellschafterausscheiden unter Wert oder nur gegen Verzicht
Trigger: Abfindung zum hälftigen Buchwert oder Nennbetrag ohne Verkehrswert, Ausblenden stiller Reserven, Marke oder Kundenstamm, einseitige Call-Option, Zwangseinziehung, Auszahlung nur gegen Verzichtserklärung oder Ausgleichsquittung. Citation: § 307 Abs. 1 BGB, § 738 BGB, § 34 GmbHG.

## 90. `corporate_shareholder_governance_deficit` — Minderheitenschutz in der Gesellschafterversammlung ausgehebelt
Trigger: Stimmbindung an Mehrheitsgesellschafter oder Geschäftsführer, bindende Beiratsentscheidung bei Deadlock, Alleinentscheidung des Vorsitzenden, Mehrheitsbeschluss über Gesellschafterrechte, Restrukturierungsplan ohne Gruppenbildung, beschränkte Auskunfts- und Einsichtsrechte. Citation: § 307 Abs. 1 BGB, § 47 GmbHG, § 53 GmbHG, § 242 BGB.

## 91. `consumer_price_renewal_asymmetry` — Verbraucherpreis, Tarif oder Vertragsverlängerung einseitig verschoben
Trigger: Preisgarantie nur für die Erstlaufzeit, einseitige Abschlagsanpassung ohne Prognose, Wechselbindung über die gesetzliche Frist, automatische Tarifumschlüsselung, Preisanpassung ohne Sonderkündigungsrecht, Mindestumsatz ohne Anpassung, Drosselung ohne Erstattung, Tarifwechsel nur zum Jahresende. Citation: § 307 Abs. 1 BGB, § 41 EnWG, § 309 Nr. 9 BGB.

## 92. `consumer_stored_value_forfeiture_deficit` — Gespeichertes Guthaben oder Gutscheinwert ersatzlos entzogen
Trigger: Gutscheinverfall ohne Barauszahlung oder Verlängerung, Restguthabenverfall binnen 30 Tagen, Treuepunkteverfall ohne Hinweis. Citation: § 307 Abs. 1 BGB, § 812 BGB.

## 93. `commercial_agent_commission_territory_deficit` — Handelsvertreterprovision oder Bezirksrecht einseitig entzogen
Trigger: verengte Bezirksvertretung ohne Provision für größere Geschäfte, einseitige Änderung des Provisionssatzes, Provisionsentfall für Lagerverkäufe oder bei Storno nach Ermessen, pauschale Erledigung aller Beendigungsansprüche. Citation: §§ 87, 87a, 89b HGB, § 307 Abs. 1 BGB.

## 94. `construction_acceptance_defect_deficit` — Abnahme, Mängelrüge oder Nacherfüllung unangemessen erschwert
Trigger: Abnahme nur bei vollständiger Unbrauchbarkeit, Verlust erkennbarer Mängel durch vorbehaltlose Abnahme, nur ein Nachbesserungsversuch mit Dreitagefrist, keine Verjährungshemmung, Ausschluss von Ersatzvornahme oder Kostenvorschuss, Abnahme unter Vorbehalt mit Zahlungspflicht, Bagatellmängel ohne Zurückbehaltung, bindende Fertigstellungsfeststellung. Citation: § 307 Abs. 1 BGB, § 634 BGB, § 637 BGB, § 640 BGB.

## 95. `construction_payment_security_deficit` — Bau- oder Lieferzahlung ohne Leistungsstand und Sicherung
Trigger: Abschlag nach Anzeige statt Leistungsstand, Vorauskasse ohne Sicherheit, einseitig verlängertes Zahlungsziel, vorverlegter Gefahrübergang, MaBV-widriger Ratenplan, Schlussrate ohne Lastenfreistellung, Grundschuld ohne Freigabe, widerrufliche Auflassungsvormerkung, fehlende Sicherheit für Vorleistungen. Citation: § 307 Abs. 1 BGB, § 632a BGB, § 648a BGB.

## 96. `consumer_withdrawal_scope_deficit` — Verbraucherwiderruf oder Rücksendung pauschal ausgeschlossen
Trigger: Rücksendekosten für Sperrgut pauschal, Widerrufsausschluss für standardisierte Anfertigungen, Leasing ohne Widerrufsrecht, Kopplung von Kredit und Restschuldversicherung. Citation: § 307 Abs. 1 BGB, § 355 BGB, § 312k BGB.

## 97. `delivery_risk_allocation_deficit` — Lieferrisiko, Menge oder Termin einseitig auf den Besteller verlagert
Trigger: Gefahrübergang bereits mit Anmeldung, Bereitstellung oder Werkshallen, Transport- und Lagerkosten beim Besteller, unverbindliche Liefertermine, einseitiger Mengenvorbehalt, Teilfälligkeit ohne Rücktrittsrecht, Produktabkündigung und Ersatzteilende ohne Ankündigung. Citation: § 307 Abs. 1 BGB, § 446 BGB, § 447 BGB, § 377 HGB.

## 98. `consumer_post_term_lock_in_deficit` — Verbraucher nach Vertragsende oder bei Nichtnutzung gebunden
Trigger: Gerätesperre nach Vertragsende, dauerhafte Kontosperre mit Einbehalt der Jahresgebühr, Grundgebühr trotz längerer Nichtnutzung, ausschließliche Routerpflicht mit Entstörungsfolge. Citation: § 307 Abs. 1 BGB, § 309 Nr. 5 BGB, § 312k BGB.

## 99. `share_transfer_control_deficit` — Anteilsübertragung, Vorkauf oder Drag-along einseitig erschwert
Trigger: Vorkaufsfrist von zwei Wochen, Drag-along ab 75 Prozent, unwiderrufliche Registervollmacht, Vesting mit Rückübertragung nicht erdienter Anteile zum Nennbetrag. Citation: § 307 Abs. 1 BGB, § 15 GmbHG, § 34 GmbHG, § 138 BGB.

## 100. `distribution_restriction_deficit` — Vertriebsgebiet, Bezugsbindung oder Preisstellung einseitig beschränkt
Trigger: ausschließliches Gebiet mit Belieferungsverbot außerhalb, Onlinevertriebsverbot, Wettbewerbsverbot ohne Interessenkollision, vollständige Warenbezugsbindung, festgesetzte Endverkaufspreise, Konkurrenzgeschäfte ohne Offenlegung. Citation: § 307 Abs. 1 BGB, Art. 101 AEUV, § 1 GWB.

## 101. `performance_withholding_deficit` — Leistung ohne sachlichen Grund verweigert, zurückgehalten oder nachrangig erbracht
Trigger: Leistungsverweigerung ohne Angabe von Gründen, Zurückhaltung bis zur Klärung fälliger Nebenpunkte, nachrangige Erbringung mit Beschränkung auf Nachholung, Ausschluss von Verzögerungsansprüchen bei reiner Vorauszahlung. Citation: § 307 Abs. 1 und Abs. 2 Nr. 1 BGB, § 320 BGB.

## 102. `software_escrow_deficit` — Quellcode-Hinterlegung verweigert oder nur auf Kundenkosten
Trigger: Quellcode-Escrow ausschließlich auf Kosten des Kunden, keine Hinterlegung vorgesehen, kein Zugriff bei Ausfall des Anbieters, Herausgabe nur bei Insolvenz und zusätzlicher Freigabe. Citation: § 307 Abs. 1 und Abs. 2 Nr. 2 BGB.

## 103. `construction_variation_authority_deficit` — Sonderwunsch, Bemusterung oder Bauteilaustausch einseitig dem Bauträger überlassen
Trigger: Planungspauschale für nicht ausgeführte Sonderwünsche, einseitige Bemusterung mit Mehrkostenfolge, alleinige Entscheidung über die Gleichwertigkeit ausgetauschter Bauteile. Citation: § 307 Abs. 1 BGB, § 650 BGB.

## 104. `corporate_shareholder_burden_deficit` — Gesellschafter mit unbegrenzter Nachschuss-, Steuer- oder Rückforderungslast
Trigger: unbegrenzte Nachschusspflicht, Unterwerfung unter künftige Satzungsänderungen mit Leistungspflichten, verschuldensunabhängige Rückforderung von Tantiemen, Abwälzung von Steuernachforderungen. Citation: § 707 BGB, § 53 GmbHG, § 307 BGB.

## 105. `post_termination_customer_restriction_deficit` — Nachvertraglicher Kundenschutz ohne Ausgleich
Trigger: achtzehnmonatiges Kunden- oder Geschäftskontaktverbot nach Ende des Arbeitsverhältnisses ohne Karenzentschädigung. Citation: § 74 Abs. 2 HGB, § 110 GewO, § 307 BGB.

## 106. `transaction_warranty_limitation_deficit` — Garantie-, Gewährleistungs- oder Rechtsbehelfsbeschränkung im Unternehmenskauf
Trigger: Garantien nur bei positiver Kenntnis des Verkäufers, kumulierte Bagatell-, Freigrenzen- und Haftungsobergrenzen, No-reliance- oder Sole-remedies-Klausel, Ausschluss der gerichtlichen Überprüfung einer Garantie. Citation: § 444 BGB, § 307 Abs. 1 BGB, § 309 Nr. 8 lit. b BGB.

## 107. `transaction_price_determination_deficit` — Einseitige Kaufpreis-, Earn-out- oder Ausgleichsmechanik im Unternehmenskauf
Trigger: verbindliches Gutachten eines vom Verkäufer benannten Wirtschaftsprüfers unter Ausschluss gerichtlicher Überprüfung, alleinige Earn-out-Steuerung durch den Käufer, Change-of-Control-Zahlung ohne Schadensnachweis. Citation: § 315 BGB, § 317 BGB, § 307 Abs. 1 BGB.

## 108. `post_termination_data_return_deficit` — Datenrückgabe oder Löschung nach Vertragsende unvollständig
Trigger: Export nur der Stammdaten ohne Verlaufsdaten oder Auswertungen, Löschung ohne Protokoll oder Bestätigung, Löschungspflicht im Widerspruch zu gesetzlichen Aufbewahrungspflichten. Citation: Art. 28 Abs. 3 lit. g DSGVO, Art. 20 DSGVO, Art. 25 VO (EU) 2023/2854, § 307 BGB.

## 109. `green_claim_substantiation_deficit` — Klima- oder Nachhaltigkeitsversprechen ohne belastbaren Nachweis
Trigger: Klimaneutralitäts- oder Umweltversprechen auf nicht nachgewiesene Kompensation gestützt, Kinderarbeits- oder Klimazusage ohne Berechnungs- oder Prüfnachweis, Nachhaltigkeitsangabe ohne Beleg. Citation: § 5 Abs. 1 UWG, Art. 6 und 7 Richtlinie 2005/29/EG, § 307 BGB.

## 110. `unilateral_code_of_conduct_deficit` — Einseitiger Verhaltenskodex mit fristloser Beendigungsfolge
Trigger: einseitig änderbarer Verhaltenskodex, jeder Verstoß berechtigt ohne Abmahnung oder Verhältnismäßigkeitsprüfung zur fristlosen Kündigung. Citation: § 307 Abs. 1 BGB, § 314 Abs. 1 BGB.

## 111. `energy_supply_terms_deficit` — Energieversorgung: Preis, Grundversorgung oder Sperre einseitig geregelt
Trigger: Messstellenentgelt außerhalb der gesetzlichen Preisobergrenzen, Sperre bleibt nach vollständigem Ausgleich bestehen, automatische Grundversorgung ohne Mitteilung, Grundpreis vor wirksamer Netzanmeldung, Bonusverfall bei Sonderkündigung. Citation: § 36 EnWG, § 38 EnWG, § 41 EnWG, § 30 MsbG, § 307 BGB.

## 112. `insurance_coverage_forfeiture` — Versicherungsschutz oder Leistung einseitig entzogen
Trigger: Leistungsfreiheit bei jeder Obliegenheitsverletzung unter Verzicht auf den Kausalitätsnachweis, Schutz erst nach Prämienerhalt, Anspruchsverlust nach verspäteter Schadenmeldung, rückwirkender Schutzverlust bei Gefahrerhöhung, Übertragungsausschluss ohne Prämienanteil, keine Erstattung bei Doppelversicherung, Verwertung anderer Sicherheiten vor der Leistung, keine Bindung an Auskünfte von Vermittlern, Rücktritt bei unrichtiger Anzeige unter Einbehalt der Jahresprämie, Wartezeit mit Rückwirkungsausschluss. Citation: §§ 6, 19, 21, 23, 26, 28, 30, 61, 78, 81, 82, 86 VVG, § 307 BGB.

## 113. `staffing_terms_deficit` — Arbeitnehmerüberlassung: Equal Pay, Arbeitsbedingungen und Erlaubnis abbedungen
Trigger: Equal Pay durch Haustarifvertrag des Verleihers ausgeschlossen, Einsatz über achtzehn Monate fortgesetzt, Bauhauptgewerbe ohne Tarifbindung, Überlassung durch Konzerngesellschaft ohne AÜG-Erlaubnis, unbeschränktes Austauschverlangen, Eingliederungszuschüsse auf das Entgelt angerechnet, Mehrarbeit und Feiertagsarbeit ohne Zuschlag, Unterkunft ohne Mietvertrag einbehalten, abgesagter Einsatz ohne Anrechnung ersparter Aufwendungen, Personalgestellung ohne Offenlegung als Überlassung, Schutzausrüstung auf den Leiharbeitnehmer abgewälzt, Verwaltungskostenanteil vom Entgelt abgezogen, Schulungskosten zurückgefordert, Scheinwerkvertrag mit Eingliederung in den Entleiherbetrieb, Sonderzahlungen nur für die Stammbelegschaft. Citation: §§ 1, 3, 8–13, 17 AÜG, § 611a BGB, § 307 BGB.

## 114. `medical_care_terms_deficit` — Behandlung und Pflege: Aufklärung, Dokumentation, Honorar und Heimvertrag einseitig
Trigger: Aufklärung nur per Broschüre, Dokumentation nur abgerechneter Maßnahmen, kostenpflichtige Akteneinsicht, pauschale Schweigepflichtentbindung, Honorar vor Behandlungsbeginn, Wahlleistungspauschale ohne Einzelleistung, Verweisung auf hinzugezogene Ärzte, Einwilligung nur per Formular, Ausschluss von Vertrauenspersonen, Ausfallhonorar ohne Schadensnachweis, Gutachterbindung der Gerichte, Heimvertrag mit zwei Wochen Kündigungsfrist, Teilnahmepflicht an Betreuungsangeboten, unverzinsliche Kaution von drei Monatsentgelten, einseitig änderbarer Leistungskatalog. Citation: §§ 630a–630g BGB, § 823 BGB, §§ 13, 16 WTG, § 307 BGB.

## 115. `bauspar_terms_deficit` — Bausparvertrag: Zuteilung, Zinsen, Kosten und Kündigung einseitig
Trigger: pauschaler Abschlag beim Tarifwechsel ohne Kosten nachweis, Zuteilung nach Ermessen der Bausparkasse, verzögerte unverzinsliche Abschlagszahlung, kurze Nachweisfrist mit Vertragsabrechnung, unverzinsliches Nebenkonto für Übersparbeträge, Kontoführungsentgelt ohne Geschäftsvorfall, Sparzins ohne Anpassung und ohne Lösungsrecht, Rückforderung aller Prämien, Kündigung bei Sparrückstand, Sondertilgung ausgeschlossen, Übertragung nur mit Zustimmung, Treuebonus erst bei Darlehensabnahme. Citation: §§ 488, 489, 307–309 BGB, Bausparkassengesetz.

## 116. `insolvency_plan_deficit` — Insolvenz- und Restrukturierungsplan: Forderungen, Sicherheiten und Planbindung einseitig
Trigger: Rangrücktritt ohne Besserungsschein, Zahlungsverbot ohne Gutachtenmaßstab, Verzicht auf Anfechtung nach §§ 129 ff. InsO, Abtretung von Anfechtungsansprüchen, Forderungsverzicht mit rückwirkender Steuerklausel, Besserungsschein nach eigener Einschätzung, Globalzession künftiger Forderungen, Verzicht auf Planunterlagen und Einsicht, Nachzahlung bei Planbestätigung, Sicherheitenfreigabe nach Ermessen des Schuldners, Verwertung nach Wahl des Gläubigers, Verzicht auf Aussonderung und Absonderung, Schiedsklausel für Planstreitigkeiten, fristlose Kreditkündigung ohne Heilungsfrist. Citation: §§ 39, 50, 51, 129, 133, 217, 223, 254 InsO, §§ 4 ff. StaRUG, § 307 BGB.

## 117. `construction_terms_deficit` — Bau- und Werkvertrag: Risiko, Verzug, Kündigung, Mängel und Abnahme einseitig verlagert
Trigger: Rückgriff in der Lieferkette ausgeschlossen, Verzicht auf § 648 BGB, einseitig verlängertes Zahlungsziel, unverzinste Vorauskasse, rückwirkender Skontoverlust, Eigentumsübergang an beigestellten Werkzeugen, Aufrechnung nur mit titulierter Forderung, Rügefrist von sieben Kalendertagen, Verzugsentschädigung als Obergrenze, Rückzahlung erst nach Weiterverkauf ohne Zinsen, Ersatzwohnung ohne Wahlrecht, fünfjähriger Instandhaltungsvertrag ohne Kündigung, Haftungsfreistellung für ausführende Gewerke, Erschließungskosten ohne Angemessenheitsnachweis. Citation: §§ 634a, 637, 640, 641, 648 BGB, § 309 Nr. 8 BGB, § 307 BGB.

## 118. `transaction_protection_deficit` — Unternehmenskauf: Vollzug, Kaufpreis und Rechtsbehelfe einseitig
Trigger: Kaufpreisverwahrung mit einseitiger Verlängerung, Vollzug unter Kartellfreigabe mit überlanger Frist, Kartellauflagen zulasten des Veräußerers, unwiderrufliche Übertragungsvollmacht über Vertragsende hinaus, grundloser Rücktrittsvorbehalt des Käufers, Aufrechnung nur mit unbestrittener Forderung. Citation: §§ 311b, 433, 444, 307 BGB, Art. 101 AEUV, § 41 GWB.

## 119. `corporate_governance_deficit` — Gesellschaftsvertrag: Bestellung, Vergütung und Abgeltung einseitig
Trigger: jederzeitiger Widerruf der Bestellung mit fristlosem Vertragsende und ohne Abfindung, Vorabvergütung vor Gewinnverteilung, Ausgleichsquittung für alle Ansprüche, rückwirkender Vertragsbeginn mit Kostentragung, Gesellschaftererklärungen nur über ein Portal. Citation: §§ 38, 46, 47, 53 GmbHG, § 611a BGB, § 738 BGB, § 307 BGB.

## 120. `software_license_terms_deficit` — Softwarelizenz und SaaS: Nutzung, Support, Änderungen und Rechtsbehelfe einseitig
Trigger: Residualklausel ohne Einschränkung, einseitig widerrufliche Meistbegünstigung, Benchmarkveröffentlichung mit Kundendaten, Nutzung nur für bezeichnete interne Verwendung, automatische Nachlizenzierung bei Nutzerüberschreitung, Beteiligung des Urhebers von höchstens fünf Prozent, Ausfuhr nur mit Anbietergenehmigung, automatisierte Entscheidung ohne menschliche Überprüfung, Support nur für die neueste Version, Nacherfüllung erst nach Vollzahlung, Bedingungen erst nach Vertragsschluss, Rückführung auf Mindestumfang ohne Entgeltanpassung, Wirksamkeit nur durch Einstellung ins Benachrichtigungsportal, Zurückbehaltung nur im selben Abrechnungszeitraum. Citation: §§ 305 Abs. 2, 307, 309 Nr. 8 BGB, §§ 31, 69d UrhG, Art. 5, 22 DSGVO.

## 121. `commercial_unilateral_privilege_deficit` — B2B-Klauseln: Annahme, Rücktritt, Leistungsbestimmung und Mahnung einseitig
Trigger: zwölfmonatige Bindung an das Angebot, Rücktritt ohne sachlichen Grund, Leistungsbestimmung nach Ermessen, Freigabefiktion für Bestellungen, unbestimmte Annahmefrist, Schadensersatz und Beendigung ohne Mahnung oder Fristsetzung. Citation: §§ 308 Nr. 1, 3, 4, 5, 309 Nr. 4 BGB, § 307 BGB.

## 122. `commercial_commission_and_agency_deficit` — Handelsvertreter und Kommission: Ausgleich, Provision und Risiko einseitig
Trigger: Ausgleich entfällt auch bei vertragswidriger Kündigungsveranlassung, Wettbewerbsverbot ohne Interessenkollision, Kommission nur auf schriftliche Weisung, Selbsteintritt mit Preisbestimmung nach Ermessen, Ausfallrisiko trotz positiver Bonitätsprüfung, Verzinsung der Auslagen ab Verauslagung. Citation: §§ 87, 87a, 89b, 383, 384, 400 HGB, § 307 BGB.

## 123. `leasing_risk_deficit` — Leasing: zufälliger Untergang und Restwertrisiko einseitig auf den Leasingnehmer
Trigger: Leasingnehmer trägt zufälligen Untergang, Beschädigung und Verlust und zahlt die Raten auch bei unverschuldeter Unbrauchbarkeit weiter. Citation: § 307 BGB, §§ 446, 535, 598 BGB.

## 124. `tenancy_use_restriction_deficit` — Wohnraumnutzung: Kurzzeitvermietung, Gewerbe und bauliche Änderungen einseitig
Trigger: Kurzzeitvermietung an Reisende ausgeschlossen, Gewerbenutzung nur mit schriftlicher Zustimmung, Werbeanlagen nur mit jederzeit widerruflicher Zustimmung, Ladeeinrichtung nur mit Zustimmung und Rückbaupflicht, Nutzung nur durch Mieter und Angehörige, Kündigung zur anderweitigen Verwertung mit zwei Wochen Frist ohne Härtefallprüfung. Citation: §§ 535, 553, 554, 573, 573c BGB, § 307 BGB.

## 125. `agb_control_evasion` — AGB-Kontrolle durch Abbedingung der §§ 305–309 BGB ausgehebelt
Trigger: Die Klausel erklärt die §§ 305 bis 309 BGB insgesamt für unanwendbar, schließt die Klauselverbote aus oder entzieht den AGB pauschal die Inhaltskontrolle. Citation: § 307 BGB, § 310 Abs. 1 BGB, § 305 BGB. Rechtsfolge: Die Abbedingung ist unwirksam; die zwingenden Wertungen des § 307 BGB und die engen Bereichsausnahmen des § 310 Abs. 1 BGB bleiben anwendbar.

## 126. `language_control_deficit` — Sprachklausel macht die deutsche Fassung einseitig unverbindlich
Trigger: Die deutsche Fassung dient nur Informationszwecken oder ist nicht verbindlich, die englische Fassung ist allein maßgeblich, oder eine Übersetzung ist ausdrücklich unverbindlich. Citation: § 305c Abs. 2 BGB, § 307 BGB, Art. 5 Abs. 1 GG, Art. 101 AEUV. Rechtsfolge: Die pauschale Entwertung der deutschen Fassung verletzt das Transparenzgebot und die Unklarheitenregel; beide Fassungen sind gleich verbindlich zu stellen.

## 127. `consumer_terms_transparency_deficit` — Verbraucherklausel: Zahlung, Vertragsschluss, Auslegung oder Nebenpflicht einseitig
Trigger: Lieferung nur nach vollständiger Vorauszahlung bei Ausschluss des Rechnungskaufs, SEPA-Einzug vor Fälligkeit ohne erbrachte Leistung, Vertragsschluss erst bei Auslieferung mit freiem Ablehnungsrecht, Rufnummernmitnahme unabhängig vom Erfolg entgeltpflichtig, Nachforderung nach Zwölfmonatsabrechnung, Beratung nur bei Abnahme mehrerer Servicepakete, Auslegung im Zweifel zulasten des Verbrauchers, Haftungsausschluss für den Abschlussvertreter, Bewertungsverbot mit Sanktion, Garantieverlust bei nicht freigegebenen Bauteilen. Citation: § 307 BGB, § 309 Nr. 11 BGB, § 312j BGB, § 305c Abs. 2 BGB, § 433 BGB, § 355 BGB. Rechtsfolge: Die einseitige Verlagerung ist unwirksam; Zahlung, Vertragsschluss, Auslegung und Nebenpflichten müssen gesetzmäßig und vorhersehbar bleiben.

## 128. `credit_deterioration_short_notice` — Darlehen: vierwöchige Kündigung bei bloß ungünstiger Bewertung
Trigger: Die Bank, der Darlehensgeber oder Kreditgeber kündigt mit einer Frist von vier Wochen, weil die von ihr vorgenommene Bewertung der weiteren Vermögensverhältnisse ungünstig ausfällt. Citation: § 490 Abs. 2 S. 2 BGB, § 307 Abs. 1 S. 1 BGB. Positivkontrolle: `lsd-032`. Negativkontrollen: die gesetzliche Kündigung bei wesentlicher Verschlechterung mit drei Monaten Frist und ein vierwöchiges Kündigungsrecht des Darlehensnehmers bleiben still. Rechtsfolge: Die Verkürzung der gesetzlichen Drei-Monats-Frist und die Absenkung des Tatbestands auf eine bloße Bewertung benachteiligen den Darlehensnehmer unangemessen.

---

## Mehrsatz-Klauseln (Tier 13)

Klauseln wie "Nach Ablauf dieser Frist ist eine Schadenmeldung ausgeschlossen; Ansprüche erlöschen ohne Prüfung" tragen Tatbestand und Rechtsfolge in zwei Sätzen. Für die betroffenen Familien (u. a. `employment_unwaivable_right`, `penalty`, `insurance_coverage_forfeiture`, `staffing_terms_deficit`, `transaction_protection_deficit`) wertet die Engine deshalb ein begrenztes Absatzfenster von höchstens drei Sätzen aus. Eine Leerzeile beendet das Fenster grundsätzlich; nur bei nummerierten Unterabsätzen und einem bereits im laufenden Fenster vorhandenen Straftatbestand (`penalty`) wird der nächste nummerierte Absatz einbezogen, damit amtliche Nummerierung die Klausel nicht zerreißt. Die Ergänzungsmuster stehen in `src/rules_tier13.js`; jedes Muster verlangt weiterhin einen konkreten Trigger und eine konkrete Rechtsfolge und ist nicht auf ein einzelnes Vertragswerk zugeschnitten.

---

## 5-Achsen-Rechtskontext (Tier 14 / Workstream C)

Jede Klausel wird mit einem expliziten Rechtskontext ausgewertet. Die Achsen sind keine UI-Präferenzen, sondern normative Einordnungen:

| Achse | Werte | Rechtsgrundlage |
|---|---|---|
| `regime` | `b2b`, `b2c`, `employment`, `public` | § 13, § 14, § 310 Abs. 1 BGB; §§ 611a, 622 BGB; Vergaberecht |
| `agbStatus` | `agb`, `individual` | §§ 305 Abs. 1, 305b BGB; Individualabreden unterliegen nicht §§ 308–309 BGB |
| `contractType` | `general`, `saas`, `it_project_werk`, `consulting_dienst`, `purchase_kauf`, `commercial_lease`, `employment`, `ma_spa`, `dpa_avv`, `nda` | Vertragstypus und einschlägige Sondernormen (u. a. §§ 535, 611, 631, 650 BGB; Art. 28 DSGVO; EU Data Act) |
| `partyRole` | `customer`, `vendor`, `neutral_dd` | Perspektive des Verwenders/der geprüften Partei; § 306 Abs. 2 BGB, UKlaG/UWG |
| `jurisdiction` | `DE`, `AT`, `CH`, `EN` | § 38 ZPO; Art. 6 Rom I-VO; jeweilige Rechtsordnung |

**Berechnung.** `inferDocumentContextDetailed()` liest die Achsen aus dem Dokument (Verbraucher-/Arbeitnehmer-/Vergabehinweise, positive B2B-Hinweise wie Unternehmer, GmbH, gewerbliche Zwecke, Individualabrede, Vertragstyp, Rechtswahl) und protokolliert je Achse, ob ein positiver Dokumenthinweis (`high`) oder nur der konservative Default (`default`) vorliegt. `contextForClause()` verfeinert sie je Klausel nur bei einem eindeutigen lokalen Hinweis; die Dokumentachse bleibt sonst erhalten. Explizite Werte aus CLI, REST, MCP, Profil oder Studio überschreiben die Inferenz und gelten als `explicit`. Ungültige Achsenwerte führen zu einem Fehler statt zu einem stillen Fallback.

**Autorität der Inferenz.** Eine hohe Inferenz ist rechtlich verbindlich, nicht bloß Information: Ein Dokument, das sich selbst als B2B-Vertrag ausweist (z. B. „die Muster GmbH als Anbieter und die Beispiel AG als Kunde“), wird ohne CLI-Flag nach § 310 Abs. 1 BGB behandelt. Der stille B2B-Default ohne positiven Hinweis bleibt dagegen unverbindlich; ein Verbrauchervertrag, der das Wort „Verbraucher“ nicht nennt, wird dadurch nicht stillschweigend als B2B eingeordnet. Diese Trennung verhindert sowohl Consumer-Alarme bei echten B2B-SaaS-Verträgen als auch die Umqualifizierung von Verbrauchern durch den Default.

**Regel-Gating.** Regeln können Kontexte verlangen oder ausschließen, z. B. `context: { agbStatus: ["agb"] }`. Der Treffer wird dann nur in passenden Klauseln erzeugt; `contextSeverity()` darf die Schwere innerhalb eines passenden Kontexts anpassen. Jeder Befund und das Gesamtergebnis tragen den tatsächlich verwendeten Kontext.

**Ausgewertete Familien.**
- `auto_renewal`: Ist B2B ausdrücklich gesetzt oder im Dokument positiv indiziert (Unternehmer, GmbH/AG, gewerblicher Zweck), bleibt eine zwölfmonatige Verlängerung mit höchstens dreimonatiger Kündigungsfrist als **niedrig/informational** sichtbar (§ 310 Abs. 1, § 307 Abs. 1 BGB); § 309 Nr. 9 lit. b BGB ist nicht unmittelbar anwendbar. Im B2C-Verkehr bleibt die Verlängerung **hoch**. Individualabreden werden nicht an der AGB-Kontrolle gemessen und lösen den Treffer nicht aus (§ 305b BGB). Der bloße Default ohne positiven Hinweis ändert die Schwere nicht.
- `jurisdiction`: Ist B2B ausdrücklich gesetzt oder positiv indiziert, ist ein ausschließlicher Gerichtsstand am Sitz des Verwenders unter Kaufleuten nach § 38 Abs. 1 ZPO wirksam und wird als **niedrig/commercial risk** eingeordnet; gegenüber Verbrauchern bleibt er **hoch**. Die Erklärung wechselt bei `partyRole: "vendor"` auf das Unwirksamkeits-, § 306 Abs. 2 BGB- und UKlaG/UWG-Risiko des Verwenders.

**Negativkontrolle Freistellung.** `unilateral_convenience_termination` schweigt bei einer bezahlten Freistellung von der Arbeitspflicht („Der Arbeitgeber kann den Arbeitnehmer unter Fortzahlung der Bezüge jederzeit … von der Arbeitspflicht entbinden“). Das ist kein Kündigungsrecht, sondern die Aufrechterhaltung des Arbeitsverhältnisses; maßgeblich sind § 106 GewO und § 611a BGB. Die Entscheidung ist als Negativkontrolle in `test/context_axes.test.js` und im Katalog-Scope dokumentiert.

**Policy-Profile.** `b2b_saas`, `freelance_consulting` und `procurement_strict` liefern jetzt Default-Achsen und echte Detektor-Gewichtsmultiplikatoren; das Standardprofil bleibt unverändert bei den gemessenen globalen Gewichten.

---

## Produktions-Parsing und Worker-Threads (Tier 15 / Workstream D)

**PDF.** `src/pdfextract.js` nutzt primär das gepinnte `pdfjs-dist@4.10.38` über den isolierten Helfer `src/pdfjs_extract.mjs`. Der Helfer dekodiert `/ToUnicode`-CMaps, Objektstreams und die `/Pages`-Baumreihenfolge und rekonstruiert Zeilen aus den x/y-Koordinaten; visuelle Spalten- und Tabellenabstände werden zu Tabulatoren, normale Kerning-Abstände zu Leerzeichen. Der bisherige Stream-Parser bleibt nur als Fallback für absichtlich malformed synthetische PDFs. Ist eine Seite bildgebend oder der Text unbrauchbar (mehr als 2 % Ersatz-/Steuerzeichen), routet `src/ocr.js` das PDF an einen optionalen lokalen OCR-Sidecar, wenn `CLAUSELENS_OCR_URL` gesetzt ist (Tesseract 5 `deu+eng` oder PaddleOCR). Ohne Sidecar bleibt die explizite Diagnose „OCR erforderlich“ erhalten; es wird kein Cloud-Dienst aufgerufen.

**DOCX.** `src/docxextract.js` erhält die Tabellenstruktur (`</w:tc>` → Tabulator, `</w:tr>` → Zeilenumbruch), entfernt Feldbefehle (`<w:instrText>`) und weggezogenen Track-Change-Text (`<w:moveFrom>`), rekonstruiert Listen aus `word/numbering.xml` und liest `word/comments.xml` als strukturierte Anmerkungen. Kommentare werden **nicht** in den Vertragstext aufgenommen: Randbemerkungen der Gegenseite sind Metadaten, keine Klauseln, und dürfen keinen Treffer erzeugen. Fußnoten, Endnoten, Kopf- und Fußzeilen bleiben Bestandteil des Texts.

**Worker-Threads.** `src/server.js` führt `analyzeContract()` über `src/analysis_pool.js` in einem kleinen `worker_threads`-Pool aus (Standard zwei, `CLAUSELENS_ANALYSIS_WORKERS` begrenzt auf vier). Damit blockiert die synchrone Regex-Engine bei einer 100-Seiten-SPA nicht mehr den HTTP-Event-Loop; `/api/v1/analyze`, `/compare` und `/batch` bleiben API-kompatibel. `server.close()` beendet die Worker. Für Umgebungen ohne Worker existiert der explizite Schalter `CLAUSELENS_SYNC_ANALYZE=1`.

**Grenzen.** Die OCR-Route ist ein lokaler Sidecar, kein gebündelter nativer Dienst; ohne konfigurierten Sidecar werden Scans weiterhin klar als nicht analysierbar gemeldet. Die Blind-AGB-Suite bleibt bei den 25 vorab gelabelten echten Verträgen; die 26 öffentlichen Bonterms-Verträge sind ein separater, nicht blinder Korpus und werden nicht nachträglich in die blinde Suite gemischt.

---

## Scoring-Logik

```
riskScore = min(100, Σ weight(severity))      hoch=15 · mittel=7 · niedrig=2
riskLevel = [70..100]→hoch · [35..69]→mittel · [0..34]→niedrig
```

---

## Herkunft und Prüfbarkeit der Muster

Die Detektoren sollen Rechtssubstanz abbilden, nicht die Formulierungen der
Bewertungskorpora. Zwei Instrumente belegen das und sind Teil der Testsuite:

- **Herkunfts-Audit** — `node tools/audit_provenance.mjs` extrahiert aus jeder
  Regex und jedem Severity-Guard die literalen Wortfolgen und sucht sie in den
  unabhängigen Korpora (Vertragskorpus, Holdout, Blind-AGB). Zusätzlich wird auf
  Benchmark-IDs, Korpuspfade, Dateinamen und Firmennamen geprüft. Ergebnis:
  **0 Verstöße** (`docs/AUDIT_PROVENANCE.md`).
- **Vertragskorpus** — `node "benchmark/contract_corpus/runner.mjs"` prüft
  Dokumentverhalten: jede Falle trifft typ-exakt, jede rechtmäßige Klausel bleibt
  still, keine Duplikate; die zwölf Mehrfachbefunde sind normbegründet
  (`docs/DOUBLE_FINDINGS.md`).

Jeder neue oder erweiterte Detektor braucht drei Belege: ein Positivbeispiel, ein
rechtmäßiges Negativbeispiel und einen grenzwertigen Near-Miss, der still bleibt.
Die Near-Miss-Suite liegt in `test/fresh_corpus_detectors.test.js`.
