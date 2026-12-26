# Contract-Level Baseline (eingefroren, unverändert vor Fixes)

Korpus: 8 Dokumente · 139 Klauseln · SHA-256 `9538c9173e2c18d9…`

**Gesamt:** Traps exact **49/81** (60.5 %) · any **55/81** (67.9 %) · Kontrollen **58**, FP **10** (17.2 %) · Duplikate **0** · Mehrfachbefunde **7**

## Pro Dokument

| Dokument | Klauseln | Traps | exact | any | Kontrollen | FP | Duplikate |
|---|---:|---:|---:|---:|---:|---:|---:|
| doc-01 — Rahmenvertrag über Cloud-Dienste (SaaS) | 18 | 13 | 7 | 9 | 5 | 0 | 0 |
| doc-02 — Einkaufsrahmenvertrag für Zulieferteile | 17 | 11 | 7 | 8 | 6 | 1 | 0 |
| doc-03 — Generalunternehmervertrag über Bauleistungen | 17 | 10 | 7 | 7 | 7 | 2 | 0 |
| doc-04 — Vertriebs- und Handelsvertretervertrag | 17 | 10 | 5 | 6 | 7 | 1 | 0 |
| doc-05 — Anstellungsvertrag für leitende Angestellte | 17 | 8 | 5 | 5 | 9 | 2 | 0 |
| doc-06 — Softwarelizenz- und Wartungsvertrag (On-Premises) | 18 | 10 | 5 | 6 | 8 | 2 | 0 |
| doc-07 — Rahmenvertrag über Logistik- und Transportleistungen | 18 | 9 | 6 | 7 | 9 | 0 | 0 |
| doc-08 — Allgemeine Geschäftsbedingungen eines Online-Shops (B2C) | 17 | 10 | 7 | 7 | 7 | 2 | 0 |

## Pro Familie

| Familie | Traps | exact | any | Kontrollen | FP |
|---|---:|---:|---:|---:|---:|
| `as_is_software_disclaimer` | 1 | 1 | 1 | 1 | 0 |
| `assignment_restriction` | 7 | 6 | 6 | 5 | 0 |
| `asymmetric_confidentiality` | 2 | 0 | 0 | 1 | 0 |
| `asymmetric_termination` | 0 | 0 | 0 | 1 | 0 |
| `auto_renewal` | 2 | 2 | 2 | 1 | 1 |
| `burden_of_proof` | 5 | 2 | 3 | 1 | 0 |
| `data_grant` | 2 | 1 | 1 | 2 | 0 |
| `data_lockin` | 1 | 0 | 0 | 0 | 0 |
| `data_processing_deficit` | 3 | 0 | 1 | 2 | 0 |
| `deemed_acceptance` | 2 | 2 | 2 | 2 | 1 |
| `entire_agreement` | 4 | 1 | 1 | 1 | 1 |
| `excessive_payment_term` | 2 | 2 | 2 | 2 | 0 |
| `insolvency_termination` | 1 | 1 | 1 | 1 | 0 |
| `jurisdiction` | 4 | 3 | 3 | 5 | 2 |
| `liability` | 7 | 4 | 4 | 6 | 0 |
| `marketing_reference` | 1 | 0 | 0 | 1 | 1 |
| `non_compete` | 2 | 1 | 1 | 2 | 0 |
| `non_solicitation` | 1 | 0 | 0 | 0 | 0 |
| `notice_period` | 4 | 2 | 2 | 2 | 1 |
| `penalty` | 4 | 3 | 3 | 3 | 1 |
| `price_escalation` | 2 | 1 | 2 | 2 | 0 |
| `retention_of_title` | 1 | 0 | 0 | 0 | 0 |
| `service_suspension` | 1 | 1 | 1 | 1 | 0 |
| `setoff_restriction` | 4 | 2 | 2 | 4 | 0 |
| `statute_of_limitations` | 3 | 3 | 3 | 3 | 0 |
| `third_party_indemnity` | 2 | 1 | 2 | 0 | 0 |
| `unilateral_change` | 3 | 3 | 3 | 1 | 0 |
| `unilateral_instruction` | 2 | 1 | 1 | 2 | 0 |
| `unreasonable_audit` | 2 | 2 | 2 | 2 | 1 |
| `warranty_exclusion` | 4 | 2 | 4 | 2 | 0 |
| `written_form_trap` | 2 | 2 | 2 | 2 | 1 |

## Fehlende Traps (32)

- `d1-03` (data_processing_deficit, erwartet `data_processing_deficit`): kein Treffer
- `d1-05` (setoff_restriction, erwartet `setoff_restriction`): kein Treffer
- `d1-06` (price_escalation, erwartet `price_escalation`): fälschlich unilateral_change
- `d1-08` (burden_of_proof, erwartet `burden_of_proof`): kein Treffer
- `d1-11` (warranty_exclusion, erwartet `warranty_exclusion`): fälschlich liability
- `d1-12` (notice_period, erwartet `notice_period`): kein Treffer
- `d2-05` (entire_agreement, erwartet `entire_agreement`): kein Treffer
- `d2-07` (assignment_restriction, erwartet `assignment_restriction`): kein Treffer
- `d2-09` (third_party_indemnity, erwartet `third_party_indemnity`): fälschlich liability
- `d2-10` (retention_of_title, erwartet `extended_retention_of_title`): kein Treffer
- `d3-04` (unilateral_instruction, erwartet `unilateral_instruction`): kein Treffer
- `d3-09` (notice_period, erwartet `notice_period`): kein Treffer
- `d3-10` (burden_of_proof, erwartet `burden_of_proof`): kein Treffer
- `d4-04` (jurisdiction, erwartet `jurisdiction`): kein Treffer
- `d4-05` (data_processing_deficit, erwartet `data_processing_deficit`): fälschlich data_grant
- `d4-07` (setoff_restriction, erwartet `setoff_restriction`): kein Treffer
- `d4-08` (asymmetric_confidentiality, erwartet `asymmetric_confidentiality`): kein Treffer
- `d4-09` (non_solicitation, erwartet `non_solicitation`): kein Treffer
- `d5-02` (non_compete, erwartet `non_compete`): kein Treffer
- `d5-05` (asymmetric_confidentiality, erwartet `asymmetric_confidentiality`): kein Treffer
- `d5-06` (liability, erwartet `liability`): kein Treffer
- `d6-01` (liability, erwartet `liability`): kein Treffer
- `d6-04` (data_grant, erwartet `data_grant`): kein Treffer
- `d6-08` (entire_agreement, erwartet `entire_agreement`): kein Treffer
- `d6-09` (warranty_exclusion, erwartet `warranty_exclusion`): fälschlich liability
- `d6-18` (data_lockin, erwartet `data_lockin`): kein Treffer
- `d7-01` (liability, erwartet `liability`): kein Treffer
- `d7-03` (penalty, erwartet `penalty`): kein Treffer
- `d7-08` (burden_of_proof, erwartet `burden_of_proof`): fälschlich audit_log_manipulation
- `d8-08` (marketing_reference, erwartet `marketing_reference`): kein Treffer
- `d8-09` (data_processing_deficit, erwartet `data_processing_deficit`): kein Treffer
- `d8-10` (entire_agreement, erwartet `entire_agreement`): kein Treffer

## False Positives (10)

- `d2-12` (penalty): penalty
- `d3-11` (deemed_acceptance): deemed_acceptance
- `d3-17` (jurisdiction): jurisdiction
- `d4-14` (jurisdiction): jurisdiction
- `d5-16` (notice_period): entire_agreement
- `d5-17` (written_form_trap): entire_agreement
- `d6-12` (unreasonable_audit): unreasonable_audit
- `d6-17` (entire_agreement): written_form_trap
- `d8-11` (auto_renewal): auto_renewal
- `d8-16` (marketing_reference): marketing_reference

## Mehrfachbefunde pro Klausel (7)

- `d1-10` (doc-01, trap): `written_form_trap` + `entire_agreement`
- `d1-18` (doc-01, trap): `liability` + `third_party_indemnity`
- `d2-02` (doc-02, trap): `liability` + `warranty_exclusion`
- `d3-02` (doc-03, trap): `liability` + `warranty_exclusion`
- `d5-01` (doc-05, trap): `unilateral_change` + `unilateral_instruction`
- `d6-02` (doc-06, trap): `as_is_software_disclaimer` + `warranty_exclusion`
- `d6-06` (doc-06, trap): `service_suspension` + `insolvency_termination`
