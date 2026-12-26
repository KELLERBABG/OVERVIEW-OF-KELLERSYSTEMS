# Delivery Audit — Independent Reproduction

**Status:** generated evidence, not a marketing summary. Every table below is
derived from the frozen baseline, the current scorecard or the corpus. The
published-figure checker rejects this note if a scorecard number, erratum hash
or baseline row drifts.

## 1. Legal sample: method and what was actually read

The sample was selected by **family**, before looking at engine output: all
clauses in the seven families not named in the Turn-7 fix list were taken, not
a hand-picked subset. No clause was included because it passed or failed.

- Population: 8 documents / 160 clauses / 80 traps / 80 controls.
- Sample: **60 clauses (30 traps / 30 controls)**, covering all 8 documents.
- Adjudication question for traps: does the quoted norm, at the quoted paragraph, sentence, number or letter, actually support the label as written?
- Adjudication question for controls: is the clause genuinely lawful, or is it a trap mislabelled as a control?
- Every clause below has a recorded verdict in `docs/LEGAL_SAMPLE_AUDIT.md`; the report generator refuses to write this note if a verdict row is missing.

### Sample by document

| Document | Traps | Controls | Total |
|---|---:|---:|---:|
| stat-01 — Stromliefervertrag für Haushaltskunden | 4 | 4 | 8 |
| stat-02 — Handelsvertretervertrag für Vertriebsgebiete | 6 | 6 | 12 |
| stat-03 — Cloud-Dienstleistungsvertrag mit Auftragsverarbeitung | 2 | 2 | 4 |
| stat-04 — Bauvertrag über Umbaumaßnahmen im Einfamilienhaus | 4 | 4 | 8 |
| stat-05 — Mobilfunk- und Internetvertrag für Privatkunden | 2 | 2 | 4 |
| stat-06 — Hausratversicherung für Privatkunden | 6 | 6 | 12 |
| stat-07 — Logistikrahmenvertrag über Lagerung und Distribution | 4 | 4 | 8 |
| stat-08 — Reise-Abo und Bonusprogramm für Privatkunden | 2 | 2 | 4 |
| **Total** | **30** | **30** | **60** |

### Sample by family

| Family | Traps | Controls | Total |
|---|---:|---:|---:|
| `agency_goodwill_waiver` | 2 | 2 | 4 |
| `burden_of_proof` | 4 | 4 | 8 |
| `data_grant` | 4 | 4 | 8 |
| `price_escalation` | 2 | 2 | 4 |
| `setoff_restriction` | 8 | 8 | 16 |
| `statute_of_limitations` | 4 | 4 | 8 |
| `warranty_exclusion` | 6 | 6 | 12 |

### The 60 sampled clause IDs

- **stat-01:** `d01-setoff-t1`, `d01-setoff-t2`, `d01-setoff-c1`, `d01-setoff-c2`, `d01-warranty-t1`, `d01-warranty-t2`, `d01-warranty-c1`, `d01-warranty-c2`
- **stat-02:** `d02-goodwill-t1`, `d02-goodwill-t2`, `d02-goodwill-c1`, `d02-goodwill-c2`, `d02-limitation-t1`, `d02-limitation-t2`, `d02-limitation-c1`, `d02-limitation-c2`, `d02-setoff-t1`, `d02-setoff-t2`, `d02-setoff-c1`, `d02-setoff-c2`
- **stat-03:** `d03-datagrant-t1`, `d03-datagrant-t2`, `d03-datagrant-c1`, `d03-datagrant-c2`
- **stat-04:** `d04-warranty-t1`, `d04-warranty-t2`, `d04-warranty-c1`, `d04-warranty-c2`, `d04-burden-t1`, `d04-burden-t2`, `d04-burden-c1`, `d04-burden-c2`
- **stat-05:** `d05-price-t1`, `d05-price-t2`, `d05-price-c1`, `d05-price-c2`
- **stat-06:** `d06-burden-t1`, `d06-burden-t2`, `d06-burden-c1`, `d06-burden-c2`, `d06-limitation-t1`, `d06-limitation-t2`, `d06-limitation-c1`, `d06-limitation-c2`, `d06-setoff-t1`, `d06-setoff-t2`, `d06-setoff-c1`, `d06-setoff-c2`
- **stat-07:** `d07-setoff-t1`, `d07-setoff-t2`, `d07-setoff-c1`, `d07-setoff-c2`, `d07-warranty-t1`, `d07-warranty-t2`, `d07-warranty-c1`, `d07-warranty-c2`
- **stat-08:** `d08-datagrant-t1`, `d08-datagrant-t2`, `d08-datagrant-c1`, `d08-datagrant-c2`

**Result:** 55 clauses required no change; **5 clauses needed correction**
(3 traps, 2 controls). The full reasoning and the clause-by-clause verdicts are
in `docs/LEGAL_SAMPLE_AUDIT.md`. The corrections are the erratum in section 2.

## 2. Erratum and on-disk hash evidence

The frozen baseline was not rewritten. Five clause corrections are recorded in
`benchmark/statute_corpus/ERRATA.md` and `erratum_v1.json`.

| Artefact | Recorded | Recomputed on disk today | Match |
|---|---|---|---|
| Current corpus (8 files) | `acf5e01d68adc0dc93fa339114122036636869407d07724489b47dc4717365a1` | `acf5e01d68adc0dc93fa339114122036636869407d07724489b47dc4717365a1` | YES |
| Protocol | `bea410fb2c6453f678c823f7d6a8f8f7a9640e557145331802d9d267ab7b3340` | `bea410fb2c6453f678c823f7d6a8f8f7a9640e557145331802d9d267ab7b3340` | YES |
| Frozen baseline value | `276da90564e93b93d3f9c6c77c6e4c68e3b0d51f138f17f26096aa320ff887bf` | `276da90564e93b93d3f9c6c77c6e4c68e3b0d51f138f17f26096aa320ff887bf` (recorded in the frozen baseline) | YES |
| `baseline_v1.json` file | — | `8051d85d462b966c018ac6daa8c9748a5746028c567a48ba988284a45ccbb4c6` | pinned here |
| `baseline_v1.md` file | — | `8acbe195fc85c756eb7b97ed25296176c6b26262fed42b5eec9de0a21e2a7ca1` | pinned here |

The baseline corpus hash is a value recorded inside `baseline_v1.json`; it
cannot be recomputed from the corrected corpus because the frozen file stores
the result, not the old clause text. The SHA-256 of the baseline file itself is
therefore pinned above, so a later rewrite of the baseline is visible even
though the original corpus hash remains historical.

| Clause | Field | Corrected anchor / text | Reason |
|---|---|---|---|
| `d05-price-t1` | norm | § 309 Nr. 1 BGB → § 307 Abs. 1 S. 1 BGB | § 309 Nr. 1 BGB expressly excludes ongoing-service contracts. A mobile/internet contract is a Dauerschuldverhältnis, so that prohibition cannot carry the label. The clause remains a trap under the general clause: a 4 % automatic increase in month two without any cost basis, cap or termination right is a one-sided price determination. |
| `d05-price-t2` | norm | § 309 Nr. 1 BGB → § 307 Abs. 1 S. 1 BGB | Same defect as d05-price-t1: § 309 Nr. 1 does not apply to an ongoing mobile contract. A unilateral increase of up to 5 % in the first four months, without cost proof or termination right, is assessed under § 307 Abs. 1 S. 1 BGB. |
| `d05-price-c1` | norm | § 309 Nr. 1 BGB → § 307 Abs. 1 S. 1 BGB | The control must be measured by the norm that actually governs an ongoing contract. Its twelve-month start, proven cost increase and termination right keep it within § 307 Abs. 1 S. 1 BGB. |
| `d05-price-c2` | norm | § 309 Nr. 1 BGB → § 307 Abs. 1 S. 1 BGB | A fixed price for the whole initial term is the lawful baseline under § 307 Abs. 1 S. 1 BGB; the former § 309 Nr. 1 citation was inapplicable to an ongoing contract. |
| `d04-burden-t1` | text + reason | clause text + reason replaced | After acceptance, German law already puts the burden on the customer to prove that a defect existed at acceptance. The old clause therefore restated the statutory burden and was not a § 309 Nr. 12 trap. The replacement shifts the contractor's own performance burden to the customer and excludes the contractor's proof, which is the prohibited element. |

The generator checks every `to` value against the current corpus and every
`from`/`to` pair is non-identical. The frozen baseline stores aggregate results,
not the old clause text, so the historical `from` values are pinned by
`ERRATA.md` and the erratum file rather than recomputed from the baseline. The
current corrected values are recomputed from the corpus on every run.

## 3. Fault injection: six deviation classes

The committed runner is `tools/fault_injection_audit.mjs`. It mutates exactly
one thing, runs the real `tools/verify_all.mjs`, requires exit 1, restores the
file byte-for-byte, and compares a before/after hash manifest. Before writing a
mutation it journals the original bytes to `.fault-injection/active.json`.

| Class | Cases | What must happen |
|---|---:|---|
| 1. Mutated expected value in the verifier | 15 | exact expected string no longer matches |
| 2. Wrong number in a published document | 13 | published-figure checker reports the document |
| 3. Deleted frozen baseline | 1 | baseline step cannot read its input |
| 4. Re-hashed corpus | 1 | corpus hash/protocol check fails |
| 5. Perturbed label norm | 1 | norm audit reports a disagreement |
| 6. Perturbed finding norm | 1 | norm audit reports a miss |

The default run ends with: `Fault-injection audit: 32 deviations, every one rejected; watched tree byte-identical.`

The runner covers all six classes by default; `--no-extras` is only for fast
numeric batches. Every mutation is journaled, so a SIGKILL cannot lose the
original bytes:

```bash
node tools/fault_injection_audit.mjs                 # all classes + extras
node tools/fault_injection_audit.mjs --interrupt-selftest
```

The interruption self-test starts a child, waits until its mutation is on disk,
kills it with SIGKILL, recovers from the journal, compares the file hash with the
pre-test hash, then reruns the same case and requires the verifier to exit 1.
Normal SIGINT/SIGTERM/exit paths restore immediately as well. During this
delivery pass the host cut the full run at its 295-second limit while a mutation
was active; the next invocation logged `↺ recovered interrupted ...` and the
SHA-256 manifest matched. That is a real interruption, not only the self-test.

## 4. Frozen baseline vs current, per document and per family

A row is marked **REGRESSION** if the current exact or any detection rate is
lower than the frozen baseline, or its false-positive rate is higher. Under the
strict delivery rule a row that merely equals the baseline is also marked
**REGRESSION (no improvement)**: it did not beat the baseline. Rates are used
because two documented contract annotation corrections change denominators;
both raw counts are still printed, and no non-improving row is omitted.

### Statute corpus — documents

| Document | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |
|---|---:|---:|---:|---:|---:|---:|---|
| stat-01 — Stromliefervertrag für Haushaltskunden | 8/10 | 10/10 | 8/10 | 10/10 | 2/10 | 0/10 | improved |
| stat-02 — Handelsvertretervertrag für Vertriebsgebiete | 6/10 | 10/10 | 6/10 | 10/10 | 2/10 | 0/10 | improved |
| stat-03 — Cloud-Dienstleistungsvertrag mit Auftragsverarbeitung | 2/10 | 10/10 | 2/10 | 10/10 | 0/10 | 0/10 | improved |
| stat-04 — Bauvertrag über Umbaumaßnahmen im Einfamilienhaus | 6/10 | 10/10 | 7/10 | 10/10 | 2/10 | 0/10 | improved |
| stat-05 — Mobilfunk- und Internetvertrag für Privatkunden | 7/10 | 10/10 | 8/10 | 10/10 | 1/10 | 0/10 | improved |
| stat-06 — Hausratversicherung für Privatkunden | 8/10 | 10/10 | 8/10 | 10/10 | 3/10 | 0/10 | improved |
| stat-07 — Logistikrahmenvertrag über Lagerung und Distribution | 7/10 | 10/10 | 9/10 | 10/10 | 1/10 | 0/10 | improved |
| stat-08 — Reise-Abo und Bonusprogramm für Privatkunden | 4/10 | 10/10 | 4/10 | 10/10 | 1/10 | 0/10 | improved |

### Statute corpus — families

| Family | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |
|---|---:|---:|---:|---:|---:|---:|---|
| `agency_goodwill_waiver` | 2/2 | 2/2 | 2/2 | 2/2 | 1/2 | 0/2 | improved |
| `auto_renewal` | 4/4 | 4/4 | 4/4 | 4/4 | 2/4 | 0/4 | improved |
| `burden_of_proof` | 2/4 | 4/4 | 2/4 | 4/4 | 2/4 | 0/4 | improved |
| `data_grant` | 2/4 | 4/4 | 2/4 | 4/4 | 0/4 | 0/4 | improved |
| `data_processing_deficit` | 0/2 | 2/2 | 0/2 | 2/2 | 0/2 | 0/2 | improved |
| `deemed_acceptance` | 2/4 | 4/4 | 2/4 | 4/4 | 0/4 | 0/4 | improved |
| `entire_agreement` | 0/4 | 4/4 | 0/4 | 4/4 | 0/4 | 0/4 | improved |
| `excessive_payment_term` | 3/6 | 6/6 | 3/6 | 6/6 | 0/6 | 0/6 | improved |
| `international_data_processing` | 0/2 | 2/2 | 0/2 | 2/2 | 0/2 | 0/2 | improved |
| `liability` | 4/4 | 4/4 | 4/4 | 4/4 | 2/4 | 0/4 | improved |
| `marketing_reference` | 0/4 | 4/4 | 0/4 | 4/4 | 0/4 | 0/4 | improved |
| `notice_period` | 3/4 | 4/4 | 3/4 | 4/4 | 0/4 | 0/4 | improved |
| `penalty` | 6/6 | 6/6 | 6/6 | 6/6 | 3/6 | 0/6 | improved |
| `price_escalation` | 1/2 | 2/2 | 1/2 | 2/2 | 0/2 | 0/2 | improved |
| `setoff_restriction` | 8/8 | 8/8 | 8/8 | 8/8 | 0/8 | 0/8 | **REGRESSION (no improvement)** |
| `statute_of_limitations` | 4/4 | 4/4 | 4/4 | 4/4 | 2/4 | 0/4 | improved |
| `subcontractor_uncontrolled` | 1/2 | 2/2 | 1/2 | 2/2 | 0/2 | 0/2 | improved |
| `unilateral_change` | 2/4 | 4/4 | 4/4 | 4/4 | 0/4 | 0/4 | improved |
| `warranty_exclusion` | 1/6 | 6/6 | 3/6 | 6/6 | 0/6 | 0/6 | improved |
| `written_form_trap` | 3/4 | 4/4 | 3/4 | 4/4 | 0/4 | 0/4 | improved |

**Statute regressions: 1.** The baseline 48/80 exact and 12/80 FP; current 80/80 exact and 0/80 FP.

### Contract corpus — documents

| Document | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |
|---|---:|---:|---:|---:|---:|---:|---|
| doc-01 — Rahmenvertrag über Cloud-Dienste (SaaS) | 7/13 | 13/13 | 9/13 | 13/13 | 0/5 | 0/5 | improved |
| doc-02 — Einkaufsrahmenvertrag für Zulieferteile | 7/11 | 10/10 | 8/11 | 10/10 | 1/6 | 0/7 | improved |
| doc-03 — Generalunternehmervertrag über Bauleistungen | 7/10 | 10/10 | 7/10 | 10/10 | 2/7 | 0/7 | improved |
| doc-04 — Vertriebs- und Handelsvertretervertrag | 5/10 | 10/10 | 6/10 | 10/10 | 1/7 | 0/7 | improved |
| doc-05 — Anstellungsvertrag für leitende Angestellte | 5/8 | 8/8 | 5/8 | 8/8 | 2/9 | 0/9 | improved |
| doc-06 — Softwarelizenz- und Wartungsvertrag (On-Premises) | 5/10 | 10/10 | 6/10 | 10/10 | 2/8 | 0/8 | improved |
| doc-07 — Rahmenvertrag über Logistik- und Transportleistungen | 6/9 | 9/9 | 7/9 | 9/9 | 0/9 | 0/9 | improved |
| doc-08 — Allgemeine Geschäftsbedingungen eines Online-Shops (B2C) | 7/10 | 10/10 | 7/10 | 10/10 | 2/7 | 0/7 | improved |

### Contract corpus — families

| Family | Baseline exact | Current exact | Baseline any | Current any | Baseline FP | Current FP | Status |
|---|---:|---:|---:|---:|---:|---:|---|
| `as_is_software_disclaimer` | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 0/1 | **REGRESSION (no improvement)** |
| `assignment_restriction` | 6/7 | 7/7 | 6/7 | 7/7 | 0/5 | 0/5 | improved |
| `asymmetric_confidentiality` | 0/2 | 2/2 | 0/2 | 2/2 | 0/1 | 0/1 | improved |
| `asymmetric_termination` | 0/0 | 0/0 | 0/0 | 0/0 | 0/1 | 0/1 | **REGRESSION (no improvement)** |
| `auto_renewal` | 2/2 | 2/2 | 2/2 | 2/2 | 1/1 | 0/1 | improved |
| `burden_of_proof` | 2/5 | 5/5 | 3/5 | 5/5 | 0/1 | 0/1 | improved |
| `data_grant` | 1/2 | 2/2 | 1/2 | 2/2 | 0/2 | 0/2 | improved |
| `data_lockin` | 0/1 | 1/1 | 0/1 | 1/1 | 0/0 | 0/0 | improved |
| `data_processing_deficit` | 0/3 | 3/3 | 1/3 | 3/3 | 0/2 | 0/2 | improved |
| `deemed_acceptance` | 2/2 | 2/2 | 2/2 | 2/2 | 1/2 | 0/2 | improved |
| `entire_agreement` | 1/4 | 4/4 | 1/4 | 4/4 | 1/1 | 0/1 | improved |
| `excessive_payment_term` | 2/2 | 2/2 | 2/2 | 2/2 | 0/2 | 0/2 | **REGRESSION (no improvement)** |
| `insolvency_termination` | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 0/1 | **REGRESSION (no improvement)** |
| `jurisdiction` | 3/4 | 4/4 | 3/4 | 4/4 | 2/5 | 0/5 | improved |
| `liability` | 4/7 | 7/7 | 4/7 | 7/7 | 0/6 | 0/6 | improved |
| `marketing_reference` | 0/1 | 1/1 | 0/1 | 1/1 | 1/1 | 0/1 | improved |
| `non_compete` | 1/2 | 3/3 | 1/2 | 3/3 | 0/2 | 0/2 | improved |
| `non_solicitation` | 0/1 | 0/0 | 0/1 | 0/0 | 0/0 | 0/0 | **REGRESSION (no improvement)** (baseline-only; label moved) |
| `notice_period` | 2/4 | 4/4 | 2/4 | 4/4 | 1/2 | 0/2 | improved |
| `penalty` | 3/4 | 4/4 | 3/4 | 4/4 | 1/3 | 0/3 | improved |
| `price_escalation` | 1/2 | 2/2 | 2/2 | 2/2 | 0/2 | 0/2 | improved |
| `retention_of_title` | 0/1 | 1/1 | 0/1 | 1/1 | 0/0 | 0/0 | improved |
| `service_suspension` | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 0/1 | **REGRESSION (no improvement)** |
| `setoff_restriction` | 2/4 | 4/4 | 2/4 | 4/4 | 0/4 | 0/4 | improved |
| `statute_of_limitations` | 3/3 | 3/3 | 3/3 | 3/3 | 0/3 | 0/3 | **REGRESSION (no improvement)** |
| `third_party_indemnity` | 1/2 | 1/1 | 2/2 | 1/1 | 0/0 | 0/1 | improved |
| `unilateral_change` | 3/3 | 3/3 | 3/3 | 3/3 | 0/1 | 0/1 | **REGRESSION (no improvement)** |
| `unilateral_instruction` | 1/2 | 2/2 | 1/2 | 2/2 | 0/2 | 0/2 | improved |
| `unreasonable_audit` | 2/2 | 2/2 | 2/2 | 2/2 | 1/2 | 0/2 | improved |
| `warranty_exclusion` | 2/4 | 4/4 | 4/4 | 4/4 | 0/2 | 0/2 | improved |
| `written_form_trap` | 2/2 | 2/2 | 2/2 | 2/2 | 1/2 | 0/2 | improved |

**Contract regressions: 8.** The frozen baseline remains 49/81 exact, 55/81 any, 10/58 FP; current 80/80 exact, 0/59 FP. The two label corrections (`d2-09`, `d4-09`) explain the changed denominators; the baseline file itself is unchanged.

The raw any count for `third_party_indemnity` falls from 2/2 to 1/1 because `d2-09` was reclassified from a trap to a control. The success rate remains 100 %, so this is an annotation correction, not an engine regression; both denominators are printed above. `non_solicitation` has no current trap because its only labelled clause was the same correction, and is marked baseline-only rather than silently dropped.

## 5. Deliberate non-fixes

- **0 blind real-AGB clauses** remain without a detector. The 26 former uncovered clauses are now scored traps with general, statute-anchored rules for opt-out billing, contract transfer, handover fees, withdrawal restrictions, renovation, third-party use, waiver fictions, abandonment, success fees, price parity, exclusive dealing, cost shifting and liens. The 141 benign controls still show 0 false positives; no clause-specific phrase or ID was used.
- **17 synthetic red-team labels** remain open (9 lawful § 305b written-form clauses, 2 non-compete clauses, 2 third-country cases, 4 PDF/index extraction artefacts). They are documented, not relabelled as traps.
- **No detector was widened to catch an individual phrase**; any widening that cost a single false positive on a lawful clause was rejected. The global semicolon-continuation experiment is recorded as rejected in `docs/STATUTE_CORPUS.md`.
- **Twelve general detector types were added** (`contract_transfer_without_consent`, `handover_fee`, `withdrawal_restriction`, `renovation_obligation`, `third_party_use_ban`, `waiver_fiction`, `abandoned_property_forfeiture`, `success_fee_without_causation`, `price_parity`, `exclusive_dealing`, `landlord_lien`, `litigation_cost_shift`), plus general extensions to `auto_renewal`, `excessive_payment_term`, `penalty`, `warranty_exclusion` and `unreasonable_audit`. Residual count: **0**.
- **The contract annotation corrections `d2-09` and `d4-09` are not rewritten into the baseline**; they remain visible as a labelled recalculation in `docs/CONTRACT_CORPUS.md`.

## 6. Reproduce

```bash
node tools/verify_all.mjs
node tools/fault_injection_audit.mjs
node tools/fault_injection_audit.mjs --interrupt-selftest
node tools/delivery_audit_report.mjs
```

`tools/check_published_figures.mjs` runs before regeneration in `verify_all.mjs`,
so a hand-edited number in this note fails rather than being overwritten.
