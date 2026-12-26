# Norm Agreement: Label Norm vs. Engine Citation

Every trap in the statute-anchored corpus is labelled with the norm that decides it
(paragraph, Absatz, Nummer/Buchstabe), the verbatim norm text, the official source
and a one-line legal reason. This report asks a narrower, harder question:
**does the finding the engine emits for that clause name the same norm at the same
precision?** It is generated from the frozen corpus and the current engine, not
from prose.

- Corpus SHA-256: `acf5e01d68adc0dc93fa339114122036636869407d07724489b47dc4717365a1`
- Protocol SHA-256: `bea410fb2c6453f678c823f7d6a8f8f7a9640e557145331802d9d267ab7b3340`
- Scored traps: **80**
- Agreement: **80/80**
- Disagreements: **0**
- Traps without a finding (norm cannot be checked): **0**

**PASS.** Every scored trap's finding names the label's norm at the same precision.

## Per family

| Family | Traps | agree | disagree | miss |
|---|---:|---:|---:|---:|
| `agency_goodwill_waiver` | 2 | 2 | 0 | 0 |
| `auto_renewal` | 4 | 4 | 0 | 0 |
| `burden_of_proof` | 4 | 4 | 0 | 0 |
| `data_grant` | 4 | 4 | 0 | 0 |
| `data_processing_deficit` | 2 | 2 | 0 | 0 |
| `deemed_acceptance` | 4 | 4 | 0 | 0 |
| `entire_agreement` | 4 | 4 | 0 | 0 |
| `excessive_payment_term` | 6 | 6 | 0 | 0 |
| `international_data_processing` | 2 | 2 | 0 | 0 |
| `liability` | 4 | 4 | 0 | 0 |
| `marketing_reference` | 4 | 4 | 0 | 0 |
| `notice_period` | 4 | 4 | 0 | 0 |
| `penalty` | 6 | 6 | 0 | 0 |
| `price_escalation` | 2 | 2 | 0 | 0 |
| `setoff_restriction` | 8 | 8 | 0 | 0 |
| `statute_of_limitations` | 4 | 4 | 0 | 0 |
| `subcontractor_uncontrolled` | 2 | 2 | 0 | 0 |
| `unilateral_change` | 4 | 4 | 0 | 0 |
| `warranty_exclusion` | 6 | 6 | 0 | 0 |
| `written_form_trap` | 4 | 4 | 0 | 0 |

## Every scored trap

| Clause | Family | Label norm | Finding citation(s) | Status |
|---|---|---|---|---|
| `d01-setoff-t1` | `setoff_restriction` | `§ 309 Nr. 3 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d01-setoff-t2` | `setoff_restriction` | `§ 309 Nr. 3 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d01-penalty-t1` | `penalty` | `§ 309 Nr. 6 BGB` | `§ 309 Nr. 6 BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d01-penalty-t2` | `penalty` | `§ 309 Nr. 6 BGB` | `§ 309 Nr. 6 BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d01-liability-t1` | `liability` | `§ 309 Nr. 7 lit. a BGB` | `§ 309 Nr. 7 lit. a BGB, § 309 Nr. 7 lit. b BGB, § 307 Abs. 2 Nr. 2 BGB` | agree |
| `d01-liability-t2` | `liability` | `§ 309 Nr. 7 lit. b BGB` | `§ 309 Nr. 7 lit. a BGB, § 309 Nr. 7 lit. b BGB, § 307 Abs. 2 Nr. 2 BGB` | agree |
| `d01-warranty-t1` | `warranty_exclusion` | `§ 309 Nr. 8 lit. b aa BGB` | `§ 309 Nr. 8 lit. b aa BGB, § 309 Nr. 8 lit. b bb BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 536d BGB` | agree |
| `d01-warranty-t2` | `warranty_exclusion` | `§ 309 Nr. 8 lit. b bb BGB` | `§ 309 Nr. 8 lit. b aa BGB, § 309 Nr. 8 lit. b bb BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 536d BGB` | agree |
| `d01-payment-t1` | `excessive_payment_term` | `§ 308 Nr. 1a BGB` | `§ 308 Nr. 1a BGB, § 308 Nr. 1b BGB, § 271a Abs. 1 BGB, § 271a Abs. 2 BGB, § 271a Abs. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d01-payment-t2` | `excessive_payment_term` | `§ 308 Nr. 1b BGB` | `§ 308 Nr. 1a BGB, § 308 Nr. 1b BGB, § 271a Abs. 1 BGB, § 271a Abs. 2 BGB, § 271a Abs. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d02-goodwill-t1` | `agency_goodwill_waiver` | `§ 89b Abs. 4 S. 1 HGB` | `§ 89b Abs. 4 S. 1 HGB` | agree |
| `d02-goodwill-t2` | `agency_goodwill_waiver` | `§ 89b Abs. 4 S. 1 HGB` | `§ 89b Abs. 4 S. 1 HGB` | agree |
| `d02-integration-t1` | `entire_agreement` | `§ 305b BGB` | `§ 305b BGB, § 307 Abs. 1 BGB, § 309 Nr. 12 lit. b BGB` | agree |
| `d02-integration-t2` | `entire_agreement` | `§ 305b BGB` | `§ 305b BGB, § 307 Abs. 1 BGB, § 309 Nr. 12 lit. b BGB` | agree |
| `d02-limitation-t1` | `statute_of_limitations` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 8 lit. b ff BGB, § 202 Abs. 1 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d02-limitation-t2` | `statute_of_limitations` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 8 lit. b ff BGB, § 202 Abs. 1 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d02-setoff-t1` | `setoff_restriction` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d02-setoff-t2` | `setoff_restriction` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d02-payment-t1` | `excessive_payment_term` | `§ 271a Abs. 1 BGB` | `§ 308 Nr. 1a BGB, § 308 Nr. 1b BGB, § 271a Abs. 1 BGB, § 271a Abs. 2 BGB, § 271a Abs. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d02-payment-t2` | `excessive_payment_term` | `§ 271a Abs. 1 BGB` | `§ 308 Nr. 1a BGB, § 308 Nr. 1b BGB, § 271a Abs. 1 BGB, § 271a Abs. 2 BGB, § 271a Abs. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d03-subprocessor-t1` | `subcontractor_uncontrolled` | `Art. 28 Abs. 2 DSGVO` | `§ 307 Abs. 1 BGB, Art. 28 Abs. 2 DSGVO` | agree |
| `d03-subprocessor-t2` | `subcontractor_uncontrolled` | `Art. 28 Abs. 2 DSGVO` | `§ 307 Abs. 1 BGB, Art. 28 Abs. 2 DSGVO` | agree |
| `d03-transfer-t1` | `international_data_processing` | `Art. 44 DSGVO` | `Art. 44 DSGVO, Art. 46 DSGVO, Art. 28 Abs. 3 DSGVO, § 307 Abs. 1 S. 1 BGB` | agree |
| `d03-transfer-t2` | `international_data_processing` | `Art. 44 DSGVO` | `Art. 44 DSGVO, Art. 46 DSGVO, Art. 28 Abs. 3 DSGVO, § 307 Abs. 1 S. 1 BGB` | agree |
| `d03-dpa-t1` | `data_processing_deficit` | `Art. 28 Abs. 3 lit. a DSGVO` | `Art. 28 Abs. 2 DSGVO, Art. 28 Abs. 3 lit. a DSGVO, Art. 28 Abs. 3 lit. g DSGVO, Art. 44 DSGVO, § 307 Abs. 1 S. 1 BGB` | agree |
| `d03-dpa-t2` | `data_processing_deficit` | `Art. 28 Abs. 3 lit. g DSGVO` | `Art. 28 Abs. 2 DSGVO, Art. 28 Abs. 3 lit. a DSGVO, Art. 28 Abs. 3 lit. g DSGVO, Art. 44 DSGVO, § 307 Abs. 1 S. 1 BGB` | agree |
| `d03-datagrant-t1` | `data_grant` | `§ 307 Abs. 1 S. 1 BGB` | `§ 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG` | agree |
| `d03-datagrant-t2` | `data_grant` | `§ 307 Abs. 1 S. 1 BGB` | `§ 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG` | agree |
| `d03-marketing-t1` | `marketing_reference` | `Art. 6 Abs. 1 lit. a DSGVO` | `§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, Art. 6 Abs. 1 lit. a DSGVO` | agree |
| `d03-marketing-t2` | `marketing_reference` | `Art. 6 Abs. 1 lit. a DSGVO` | `§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, Art. 6 Abs. 1 lit. a DSGVO` | agree |
| `d04-warranty-t1` | `warranty_exclusion` | `§ 309 Nr. 8 lit. b aa BGB` | `§ 309 Nr. 8 lit. b aa BGB, § 309 Nr. 8 lit. b bb BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 536d BGB` | agree |
| `d04-warranty-t2` | `warranty_exclusion` | `§ 309 Nr. 8 lit. b bb BGB` | `§ 309 Nr. 8 lit. b aa BGB, § 309 Nr. 8 lit. b bb BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 536d BGB` | agree |
| `d04-penalty-t1` | `penalty` | `§ 309 Nr. 6 BGB` | `§ 309 Nr. 6 BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d04-penalty-t2` | `penalty` | `§ 309 Nr. 6 BGB` | `§ 309 Nr. 6 BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d04-burden-t1` | `burden_of_proof` | `§ 309 Nr. 12 lit. a BGB` | `§ 309 Nr. 12 lit. a BGB, § 309 Nr. 12 lit. b BGB, § 307 Abs. 2 Nr. 1 BGB` | agree |
| `d04-burden-t2` | `burden_of_proof` | `§ 309 Nr. 12 lit. b BGB` | `§ 309 Nr. 12 lit. a BGB, § 309 Nr. 12 lit. b BGB, § 307 Abs. 2 Nr. 1 BGB` | agree |
| `d04-deemed-t1` | `deemed_acceptance` | `§ 308 Nr. 5 BGB` | `§ 308 Nr. 5 BGB, § 640 Abs. 2 BGB` | agree |
| `d04-deemed-t2` | `deemed_acceptance` | `§ 308 Nr. 5 BGB` | `§ 308 Nr. 5 BGB, § 640 Abs. 2 BGB` | agree |
| `d04-form-t1` | `written_form_trap` | `§ 309 Nr. 13 lit. b BGB` | `§ 309 Nr. 13 lit. b BGB, § 309 Nr. 13 lit. c BGB, § 305b BGB` | agree |
| `d04-form-t2` | `written_form_trap` | `§ 309 Nr. 13 lit. b BGB` | `§ 309 Nr. 13 lit. b BGB, § 309 Nr. 13 lit. c BGB, § 305b BGB` | agree |
| `d05-renewal-t1` | `auto_renewal` | `§ 309 Nr. 9 lit. b BGB` | `§ 309 Nr. 9 lit. b BGB, § 307 Abs. 1 BGB` | agree |
| `d05-renewal-t2` | `auto_renewal` | `§ 309 Nr. 9 lit. b BGB` | `§ 309 Nr. 9 lit. b BGB, § 307 Abs. 1 BGB` | agree |
| `d05-notice-t1` | `notice_period` | `§ 309 Nr. 9 lit. c BGB` | `§ 309 Nr. 9 lit. c BGB, § 307 Abs. 1 BGB` | agree |
| `d05-notice-t2` | `notice_period` | `§ 309 Nr. 9 lit. c BGB` | `§ 309 Nr. 9 lit. c BGB, § 307 Abs. 1 BGB` | agree |
| `d05-change-t1` | `unilateral_change` | `§ 308 Nr. 4 BGB` | `§ 308 Nr. 4 BGB, § 308 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d05-change-t2` | `unilateral_change` | `§ 308 Nr. 4 BGB` | `§ 308 Nr. 4 BGB, § 308 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d05-price-t1` | `price_escalation` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 1 BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 1 S. 2 BGB` | agree |
| `d05-price-t2` | `price_escalation` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 1 BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 1 S. 2 BGB` | agree |
| `d05-form-t1` | `written_form_trap` | `§ 309 Nr. 13 lit. b BGB` | `§ 309 Nr. 13 lit. b BGB, § 309 Nr. 13 lit. c BGB, § 305b BGB` | agree |
| `d05-form-t2` | `written_form_trap` | `§ 309 Nr. 13 lit. b BGB` | `§ 309 Nr. 13 lit. b BGB, § 309 Nr. 13 lit. c BGB, § 305b BGB` | agree |
| `d06-liability-t1` | `liability` | `§ 309 Nr. 7 lit. a BGB` | `§ 309 Nr. 7 lit. a BGB, § 309 Nr. 7 lit. b BGB, § 307 Abs. 2 Nr. 2 BGB` | agree |
| `d06-liability-t2` | `liability` | `§ 309 Nr. 7 lit. b BGB` | `§ 309 Nr. 7 lit. a BGB, § 309 Nr. 7 lit. b BGB, § 307 Abs. 2 Nr. 2 BGB` | agree |
| `d06-burden-t1` | `burden_of_proof` | `§ 309 Nr. 12 lit. a BGB` | `§ 309 Nr. 12 lit. a BGB, § 309 Nr. 12 lit. b BGB, § 307 Abs. 2 Nr. 1 BGB` | agree |
| `d06-burden-t2` | `burden_of_proof` | `§ 309 Nr. 12 lit. b BGB` | `§ 309 Nr. 12 lit. a BGB, § 309 Nr. 12 lit. b BGB, § 307 Abs. 2 Nr. 1 BGB` | agree |
| `d06-limitation-t1` | `statute_of_limitations` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 8 lit. b ff BGB, § 202 Abs. 1 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d06-limitation-t2` | `statute_of_limitations` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 8 lit. b ff BGB, § 202 Abs. 1 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d06-deemed-t1` | `deemed_acceptance` | `§ 308 Nr. 5 BGB` | `§ 308 Nr. 5 BGB, § 640 Abs. 2 BGB` | agree |
| `d06-deemed-t2` | `deemed_acceptance` | `§ 308 Nr. 5 BGB` | `§ 308 Nr. 5 BGB, § 640 Abs. 2 BGB` | agree |
| `d06-setoff-t1` | `setoff_restriction` | `§ 309 Nr. 3 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d06-setoff-t2` | `setoff_restriction` | `§ 309 Nr. 3 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-setoff-t1` | `setoff_restriction` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-setoff-t2` | `setoff_restriction` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-payment-t1` | `excessive_payment_term` | `§ 271a Abs. 1 BGB` | `§ 308 Nr. 1a BGB, § 308 Nr. 1b BGB, § 271a Abs. 1 BGB, § 271a Abs. 2 BGB, § 271a Abs. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-payment-t2` | `excessive_payment_term` | `§ 271a Abs. 1 BGB` | `§ 308 Nr. 1a BGB, § 308 Nr. 1b BGB, § 271a Abs. 1 BGB, § 271a Abs. 2 BGB, § 271a Abs. 3 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-warranty-t1` | `warranty_exclusion` | `§ 307 Abs. 2 Nr. 1 BGB` | `§ 309 Nr. 8 lit. b aa BGB, § 309 Nr. 8 lit. b bb BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 536d BGB` | agree |
| `d07-warranty-t2` | `warranty_exclusion` | `§ 307 Abs. 2 Nr. 1 BGB` | `§ 309 Nr. 8 lit. b aa BGB, § 309 Nr. 8 lit. b bb BGB, § 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 536d BGB` | agree |
| `d07-penalty-t1` | `penalty` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 6 BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-penalty-t2` | `penalty` | `§ 307 Abs. 1 S. 1 BGB` | `§ 309 Nr. 6 BGB, § 309 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-change-t1` | `unilateral_change` | `§ 307 Abs. 1 S. 1 BGB` | `§ 308 Nr. 4 BGB, § 308 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d07-change-t2` | `unilateral_change` | `§ 307 Abs. 1 S. 1 BGB` | `§ 308 Nr. 4 BGB, § 308 Nr. 5 BGB, § 307 Abs. 1 S. 1 BGB` | agree |
| `d08-renewal-t1` | `auto_renewal` | `§ 309 Nr. 9 lit. b BGB` | `§ 309 Nr. 9 lit. b BGB, § 307 Abs. 1 BGB` | agree |
| `d08-renewal-t2` | `auto_renewal` | `§ 309 Nr. 9 lit. b BGB` | `§ 309 Nr. 9 lit. b BGB, § 307 Abs. 1 BGB` | agree |
| `d08-notice-t1` | `notice_period` | `§ 309 Nr. 9 lit. c BGB` | `§ 309 Nr. 9 lit. c BGB, § 307 Abs. 1 BGB` | agree |
| `d08-notice-t2` | `notice_period` | `§ 309 Nr. 9 lit. c BGB` | `§ 309 Nr. 9 lit. c BGB, § 307 Abs. 1 BGB` | agree |
| `d08-integration-t1` | `entire_agreement` | `§ 305b BGB` | `§ 305b BGB, § 307 Abs. 1 BGB, § 309 Nr. 12 lit. b BGB` | agree |
| `d08-integration-t2` | `entire_agreement` | `§ 305b BGB` | `§ 305b BGB, § 307 Abs. 1 BGB, § 309 Nr. 12 lit. b BGB` | agree |
| `d08-datagrant-t1` | `data_grant` | `§ 307 Abs. 1 S. 1 BGB` | `§ 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG` | agree |
| `d08-datagrant-t2` | `data_grant` | `§ 307 Abs. 1 S. 1 BGB` | `§ 307 Abs. 1 S. 1 BGB, § 307 Abs. 2 Nr. 1 BGB, § 31 Abs. 5 UrhG` | agree |
| `d08-marketing-t1` | `marketing_reference` | `Art. 6 Abs. 1 lit. a DSGVO` | `§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, Art. 6 Abs. 1 lit. a DSGVO` | agree |
| `d08-marketing-t2` | `marketing_reference` | `Art. 6 Abs. 1 lit. a DSGVO` | `§ 307 Abs. 1, Abs. 2 Nr. 1 BGB, Art. 6 Abs. 1 lit. a DSGVO` | agree |

## Method

- Agreement is exact-string containment after whitespace/§ normalisation, not a
  keyword or family match. `§ 309 Nr. 7 lit. a BGB` does not cover
  `§ 309 Nr. 7 lit. b BGB`, and `§ 307 BGB` does not cover `§ 307 Abs. 1 S. 1 BGB`.
- A finding for the right family with a different norm is a **disagreement**, not
  an agreement. The script exits non-zero in that case.
- The check is re-run here from the raw corpus and engine output; it does not read
  the runner's own status field.

## Reproduce

```bash
node "benchmark/statute_corpus/runner.mjs"
node tools/norm_agreement.mjs
```
