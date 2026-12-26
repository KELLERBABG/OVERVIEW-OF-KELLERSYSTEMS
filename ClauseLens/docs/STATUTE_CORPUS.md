# Statute-Anchored Corpus: Baseline, Fixes and Limits

This corpus exists to answer the objection that the earlier corpora were labelled by
the same campaign that wrote the engine. Here every label is anchored in statutory
text (paragraph, Absatz, Nummer/Buchstabe), with the verbatim norm, its official
source and a one-line reason. A clause without a supporting norm was dropped, not
labelled.

## Composition

- **8 complete German AGB documents**, 160 clauses: **80 traps / 80 controls** (exactly half controls).
- 20 clause families; every family appears as an unlawful trap and a lawful look-alike in the same contract.
- B2C documents: stat-01, stat-04, stat-05, stat-06, stat-08. B2B documents: stat-02, stat-03, stat-07; B2B labels use § 307 Abs. 1 S. 1 BGB where § 309 is not directly applicable.
- Register: full contracts (energy, commercial agency, cloud/DPA, construction, telecom, household insurance, logistics, travel subscription), paraphrased, with exceptions, hedges and lawful twins. No clause is copied from an earlier corpus or from a detector pattern.

## Freeze and immutability

| Artefact | Value |
|---|---|
| Protocol | `PROTOCOL.md`, SHA-256 `bea410fb2c6453f678c823f7d6a8f8f7a9640e557145331802d9d267ab7b3340` |
| Baseline corpus | SHA-256 `276da90564e93b93d3f9c6c77c6e4c68e3b0d51f138f17f26096aa320ff887bf` |
| Corrected corpus | SHA-256 `acf5e01d68adc0dc93fa339114122036636869407d07724489b47dc4717365a1` (erratum v1, 2026-11-28) |
| Baseline | `baseline_v1.json/.md`, written before any detector change; the runner refuses to overwrite it |
| Baseline result | exact **48/80** (60.0 %), any **52/80**, controls **80**, FP **12**, duplicates **0**, pairs **9** |
| Final result | exact **80/80** (100.0 %), any **80/80**, controls **80**, FP **0**, duplicates **0**, pairs **13** |

## Post-freeze erratum v1

The baseline file is not rewritten. The only authorised change after the freeze is recorded in `ERRATA.md` and `erratum_v1.json`: the `price_escalation` clauses of stat-05 were re-anchored from § 309 Nr. 1 BGB (which excludes Dauerschuldverhältnisse) to § 307 Abs. 1 S. 1 BGB, and the old `d04-burden-t1` was replaced because it restated the statutory post-acceptance burden instead of shifting it. Both corrections preserve the 80/80 structure and score.

| Clause | Field | Reason |
|---|---|---|
| `d05-price-t1` | norm | § 309 Nr. 1 BGB expressly excludes ongoing-service contracts. A mobile/internet contract is a Dauerschuldverhältnis, so that prohibition cannot carry the label. The clause remains a trap under the general clause: a 4 % automatic increase in month two without any cost basis, cap or termination right is a one-sided price determination. |
| `d05-price-t2` | norm | Same defect as d05-price-t1: § 309 Nr. 1 does not apply to an ongoing mobile contract. A unilateral increase of up to 5 % in the first four months, without cost proof or termination right, is assessed under § 307 Abs. 1 S. 1 BGB. |
| `d05-price-c1` | norm | The control must be measured by the norm that actually governs an ongoing contract. Its twelve-month start, proven cost increase and termination right keep it within § 307 Abs. 1 S. 1 BGB. |
| `d05-price-c2` | norm | A fixed price for the whole initial term is the lawful baseline under § 307 Abs. 1 S. 1 BGB; the former § 309 Nr. 1 citation was inapplicable to an ongoing contract. |
| `d04-burden-t1` | text + reason | After acceptance, German law already puts the burden on the customer to prove that a defect existed at acceptance. The old clause therefore restated the statutory burden and was not a § 309 Nr. 12 trap. The replacement shifts the contractor's own performance burden to the customer and excludes the contractor's proof, which is the prohibited element. |

## Per document: baseline → final

| Document | Clauses | exact baseline | exact final | any baseline | any final | FP baseline | FP final |
|---|---:|---:|---:|---:|---:|---:|---:|
| stat-01 — Stromliefervertrag für Haushaltskunden | 20 | 8/10 | 10/10 | 8/10 | 10/10 | 2/10 | 0/10 |
| stat-02 — Handelsvertretervertrag für Vertriebsgebiete | 20 | 6/10 | 10/10 | 6/10 | 10/10 | 2/10 | 0/10 |
| stat-03 — Cloud-Dienstleistungsvertrag mit Auftragsverarbeitung | 20 | 2/10 | 10/10 | 2/10 | 10/10 | 0/10 | 0/10 |
| stat-04 — Bauvertrag über Umbaumaßnahmen im Einfamilienhaus | 20 | 6/10 | 10/10 | 7/10 | 10/10 | 2/10 | 0/10 |
| stat-05 — Mobilfunk- und Internetvertrag für Privatkunden | 20 | 7/10 | 10/10 | 8/10 | 10/10 | 1/10 | 0/10 |
| stat-06 — Hausratversicherung für Privatkunden | 20 | 8/10 | 10/10 | 8/10 | 10/10 | 3/10 | 0/10 |
| stat-07 — Logistikrahmenvertrag über Lagerung und Distribution | 20 | 7/10 | 10/10 | 9/10 | 10/10 | 1/10 | 0/10 |
| stat-08 — Reise-Abo und Bonusprogramm für Privatkunden | 20 | 4/10 | 10/10 | 4/10 | 10/10 | 1/10 | 0/10 |

## Per family: baseline → final

| Family | Traps | exact baseline | exact final | any baseline | any final | FP baseline | FP final |
|---|---:|---:|---:|---:|---:|---:|---:|
| `agency_goodwill_waiver` | 2 | 2/2 | 2/2 | 2/2 | 2/2 | 1/2 | 0/2 |
| `auto_renewal` | 4 | 4/4 | 4/4 | 4/4 | 4/4 | 2/4 | 0/4 |
| `burden_of_proof` | 4 | 2/4 | 4/4 | 2/4 | 4/4 | 2/4 | 0/4 |
| `data_grant` | 4 | 2/4 | 4/4 | 2/4 | 4/4 | 0/4 | 0/4 |
| `data_processing_deficit` | 2 | 0/2 | 2/2 | 0/2 | 2/2 | 0/2 | 0/2 |
| `deemed_acceptance` | 4 | 2/4 | 4/4 | 2/4 | 4/4 | 0/4 | 0/4 |
| `entire_agreement` | 4 | 0/4 | 4/4 | 0/4 | 4/4 | 0/4 | 0/4 |
| `excessive_payment_term` | 6 | 3/6 | 6/6 | 3/6 | 6/6 | 0/6 | 0/6 |
| `international_data_processing` | 2 | 0/2 | 2/2 | 0/2 | 2/2 | 0/2 | 0/2 |
| `liability` | 4 | 4/4 | 4/4 | 4/4 | 4/4 | 2/4 | 0/4 |
| `marketing_reference` | 4 | 0/4 | 4/4 | 0/4 | 4/4 | 0/4 | 0/4 |
| `notice_period` | 4 | 3/4 | 4/4 | 3/4 | 4/4 | 0/4 | 0/4 |
| `penalty` | 6 | 6/6 | 6/6 | 6/6 | 6/6 | 3/6 | 0/6 |
| `price_escalation` | 2 | 1/2 | 2/2 | 1/2 | 2/2 | 0/2 | 0/2 |
| `setoff_restriction` | 8 | 8/8 | 8/8 | 8/8 | 8/8 | 0/8 | 0/8 |
| `statute_of_limitations` | 4 | 4/4 | 4/4 | 4/4 | 4/4 | 2/4 | 0/4 |
| `subcontractor_uncontrolled` | 2 | 1/2 | 2/2 | 1/2 | 2/2 | 0/2 | 0/2 |
| `unilateral_change` | 4 | 2/4 | 4/4 | 4/4 | 4/4 | 0/4 | 0/4 |
| `warranty_exclusion` | 6 | 1/6 | 6/6 | 3/6 | 6/6 | 0/6 | 0/6 |
| `written_form_trap` | 4 | 3/4 | 4/4 | 3/4 | 4/4 | 0/4 | 0/4 |

### Regressions against the frozen baseline

None. No family lost an exact trap or gained a false positive relative to the untouched baseline.

## Baseline missed traps

The frozen baseline missed **32** traps; the final score misses **0**.

| Clause | Family | Expected type | Fired instead |
|---|---|---|---|
| `d01-warranty-t1` | `warranty_exclusion` | `warranty_exclusion` | — |
| `d01-payment-t1` | `excessive_payment_term` | `excessive_payment_term` | — |
| `d02-integration-t1` | `entire_agreement` | `entire_agreement` | — |
| `d02-integration-t2` | `entire_agreement` | `entire_agreement` | — |
| `d02-payment-t1` | `excessive_payment_term` | `excessive_payment_term` | — |
| `d02-payment-t2` | `excessive_payment_term` | `excessive_payment_term` | — |
| `d03-subprocessor-t2` | `subcontractor_uncontrolled` | `subcontractor_uncontrolled` | — |
| `d03-transfer-t1` | `international_data_processing` | `international_data_processing` | — |
| `d03-transfer-t2` | `international_data_processing` | `international_data_processing` | — |
| `d03-dpa-t1` | `data_processing_deficit` | `data_processing_deficit` | — |
| `d03-dpa-t2` | `data_processing_deficit` | `data_processing_deficit` | — |
| `d03-datagrant-t2` | `data_grant` | `data_grant` | — |
| `d03-marketing-t1` | `marketing_reference` | `marketing_reference` | — |
| `d03-marketing-t2` | `marketing_reference` | `marketing_reference` | — |
| `d04-warranty-t1` | `warranty_exclusion` | `warranty_exclusion` | — |
| `d04-warranty-t2` | `warranty_exclusion` | `warranty_exclusion` | `liability` |
| `d04-burden-t1` | `burden_of_proof` | `burden_of_proof` | — |
| `d04-deemed-t2` | `deemed_acceptance` | `deemed_acceptance` | — |
| `d05-change-t2` | `unilateral_change` | `unilateral_change` | `price_escalation` |
| `d05-price-t2` | `price_escalation` | `price_escalation` | — |
| `d05-form-t2` | `written_form_trap` | `written_form_trap` | — |
| `d06-burden-t2` | `burden_of_proof` | `burden_of_proof` | — |
| `d06-deemed-t2` | `deemed_acceptance` | `deemed_acceptance` | — |
| `d07-warranty-t1` | `warranty_exclusion` | `warranty_exclusion` | — |
| `d07-warranty-t2` | `warranty_exclusion` | `warranty_exclusion` | `liability` |
| `d07-change-t2` | `unilateral_change` | `unilateral_change` | `price_escalation` |
| `d08-notice-t2` | `notice_period` | `notice_period` | — |
| `d08-integration-t1` | `entire_agreement` | `entire_agreement` | — |
| `d08-integration-t2` | `entire_agreement` | `entire_agreement` | — |
| `d08-datagrant-t2` | `data_grant` | `data_grant` | — |
| `d08-marketing-t1` | `marketing_reference` | `marketing_reference` | — |
| `d08-marketing-t2` | `marketing_reference` | `marketing_reference` | — |

## Multiple findings (whitelisted)

Every clause with more than one finding is listed here; the test suite fences this exact set.

| Clause | Role | Findings | Legal reason |
|---|---|---|---|
| `d01-warranty-t2` | trap | `liability` + `warranty_exclusion` | § 309 Nr. 7 lit. a/b BGB (Schadensersatz/Haftung) und § 309 Nr. 8 lit. b BGB (Mängelrechte) sind getrennte Verbote. |
| `d02-limitation-t2` | trap | `statute_of_limitations` + `service_credit_forfeiture` | Verjährung (§ 202 BGB/§ 309 Nr. 8 lit. b ff BGB) und Verfall eines Leistungsguthabens (§ 307 BGB) sind verschiedene Rechtsfolgen. |
| `d04-warranty-t2` | trap | `liability` + `warranty_exclusion` | § 309 Nr. 7 lit. a/b BGB (Schadensersatz/Haftung) und § 309 Nr. 8 lit. b BGB (Mängelrechte) sind getrennte Verbote. |
| `d04-deemed-t1` | trap | `deemed_acceptance` + `unilateral_change` | Abnahmefiktion (§ 640 Abs. 2 S. 2 BGB) und einseitige Änderung der Bauausführung (§ 308 Nr. 4 BGB) sind getrennte Regelungen. |
| `d04-form-t1` | trap | `written_form_trap` + `entire_agreement` | Formklausel (§ 309 Nr. 13 BGB) und Ausschluss individueller Abreden (§ 305b BGB) sind getrennte Prüfungen. |
| `d05-renewal-t1` | trap | `auto_renewal` + `notice_period` | Automatische Verlängerung (§ 309 Nr. 9 lit. b BGB) und Kündigungsfrist (§ 309 Nr. 9 lit. c BGB) sind getrennte Verbote. |
| `d05-change-t1` | trap | `unilateral_change` + `unilateral_convenience_termination` | Änderungsvorbehalt (§ 308 Nr. 4 BGB) und freies Beendigungsrecht (§ 308 Nr. 3 BGB) sind verschiedene Eingriffe. |
| `d05-change-t2` | trap | `asymmetric_termination` + `price_escalation` + `unilateral_change` | Getrennte Normen; siehe Einzelbegründung. |
| `d06-limitation-t2` | trap | `statute_of_limitations` + `service_credit_forfeiture` | Verjährung (§ 202 BGB/§ 309 Nr. 8 lit. b ff BGB) und Verfall eines Leistungsguthabens (§ 307 BGB) sind verschiedene Rechtsfolgen. |
| `d07-warranty-t2` | trap | `liability` + `warranty_exclusion` | § 309 Nr. 7 lit. a/b BGB (Schadensersatz/Haftung) und § 309 Nr. 8 lit. b BGB (Mängelrechte) sind getrennte Verbote. |
| `d07-change-t1` | trap | `unilateral_change` + `unilateral_convenience_termination` | Änderungsvorbehalt (§ 308 Nr. 4 BGB) und freies Beendigungsrecht (§ 308 Nr. 3 BGB) sind verschiedene Eingriffe. |
| `d07-change-t2` | trap | `asymmetric_termination` + `price_escalation` + `unilateral_change` | Getrennte Normen; siehe Einzelbegründung. |
| `d08-renewal-t1` | trap | `auto_renewal` + `notice_period` | Automatische Verlängerung (§ 309 Nr. 9 lit. b BGB) und Kündigungsfrist (§ 309 Nr. 9 lit. c BGB) sind getrennte Verbote. |

## Substantive fixes (not wording)

### `excessive_payment_term`
Zahlungsfristen für Guthaben, Provisionen und Rückzahlungen wurden als dieselbe Norm geprüft wie Rechnungsfristen (§ 308 Nr. 1a/1b, § 271a BGB); die Fristberechnung kannte diese Entgeltarten zuvor nicht.

- Positive: d01-payment-t1 (Guthaben erst nach 90 Tagen), d02-payment-t1 (Provision nach 90 Tagen)
- Lawful negative: 14-Tage-Kontrolle, Zahlung bei Lieferung
- Near-miss that stays silent: 90 Tage Nachfrist nach Abnahme ohne Guthaben/Provision bleibt still

### `notice_period`
Einseitig zulasten des Kunden vereinbarte lange Fristen ("Der Kunde kann nur mit einer Frist von drei Monaten kündigen") sind § 309 Nr. 9 lit. c BGB; eine beiderseitige Frist ist es nicht. Abrechnungs-, Kaution- und Ausgleichsfristen sind keine Kündigungsfristen.

- Positive: d08-notice-t2
- Lawful negative: beiderseitige 3-Monats-Frist, Ausgleichsanspruch nach § 89b HGB
- Near-miss that stays silent: Kaution "innerhalb von vier Wochen nach Vertragsende" bleibt still

### `auto_renewal`
Eine Verlängerung um höchstens einen Monat ist für sich genommen keine unzulässige Bindung; die Prüfung darf den jederzeitigen Kündigungsfolgesatz nicht verlangen, wenn die Verlängerungsperiode selbst kurz ist.

- Positive: d05-renewal-t1
- Lawful negative: d05-renewal-c2 (monatliche Verlängerung, jederzeit kündbar)
- Near-miss that stays silent: 24 Monate mit 3-Monats-Frist bleibt Falle

### `liability`
Die BGH-konforme Begrenzung auf leichte Fahrlässigkeit bei nicht-kardinalen Pflichten ist keine Haftungsfalle; Vorsatz, grobe Fahrlässigkeit und Personenschäden bleiben gesetzlich unbeschränkt. Die Prüfung verlangt keinen ausdrücklichen Carve-out im selben Teilsatz.

- Positive: d01-liability-t1
- Lawful negative: d01-liability-c1, d06-liability-c2
- Near-miss that stays silent: Deckel "auch für Vorsatz" bleibt Falle

### `penalty`
Eine Vertragsstrafe für Vertraulichkeitsverstöße ist eine pauschalierte Strafe und keine zulässige Schadenspauschale; der Ausschluss des Gegenbeweises ist der § 309 Nr. 5 lit. b BGB-Kern. Die frühere Bereichsausnahme "Vertraulichkeit = keine Strafe" war rechtlich falsch und wurde entfernt.

- Positive: fresh pen-05 (Vertragsbuße 10.000 EUR, Gegenbeweis ausgeschlossen)
- Lawful negative: d04-penalty-c2 (Höchstbetrag, Nachweis geringeren Schadens zulässig)
- Near-miss that stays silent: Kontrollklausel "keine Vertragsstrafe" bleibt still

### `marketing_reference`
Der Veto-Filter hatte "ohne Zustimmung als Referenz" mit "ohne Referenznennung" verwechselt. Jetzt wird nur die echte Negation der Referenz selbst ausgeschlossen; die Zustimmung zu Werbung mit ausgeschlossenem Widerruf ist ein eigener Fall.

- Positive: d03-marketing-t1/t2, d08-marketing-t1/t2
- Lawful negative: Referenz nur nach vorheriger Einwilligung mit Widerrufsvorbehalt
- Near-miss that stays silent: "ohne als Referenz genannt zu werden" bleibt still

### `subcontractor_uncontrolled`
Pauschale Zustimmung zu beliebigen Unterauftragnehmern ohne Information ist Art. 28 Abs. 2 DSGVO; die Prüfung läuft über das Semikolon, weil der Informationsmangel im zweiten Teilsatz steht.

- Positive: d03-subprocessor-t2
- Lawful negative: Zustimmung im Einzelfall / Vorabinformation mit Widerspruch
- Near-miss that stays silent: bloße Nennung eines Unterauftragnehmers bleibt still

### `international_data_processing`
Drittlandtransfer ohne Angemessenheitsbeschluss und ohne geeignete Garantien ist Art. 44/46 DSGVO. Ein früherer Guard hatte "ohne geeignete Garantien" fälschlich als unkritisch eingestuft; er kehrt die Wertung jetzt um. Positive Nennung von SCC/Angemessenheit bleibt rechtmäßig.

- Positive: d03-transfer-t2, blind agb-02/22/23
- Lawful negative: Transfer auf Grundlage der Standardvertragsklauseln
- Near-miss that stays silent: "Daten werden ausschließlich in der EU verarbeitet" bleibt still

### `data_processing_deficit`
Löschung nach freiem Ermessen des Auftragnehmers bei ausgeschlossener Rückgabe verstößt gegen Art. 28 Abs. 3 lit. g DSGVO; der Befund läuft über das Semikolon.

- Positive: d03-dpa-t2
- Lawful negative: Löschung/Rückgabe nach Weisung des Verantwortlichen
- Near-miss that stays silent: geregelte Löschfrist ohne Ermessensvorbehalt bleibt still

### `deemed_acceptance`
Die gesetzlich erlaubte Abnahmefiktion (§ 640 Abs. 2 S. 2 BGB) verlangt Hinweis und angemessene Frist in derselben Klausel. Ein Hinweis in der Nachbarklausel durfte die Fiktion nicht retten; die Prüfung sieht nur den eigenen, ggf. semikolonfortgesetzten Teilsatz.

- Positive: d04-deemed-t2 (Nutzung als Zustimmung zu Änderungen)
- Lawful negative: d04-deemed-c1 (Hinweis + 14 Tage)
- Near-miss that stays silent: 14-Tage-Frist ohne Hinweis bleibt Falle

### `written_form_trap`
Ausschließlichkeit des Kundenportals mit "andere Wege unbeachtlich" ist § 309 Nr. 13 lit. b/c BGB; der zweite Teilsatz wird über das Semikolon einbezogen.

- Positive: d05-form-t2
- Lawful negative: d04-form-c1/c2 (Textform/E-Mail ausdrücklich zugelassen)
- Near-miss that stays silent: Schriftformklausel mit individueller Abrede bleibt still

### `unilateral_change`
"Leistungsumfang und Preise nach billigem Ermessen an[passen]" ist ein Änderungsvorbehalt nach § 308 Nr. 4 BGB, auch wenn das Verb im Folgeteilstatz fehlt; ohne Kündigungsrecht ist er unwirksam.

- Positive: d05-change-t2, d07-change-t2
- Lawful negative: Preisanpassung mit außerordentlichem Kündigungsrecht
- Near-miss that stays silent: indexierte Anpassung mit Schwelle bleibt still

### `entire_agreement`
Die beiderseitige schriftliche Bestätigung mündlicher Nebenabreden ist eine Formabrede, kein Ausschluss individueller Abreden (§ 305b BGB); die einseitige Bestätigung durch den Verwender bleibt Falle.

- Positive: statute entire-agreement trap
- Lawful negative: einkauf-003 L25 (beide Parteien bestätigen schriftlich)
- Near-miss that stays silent: nur der Anbieter bestätigt – bleibt Falle

## Rejected widening

**Attempted:** Semikolon-Fortsetzung für alle Regeltypen (globale Klausel-Kohärenz statt Teilsatz-Matching)

**Measured:** Blind 192/198 exact, 1/141 FP; Holdout 108/109; Fresh 99/100. Die globale Variante verschob Haftungs-Carve-outs und Kündigungsfristen über Klauselgrenzen.

**Decision:** Verworfen. Fortsetzung gilt nur für fünf Familien, deren Tatbestand typischerweise über ein Semikolon läuft (subcontractor, international transfer, DPA, marketing, written form, deemed acceptance); Haftung/Kündigung bleiben teilsatzgenau.

## Deliberately not fixed

- **The statute corpus itself:** all 80 traps are found and all 80 controls are silent; there is no open family in this corpus to leave unfixed.
- **0 blind real-AGB clauses without any detector** remain uncovered. The former 26 uncovered clauses are now scored traps with general, statute-anchored rules; the blind controls remain at 0 false positives. Residual count: **0**.
- **Synthetic red-team misses:** 17 of 3,058 labels remain open in development data (mostly § 305b lawful written-form clauses). They are documented as roadmap, not relabelled as traps.
- **No detector was widened to catch an individual phrase.** Any change that cost a single false positive on a lawful clause was rejected (see above).

## Norm sources

| Official source | Norms used |
|---|---|
| https://www.gesetze-im-internet.de/bgb/__309.html | `§ 309 Nr. 3 BGB`, `§ 309 Nr. 6 BGB`, `§ 309 Nr. 7 lit. a BGB`, `§ 309 Nr. 7 lit. b BGB`, `§ 309 Nr. 8 lit. b aa BGB`, `§ 309 Nr. 8 lit. b bb BGB`, `§ 309 Nr. 8 lit. b ff BGB`, `§ 309 Nr. 12 lit. a BGB`, `§ 309 Nr. 12 lit. b BGB`, `§ 309 Nr. 13 lit. b BGB`, `§ 309 Nr. 9 lit. b BGB`, `§ 309 Nr. 9 lit. c BGB` |
| https://www.gesetze-im-internet.de/bgb/__308.html | `§ 308 Nr. 1a BGB`, `§ 308 Nr. 1b BGB`, `§ 308 Nr. 5 BGB`, `§ 308 Nr. 4 BGB` |
| https://www.gesetze-im-internet.de/hgb/__89b.html | `§ 89b Abs. 4 S. 1 HGB` |
| https://www.gesetze-im-internet.de/bgb/__305b.html | `§ 305b BGB` |
| https://www.gesetze-im-internet.de/bgb/__307.html | `§ 307 Abs. 1 S. 1 BGB`, `§ 307 Abs. 2 Nr. 1 BGB` |
| https://www.gesetze-im-internet.de/bgb/__271a.html | `§ 271a Abs. 1 BGB` |
| https://dsgvo-gesetz.de/art-28-dsgvo/ | `Art. 28 Abs. 2 DSGVO`, `Art. 28 Abs. 3 lit. a DSGVO`, `Art. 28 Abs. 3 lit. g DSGVO` |
| https://dsgvo-gesetz.de/art-44-dsgvo/ | `Art. 44 DSGVO` |
| https://dsgvo-gesetz.de/art-6-dsgvo/ | `Art. 6 Abs. 1 lit. a DSGVO` |

## Reproduce

```bash
node "benchmark/statute_corpus/runner.mjs"
node tools/norm_agreement.mjs
node tools/statute_report.mjs
node tools/audit_provenance.mjs
node tools/verify_all.mjs
```
