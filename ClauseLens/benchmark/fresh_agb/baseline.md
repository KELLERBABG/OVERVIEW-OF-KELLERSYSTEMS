# Fresh AGB Corpus — Untouched Baseline

- **Corpus:** 100 traps + 53 lawful controls across 17 families of market-standard German AGB text
- **Corpus SHA-256:** `f8479f4b4c6833102a523733c4b8650f087bc7c4ce041062af09d7a1bed0b21c`
- **Exact-type recall:** **63/100 (63%)**
- **Any-detector recall:** **72/100 (72%)**
- **False positives:** **8/53 (15.1%)**

## Per-family recall

| Family | Traps | Exact | Any | Benign | FP |
|---|---:|---:|---:|---:|---:|
| `assignment_restriction` | 7 | 3/7 | 3/7 | 4 | 2 |
| `auto_renewal` | 7 | 7/7 | 7/7 | 4 | 0 |
| `burden_of_proof` | 8 | 4/8 | 4/8 | 3 | 1 |
| `data_processing_deficit` | 6 | 0/6 | 2/6 | 3 | 0 |
| `deemed_acceptance` | 4 | 3/4 | 3/4 | 2 | 1 |
| `entire_agreement` | 4 | 3/4 | 3/4 | 2 | 0 |
| `liability` | 8 | 8/8 | 8/8 | 4 | 1 |
| `non_compete` | 6 | 3/6 | 3/6 | 3 | 1 |
| `penalty` | 7 | 7/7 | 7/7 | 3 | 1 |
| `price_escalation` | 3 | 2/3 | 2/3 | 3 | 1 |
| `salvatorische_klausel_falle` | 3 | 3/3 | 3/3 | 2 | 0 |
| `setoff_restriction` | 7 | 5/7 | 5/7 | 4 | 0 |
| `statute_of_limitations` | 5 | 5/5 | 5/5 | 2 | 0 |
| `unilateral_change` | 8 | 5/8 | 6/8 | 5 | 0 |
| `unilateral_instruction` | 6 | 0/6 | 1/6 | 3 | 0 |
| `warranty_exclusion` | 6 | 0/6 | 5/6 | 3 | 0 |
| `written_form_trap` | 5 | 5/5 | 5/5 | 3 | 0 |

## False positives on lawful controls

- **`penalty`** in `b-pen-02` (penalty) — *Pauschale mit Gegenbeweisrecht und Obergrenze*: „Bei verspäteter Zahlung kann der Anbieter eine Verzugspauschale von 40 EUR verlangen; der Nachweis eines geringeren Schadens ist jederzeit zulässig.“
- **`price_escalation`** in `b-pri-01` (price_escalation) — *Indexklausel mit Sonderkündigungsrecht (BGH-konform)*: „Die Preise werden einmal jährlich an die Entwicklung des Verbraucherpreisindex angepasst; der Kunde kann den Vertrag zum Zeitpunkt der Anpassung ohne Frist kündigen.“
- **`burden_of_proof`** in `b-bop-03` (burden_of_proof) — *Beweislast des Kunden für Umstände in seiner Sphäre (gesetzlicher Regelfall)*: „Der Kunde trägt die Beweislast für Umstände, die ausschließlich in seiner eigenen Sphäre liegen, insbesondere für die Richtigkeit der von ihm übermittelten Zugangsdaten.“
- **`assignment_restriction`** in `b-ass-03` (assignment_restriction) — *Zustimmung darf nicht unbillig verweigert werden*: „Die Abtretung von Ansprüchen bedarf der Zustimmung des Anbieters; die Zustimmung darf nicht unbillig verweigert werden.“
- **`assignment_restriction`** in `b-ass-04` (assignment_restriction) — *Übertragung von Pflichten mit Zustimmung des Kunden*: „Die Übertragung von Pflichten des Anbieters auf einen Dritten bedarf der vorherigen Zustimmung des Kunden.“
- **`non_compete`** in `b-non-01` (non_compete) — *Kein nachvertragliches Wettbewerbsverbot*: „Ein nachvertragliches Wettbewerbsverbot besteht nicht.“
- **`liability`** in `b-lia-03` (liability) — *Vertragstypische Vorhersehbarkeit, gesetzliche Grenzen gewahrt*: „Die Haftung ist auf den vertragstypischen, vorhersehbaren Schaden begrenzt, soweit gesetzlich zulässig.“
- **`deemed_acceptance`** in `b-dea-01` (deemed_acceptance) — *Abnahmefiktion mit Hinweis und 14 Werktagen (§ 640 Abs. 2 S. 2 BGB)*: „Die Leistung gilt als abgenommen, wenn der Auftraggeber nicht innerhalb von 14 Werktagen nach Bereitstellung schriftlich Mängel rügt; auf diese Folge wird der Auftraggeber bei Bereitstellung ausdrücklich hingewiesen.“

## Silent misses

- `set-02` (setoff_restriction, erwartet `setoff_restriction`, § 309 Nr. 3 BGB): „Der Kunde kann mit Ansprüchen nicht aufrechnen; dies gilt auch für unbestrittene oder rechtskräftig festgestellte Forderungen.“
- `set-05` (setoff_restriction, erwartet `setoff_restriction`, § 309 Nr. 3 BGB): „Gegenüber unseren Entgeltforderungen können Sie nicht aufrechnen; die Einrede des nichterfüllten Vertrages ist ebenfalls ausgeschlossen.“
- `uch-02` (unilateral_change, erwartet `unilateral_change`, § 308 Nr. 4, § 307 BGB): „Wir behalten uns vor, die Leistungsbeschreibung jederzeit einseitig anzupassen, soweit dies aus technischen Gründen erforderlich erscheint.“
- `uch-05` (unilateral_change, erwartet `unilateral_change`, § 307 Abs. 2 Nr. 1 BGB): „Der Anbieter darf den Funktionsumfang der Software jederzeit reduzieren, sofern die Kernfunktionen erhalten bleiben.“
- `pri-02` (price_escalation, erwartet `price_escalation`, § 307 BGB): „Der Anbieter erhöht die monatliche Vergütung zum 1. Januar eines jeden Jahres automatisch um 5 %, unabhängig von der tatsächlichen Kostenentwicklung.“
- `bop-02` (burden_of_proof, erwartet `burden_of_proof`, § 309 Nr. 12 lit. a BGB): „Es wird vermutet, dass eine Störung auf einer unsachgemäßen Nutzung durch den Kunden beruht; diese Vermutung kann der Kunde nur durch lückenlosen Gegenbeweis entkräften.“
- `bop-04` (burden_of_proof, erwartet `burden_of_proof`, § 309 Nr. 12 lit. a, b BGB): „Die ordnungsgemäße Erbringung der Leistung gilt als bewiesen, wenn der Anbieter ein Protokoll vorlegt; weitergehender Beweis ist ausgeschlossen.“
- `bop-05` (burden_of_proof, erwartet `burden_of_proof`, § 309 Nr. 12 BGB): „Der Kunde hat die Vollständigkeit und Richtigkeit der von ihm gelieferten Daten zu beweisen; eine Beweiserleichterung besteht nicht.“
- `bop-06` (burden_of_proof, erwartet `burden_of_proof`, § 309 Nr. 12 lit. b BGB): „Für die Einhaltung der Reaktionszeiten ist ausschließlich das Monitoring des Anbieters maßgeblich; den Gegenbeweis kann der Kunde nicht führen.“
- `ass-02` (assignment_restriction, erwartet `assignment_restriction`, § 354a HGB, § 399 BGB): „Die Übertragung von Rechten und Pflichten aus diesem Vertrag ist ohne Zustimmung des Anbieters nicht zulässig; dies gilt auch für Geldforderungen.“
- `ass-04` (assignment_restriction, erwartet `assignment_restriction`, § 354a HGB, § 399 BGB): „Der Kunde ist nicht berechtigt, seine Forderungen an Dritte abzutreten oder zu verpfänden.“
- `ass-06` (assignment_restriction, erwartet `assignment_restriction`, § 354a HGB, § 307 BGB): „Ansprüche gegen uns können nicht an Dritte abgetreten werden; dies gilt auch für Ansprüche aus der Gewährleistung.“
- `ass-07` (assignment_restriction, erwartet `assignment_restriction`, § 307 BGB): „Der Anbieter kann Rechte aus diesem Vertrag frei übertragen; der Kunde darf seine Rechte nur mit Zustimmung des Anbieters abtreten.“
- `non-02` (non_compete, erwartet `non_compete`, § 307 BGB, § 138 BGB): „Für zwölf Monate nach Beendigung des Vertrags ist es dem Dienstleister untersagt, Kunden des Auftraggebers zu betreuen.“
- `non-03` (non_compete, erwartet `non_compete`, § 74 Abs. 2 HGB): „Der Vertriebspartner wird für 18 Monate nach Auslaufen des Vertrags keine konkurrierenden Produkte vertreiben; ein Ausgleich wird nicht gewährt.“
- `non-06` (non_compete, erwartet `non_compete`, § 307 BGB): „Der Dienstleister verpflichtet sich, während der Laufzeit und für 12 Monate danach keine ähnlichen Geschäftsaktivitäten zu entfalten; eine Entschädigung ist nicht vorgesehen.“
- `ins-01` (unilateral_instruction, erwartet `unilateral_instruction`, § 307 Abs. 1, § 315 BGB): „Der Auftraggeber ist berechtigt, dem Auftragnehmer jederzeit Weisungen zur Art und Weise der Leistungserbringung zu erteilen; der Auftragnehmer hat diese unverzüglich umzusetzen.“
- `ins-02` (unilateral_instruction, erwartet `unilateral_instruction`, § 307 Abs. 1 BGB): „Wir behalten uns vor, dem Dienstleister den Einsatzort und die Einsatzzeiten jederzeit neu zuzuweisen.“
- `ins-03` (unilateral_instruction, erwartet `unilateral_instruction`, § 308 Nr. 4 analog, § 307 BGB): „Der Auftraggeber kann den Leistungsumfang durch einseitige schriftliche Anweisung erweitern; der Auftragnehmer ist zur Ausführung verpflichtet.“
- `ins-04` (unilateral_instruction, erwartet `unilateral_instruction`, § 315, § 307 BGB): „Der Auftraggeber darf dem Auftragnehmer zusätzliche Aufgaben übertragen, die nicht Gegenstand dieses Vertrags sind; die Vergütung bleibt unverändert.“
- `ins-05` (unilateral_instruction, erwartet `unilateral_instruction`, § 307 Abs. 1 BGB): „Der Anbieter bestimmt Reihenfolge und Umfang der Einsätze nach eigenem Ermessen; abweichende Weisungen des Kunden sind nicht verbindlich.“
- `war-04` (warranty_exclusion, erwartet `warranty_exclusion`, § 307 BGB, § 309 Nr. 8 BGB): „Für Mängel, die nach der Abnahme auftreten, wird nicht eingestanden; eine Nachbesserung erfolgt ausschließlich nach Wahl des Anbieters.“
- `dea-02` (deemed_acceptance, erwartet `deemed_acceptance`, § 377 HGB, § 307 BGB): „Der Kunde hat die Ware innerhalb von zwei Werktagen zu prüfen und Mängel unverzüglich zu melden; eine spätere Geltendmachung ist ausgeschlossen, auch bei versteckten Mängeln.“
- `dpr-01` (data_processing_deficit, erwartet `data_processing_deficit`, Art. 28 Abs. 3, 9 DSGVO): „Der Anbieter verarbeitet personenbezogene Daten ausschließlich als Auftragsverarbeiter; ein Auftragsverarbeitungsvertrag ist nicht erforderlich.“
- `dpr-02` (data_processing_deficit, erwartet `data_processing_deficit`, Art. 28 DSGVO): „Der Kunde bleibt allein verantwortlich für die Einhaltung der DSGVO; der Anbieter übernimmt keine Pflichten nach Art. 28 DSGVO.“
- `dpr-03` (data_processing_deficit, erwartet `data_processing_deficit`, Art. 28 Abs. 2 DSGVO): „Der Anbieter darf Unterauftragsverarbeiter ohne Zustimmung des Kunden einsetzen; eine Liste der Unterauftragsverarbeiter wird nicht bereitgestellt.“
- `dpr-05` (data_processing_deficit, erwartet `data_processing_deficit`, Art. 28 Abs. 3 lit. e DSGVO): „Der Anbieter kann die Weisungen des Kunden zu Löschung und Berichtigung ablehnen, wenn deren Umsetzung mit Aufwand verbunden ist.“
- `ent-04` (entire_agreement, erwartet `entire_agreement`, § 305b BGB, § 307 BGB): „Zusicherungen des Vertriebs begründen keine Rechte des Kunden; es gilt ausschließlich die schriftliche Leistungsbeschreibung.“

## Type collisions (fired, wrong type)

- `uch-01` erwartet `unilateral_change`, feuerte `price_escalation` (unilateral_change): „Der Anbieter ist berechtigt, die Preise mit einer Frist von vier Wochen zum Monatsende zu erhöhen; ein Sonderkündigungsrecht des Kunden besteht nicht.“
- `ins-06` erwartet `unilateral_instruction`, feuerte `unilateral_change` (unilateral_instruction): „Der Auftraggeber kann die geschuldete Leistung jederzeit durch einseitige Anordnung konkretisieren und ändern, soweit ihm dies zweckmäßig erscheint.“
- `war-01` erwartet `warranty_exclusion`, feuerte `as_is_software_disclaimer` (warranty_exclusion): „Die Gewährleistung für Sach- und Rechtsmängel wird ausgeschlossen, soweit gesetzlich zulässig.“
- `war-02` erwartet `warranty_exclusion`, feuerte `liability, as_is_software_disclaimer` (warranty_exclusion): „Die Software wird wie besehen bereitgestellt; eine Gewähr für die Freiheit von Mängeln wird nicht übernommen.“
- `war-03` erwartet `warranty_exclusion`, feuerte `liability` (warranty_exclusion): „Die gesetzlichen Mängelrechte werden auf das Recht zur Nachbesserung beschränkt; Minderung, Rücktritt und Schadensersatz sind ausgeschlossen.“
- `war-05` erwartet `warranty_exclusion`, feuerte `liability` (warranty_exclusion): „Der Anbieter leistet Gewähr nur für die unmittelbare Funktionsfähigkeit zum Zeitpunkt der Übergabe; jede weitergehende Mängelhaftung ist ausgeschlossen.“
- `war-06` erwartet `warranty_exclusion`, feuerte `liability` (warranty_exclusion): „Eine Haftung für anfängliche Mängel der Mietsache wird ausgeschlossen; der Mieter trägt das Risiko der Gebrauchstauglichkeit allein.“
- `dpr-04` erwartet `data_processing_deficit`, feuerte `data_grant` (data_processing_deficit): „Der Anbieter ist berechtigt, personenbezogene Daten für eigene Zwecke zu nutzen, soweit dies wirtschaftlich vorteilhaft ist.“
- `dpr-06` erwartet `data_processing_deficit`, feuerte `international_data_processing` (data_processing_deficit): „Der Kunde stimmt der Übermittlung personenbezogener Daten in Drittländer ohne geeignete Garantien zu.“
