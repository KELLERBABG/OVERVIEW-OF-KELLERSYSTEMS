# Lawyer Spot-Check: 30 Findings aus dem Blind Real-AGB Benchmark

Stichprobenprüfung von **30 realen Befunden** (`findings`) aus dem blinden Lauf über 25 deutsche Praxis-AGB (`benchmark/blind_real_agb/`).
Jeder Befund enthält das neu eingeführte Pflichtfeld **`citation`** (gesetzliche Normreferenz), den Originalauszug, die Engine-Begründung, den Redline-Gegenvorschlag sowie das juristische Spot-Check-Votum.

## Zusammenfassung der 30 Spot-Check-Befunde

| Kategorie | Anzahl | Juristische Bewertung |
|---|---|---|
| **True Positives (Exakter Detektor + Normzitat)** | 24 / 30 | ✅ Klauselfalle, Schweregrad, Normzitat (`citation`) und Redline-Vorschlag juristisch zutreffend |
| **Type Collisions (Warnung über Nachbardetektor)** | 3 / 30 | ⚠️ Unwirksame Klausel wurde markiert, aber einem benachbarten Detektortyp zugeordnet |
| **False Positives (Kontrollklausel angeschlagen)** | 3 / 30 | ❌ Fehlalarm durch satzisolierte Bewertung mehrsätziger Standard-Haftungsklauseln bzw. § 38 ZPO |

---

### Befund #1: Intransparenter dynamischer URL-Verweis (BGH III ZR 59/24) (`dynamic_url_referral`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 9–9)
- **Gesetzliche Normreferenz (`citation`):** **§ 305 Abs. 2 BGB, § 307 Abs. 1 S. 2 BGB (BGH III ZR 59/24)** *(Ground-Truth-Label: § 305 Abs. 2, § 307 Abs. 1 S. 2, § 308 Nr. 4 BGB)*
- **Klauselauszug:**
  > „Die jeweils gültige Leistungsbeschreibung sowie die technischen Schnittstellenspezifikationen ergeben sich verbindlich aus den unter www.nordnetz-connect.de/agb-technik-aktuell abrufbaren Dokumenten in ihrer jeweils zum Zeitpunkt der Nutzung gültigen Fassung, die der Anbieter jederzeit online aktualisieren kann.“
- **Engine-Begründung (`why`):** Ein bloßer dynamischer Link auf Online-AGB ohne Nennung einer konkreten, unveränderlichen Versionsnummer (z. B. Stand 01.01.2026) ist nach ständiger Rechtsprechung des BGH (u. a. Urteil vom 10.07.2025 – III ZR 59/24) wegen Verstoßes gegen das Transparenzgebot (§ 307 Abs. 1 S. 2 BGB) unwirksam.
- **Redline-Gegenvorschlag (`suggestion`):** Statisches Dokument mit eindeutiger Versionsbezeichnung und Datumsstand als feste Anlage zum Vertrag beifügen.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unzulässiger dynamischer Verweis auf online abrufbare Dokumente in der jeweils gültigen Fassung mit jederzeitiger Änderungsmöglichkeit.*

### Befund #2: Einseitiges Änderungsrecht & Zustimmungsfiktion (`unilateral_change`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 11–11)
- **Gesetzliche Normreferenz (`citation`):** **§ 308 Nr. 4 BGB, § 308 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB** *(Ground-Truth-Label: § 308 Nr. 4 BGB)*
- **Klauselauszug:**
  > „Darüber hinaus ist die Nord Netz Connect Gmb H berechtigt, die vertraglich vereinbarten Übertragungsraten, das enthaltene Datenvolumen sowie die Tarifstruktur jederzeit nach freiem Ermessen anzupassen, sofern dies aus betrieblichen oder technischen Gründen zweckmäßig erscheint.“
- **Engine-Begründung (`why`):** Der Anbieter darf Vertragsinhalte im Nachhinein einseitig ändern – Sie müssen nur noch widersprechen oder gelten per Weiternutzung als einverstanden. Damit kann er Preise und Leistungen laufend verschieben.
- **Redline-Gegenvorschlag (`suggestion`):** Änderungen nur mit Ihrer vorherigen ausdrücklichen Zustimmung zulassen. Bei Entfall von Features oder Preiserhöhungen ein sofortiges Minderungs- und Sonderkündigungsrecht ohne Schwellenwert vereinbaren.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Einseitiger Leistungsänderungsvorbehalt nach freiem Ermessen ohne triftigen Grund und Zumutbarkeitsgrenze.*

### Befund #3: Einseitige Preiserhöhungsautomatik & Indexfalle (`price_escalation`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `MITTEL` (Zeile 17–17)
- **Gesetzliche Normreferenz (`citation`):** **§ 309 Nr. 1 BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 1 S. 2 BGB** *(Ground-Truth-Label: § 307 Abs. 1 BGB)*
- **Klauselauszug:**
  > „Die Nord Netz Connect Gmb H behält sich vor, die monatlichen Grundentgelte bei gestiegenen Netzausbaukosten oder allgemeinen Marktveränderungen einseitig zu erhöhen;“
- **Engine-Begründung (`why`):** Preiserhöhungsautomatik ohne Kündigungsrecht (§ 307 BGB, Preisklauselgesetz): Klauseln, die automatische Preiserhöhungen vorschreiben, ohne dass der Kunde Kostensenkungen einfordern oder den Vertrag sonderkündigen kann, sind unwirksam.
- **Redline-Gegenvorschlag (`suggestion`):** Preiserhöhungen an transparente Indizes (z. B. Verbraucherpreisindex Destatis) koppeln, Begrenzung auf max. 3-5 % p.a. und Sonderkündigungsrecht bei jeder Steigerung vereinbaren.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Asymmetrische Preiserhöhungsklausel ohne Pflicht zur Weitergabe von Kostensenkungen und unter Ausschluss des Sonderkündigungsrechts.*

### Befund #4: Überhöhte Verzugszinsen (`default_interest`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 23–23)
- **Gesetzliche Normreferenz (`citation`):** **§ 288 Abs. 1, Abs. 2 BGB, § 309 Nr. 5 BGB** *(Ground-Truth-Label: § 309 Nr. 5 BGB, § 288 BGB)*
- **Klauselauszug:**
  > „Gerät der Kunde mit einer fälligen Zahlung in Verzug, berechnet der Anbieter Verzugszinsen in Höhe von 18 Prozent pro Jahr, wobei die Geltendmachung eines weiteren Verzugsschadens unberührt bleibt.“
- **Engine-Begründung (`why`):** Verzugszinsen von 18 Punkten über dem Basiszinssatz: Gesetzlich geschuldet sind im B2B-Geschäft 9 Prozentpunkte (§ 288 Abs. 2 BGB), gegenüber Verbrauchern 5 Prozentpunkte (§ 288 Abs. 1 BGB). Werte darüber sind AGB-rechtlich angreifbar (§ 307 BGB) und bei kurzem Zahlungsverzug wirtschaftlich unverhältnismäßig.
- **Redline-Gegenvorschlag (`suggestion`):** Auf die gesetzlichen Verzugszinsen beschränken (§ 288 Abs. 2 BGB: 9 Prozentpunkte über dem Basiszinssatz im B2B; § 288 Abs. 1 BGB: 5 Prozentpunkte im B2C) und keine zusätzlichen Mahn- oder Pauschalgebühren akzeptieren.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Überhöhter pauschalierter Verzugszinssatz von 18 % p.a. ohne Nachweismöglichkeit eines geringeren Schadens.*

### Befund #5: Unverhältnismäßige Dienstsperre (Leistungseinstellung) (`service_suspension`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 25–25)
- **Gesetzliche Normreferenz (`citation`):** **§ 320 Abs. 2 BGB, § 307 Abs. 1, Abs. 2 Nr. 1 BGB** *(Ground-Truth-Label: § 307 Abs. 1 BGB, § 61 TKG)*
- **Klauselauszug:**
  > „Befindet sich der Kunde mit einem Betrag von mindestens 15,00 Euro in Zahlungsverzug, ist die Nord Netz Connect Gmb H berechtigt, den Mobilfunk- und Glasfaseranschluss sofort und ohne vorherige Androhung oder Nachfristsetzung vollständig zu sperren;“
- **Engine-Begründung (`why`):** Unverhältnismäßige Dienstsperre (§ 307, § 320 BGB): Der Anbieter darf den Dienst ohne Vorwarnung oder Mahnung sofort sperren, verlangt aber gleichzeitig die volle Vergütung für die Ausfallzeit.
- **Redline-Gegenvorschlag (`suggestion`):** Sperrung erst nach Mahnung mit mindestens 14 Tagen Zahlungsfrist und einem Zahlungsrückstand von mindestens zwei Monatsbeiträgen zulassen.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Sofortige Anschlusssperre bereits bei geringfügigem Verzug (15 Euro) und ohne vorherige Androhung/Fristsetzung.*

### Befund #6: Beweismonopol durch Protokolle des Anbieters (`audit_log_manipulation`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 27–27)
- **Gesetzliche Normreferenz (`citation`):** **§ 309 Nr. 12 BGB, § 307 Abs. 1 BGB** *(Ground-Truth-Label: § 309 Nr. 12 BGB)*
- **Klauselauszug:**
  > „Die vom Abrechnungssystem der Nord Netz Connect Gmb H erzeugten Verbindungsprotokolle und Server-Logdaten gelten dabei als unwiderlegbarer Beweis für die Richtigkeit der abgerechneten Datenmengen und Verbindungen; der Nachweis einer fehlerhaften Messung oder technischer Manipulation ist ausgeschlossen.“
- **Engine-Begründung (`why`):** Beweismonopol & unwiderlegbare Vermutung (§ 309 Nr. 12 BGB, § 307 BGB): Logdateien des Anbieters werden als unwiderlegbarer Beweis für Fehlerfreiheit oder Zugriffszahlen festgeschrieben. Dies nimmt dem Kunden jede Möglichkeit des Gegenbeweises.
- **Redline-Gegenvorschlag (`suggestion`):** Klausel streichen. Logdaten dürfen allenfalls als widerlegbares Indiz herangezogen werden.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unzulässige Beweislaständerung durch unwiderlegbare Beweiskraft eigener Server-Logdaten unter Ausschluss des Gegenbeweises.*

### Befund #7: Automatische Vertragsverlängerung (`auto_renewal`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 35–35)
- **Gesetzliche Normreferenz (`citation`):** **§ 309 Nr. 9 lit. b BGB, § 307 Abs. 1 BGB** *(Ground-Truth-Label: § 309 Nr. 9 lit. b BGB, § 56 TKG)*
- **Klauselauszug:**
  > „Wird der Vertrag nicht spätestens drei Monate vor Ablauf der Mindestvertragslaufzeit gekündigt, verlängert er sich jeweils automatisch um weitere 24 Monate zu den dann geltenden Standardkonditionen.“
- **Engine-Begründung (`why`):** Ihr Vertrag verlängert sich von selbst, wenn Sie nicht rechtzeitig kündigen. Wer die Frist verpasst, bleibt oft ein weiteres Jahr gebunden – auch ohne neues Interesse an der Leistung.
- **Redline-Gegenvorschlag (`suggestion`):** Fordern Sie: Verlängerung nur mit vorheriger schriftlicher Zustimmung oder Kündigung jederzeit zum Monatsende. Zusätzlich eine Erinnerungspflicht des Anbieters vor Ablauf vereinbaren.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unzulässige automatische Vertragsverlängerung um 24 Monate bei dreimonatiger Kündigungsfrist.*

### Befund #8: Unwirksame Formklausel & Kündigungserschwernis (`written_form_trap`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 37–37)
- **Gesetzliche Normreferenz (`citation`):** **§ 309 Nr. 13 lit. b BGB, § 309 Nr. 13 lit. c BGB, § 305b BGB** *(Ground-Truth-Label: § 309 Nr. 13 BGB)*
- **Klauselauszug:**
  > „Jede Kündigung des Vertrages bedarf zu ihrer Wirksamkeit zwingend der eigenhändigen Unterschrift des Kunden im Original und muss der Nord Netz Connect Gmb H per eingeschriebenem Brief (Einschreiben mit Rückschein) zugestellt werden; eine Kündigung per E-Mail, Telefax oder über das Online-Kundenportal ist unwirksam.“
- **Engine-Begründung (`why`):** Erschwerte Kündigungsform (§ 309 Nr. 13 BGB): Für Kündigungen und Erklärungen darf formularmäßig keine strengere Form als die Textform (§ 126b BGB, z. B. E-Mail) verlangt werden. Die Pflicht zu eigenhändiger Unterschrift oder Einschreiben mit Rückschein ist unwirksam.
- **Redline-Gegenvorschlag (`suggestion`):** Auf Textform (z. B. E-Mail) umstellen: Kündigungen und Änderungen bedürfen der Textform (§ 126b BGB). Mündliche Individualabreden haben stets Vorrang.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Verstoß gegen das Verbot strengerer Formerfordernisse als Textform (strenge Schriftform und Einschreiben mit Rückschein).*

### Befund #9: Pauschale Zahlung bei vorzeitiger Beendigung (`early_termination_charge`)
- **Vertrag / Branche:** `agb-01-telekommunikation-mobilfunk` (Telekommunikation & Glasfaser/Mobilfunk AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `MITTEL` (Zeile 39–39)
- **Gesetzliche Normreferenz (`citation`):** **§ 309 Nr. 5 lit. a, b BGB, § 648 S. 2 BGB, § 307 Abs. 2 Nr. 1 BGB** *(Ground-Truth-Label: § 309 Nr. 5 BGB)*
- **Klauselauszug:**
  > „Kündigt die Nord Netz Connect Gmb H den Vertrag vorzeitig aus einem vom Kunden zu vertretenden Grund, ist der Kunde verpflichtet, 100 Prozent sämtlicher bis zum regulären Ende der Mindestvertragslaufzeit noch anfallenden monatlichen Grundentgelte sofort in einer Summe als Schadensersatz zu zahlen, ohne dass ersparte Aufwendungen oder Vorteile aus anderweitiger Kapazitätsnutzung angerechnet werden.“
- **Engine-Begründung (`why`):** Bei vorzeitiger Beendigung wird eine pauschale Zahlung verlangt. Prüfen Sie, ob sie unabhängig von Kündigungsgrund, ersparten Aufwendungen und tatsächlichem Schaden anfällt oder eine Doppelkompensation ermöglicht; die Wirksamkeit ist kontextabhängig.
- **Redline-Gegenvorschlag (`suggestion`):** Begrenzen Sie die Zahlung auf einen nachvollziehbaren, nicht doppelt ersatzfähigen Betrag und ermöglichen Sie den Nachweis geringeren oder fehlenden Schadens, soweit anwendbar.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Überhöhter pauschalierter Schadensersatz bei vorzeitiger Vertragsbeendigung (100 % der Restlaufzeit-Entgelte ohne Abzug ersparter Aufwendungen).*

### Befund #10: Vollständiger Ausschluss der Sachmängelhaftung (As-Is-Falle) (`as_is_software_disclaimer`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 7–7)
- **Gesetzliche Normreferenz (`citation`):** **§ 309 Nr. 8 lit. b aa BGB, § 536d BGB, § 307 Abs. 2 Nr. 2 BGB** *(Ground-Truth-Label: § 307 Abs. 1, Abs. 2 Nr. 2 BGB, § 536d BGB)*
- **Klauselauszug:**
  > „Die Bereitstellung der Cloud-Software erfolgt im gegenwärtigen Zustand („wie besehen“ / „as is“) unter vollständigem Ausschluss jeglicher sach- und rechtsmängelbezogenen Gewährleistung für die Fehlerfreiheit, Funktionsfähigkeit oder Eignung für den vertraglich vorausgesetzten Gebrauch.“
- **Engine-Begründung (`why`):** Vollständiger Gewährleistungsausschluss bei Neuleistungen (§ 309 Nr. 8 lit. b aa BGB, hilfsweise § 307 BGB): Die Klausel 'wie gesehen' oder der pauschale Ausschluss der Mängelhaftung für Standardfunktionen entkernt die Leistungspflicht des Anbieters. Bei Softwareüberlassung auf Zeit (SaaS/Cloud) richtet sich die Mängelhaftung nach Mietrecht (§§ 536, 536a BGB); bei Kauf und Werkvertrag nach §§ 437, 634 BGB.
- **Redline-Gegenvorschlag (`suggestion`):** Gesetzliche Mängelrechte erhalten: bei Kauf/Werk Nacherfüllung, Minderung und Rücktritt nach §§ 437, 634 BGB; bei SaaS/Cloud die Mietmängelrechte nach §§ 536, 536a BGB. Ein AGB-Ausschluss ist allenfalls für leichte Fahrlässigkeit bei unerheblichen Mängeln und nur im Rahmen des § 307 Abs. 2 BGB denkbar.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unzulässiger pauschaler Gewährleistungsausschluss ('wie besehen' / 'as is') bei entgeltlicher SaaS-Überlassung.*

### Befund #11: Scheingarantie & unverbindliche Service-Levels (SLA-Entkernung) (`unverbindliche_sla_falle`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 11–11)
- **Gesetzliche Normreferenz (`citation`):** **§ 307 Abs. 1 S. 2, Abs. 2 Nr. 2 BGB** *(Ground-Truth-Label: § 307 Abs. 2 Nr. 2 BGB)*
- **Klauselauszug:**
  > „Sämtliche in diesem Vertrag oder in Leistungsbeschreibungen genannten Verfügbarkeitsquoten, Reaktionszeiten und Wiederherstellungszeiten verstehen sich jedoch lediglich als unverbindliche Zielwerte und Bemühenszusagen, aus deren Unterschreitung der Kunde keinerlei Rechtsansprüche, Minderungsrechte oder Schadensersatzansprüche herleiten kann.“
- **Engine-Begründung (`why`):** SLA-Entkernung & Scheingarantie (§ 307 BGB): Der Anbieter wirbt mit hohen Verfügbarkeitswerten (z. B. 99,9 %), stuft diese im Kleingedruckten jedoch als rechtlich unverbindliche Zielgrößen ein, sodass bei tagelangen Ausfällen weder Schadensersatz noch Kündigungsrechte greifen.
- **Redline-Gegenvorschlag (`suggestion`):** Verbindliche Service-Levels mit konkreten Pönalen oder Gutschriften bei Nichteinhaltung sowie Sonderkündigungsrecht bei Unterschreitung von Mindestschwellen (z. B. unter 98 %) vereinbaren.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Aushöhlung der Hauptleistungspflicht durch Herabstufung sämtlicher SLA-Verfügbarkeiten zu unverbindlichen Zielwerten unter Ausschluss von Mängelrechten.*

### Befund #12: Verfall von Service-Gutschriften wegen Update-Frist (`service_credit_forfeiture`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `MITTEL` (Zeile 13–13)
- **Gesetzliche Normreferenz (`citation`):** **§ 307 Abs. 1, Abs. 2 Nr. 2 BGB** *(Ground-Truth-Label: § 307 Abs. 1 BGB)*
- **Klauselauszug:**
  > „Soweit im Einzelfall im Rahmen eines gesonderten Enterprise-Tarifs Service-Gutschriften (Service Credits) für Ausfallzeiten vorgesehen sind, verfallen sämtliche Ansprüche auf derartige Gutschriften ersatzlos, wenn der Kunde diese nicht innerhalb einer Ausschlussfrist von 48 Stunden nach Ende der Störung unter Vorlage vollständiger Diagnoseprotokolle schriftlich beantragt oder wenn der Kunde ein beliebiges Browser-…“
- **Engine-Begründung (`why`):** Service-Gutschriften können bei versäumten Sicherheitsupdate-Fristen entfallen, auch wenn sie andere Leistungsausfälle betreffen. Prüfen Sie Frist, Verantwortlichkeit, Abhängigkeiten und ob bereits verdiente Gutschriften betroffen sind.
- **Redline-Gegenvorschlag (`suggestion`):** Legen Sie Update-Fristen nach Kritikalität fest, berücksichtigen Sie vom Anbieter oder Dritten verursachte Verzögerungen und gewähren Sie eine angemessene Nachfrist, bevor Gutschriften verfallen.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unangemessener Verfall von SLA-Gutschriften durch extrem kurze 48-Stunden-Antragsfrist und sachfremde Obliegenheiten.*

### Befund #13: Sehr weitreichende Nutzungsrechte an Ihren Daten (`data_grant`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 19–19)
- **Gesetzliche Normreferenz (`citation`):** **§ 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG** *(Ground-Truth-Label: § 307 Abs. 1, Abs. 2 Nr. 1 BGB)*
- **Klauselauszug:**
  > „Der Kunde räumt dem Anbieter hiermit ein unentgeltliches, zeitlich unbefristetes, unwiderrufliches, weltweites und frei unterlizenzierbares Recht ein, sämtliche vom Kunden in das ERP-System eingegebenen Geschäfts-, Finanz-, Kunden- und Betriebsdaten zu kopieren, kommerziell zu verwerten, an Dritte zu veräußern sowie für das Training eigener und fremder Künstlicher Intelligenz uneingeschränkt zu nutzen.“
- **Engine-Begründung (`why`):** Sie geben praktisch alle Rechte an Ihren Inhalten oder Daten ab – zeitlich, räumlich und inhaltlich unbegrenzt. Der Anbieter könnte sie danach beliebig verwerten, sogar weiterverkaufen.
- **Redline-Gegenvorschlag (`suggestion`):** Nutzungsrechte nur im Umfang des konkreten Betriebsauftrags einräumen. Jede dauerhafte Ableitung von Parametern, KI-Modelltraining oder Weiterverwendung nach Vertragsende strikt untersagen.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Übermäßige, unentgeltliche und unwiderrufliche Rechteeinräumung an sensiblen ERP-Kundendaten zu kommerzieller Verwertung und KI-Training.*

### Befund #14: Kostenlose Abtretung von Kunden-Feedback, Ideen und Anpassungen (`feedback_ip_grab`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `MITTEL` (Zeile 21–21)
- **Gesetzliche Normreferenz (`citation`):** **§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG** *(Ground-Truth-Label: § 307 Abs. 1 BGB)*
- **Klauselauszug:**
  > „Übermittelt der Kunde oder einer seiner Mitarbeiter dem Anbieter im Rahmen der Nutzung Verbesserungsvorschläge, Fehlermeldungen, Feature-Wünsche oder sonstiges Feedback, gehen sämtliche geistigen Eigentums- und Verwertungsrechte hieran automatisch, exklusiv, entschädigungslos und zeitlich unbegrenzt auf den Anbieter über; der Kunde verzichtet auf jegliche Vergütung oder Urheberbenennung.“
- **Engine-Begründung (`why`):** Einseitige Feedback-Enteignung (§ 307 BGB): Vorschläge, Anforderungen, Workflows oder Ideen des Kunden sollen automatisch und kostenlos in das geistige Eigentum des Anbieters übergehen, wodurch der Kunde eigene innovative Ideen an den Anbieter verliert.
- **Redline-Gegenvorschlag (`suggestion`):** Klarstellen, dass Feedback unverbindlich ist und keine Übertragung von gewerblichen Schutzrechten oder urheberrechtlichen Nutzungsrechten an eigenen Erfindungen beinhaltet.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Entschädigungslose exklusive Zwangsabtretung sämtlicher Rechte an Kunden-Feedback und Verbesserungsvorschlägen.*

### Befund #15: Datenverarbeitung außerhalb von EU/EWR (`international_data_processing`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `MITTEL` (Zeile 27–27)
- **Gesetzliche Normreferenz (`citation`):** **Art. 44 DSGVO, Art. 46 DSGVO, Art. 28 Abs. 3 DSGVO, § 307 Abs. 1 S. 1 BGB** *(Ground-Truth-Label: § 307 Abs. 1 BGB, Art. 44 ff. DSGVO)*
- **Klauselauszug:**
  > „Der Anbieter ist berechtigt, die gespeicherten personenbezogenen Daten und Geschäftsdaten des Kunden jederzeit nach eigenem Ermessen auf Server in beliebige Drittstaaten außerhalb der Europäischen Union und des Europäischen Wirtschaftsraums zu übertragen und dort durch lokale Dienstleister verarbeiten zu lassen, auch wenn für das betreffende Drittland kein Angemessenheitsbeschluss der EU-Kommission und keine geeig…“
- **Engine-Begründung (`why`):** Der Vertrag sieht eine Verarbeitung oder Nutzung von Daten außerhalb der EU/des EWR oder in einem Drittland vor. Das ist ein Prüfhinweis, keine automatische Rechtswidrigkeit: Es kommt unter anderem auf Datenart, Empfängerland und einen anwendbaren Übermittlungsmechanismus nach Art. 44–49 DSGVO an.
- **Redline-Gegenvorschlag (`suggestion`):** Klären Sie Datenarten, Empfänger, Speicher- und Zugriffsort sowie den Übermittlungsmechanismus (z. B. Angemessenheitsbeschluss oder geeignete Garantien) und regeln Sie Informations- und Widerspruchsrechte.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Rechtswidriger Vorbehalt zur Datenübermittlung in beliebige Drittländer ohne Angemessenheitsbeschluss oder Garantien nach Art. 46 DSGVO.*

### Befund #16: Ungefragte Referenznennung & Markennutzung zu Werbezwecken (`marketing_reference`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `MITTEL` (Zeile 39–39)
- **Gesetzliche Normreferenz (`citation`):** **§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, Art. 6 Abs. 1 lit. a DSGVO** *(Ground-Truth-Label: § 307 Abs. 1 BGB)*
- **Klauselauszug:**
  > „Ungeachtet vorstehender Vertraulichkeit ist der Anbieter unwiderruflich und ohne gesonderte Einwilligung berechtigt, den Namen, die geschützten Marken sowie das Unternehmenslogo des Kunden unentgeltlich auf seiner Webseite, in Pressemitteilungen, auf Messen sowie in weltweiten Werbekampagnen als Referenzkunden zu veröffentlichen und werblich zu nutzen.“
- **Engine-Begründung (`why`):** Ungefragte Referenzwerbung & Logo-Nutzung (§ 307 BGB, MarkenG): Der Anbieter räumt sich formularmäßig das Recht ein, Ihre Marke, Ihren Firmennamen und Ihr Logo ohne gesonderte Freigabe oder Vergütung für eigene Marketing- und Werbekampagnen zu nutzen.
- **Redline-Gegenvorschlag (`suggestion`):** Referenznennung und Logo-Nutzung nur mit vorheriger schriftlicher Zustimmung (Einzelfreigabe) und mit jederzeitiger Widerrufsmöglichkeit vereinbaren.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unwiderrufliche Einräumung von Marken- und Logonutzungsrechten zu Werbezwecken ohne gesonderte Einwilligung oder Widerrufsmöglichkeit.*

### Befund #17: Daten-Lock-in & Entgelte für Datenherausgabe (`data_lockin`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 49–49)
- **Gesetzliche Normreferenz (`citation`):** **§ 307 Abs. 1, Abs. 2 Nr. 2 BGB, Art. 23–31 VO (EU) 2023/2854 (Data Act), Art. 28 Abs. 3 lit. g DSGVO** *(Ground-Truth-Label: § 307 Abs. 1, Abs. 2 BGB, Art. 28 Abs. 3 lit. g DSGVO)*
- **Klauselauszug:**
  > „Bei Beendigung des Vertragsverhältnisses gleich aus welchem Rechtsgrund erfolgt eine Herausgabe oder ein Export der in der Cloud gespeicherten ERP-Bestandsdaten des Kunden ausschließlich gegen Zahlung einer pauschalen Datenexport- und Bereitstellungsgebühr in Höhe von 35.000,00 Euro zuzüglich eines Tagessatzes von 2.400,00 Euro;“
- **Engine-Begründung (`why`):** Daten-Lock-in & Herausgabesperre: Der Anbieter erschwert den Wechsel zu anderen Dienstleistern, indem er die Herausgabe der Unternehmensdaten kostenpflichtig macht oder in proprietären Formaten verweigert. Art. 20 DSGVO schützt nur personenbezogene Daten natürlicher Personen und trägt B2B-Unternehmensdaten nicht; maßgeblich sind die Wechsel- und Portabilitätspflichten der Art. 23–31 VO (EU) 2023/2854 (Data Act) sowie § 307 Abs. 1, Abs. 2 Nr. 2 BGB und Art. 28 Abs. 3 lit. g DSGVO für Auftragsverarbeitungsdaten.
- **Redline-Gegenvorschlag (`suggestion`):** Kostenfreie Datenherausgabe in einem gängigen, offenen und maschinenlesbaren Format (z. B. CSV, JSON, SQL) innerhalb von 30 Tagen nach Vertragsende vereinbaren (Art. 25, Art. 29 VO (EU) 2023/2854); Wechselentgelte sind ab dem 12. Januar 2027 unzulässig. Für Auftragsverarbeitungsdaten zusätzlich die Lösch- und Rückgabepflichten nach Art. 28 Abs. 3 lit. g DSGVO regeln.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unzulässiger Daten-Lock-in durch prohibitive Exportgebühr von 35.000 Euro für die Herausgabe eigener Bestandsdaten bei Vertragsende.*

### Befund #18: Unwirksame geltungserhaltende Reduktion (Salvatorische Klausel) (`salvatorische_klausel_falle`)
- **Vertrag / Branche:** `agb-02-cloud-saas-erp` (B2B Cloud-ERP & SaaS-Nutzungsbedingungen)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 55–55)
- **Gesetzliche Normreferenz (`citation`):** **§ 306 Abs. 1, Abs. 2 BGB, § 307 Abs. 1 S. 2 BGB** *(Ground-Truth-Label: § 306 Abs. 2, § 307 Abs. 1 S. 2 BGB)*
- **Klauselauszug:**
  > „die unwirksame Klausel ist in diesem Fall im Wege der geltungserhaltenden Reduktion mit demjenigen Inhalt aufrechtzuerhalten, der das vom Anbieter beabsichtigte Maximum des gesetzlich gerade noch Zulässigen ausschöpft.“
- **Engine-Begründung (`why`):** Verstoß gegen das Verbot der geltungserhaltenden Reduktion (§ 306 Abs. 2 BGB): In AGB ist eine Klausel, die vorsieht, dass unwirksame Bestimmungen automatisch durch eine andere wirksame Regelung ersetzt werden, unzulässig. An die Stelle unwirksamer Klauseln tritt zwingend das BGB.
- **Redline-Gegenvorschlag (`suggestion`):** Streichen. Gesetzliche Rechtsfolge nach § 306 Abs. 2 BGB (Geltung der gesetzlichen Vorschriften) greifen lassen.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unwirksame salvatorische Klausel mit Anordnung einer geltungserhaltenden Reduktion anstelle des gesetzlichen Dispositivrechts.*

### Befund #19: Verschuldensunabhängige Drittfreistellung (`third_party_indemnity`)
- **Vertrag / Branche:** `agb-03-webhosting-dedicated` (Webhosting, Domains & Server-Housing AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 17–17)
- **Gesetzliche Normreferenz (`citation`):** **§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, § 276 BGB** *(Ground-Truth-Label: § 307 Abs. 1, Abs. 2 Nr. 1 BGB)*
- **Klauselauszug:**
  > „Der Kunde stellt den Provider auf erstes Anfordern und unabhängig von einem eigenen Verschulden vollumfänglich von sämtlichen Ansprüchen Dritter, behördlichen Bußgeldern sowie sämtlichen Rechtsverteidigungskosten ohne betragsmäßige Begrenzung frei, die im Zusammenhang mit der Nutzung des Servers oder einer gehosteten Domain gegen den Provider erhoben werden, selbst wenn den Kunden hieran keinerlei Verschulden trifft.“
- **Engine-Begründung (`why`):** Unzulässige verschuldensunabhängige Drittfreistellung (§ 307 BGB): Der Kunde wird verpflichtet, den Anbieter von Ansprüchen Dritter freizustellen, selbst wenn ihn überhaupt kein eigenes Verschulden trifft. Dies verlagert das unternehmerische Rechtsrisiko einseitig auf den Kunden.
- **Redline-Gegenvorschlag (`suggestion`):** Freistellungsverpflichtungen zwingend auf Fälle beschränken, in denen der Kunde den Anspruch durch eine nachweisbare schuldhafte Pflichtverletzung selbst verursacht hat.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unzulässige verschuldensunabhängige Freistellungsklausel für Ansprüche Dritter entgegen dem Verschuldensprinzip des BGB.*

### Befund #20: Pauschales Aufrechnungsverbot oder Einbehaltssperre (`setoff_restriction`)
- **Vertrag / Branche:** `agb-03-webhosting-dedicated` (Webhosting, Domains & Server-Housing AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 23–23)
- **Gesetzliche Normreferenz (`citation`):** **§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB** *(Ground-Truth-Label: § 309 Nr. 3, Nr. 2 BGB)*
- **Klauselauszug:**
  > „Eine Aufrechnung oder die Ausübung eines Zurückbehaltungsrechts durch den Kunden gegenüber Zahlungsansprüchen des Providers ist in jedem Fall vollständig ausgeschlossen;“
- **Engine-Begründung (`why`):** Ausschluss des Zurückbehaltungsrechts (§ 309 Nr. 2 lit. b, § 307 BGB): Das gesetzliche Leistungsverweigerungsrecht aus § 273 und § 320 BGB darf formularmäßig nicht pauschal abbedungen werden. Der Ausschluss ist auch im B2B unangemessen.
- **Redline-Gegenvorschlag (`suggestion`):** Gesetzliche Zurückbehaltungsrechte (§ 273, § 320 BGB) uneingeschränkt aufrechterhalten und Aufrechnung mit unbestrittenen oder rechtskräftigen Gegenforderungen stets zulassen.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Verstoß gegen das Klauselverbot des § 309 Nr. 3 BGB durch Ausschluss der Aufrechnung auch mit unbestrittenen oder rechtskräftig festgestellten Forderungen.*

### Befund #21: Abtretungsverbot von Geldforderungen (`assignment_restriction`)
- **Vertrag / Branche:** `agb-03-webhosting-dedicated` (Webhosting, Domains & Server-Housing AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 25–25)
- **Gesetzliche Normreferenz (`citation`):** **§ 308 Nr. 9 BGB, § 354a Abs. 1 HGB** *(Ground-Truth-Label: § 308 Nr. 9 lit. a BGB, § 354a HGB)*
- **Klauselauszug:**
  > „Dem Kunden ist es strikt untersagt, gegen den Provider gerichtete Ansprüche – einschließlich reiner Geldforderungen aus Überzahlungen, Rückerstattungen oder Schadensersatz – ohne vorherige schriftliche Genehmigung des Providers an Dritte abzutreten oder zu verpfänden.“
- **Engine-Begründung (`why`):** Abtretungsverbot von Geldforderungen (§ 354a HGB, § 307 BGB): Ein formularmäßiges Verbot, Geldforderungen aus beiderseitigen Handelsgeschäften abzutreten, schränkt die Liquidität ein und behindert Factoring oder Vorfinanzierung.
- **Redline-Gegenvorschlag (`suggestion`):** Abtretung von Geldforderungen ausdrücklich gestatten (§ 354a HGB). Klausel auf höchstens höchstpersönliche Leistungsansprüche beschränken.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unwirksames Abtretungsverbot für auf Geld gerichtete Ansprüche des Kunden.*

### Befund #22: Einseitige Klausel über höhere Gewalt (Force Majeure) (`force_majeure_asymmetry`)
- **Vertrag / Branche:** `agb-03-webhosting-dedicated` (Webhosting, Domains & Server-Housing AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 29–29)
- **Gesetzliche Normreferenz (`citation`):** **§ 326 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB** *(Ground-Truth-Label: § 307 Abs. 2 Nr. 1 BGB, § 326 Abs. 1 BGB)*
- **Klauselauszug:**
  > „der Kunde bleibt während des gesamten Zeitraums der Nichtleistung jedoch uneingeschränkt zur fortlaufenden Zahlung der vollen monatlichen Hosting- und Housing-Entgelte verpflichtet und ist nicht zur Kündigung oder Minderung berechtigt.“
- **Engine-Begründung (`why`):** Einseitige Force-Majeure-Klausel (§ 307 BGB): Der Anbieter entlastet sich bei Betriebsstörungen von seiner Leistungspflicht, verpflichtet den Kunden aber zur uneingeschränkten Fortzahlung der Vergütung oder schließt dessen Kündigungsrecht aus.
- **Redline-Gegenvorschlag (`suggestion`):** Beidseitige Suspendierung der Hauptleistungspflichten bei höherer Gewalt sowie Kündigungsrecht beider Parteien nach spätestens 30 bis 60 Tagen ununterbrochener Störung.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Asymmetrische Force-Majeure-Klausel, die den Provider von der Leistung befreit, dem Kunden aber die volle Zahlungspflicht auferlegt.*

### Befund #23: Fingierter Zugang von Erklärungen & Rechnungen (Zugangsfiktion) (`fictitious_receipt`)
- **Vertrag / Branche:** `agb-03-webhosting-dedicated` (Webhosting, Domains & Server-Housing AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `MITTEL` (Zeile 33–33)
- **Gesetzliche Normreferenz (`citation`):** **§ 308 Nr. 6 BGB, § 130 Abs. 1 S. 1 BGB** *(Ground-Truth-Label: § 308 Nr. 6 BGB, § 130 BGB)*
- **Klauselauszug:**
  > „Jede vom Provider abgesandte E-Mail gilt unwiderlegbar genau zwei Stunden nach dem Absendezeitpunkt des Ausgangsservers als dem Kunden ordnungsgemäß zugegangen, völlig unabhängig davon, ob die E-Mail das Postfach des Kunden tatsächlich erreicht hat oder durch Serverfehler untergegangen ist.“
- **Engine-Begründung (`why`):** Unzulässige Zugangsfiktion (§ 308 Nr. 6 BGB): Erklärungen, Preiserhöhungen oder Rechnungen sollen nach wenigen Tagen automatisch als zugegangen gelten, selbst wenn sie im Spam-Filter hängen bleiben oder auf dem Postweg verloren gehen.
- **Redline-Gegenvorschlag (`suggestion`):** Zugangsfiktion ersatzlos streichen. Maßgeblich muss stets der tatsächliche Zugang beim Empfänger (§ 130 BGB) sein.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unwirksame Zugangsfiktion für E-Mails unabhängig vom tatsächlichen Eingang im Machtbereich des Empfängers.*

### Befund #24: Unwirksame insolvenzabhängige Lösungsklausel (`insolvency_termination`)
- **Vertrag / Branche:** `agb-03-webhosting-dedicated` (Webhosting, Domains & Server-Housing AGB)
- **Kategorie:** True Positive (Korrekter Treffer)
- **Schweregrad:** `HOCH` (Zeile 43–43)
- **Gesetzliche Normreferenz (`citation`):** **§ 119 InsO, § 103 InsO, § 307 Abs. 2 Nr. 1 BGB (BGH IX ZR 169/11, IX ZR 213/21)** *(Ground-Truth-Label: §§ 103, 112, 119 InsO, § 307 BGB)*
- **Klauselauszug:**
  > „Wird über das Vermögen des Kunden ein Antrag auf Eröffnung des Insolvenzverfahrens gestellt, nimmt der Kunde Verhandlungen über eine außergerichtliche Schuldenbereinigung auf oder verschlechtert sich seine Bonitätsauskunft, so endet dieses Vertragsverhältnis automatisch und fristlos im Zeitpunkt der Antragstellung, und der Provider ist berechtigt, sämtliche Server und Domains sofort abzuschalten.“
- **Engine-Begründung (`why`):** Unwirksame insolvenzabhängige Lösungsklausel (§ 119 InsO, BGH IX ZR 169/11): Vertragsklauseln, die an den bloßen Antrag auf Eröffnung eines Insolvenzverfahrens Kündigungsrechte knüpfen, sind unwirksam, da sie die Fortführung des Unternehmens im Insolvenzverfahren vereiteln.
- **Redline-Gegenvorschlag (`suggestion`):** Klausel streichen. Kündigung nur nach den allgemeinen insolvenzrechtlichen Regeln des Insolvenzverwalters zulassen.
- **Anwaltlicher Spot-Check (Verdict):** ✅ Juristisch zutreffend (Treffer & Normzitat korrekt) — *Unwirksame insolvenzabhängige Lösungsklausel, die das Wahlrecht des Insolvenzverwalters nach § 103 InsO unterläuft.*
