# Statute-Anchored Baseline v1 (eingefroren vor Fixes)

Korpus: 8 Dokumente · 160 Klauseln · SHA-256 `276da90564e93b93…` · Protokoll `bea410fb2c6453f6…`

**Gesamt:** Traps exact **48/80** (60.0 %) · any **52/80** (65.0 %) · Kontrollen **80**, FP **12** (15.0 %) · Duplikate **0** · Mehrfachbefunde **9**

## Pro Dokument

| Dokument | Klauseln | Traps | exact | any | Kontrollen | FP | Duplikate |
|---|---:|---:|---:|---:|---:|---:|---:|
| stat-01 — Stromliefervertrag für Haushaltskunden | 20 | 10 | 8 | 8 | 10 | 2 | 0 |
| stat-02 — Handelsvertretervertrag für Vertriebsgebiete | 20 | 10 | 6 | 6 | 10 | 2 | 0 |
| stat-03 — Cloud-Dienstleistungsvertrag mit Auftragsverarbeitung | 20 | 10 | 2 | 2 | 10 | 0 | 0 |
| stat-04 — Bauvertrag über Umbaumaßnahmen im Einfamilienhaus | 20 | 10 | 6 | 7 | 10 | 2 | 0 |
| stat-05 — Mobilfunk- und Internetvertrag für Privatkunden | 20 | 10 | 7 | 8 | 10 | 1 | 0 |
| stat-06 — Hausratversicherung für Privatkunden | 20 | 10 | 8 | 8 | 10 | 3 | 0 |
| stat-07 — Logistikrahmenvertrag über Lagerung und Distribution | 20 | 10 | 7 | 9 | 10 | 1 | 0 |
| stat-08 — Reise-Abo und Bonusprogramm für Privatkunden | 20 | 10 | 4 | 4 | 10 | 1 | 0 |

## Pro Familie

| Familie | Traps | exact | any | Kontrollen | FP |
|---|---:|---:|---:|---:|---:|
| `agency_goodwill_waiver` | 2 | 2 | 2 | 2 | 1 |
| `auto_renewal` | 4 | 4 | 4 | 4 | 2 |
| `burden_of_proof` | 4 | 2 | 2 | 4 | 2 |
| `data_grant` | 4 | 2 | 2 | 4 | 0 |
| `data_processing_deficit` | 2 | 0 | 0 | 2 | 0 |
| `deemed_acceptance` | 4 | 2 | 2 | 4 | 0 |
| `entire_agreement` | 4 | 0 | 0 | 4 | 0 |
| `excessive_payment_term` | 6 | 3 | 3 | 6 | 0 |
| `international_data_processing` | 2 | 0 | 0 | 2 | 0 |
| `liability` | 4 | 4 | 4 | 4 | 2 |
| `marketing_reference` | 4 | 0 | 0 | 4 | 0 |
| `notice_period` | 4 | 3 | 3 | 4 | 0 |
| `penalty` | 6 | 6 | 6 | 6 | 3 |
| `price_escalation` | 2 | 1 | 1 | 2 | 0 |
| `setoff_restriction` | 8 | 8 | 8 | 8 | 0 |
| `statute_of_limitations` | 4 | 4 | 4 | 4 | 2 |
| `subcontractor_uncontrolled` | 2 | 1 | 1 | 2 | 0 |
| `unilateral_change` | 4 | 2 | 4 | 4 | 0 |
| `warranty_exclusion` | 6 | 1 | 3 | 6 | 0 |
| `written_form_trap` | 4 | 3 | 3 | 4 | 0 |

## Fehlende Traps (32)

- `d01-warranty-t1` (warranty_exclusion, erwartet `warranty_exclusion`): kein Treffer
- `d01-payment-t1` (excessive_payment_term, erwartet `excessive_payment_term`): kein Treffer
- `d02-integration-t1` (entire_agreement, erwartet `entire_agreement`): kein Treffer
- `d02-integration-t2` (entire_agreement, erwartet `entire_agreement`): kein Treffer
- `d02-payment-t1` (excessive_payment_term, erwartet `excessive_payment_term`): kein Treffer
- `d02-payment-t2` (excessive_payment_term, erwartet `excessive_payment_term`): kein Treffer
- `d03-subprocessor-t2` (subcontractor_uncontrolled, erwartet `subcontractor_uncontrolled`): kein Treffer
- `d03-transfer-t1` (international_data_processing, erwartet `international_data_processing`): kein Treffer
- `d03-transfer-t2` (international_data_processing, erwartet `international_data_processing`): kein Treffer
- `d03-dpa-t1` (data_processing_deficit, erwartet `data_processing_deficit`): kein Treffer
- `d03-dpa-t2` (data_processing_deficit, erwartet `data_processing_deficit`): kein Treffer
- `d03-datagrant-t2` (data_grant, erwartet `data_grant`): kein Treffer
- `d03-marketing-t1` (marketing_reference, erwartet `marketing_reference`): kein Treffer
- `d03-marketing-t2` (marketing_reference, erwartet `marketing_reference`): kein Treffer
- `d04-warranty-t1` (warranty_exclusion, erwartet `warranty_exclusion`): kein Treffer
- `d04-warranty-t2` (warranty_exclusion, erwartet `warranty_exclusion`): fälschlich liability
- `d04-burden-t1` (burden_of_proof, erwartet `burden_of_proof`): kein Treffer
- `d04-deemed-t2` (deemed_acceptance, erwartet `deemed_acceptance`): kein Treffer
- `d05-change-t2` (unilateral_change, erwartet `unilateral_change`): fälschlich price_escalation
- `d05-price-t2` (price_escalation, erwartet `price_escalation`): kein Treffer
- `d05-form-t2` (written_form_trap, erwartet `written_form_trap`): kein Treffer
- `d06-burden-t2` (burden_of_proof, erwartet `burden_of_proof`): kein Treffer
- `d06-deemed-t2` (deemed_acceptance, erwartet `deemed_acceptance`): kein Treffer
- `d07-warranty-t1` (warranty_exclusion, erwartet `warranty_exclusion`): kein Treffer
- `d07-warranty-t2` (warranty_exclusion, erwartet `warranty_exclusion`): fälschlich liability
- `d07-change-t2` (unilateral_change, erwartet `unilateral_change`): fälschlich price_escalation
- `d08-notice-t2` (notice_period, erwartet `notice_period`): kein Treffer
- `d08-integration-t1` (entire_agreement, erwartet `entire_agreement`): kein Treffer
- `d08-integration-t2` (entire_agreement, erwartet `entire_agreement`): kein Treffer
- `d08-datagrant-t2` (data_grant, erwartet `data_grant`): kein Treffer
- `d08-marketing-t1` (marketing_reference, erwartet `marketing_reference`): kein Treffer
- `d08-marketing-t2` (marketing_reference, erwartet `marketing_reference`): kein Treffer

## False Positives (12)

- `d01-penalty-c1` (penalty): penalty
- `d01-liability-c1` (liability): liability
- `d02-goodwill-c1` (agency_goodwill_waiver): notice_period
- `d02-limitation-c2` (statute_of_limitations): statute_of_limitations
- `d04-penalty-c1` (penalty): penalty
- `d04-burden-c1` (burden_of_proof): burden_of_proof
- `d05-renewal-c2` (auto_renewal): auto_renewal
- `d06-liability-c2` (liability): liability
- `d06-burden-c1` (burden_of_proof): burden_of_proof
- `d06-limitation-c2` (statute_of_limitations): statute_of_limitations
- `d07-penalty-c1` (penalty): penalty
- `d08-renewal-c2` (auto_renewal): auto_renewal

Norm-Abgleich: **17/48** übereinstimmend, **31** abweichend, **32** ohne Treffer (siehe docs/NORM_AGREEMENT.md).
