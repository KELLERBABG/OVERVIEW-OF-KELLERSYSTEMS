# Mehrfachbefunde im Vertragskorpus: Begründung statt Unterdrückung

Im adversariellen Vertragskorpus (`benchmark/contract_corpus`) melden zwölf Klauseln
zwei Detektortypen. Jeder dieser Befunde ist **kein Duplikat**: die beiden Typen
prüfen unterschiedliche Normen und unterschiedliche Rechtsfolgen. Eine
Unterdrückung würde einen echten Treffer kosten; in früheren Turns hat genau das
die Holdout-Recall-Zahl gesenkt.

Erzeugt/geprüft von `node "benchmark/contract_corpus/runner.mjs"` (Abschnitt
„Mehrfachbefunde") und `docs/CONTRACT_CORPUS.md`.

| Klausel | Typen | Warum zwei Befunde richtig sind |
|---|---|---|
| `d1-10` | `written_form_trap` + `entire_agreement` | § 309 Nr. 13 BGB (Formerfordernis/Kündigungserschwernis) und § 305b BGB (Vorrang der Individualabrede) sind zwei Prüfungen: die Formklausel ist für sich unwirksam, die Vollständigkeitsklausel zusätzlich, weil sie individuell ausgehandelte Abreden ausschließt. |
| `d2-02` | `liability` + `warranty_exclusion` | § 309 Nr. 7 lit. a/b BGB (Haftung für Schäden, Vorsatz, Kardinalpflichten) und § 309 Nr. 8 lit. b BGB (Mängelrechte) sind getrennte Verbote. Der Satz schließt Mängelrechte **und** Schadensersatz aus; beide Ausschlüsse sind eigenständig unwirksam. |
| `d3-02` | `liability` + `warranty_exclusion` | Wie `d2-02`: „ausschließlich Nachbesserung" (Nr. 8) plus „Schadensersatz ausgeschlossen" (Nr. 7). |
| `d4-04` | `arbitration_access_barrier` + `jurisdiction` | § 307 BGB/§ 1031 ZPO (faktische Schranke des Schiedswegs) und § 38 ZPO (Gerichtsstand) regeln zwei verschiedene Zugänge zum Rechtsschutz; die Klausel belastet beide. |
| `d4-05` | `data_grant` + `data_processing_deficit` | § 31 UrhG/§ 307 BGB (Nutzungsrecht an Daten) und Art. 28, 5 Abs. 1 lit. b DSGVO (Weisungsbindung/Zweckbindung) sind verschiedene Rechtsregime; derselbe Satz verletzt beide. |
| `d5-01` | `unilateral_change` + `unilateral_instruction` | § 308 Nr. 4 BGB (Änderungsvorbehalt) und § 315 BGB/§ 307 BGB (einseitige Leistungsbestimmung, Weisungsrecht) betreffen unterschiedliche Regelungsgegenstände. |
| `d5-05` | `excessive_survival` + `asymmetric_confidentiality` | § 307 BGB (zeitlich unbegrenzte Nachwirkung) und § 307 BGB/GeschGehG (einseitige Pflicht nur des Arbeitnehmers) sind zwei selbständige Nachteile: die Dauer und die fehlende Gegenseitigkeit. |
| `d6-02` | `as_is_software_disclaimer` + `warranty_exclusion` | § 444 BGB (Arglist/Beschaffenheitsgarantie) und § 309 Nr. 8 lit. b BGB (Mängelrechte): der As-is-Hinweis beseitigt die Mängelrechte, der Gewährleistungsausschluss die Haftung. |
| `d6-06` | `service_suspension` + `insolvency_termination` | § 307 BGB (Sperrung ohne Verhältnismäßigkeit) und § 119 InsO/§ 307 BGB (Beendigung und Nichtrückzahlung im Insolvenzfall) sind verschiedene Eingriffe; die Nichtrückzahlung ist keine Zugangssperre, wird aber im selben Klauselzusammenhang geregelt. |
| `d7-04` | `setoff_restriction` + `asymmetric_termination` | § 309 Nr. 3 BGB/§ 307 BGB (Aufrechnungsverbot) und § 314 BGB (einseitiger Ausschluss der außerordentlichen Kündigung) sichern unterschiedliche Gegenrechte; beide werden getrennt entzogen. |
| `d7-08` | `burden_of_proof` + `audit_log_manipulation` | § 309 Nr. 12 BGB (Beweislastumkehr) und § 307 BGB (Beweismonopol durch Anbieterprotokolle) — die ausgeschlossene Schadensanzeige und die Protokollherrschaft sind getrennt zu prüfen. |
| `d8-02` | `asymmetric_termination` + `price_escalation` | § 314 BGB (Ausschluss der Kündigung aus wichtigem Grund) und § 307 BGB/§ 1 PrKG (einseitige Preisanpassung) betreffen Beendigung und Preisrisiko getrennt. |

## Abgrenzung

- **Duplikate** (gleicher Typ zweimal in derselben Klausel) sind im Korpus **0**.
  Der Runner zählt sie separat und der Test `test/contract_corpus.test.js` besteht
  auf 0.
- Die Whitelist der zwölf Paare ist im Test hinterlegt. Ein neuer, ungeprüfter
  Mehrfachbefund lässt den Test scheitern — Doppelbefunde können also nicht
  unbemerkt entstehen.
- Wo eine Unterdrückung **ohne** Trefferverlust möglich war, wurde sie umgesetzt
  (z. B. `unilateral_change` schweigt bei reiner Preisindexanpassung; `data_grant`
  schweigt bei reiner DSGVO-Zweckänderung; `audit_log_manipulation` schweigt bei
  generischem Beweisausschluss ohne Protokollbezug).
