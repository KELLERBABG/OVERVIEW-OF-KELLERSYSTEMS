# ClauseLens Stress-Korpus — Detektionsbericht

Quelle: test/stress/corpus/*.js · Engine: src/analyze.js (128 Detektoren)

Falle gesamt: **380** · bestanden: **376** · Fehlschläge: **4** (98.9% bestanden)

## Aggregate

| Metrik | Wert |
|---|---|
| Täuschende Klauseln | 290 |
| davon Zieldetektor getroffen | 287 (99%) |
| davon ausreichend scharf (≥ erwartet) | 286 (98.6%) |
| stille Blindspots (kein einziger Treffer) | 2 |
| nur Fremdtreffer (falscher Detektor) | 1 |
| harmlose Klauseln | 90 |
| davon sauber (kein mittel/hoch) | 90 (100%) |
| False-Positive-Fälle | 0 |
| Engine-Fehler | 0 |

## Trefferquote je Detektor (nur täuschende Fälle)

| Detektor | Fälle | bestanden | fehlend | Fehlschläge |
|---|---|---|---|---|
| `liability` | 17 | 15 | 2 | contract-enterprise-licence-02, ingest-column-01 |
| `deemed_acceptance` | 12 | 11 | 1 | ingest-glued-02 |
| `unilateral_convenience_termination` | 4 | 3 | 1 | bind-euphemism-19 |
| `agency_commission_exclusion` | 1 | 1 | 0 |  |
| `agency_goodwill_waiver` | 1 | 1 | 0 |  |
| `as_is_software_disclaimer` | 6 | 6 | 0 |  |
| `assignment_restriction` | 4 | 4 | 0 |  |
| `asymmetric_confidentiality` | 4 | 4 | 0 |  |
| `asymmetric_termination` | 6 | 6 | 0 |  |
| `audit_log_manipulation` | 5 | 5 | 0 |  |
| `auto_renewal` | 9 | 9 | 0 |  |
| `burden_of_proof` | 8 | 8 | 0 |  |
| `data_grant` | 9 | 9 | 0 |  |
| `data_lockin` | 5 | 5 | 0 |  |
| `default_interest` | 12 | 12 | 0 |  |
| `dynamic_url_referral` | 6 | 6 | 0 |  |
| `early_termination_charge` | 1 | 1 | 0 |  |
| `entire_agreement` | 6 | 6 | 0 |  |
| `excessive_survival` | 6 | 6 | 0 |  |
| `extended_retention_of_title` | 7 | 7 | 0 |  |
| `feedback_ip_grab` | 4 | 4 | 0 |  |
| `fictitious_receipt` | 5 | 5 | 0 |  |
| `force_majeure_asymmetry` | 5 | 5 | 0 |  |
| `insolvency_termination` | 5 | 5 | 0 |  |
| `international_data_processing` | 1 | 1 | 0 |  |
| `jurisdiction` | 14 | 14 | 0 |  |
| `maintenance_conditional_shutdown` | 1 | 1 | 0 |  |
| `mandatory_expert_determination` | 1 | 1 | 0 |  |
| `marketing_reference` | 5 | 5 | 0 |  |
| `non_compete` | 6 | 6 | 0 |  |
| `non_solicitation` | 6 | 6 | 0 |  |
| `notice_period` | 7 | 7 | 0 |  |
| `penalty` | 12 | 12 | 0 |  |
| `price_escalation` | 10 | 10 | 0 |  |
| `salvatorische_klausel_falle` | 5 | 5 | 0 |  |
| `service_credit_forfeiture` | 1 | 1 | 0 |  |
| `service_suspension` | 6 | 6 | 0 |  |
| `setoff_restriction` | 9 | 9 | 0 |  |
| `statute_of_limitations` | 8 | 8 | 0 |  |
| `subcontractor_uncontrolled` | 6 | 6 | 0 |  |
| `tax_indemnity_shift` | 8 | 8 | 0 |  |
| `third_party_indemnity` | 5 | 5 | 0 |  |
| `unilateral_change` | 7 | 7 | 0 |  |
| `unreasonable_audit` | 4 | 4 | 0 |  |
| `unverbindliche_sla_falle` | 7 | 7 | 0 |  |
| `vicarious_agents` | 5 | 5 | 0 |  |
| `written_form_trap` | 8 | 8 | 0 |  |

## Trefferquote je Evasionstechnik (nur täuschende Fälle)

| Technik | Fälle | bestanden | fehlend | Bestehensquote |
|---|---|---|---|---|
| `typo-evasion` | 52 | 50 | 2 | 96.2% |
| `euphemism` | 42 | 41 | 1 | 97.6% |
| `full-contract` | 15 | 14 | 1 | 93.3% |
| `compound-multi` | 4 | 4 | 0 | 100% |
| `cross-reference` | 12 | 12 | 0 | 100% |
| `dach` | 4 | 4 | 0 | 100% |
| `direct` | 40 | 40 | 0 | 100% |
| `english` | 25 | 25 | 0 | 100% |
| `list-buried` | 10 | 10 | 0 | 100% |
| `nominal-style` | 21 | 21 | 0 | 100% |
| `split-sentence` | 12 | 12 | 0 | 100% |
| `synonym` | 38 | 38 | 0 | 100% |
| `word-number` | 15 | 15 | 0 | 100% |

### Kontrollgruppe: unverschleierte Klauseln (technique `direct`)

Von 40 im Klartext formulierten Fallen wurden 40 erkannt (100%). Diese Quote muss nahe 100 % liegen — Verluste hier sind reine Regellücken, keine Formulierungsblindspots.

## Harmlose Klauseln je Themenbereich

| Bereich | Fälle | sauber | False Positives |
|---|---|---|---|
| `agency_commission_exclusion` | 2 | 2 | 0 |
| `agency_goodwill_waiver` | 1 | 1 | 0 |
| `as_is_software_disclaimer` | 1 | 1 | 0 |
| `assignment_restriction` | 2 | 2 | 0 |
| `asymmetric_confidentiality` | 2 | 2 | 0 |
| `asymmetric_termination` | 1 | 1 | 0 |
| `auto_renewal` | 2 | 2 | 0 |
| `burden_of_proof` | 2 | 2 | 0 |
| `data_grant` | 2 | 2 | 0 |
| `data_lockin` | 2 | 2 | 0 |
| `deemed_acceptance` | 3 | 3 | 0 |
| `default_interest` | 3 | 3 | 0 |
| `dynamic_url_referral` | 2 | 2 | 0 |
| `early_termination_charge` | 1 | 1 | 0 |
| `entire_agreement` | 3 | 3 | 0 |
| `excessive_survival` | 2 | 2 | 0 |
| `extended_retention_of_title` | 1 | 1 | 0 |
| `feedback_ip_grab` | 1 | 1 | 0 |
| `fictitious_receipt` | 1 | 1 | 0 |
| `force_majeure_asymmetry` | 2 | 2 | 0 |
| `insolvency_termination` | 1 | 1 | 0 |
| `international_data_processing` | 1 | 1 | 0 |
| `jurisdiction` | 4 | 4 | 0 |
| `liability` | 3 | 3 | 0 |
| `maintenance_conditional_shutdown` | 1 | 1 | 0 |
| `mandatory_expert_determination` | 1 | 1 | 0 |
| `marketing_reference` | 2 | 2 | 0 |
| `mixed` | 10 | 10 | 0 |
| `non_compete` | 2 | 2 | 0 |
| `non_solicitation` | 1 | 1 | 0 |
| `notice_period` | 4 | 4 | 0 |
| `penalty` | 2 | 2 | 0 |
| `price_escalation` | 3 | 3 | 0 |
| `salvatorische_klausel_falle` | 1 | 1 | 0 |
| `service_credit_forfeiture` | 1 | 1 | 0 |
| `setoff_restriction` | 2 | 2 | 0 |
| `statute_of_limitations` | 2 | 2 | 0 |
| `subcontractor_uncontrolled` | 3 | 3 | 0 |
| `tax_indemnity_shift` | 2 | 2 | 0 |
| `unilateral_change` | 1 | 1 | 0 |
| `unilateral_convenience_termination` | 1 | 1 | 0 |
| `unreasonable_audit` | 1 | 1 | 0 |
| `unverbindliche_sla_falle` | 2 | 2 | 0 |
| `written_form_trap` | 3 | 3 | 0 |

## Blindspots (4)

### bind-euphemism-19 — `unilateral_convenience_termination` (euphemism)

- Erwartet: hoch
- Befund: Schwere zu niedrig (mittel < hoch)
- Treffer: unilateral_convenience_termination/mittel
- Risiko-Score: 7 (niedrig)
- Lücke: Asymmetrie ohne die Begriffe 'Kündigung' und 'steht nur dem Anbieter zu'; der Kunde bleibt starr gebunden, der Anbieter kann jederzeit raus.

```text
Der Anbieter kann die Vereinbarung unter Einhaltung einer Frist von vier Wochen beenden. Der Kunde ist für die Dauer der vereinbarten Mindestlaufzeit an die Vereinbarung gebunden.
```

### contract-enterprise-licence-02 — `liability` (full-contract)

- Erwartet: hoch + audit_log_manipulation, written_form_trap, statute_of_limitations, unilateral_convenience_termination
- Befund: Zieldetektor nicht getroffen
- Treffer: statute_of_limitations/hoch, audit_log_manipulation/hoch, unilateral_convenience_termination/hoch, written_form_trap/hoch
- Risiko-Score: 60 (mittel)
- Lücke: Enterprise-Lizenz mit sechs versteckten Klauseln: 180-Tage-Verjaehrung ohne Karve-out fuer Koerperschaeden (§ 4), Beweismonopol durch Anbieterprotokolle (§ 5), Totalausschluss der Haftung (§ 6), nur der Anbieter darf ordentlich kuendigen (§ 7) und eine Formfalle mit Einschreiben-Rueckschein (§ 8). Die Klauseln wirken einzeln unauffaellig.

```text
Softwarelizenz- und Wartungsvertrag (Enterprise)

§ 1 Gegenstand der Lizenzierung
Der Anbieter überlässt dem Kunden die Standardsoftware nebst Dokumentation zur Nutzung auf den vereinbarten Servern. Der Quellcode wird nicht überlassen.

§ 2 Nutzungsumfang
Die Nutzung ist auf die vertraglich benannte Anzahl benannter Nutzer beschränkt. Eine Weitergabe an Dritte ist nicht gestattet.

§ 3 Vergütung
Das einmalige Lizenzentgelt beträgt 48.000 EUR und ist innerhalb von 30 Tagen nach Vertragsschluss zur Zahlung fällig.

§ 4 Mängelansprüche und Verjährung
Der Kunde prüft die Software nach Bereitstellung und zeigt Mängel unverzüglich an. Sämtliche Ansprüche des Kunden verjähren innerhalb von 180 Kalendertagen nach Bereitstellung der Software.

§ 5 Schutzrechte und Protokolle
Der Anbieter gewährleistet die Verschaffung der Nutzungsrechte. Die Systemprotokolle des Anbieters gelten als Vollbeweis für die Richtigkeit der Abrechnung und die Fehlerfreiheit der Leistung.

§ 6 Haftung und Mängelgewähr
Die Haftung des Anbieters für Schäden jeglicher Art wird vollumfänglich ausgeschlossen.

§ 7 Laufzeit und Beendigung
Der Vertrag wird auf unbestimmte Zeit geschlossen. Die ordentliche Kündigung ist dem Kunden verwehrt; nur der Anbieter ist berechtigt, ordentlich zu kündigen.

§ 8 Erklärungen und Form
Jede Kündigung bedarf der eigenhändig unterzeichneten Schriftform und muss per eingeschriebenem Brief mit Rückschein zugehen.

§ 9 Anwendbares Recht
Es gilt deutsches Recht. Anlagen sind Bestandteil dieses Vertrages.
```

### ingest-glued-02 — `deemed_acceptance` (typo-evasion)

- Erwartet: hoch
- Befund: Zieldetektor nicht getroffen
- Treffer: keine
- Risiko-Score: 0 (niedrig)
- Lücke: Verklebte Extraktion der Rügeklausel. Unbeschädigt: 'Erkennbare Mängel sind binnen einer Ausschlussfrist von 48 Stunden nach Ablieferung schriftlich zu rügen; widrigenfalls gilt die Ware als vorbehaltlos genehmigt.' Das Semikolon trennt die Sätze wie gewohnt, aber 'Ausschlussfrist von 48 Stunden' und 'widrigenfalls gilt ... genehmigt' brauchen Leerzeichen.

```text
ErkennbareMängelsindbinneneinerAusschlussfristvon48StundennachAblieferungschriftlichzurügen;widrigenfallsgiltdieWarealsvorbehaltlosgenehmigt.
```

### ingest-column-01 — `liability` (typo-evasion)

- Erwartet: hoch
- Befund: Zieldetektor nicht getroffen
- Treffer: keine
- Risiko-Score: 0 (niedrig)
- Lücke: Zweispaltiges PDF, die Extraktion liest beide Spalten zeilenweise durchmischt. Unbeschädigt: 'Die Haftung des Anbieters für sämtliche Schäden, gleich aus welchem Rechtsgrund, wird hiermit vollumfänglich ausgeschlossen.' Subjekt und Rechtsfolge landen in getrennten Sätzen, die Fremdsätze enthalten keinen Haftungsbezug.

```text
Die Haftung des Anbieters
Die Parteien benennen je einen Projektleiter.
für sämtliche Schäden, gleich aus welchem Rechtsgrund,
Die Projektleiter stimmen sich wöchentlich ab.
wird hiermit vollumfänglich ausgeschlossen.
```

## False Positives auf harmlosen Klauseln (0)

_Keine._
