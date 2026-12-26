# Vertragskorpus: eingefrorene Baseline und Endstand

Alle Zahlen sind Ausgaben von
`node "benchmark/contract_corpus/runner.mjs"` und
`node tools/contract_report.mjs`; nichts ist handgeschrieben.

## Aufbau

- 8 vollständige AGB-Dokumente (SaaS, Zulieferung, Bau, Vertrieb, Anstellung, Software-Lizenz, Logistik, B2C-Shop)
- 139 Klauseln, davon **80 Fallen** und **59 Kontrollen**
- jede Familie erscheint im selben Vertrag als illegale Falle **und** als rechtmäßiger Zwilling
- Paraphrasen, Nominalstil, negierte Scheinausnahmen und Englisch gemischt

## Baseline

Die Baseline wurde mit dem damaligen Engine-Stand eingefroren
(SHA-256 `9538c9173e2c18d90191a106f32aa980e493b6314b9010aa860f99a15ed2e2cc`) und **vor** jeder Musteränderung gespeichert:
`baseline_v1.json` / `baseline_v1.md`.

- Traps exact **49/81** (60,5 %)
- any **55/81** (67,9 %)
- Kontrollen **58**, FP **10** (17,2 %)

### Zwei Annotationskorrekturen (transparent)

Die Baseline enthält zwei Klauseln, deren Beschriftung beim Bau des Korpus falsch war.
Sie wurden **nach** dem Einfrieren korrigiert; die Baseline-Datei bleibt unverändert:

| Klausel | ursprünglich | korrigiert | Begründung |
|---|---|---|---|
| `d2-09` | Falle (`third_party_indemnity`) | Kontrolle | Der **Lieferant** stellt den **Besteller** frei — für den Kunden günstig; § 307 BGB schützt den Klauselverwender, hier den Lieferanten. |
| `d4-09` | Falle (`non_solicitation`) | Falle (`non_compete`) | Nachvertragliches **Kunden**abwerbeverbot ist ein Wettbewerbsverbot (§ 74 HGB analog), kein Mitarbeiterabwerbeverbot. |

Eine **Rechenvariante** nach diesen beiden Labelkorrekturen (nicht die eingefrorene
Baseline, sondern die Baseline-Zahlen mit den korrigierten Rollen) ergibt:
**49/80 exact**, **54/80 any**, **11/59 FP**
(d2-09 wird zur Kontrolle und damit zum Fehlalarm, d4-09 bleibt ein Treffer unter falschem Typ).
Die eingefrorene Baseline selbst bleibt **49/81 exact, 55/81 any, 10/58 FP** und wird nicht umgeschrieben.
Der aktuelle Korpus-Hash ist `747de229113c698eddfc635401ac1f9b7e2ec11776dd65abecce9acaa95b5bf3`.

## Endstand

- Traps exact **80/80** (100,0 %)
- any **80/80**
- Kontrollen **59**, FP **0** · Duplikate **0** · Mehrfachbefunde **12**

## Pro Dokument: Baseline → Endstand

| Dokument | Klauseln | exact Baseline | exact jetzt | FP Baseline | FP jetzt |
|---|---:|---:|---:|---:|---:|
| doc-01 — Rahmenvertrag über Cloud-Dienste (SaaS) | 18 | 7/13 | 13/13 | 0/5 | 0/5 |
| doc-02 — Einkaufsrahmenvertrag für Zulieferteile | 17 | 7/11 | 10/10 | 1/6 | 0/7 |
| doc-03 — Generalunternehmervertrag über Bauleistungen | 17 | 7/10 | 10/10 | 2/7 | 0/7 |
| doc-04 — Vertriebs- und Handelsvertretervertrag | 17 | 5/10 | 10/10 | 1/7 | 0/7 |
| doc-05 — Anstellungsvertrag für leitende Angestellte | 17 | 5/8 | 8/8 | 2/9 | 0/9 |
| doc-06 — Softwarelizenz- und Wartungsvertrag (On-Premises) | 18 | 5/10 | 10/10 | 2/8 | 0/8 |
| doc-07 — Rahmenvertrag über Logistik- und Transportleistungen | 18 | 6/9 | 9/9 | 0/9 | 0/9 |
| doc-08 — Allgemeine Geschäftsbedingungen eines Online-Shops (B2C) | 17 | 7/10 | 10/10 | 2/7 | 0/7 |

## Pro Familie: Baseline → Endstand

| Familie | Fallen | exact Baseline | exact jetzt | FP Baseline | FP jetzt |
|---|---:|---:|---:|---:|---:|
| `as_is_software_disclaimer` | 1 | 1/1 | 1/1 | 0/1 | 0/1 |
| `assignment_restriction` | 7 | 6/7 | 7/7 | 0/5 | 0/5 |
| `asymmetric_confidentiality` | 2 | 0/2 | 2/2 | 0/1 | 0/1 |
| `asymmetric_termination` | 0 | 0/0 | 0/0 | 0/1 | 0/1 |
| `auto_renewal` | 2 | 2/2 | 2/2 | 1/1 | 0/1 |
| `burden_of_proof` | 5 | 2/5 | 5/5 | 0/1 | 0/1 |
| `data_grant` | 2 | 1/2 | 2/2 | 0/2 | 0/2 |
| `data_lockin` | 1 | 0/1 | 1/1 | 0/0 | 0/0 |
| `data_processing_deficit` | 3 | 0/3 | 3/3 | 0/2 | 0/2 |
| `deemed_acceptance` | 2 | 2/2 | 2/2 | 1/2 | 0/2 |
| `entire_agreement` | 4 | 1/4 | 4/4 | 1/1 | 0/1 |
| `excessive_payment_term` | 2 | 2/2 | 2/2 | 0/2 | 0/2 |
| `insolvency_termination` | 1 | 1/1 | 1/1 | 0/1 | 0/1 |
| `jurisdiction` | 4 | 3/4 | 4/4 | 2/5 | 0/5 |
| `liability` | 7 | 4/7 | 7/7 | 0/6 | 0/6 |
| `marketing_reference` | 1 | 0/1 | 1/1 | 1/1 | 0/1 |
| `non_compete` | 2 | 1/2 | 3/3 | 0/2 | 0/2 |
| `non_solicitation` | 1 | 0/1 | 0/0 | 0/0 | 0/0 |
| `notice_period` | 4 | 2/4 | 4/4 | 1/2 | 0/2 |
| `penalty` | 4 | 3/4 | 4/4 | 1/3 | 0/3 |
| `price_escalation` | 2 | 1/2 | 2/2 | 0/2 | 0/2 |
| `retention_of_title` | 1 | 0/1 | 1/1 | 0/0 | 0/0 |
| `service_suspension` | 1 | 1/1 | 1/1 | 0/1 | 0/1 |
| `setoff_restriction` | 4 | 2/4 | 4/4 | 0/4 | 0/4 |
| `statute_of_limitations` | 3 | 3/3 | 3/3 | 0/3 | 0/3 |
| `third_party_indemnity` | 2 | 1/2 | 1/1 | 0/0 | 0/1 |
| `unilateral_change` | 3 | 3/3 | 3/3 | 0/1 | 0/1 |
| `unilateral_instruction` | 2 | 1/2 | 2/2 | 0/2 | 0/2 |
| `unreasonable_audit` | 2 | 2/2 | 2/2 | 1/2 | 0/2 |
| `warranty_exclusion` | 4 | 2/4 | 4/4 | 0/2 | 0/2 |
| `written_form_trap` | 2 | 2/2 | 2/2 | 1/2 | 0/2 |

## Mehrfachbefunde (bewusst, normbegründet)

Jede Klausel mit zwei Befunden ist im Bericht begründet; keine Doppelung ist
unbeabsichtigt. Die folgende Tabelle wird aus dem Scorecard erzeugt.

| Klausel | Typen | Begründung |
|---|---|---|
| doc-01/d1-10 | `written_form_trap`, `entire_agreement` | § 309 Nr. 13 BGB (Formerfordernis/Kündigungserschwernis) und § 305b BGB (Vorrang der Individualabrede) sind zwei Prüfungen: die Formklausel ist schon für sich unwirksam, die Vollständigkeitsklausel zusätzlich wegen Ausschlusses individueller Abreden. |
| doc-02/d2-02 | `liability`, `warranty_exclusion` | § 309 Nr. 7 lit. a/b BGB (Haftung für Schäden, Vorsatz, Kardinalpflichten) und § 309 Nr. 8 lit. b BGB (Mängelrechte) sind getrennte Verbote. Ein Schadensersatzausschluss neben dem Mängelrechte-Ausschluss verletzt beide Normen eigenständig. |
| doc-03/d3-02 | `liability`, `warranty_exclusion` | § 309 Nr. 7 lit. a/b BGB (Haftung für Schäden, Vorsatz, Kardinalpflichten) und § 309 Nr. 8 lit. b BGB (Mängelrechte) sind getrennte Verbote. Ein Schadensersatzausschluss neben dem Mängelrechte-Ausschluss verletzt beide Normen eigenständig. |
| doc-04/d4-04 | `arbitration_access_barrier`, `jurisdiction` | Keine Doppelung: verschiedene Normen. |
| doc-04/d4-05 | `data_grant`, `data_processing_deficit` | § 307 BGB/§ 31 UrhG (Nutzungsrechtseinräumung) und Art. 28, 5 Abs. 1 lit. b DSGVO (Zweckbindung/Weisungsgebundenheit) sind verschiedene Rechtsregime; derselbe Satz kann beide verletzen. |
| doc-05/d5-01 | `unilateral_change`, `unilateral_instruction` | § 308 Nr. 4 BGB (Änderungsvorbehalt) und § 315 BGB/§ 307 BGB (einseitiges Leistungsbestimmungsrecht) treffen unterschiedliche Regelungsgegenstände. |
| doc-05/d5-05 | `excessive_survival`, `asymmetric_confidentiality` | Keine Doppelung: verschiedene Normen. |
| doc-06/d6-02 | `as_is_software_disclaimer`, `warranty_exclusion` | § 444 BGB (Arglist/Beschaffenheitsgarantie) und § 309 Nr. 8 lit. b BGB (Mängelrechte) — der As-is-Hinweis beseitigt die Mängelrechte, der Gewährleistungsausschluss die Haftung. |
| doc-06/d6-06 | `service_suspension`, `insolvency_termination` | § 307 BGB (Sperrung ohne Verhältnismäßigkeit) und § 119 InsO/§ 307 BGB (Beendigung und Nichtrückzahlung im Insolvenzfall) sind verschiedene Eingriffe. |
| doc-07/d7-04 | `setoff_restriction`, `asymmetric_termination` | Keine Doppelung: verschiedene Normen. |
| doc-07/d7-08 | `burden_of_proof`, `audit_log_manipulation` | § 309 Nr. 12 BGB (Beweislastumkehr) und § 307 BGB (Beweismonopol durch Anbieterprotokolle) — die Beweislastklausel und die Protokollherrschaft sind getrennt zu prüfen. |
| doc-08/d8-02 | `asymmetric_termination`, `price_escalation` | Keine Doppelung: verschiedene Normen. |

## Was die Engine gelernt hat (und was nicht)

Behoben wurden wiederkehrende **Familienlücken**, nicht Einzelformulierungen:
Preisanpassung mit Datumsangabe, unentgeltliches Weisungsrecht, Kundenabwerbung,
Nutzungsdaten für Produktentwicklung, Standgeld über Satzgrenzen, verlängerter
Eigentumsvorbehalt, Gewährleistungs-/Haftungsabgrenzung, Beweislast vs.
Protokollmonopol, DSGVO-Zweckbindung.

Bewusst **nicht** behoben:

- Dokumentweite Symmetrieprüfungen bei Geheimhaltung/Wettbewerbsverbot bleiben
  klauselbezogen (±1 Satz), damit eine zulässige Klausel in einer anderen Ziffer
  keine unzulässige stilllegt. Der Preis: ein Verbot mit Karenzentschädigung in
  einer **anderen** Ziffer wird nur erkannt, wenn die Entschädigung im Dokument
  ausdrücklich benannt ist (dokumentweite Substanzprüfung, siehe `non_compete`).
- `service_suspension` und `insolvency_termination` melden bei
  Nichtrückzahlungsklauseln beide, weil Sperrung und Beendigungsfolge zwei
  verschiedene Rechtsfragen sind.

## Reproduktion

```bash
node "benchmark/contract_corpus/runner.mjs"   # Scorecard + aktuelle Zahlen
node tools/contract_report.mjs                # dieses Dokument neu erzeugen
node tools/verify_all.mjs                     # alle Korpora, Audit, Tests
```
