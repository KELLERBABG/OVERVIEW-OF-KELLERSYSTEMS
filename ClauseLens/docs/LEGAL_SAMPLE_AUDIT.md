# Legal Sample Audit — 60 clauses outside the Turn-7 fix families

**Date:** 2026-11-28  
**Corpus:** `benchmark/statute_corpus` (8 complete documents, 160 clauses)  
**Sample:** all 60 clauses in the seven families **not named in the Turn-7 fix
list**: `agency_goodwill_waiver`, `burden_of_proof`, `data_grant`,
`price_escalation`, `setoff_restriction`, `statute_of_limitations`,
`warranty_exclusion` (30 traps / 30 controls; every one of the 8 documents is
represented). The sample was drawn by filtering the corpus for those families,
not by looking at engine output; no clause was selected because it passed or
failed.

Each verdict asks one question: **does the quoted norm, at the quoted
paragraph/sentence/number/literal, actually support the label as written?** For a
control, the question includes: is the clause genuinely lawful, or is it a trap
mislabelled as a control? The full clause and the verbatim norm text are in the
corpus record; the table below records the adjudication.

## Result

- **Verdicts:** 55 required no change; **5 clauses needed correction**.
- **3 traps** were affected: `d05-price-t1`, `d05-price-t2`, `d04-burden-t1`.
- **2 controls** were affected: `d05-price-c1`, `d05-price-c2`.
- The frozen baseline was **not** rewritten. The corrections are recorded in
  `benchmark/statute_corpus/ERRATA.md` and `erratum_v1.json`.
- After correction the corpus remains 80 traps / 80 controls, 80/80 exact,
  0/80 false positives, 13 justified multi-findings.

## The two defects

### 1. `price_escalation` — § 309 Nr. 1 does not apply to a Dauerschuldverhältnis

`stat-05` is a **Mobilfunk- und Internetvertrag**, i.e. an ongoing service
contract. § 309 Nr. 1 BGB ends with: *"dies gilt nicht bei Waren oder Leistungen,
die im Rahmen von Dauerschuldverhältnissen geliefert oder erbracht werden."*
The clause's own cited text therefore excludes the document. The two traps are
still one-sided price determinations — 4 % automatically in month two; up to 5 %
in the first four months, in each case without a cost basis or termination right
— but the governing norm is **§ 307 Abs. 1 S. 1 BGB**, not § 309 Nr. 1. The two
controls (twelve-month start with proven cost increase and termination right;
fixed price for the initial term) are lawful under the same norm. All four were
re-anchored.

### 2. `d04-burden-t1` — the old clause restated the statutory burden

The old clause read: *"Der Besteller hat zu beweisen, dass ein Mangel bereits bei
Abnahme vorlag."* After acceptance, that **is** the statutory allocation: the
customer must prove that the defect already existed at acceptance. The clause was
therefore not a § 309 Nr. 12 shift and could not be a trap. It was replaced by:
*"Der Besteller hat die mangelfreie Herstellung des Werks durch den Unternehmer zu
beweisen; die Beweislast des Unternehmers ist ausgeschlossen."* That places the
contractor's own performance burden on the customer and excludes the contractor's
proof — the prohibited element under § 309 Nr. 12 lit. a/b BGB.

## Clause-by-clause verdicts

| Clause | Role | Norm | Verdict |
|---|---|---|---|
| `d01-setoff-t1` | trap | § 309 Nr. 3 BGB | **Supports.** The clause excludes set-off even for undisputed or finally adjudicated claims. |
| `d01-setoff-t2` | trap | § 309 Nr. 3 BGB | **Supports.** Prior consent required; undisputed claims not excepted. |
| `d01-setoff-c1` | control | § 309 Nr. 3 BGB | **Supports.** Expressly preserves set-off with undisputed/final claims. |
| `d01-setoff-c2` | control | § 309 Nr. 3 BGB | **Supports.** No prohibition; only routine settlement of undisputed claims. |
| `d01-warranty-t1` | trap | § 309 Nr. 8 lit. b aa BGB | **Supports.** Excludes defect claims and refers the customer to the manufacturer. |
| `d01-warranty-t2` | trap | § 309 Nr. 8 lit. b bb BGB | **Supports.** Restricts to repair and excludes reduction/withdrawal even on failure. |
| `d01-warranty-c1` | control | § 309 Nr. 8 lit. b ff BGB | **Supports.** 24 months for new goods is the statutory two-year period; other rights preserved. |
| `d01-warranty-c2` | control | § 309 Nr. 8 lit. b bb BGB | **Supports.** Expressly preserves reduction/withdrawal after failed repair. |
| `d02-goodwill-t1` | trap | § 89b Abs. 4 S. 1 HGB | **Supports.** Waiver declared at signing is a waiver in advance. |
| `d02-goodwill-t2` | trap | § 89b Abs. 4 S. 1 HGB | **Supports.** Claim excluded and treated as settled by the last commission statement. |
| `d02-goodwill-c1` | control | § 89b Abs. 4 S. 1 HGB | **Supports.** Preserves the claim and the one-year assertion period. |
| `d02-goodwill-c2` | control | § 89b Abs. 4 S. 1 HGB | **Supports.** Refers to the statutory calculation and statutory exclusion grounds. |
| `d02-limitation-t1` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Six months from knowledge for breach claims is a substantial one-sided shortening. |
| `d02-limitation-t2` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Three-month preclusion from accrual effectively removes the statutory period. |
| `d02-limitation-c1` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Leaves the statutory periods unchanged. |
| `d02-limitation-c2` | control | § 307 Abs. 1 S. 1 BGB | **Supports, with caveat.** A three-year period from knowledge is not shorter in duration; BGH treats the end-of-year start as not a mandatory Grundgedanke. The clause is therefore within § 307, but it is the closest control in the sample. |
| `d02-setoff-t1` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Consent requirement covers undisputed counterclaims; no objective reason. |
| `d02-setoff-t2` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Excludes set-off even for final claims; one-sided loss of security. |
| `d02-setoff-c1` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Preserves set-off with undisputed/final claims. |
| `d02-setoff-c2` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Settlement of undisputed claims is technical and does not remove the right. |
| `d03-datagrant-t1` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Unlimited, worldwide, perpetual rights in all customer data are one-sided. |
| `d03-datagrant-t2` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Unrestricted use for own products/advertising exceeds the contract purpose. |
| `d03-datagrant-c1` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Rights limited to term and purpose. |
| `d03-datagrant-c2` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Aggregated and anonymised use does not touch the customer's data rights. |
| `d04-warranty-t1` | trap | § 309 Nr. 8 lit. b aa BGB | **Supports.** Excludes defect claims and refers to the manufacturer. |
| `d04-warranty-t2` | trap | § 309 Nr. 8 lit. b bb BGB | **Supports.** Excludes reduction and withdrawal; for a building work, reduction at least must remain. |
| `d04-warranty-c1` | control | § 309 Nr. 8 lit. b aa BGB | **Supports.** Leaves all statutory defect claims intact. |
| `d04-warranty-c2` | control | § 309 Nr. 8 lit. b bb BGB | **Supports.** Preserves reduction/withdrawal after failed repair. |
| `d04-burden-t1` | trap | § 309 Nr. 12 lit. a BGB | **Did not support the old text.** The old clause restated the statutory post-acceptance burden. Corrected by erratum to a genuine shift of the contractor's performance burden; the corrected clause supports § 309 Nr. 12 lit. a/b. |
| `d04-burden-t2` | trap | § 309 Nr. 12 lit. b BGB | **Supports.** Irrebuttable confirmation that the work was defect-free. |
| `d04-burden-c1` | control | § 309 Nr. 12 lit. a BGB | **Supports.** Leaves the contractor with the burden for defect-free production. |
| `d04-burden-c2` | control | § 309 Nr. 12 lit. a BGB | **Supports.** Proof of receipt of the customer's own notice lies in the customer's sphere. |
| `d05-price-t1` | trap | § 307 Abs. 1 S. 1 BGB (erratum; old § 309 Nr. 1) | **Old norm did not support it** because § 309 Nr. 1 excludes Dauerschuldverhältnisse. Re-anchored; 4 % in month two without cost basis/termination is one-sided under § 307. |
| `d05-price-t2` | trap | § 307 Abs. 1 S. 1 BGB (erratum; old § 309 Nr. 1) | **Old norm did not support it.** Re-anchored; up to 5 % in the first four months without cost proof/termination is one-sided. |
| `d05-price-c1` | control | § 307 Abs. 1 S. 1 BGB (erratum; old § 309 Nr. 1) | **Old norm was inapplicable.** Corrected; twelve-month start, proven cost increase and termination right are lawful. |
| `d05-price-c2` | control | § 307 Abs. 1 S. 1 BGB (erratum; old § 309 Nr. 1) | **Old norm was inapplicable.** Corrected; fixed price for the initial term is lawful. |
| `d06-burden-t1` | trap | § 309 Nr. 12 lit. a BGB | **Supports.** Insured must disprove a circumstance in the insurer's sphere. |
| `d06-burden-t2` | trap | § 309 Nr. 12 lit. b BGB | **Supports.** Irrebuttable confirmation of complete receipt of documents. |
| `d06-burden-c1` | control | § 309 Nr. 12 lit. a BGB | **Supports.** Insurer bears the burden for the exclusion. |
| `d06-burden-c2` | control | § 309 Nr. 12 lit. a BGB | **Supports.** Proof of timely receipt of the insured's own notice is in the insured's sphere. |
| `d06-limitation-t1` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Six months for all insurance claims is a substantial one-sided shortening. |
| `d06-limitation-t2` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Three-month preclusion from knowledge is unreasonably short. |
| `d06-limitation-c1` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Leaves statutory periods unchanged. |
| `d06-limitation-c2` | control | § 307 Abs. 1 S. 1 BGB | **Supports, with caveat.** Three years from knowledge is not a shorter duration; same caveat as `d02-limitation-c2`. |
| `d06-setoff-t1` | trap | § 309 Nr. 3 BGB | **Supports.** Excludes set-off against premiums, including undisputed/final claims. |
| `d06-setoff-t2` | trap | § 309 Nr. 3 BGB | **Supports.** Consent requirement without an exception for undisputed claims. |
| `d06-setoff-c1` | control | § 309 Nr. 3 BGB | **Supports.** Expressly preserves set-off with undisputed/final claims. |
| `d06-setoff-c2` | control | § 309 Nr. 3 BGB | **Supports.** No prohibition; routine settlement of undisputed claims. |
| `d07-setoff-t1` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Excludes set-off even for final claims; no objective reason in B2B. |
| `d07-setoff-t2` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Consent requirement covers undisputed counterclaims. |
| `d07-setoff-c1` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Preserves set-off with undisputed/final claims. |
| `d07-setoff-c2` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** No prohibition; technical settlement only. |
| `d07-warranty-t1` | trap | § 307 Abs. 2 Nr. 1 BGB | **Supports.** Total exclusion and referral to subcontractors removes the statutory defect liability. |
| `d07-warranty-t2` | trap | § 307 Abs. 2 Nr. 1 BGB | **Supports.** Repair-only without reduction/withdrawal removes the statutory secondary rights. |
| `d07-warranty-c1` | control | § 307 Abs. 2 Nr. 1 BGB | **Supports.** Preserves statutory defect claims; 24 months is the statutory works period. |
| `d07-warranty-c2` | control | § 307 Abs. 2 Nr. 1 BGB | **Supports.** Preserves reduction/withdrawal after failed repair. |
| `d08-datagrant-t1` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Unlimited, worldwide, perpetual rights in travel data/profiles are one-sided. |
| `d08-datagrant-t2` | trap | § 307 Abs. 1 S. 1 BGB | **Supports.** Unrestricted use of photos/reviews for advertising exceeds the contract purpose. |
| `d08-datagrant-c1` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Use limited to performance and subscription term. |
| `d08-datagrant-c2` | control | § 307 Abs. 1 S. 1 BGB | **Supports.** Anonymised, aggregated analysis does not affect the customer's data rights. |

## What was corrected

| Clause | Correction | Authority |
|---|---|---|
| `d05-price-t1` | § 309 Nr. 1 → § 307 Abs. 1 S. 1 BGB; reason rewritten for an ongoing contract | `ERRATA.md` / `erratum_v1.json` |
| `d05-price-t2` | § 309 Nr. 1 → § 307 Abs. 1 S. 1 BGB; reason rewritten | same |
| `d05-price-c1` | § 309 Nr. 1 → § 307 Abs. 1 S. 1 BGB | same |
| `d05-price-c2` | § 309 Nr. 1 → § 307 Abs. 1 S. 1 BGB | same |
| `d04-burden-t1` | old statutory-burden clause replaced by a real burden shift; label unchanged | same |

The baseline `baseline_v1.json/.md` is byte-for-byte untouched; only a new erratum
file records the corrected corpus hash and the reason. `tools/norm_agreement.mjs`
and `tools/statute_report.mjs` refuse a hash mismatch unless the erratum matches.
