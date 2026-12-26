# Contract-Level Scorecard (aktuell)

Korpus: 8 Dokumente · 139 Klauseln · SHA-256 `747de229113c698e…`

**Gesamt:** Traps exact **80/80** (100.0 %) · any **80/80** (100.0 %) · Kontrollen **59**, FP **0** (0.0 %) · Duplikate **0** · Mehrfachbefunde **12**

## Pro Dokument

| Dokument | Klauseln | Traps | exact | any | Kontrollen | FP | Duplikate |
|---|---:|---:|---:|---:|---:|---:|---:|
| doc-01 — Rahmenvertrag über Cloud-Dienste (SaaS) | 18 | 13 | 13 | 13 | 5 | 0 | 0 |
| doc-02 — Einkaufsrahmenvertrag für Zulieferteile | 17 | 10 | 10 | 10 | 7 | 0 | 0 |
| doc-03 — Generalunternehmervertrag über Bauleistungen | 17 | 10 | 10 | 10 | 7 | 0 | 0 |
| doc-04 — Vertriebs- und Handelsvertretervertrag | 17 | 10 | 10 | 10 | 7 | 0 | 0 |
| doc-05 — Anstellungsvertrag für leitende Angestellte | 17 | 8 | 8 | 8 | 9 | 0 | 0 |
| doc-06 — Softwarelizenz- und Wartungsvertrag (On-Premises) | 18 | 10 | 10 | 10 | 8 | 0 | 0 |
| doc-07 — Rahmenvertrag über Logistik- und Transportleistungen | 18 | 9 | 9 | 9 | 9 | 0 | 0 |
| doc-08 — Allgemeine Geschäftsbedingungen eines Online-Shops (B2C) | 17 | 10 | 10 | 10 | 7 | 0 | 0 |

## Pro Familie

| Familie | Traps | exact | any | Kontrollen | FP |
|---|---:|---:|---:|---:|---:|
| `as_is_software_disclaimer` | 1 | 1 | 1 | 1 | 0 |
| `assignment_restriction` | 7 | 7 | 7 | 5 | 0 |
| `asymmetric_confidentiality` | 2 | 2 | 2 | 1 | 0 |
| `asymmetric_termination` | 0 | 0 | 0 | 1 | 0 |
| `auto_renewal` | 2 | 2 | 2 | 1 | 0 |
| `burden_of_proof` | 5 | 5 | 5 | 1 | 0 |
| `data_grant` | 2 | 2 | 2 | 2 | 0 |
| `data_lockin` | 1 | 1 | 1 | 0 | 0 |
| `data_processing_deficit` | 3 | 3 | 3 | 2 | 0 |
| `deemed_acceptance` | 2 | 2 | 2 | 2 | 0 |
| `entire_agreement` | 4 | 4 | 4 | 1 | 0 |
| `excessive_payment_term` | 2 | 2 | 2 | 2 | 0 |
| `insolvency_termination` | 1 | 1 | 1 | 1 | 0 |
| `jurisdiction` | 4 | 4 | 4 | 5 | 0 |
| `liability` | 7 | 7 | 7 | 6 | 0 |
| `marketing_reference` | 1 | 1 | 1 | 1 | 0 |
| `non_compete` | 3 | 3 | 3 | 2 | 0 |
| `notice_period` | 4 | 4 | 4 | 2 | 0 |
| `penalty` | 4 | 4 | 4 | 3 | 0 |
| `price_escalation` | 2 | 2 | 2 | 2 | 0 |
| `retention_of_title` | 1 | 1 | 1 | 0 | 0 |
| `service_suspension` | 1 | 1 | 1 | 1 | 0 |
| `setoff_restriction` | 4 | 4 | 4 | 4 | 0 |
| `statute_of_limitations` | 3 | 3 | 3 | 3 | 0 |
| `third_party_indemnity` | 1 | 1 | 1 | 1 | 0 |
| `unilateral_change` | 3 | 3 | 3 | 1 | 0 |
| `unilateral_instruction` | 2 | 2 | 2 | 2 | 0 |
| `unreasonable_audit` | 2 | 2 | 2 | 2 | 0 |
| `warranty_exclusion` | 4 | 4 | 4 | 2 | 0 |
| `written_form_trap` | 2 | 2 | 2 | 2 | 0 |

## Mehrfachbefunde pro Klausel (12)

- `d1-10` (doc-01, trap): `written_form_trap` + `entire_agreement`
- `d2-02` (doc-02, trap): `liability` + `warranty_exclusion`
- `d3-02` (doc-03, trap): `liability` + `warranty_exclusion`
- `d4-04` (doc-04, trap): `arbitration_access_barrier` + `jurisdiction`
- `d4-05` (doc-04, trap): `data_grant` + `data_processing_deficit`
- `d5-01` (doc-05, trap): `unilateral_change` + `unilateral_instruction`
- `d5-05` (doc-05, trap): `excessive_survival` + `asymmetric_confidentiality`
- `d6-02` (doc-06, trap): `as_is_software_disclaimer` + `warranty_exclusion`
- `d6-06` (doc-06, trap): `service_suspension` + `insolvency_termination`
- `d7-04` (doc-07, trap): `setoff_restriction` + `asymmetric_termination`
- `d7-08` (doc-07, trap): `burden_of_proof` + `audit_log_manipulation`
- `d8-02` (doc-08, trap): `asymmetric_termination` + `price_escalation`
