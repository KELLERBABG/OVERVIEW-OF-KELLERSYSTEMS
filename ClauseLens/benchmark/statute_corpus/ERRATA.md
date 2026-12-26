# Post-freeze erratum v1 (2026-11-28)

`baseline_v1.json` / `baseline_v1.md` are **not rewritten**. This file records the
only authorised correction after the freeze; machine-readable detail is in
`erratum_v1.json`.

- Original corpus SHA-256: `276da90564e93b93d3f9c6c77c6e4c68e3b0d51f138f17f26096aa320ff887bf`
- Corrected corpus SHA-256: `acf5e01d68adc0dc93fa339114122036636869407d07724489b47dc4717365a1`
- Protocol SHA-256 (unchanged): `bea410fb2c6453f678c823f7d6a8f8f7a9640e557145331802d9d267ab7b3340`

## Why an erratum is required

A legal-anchoring sample (60 clauses from seven families not changed by the
Turn-7 fixes; see `docs/LEGAL_SAMPLE_AUDIT.md`) found two defects:

1. **`d05-price-t1`, `d05-price-t2`, `d05-price-c1`, `d05-price-c2`** were anchored
   in § 309 Nr. 1 BGB. That provision expressly excludes goods or services supplied
   under a **Dauerschuldverhältnis**. The document is a mobile/internet contract, so
   the cited norm did not reach any of the four clauses. The two traps remain traps,
   but under § 307 Abs. 1 S. 1 BGB: a 4 % automatic increase in month two, and a
   unilateral increase of up to 5 % in the first four months, each without a cost
   basis or termination right, are one-sided price determinations. The two controls
   (twelve-month start plus proven cost increase plus termination right; fixed
   price) are lawful under the same norm.
2. **`d04-burden-t1`** said the customer must prove that a defect already existed at
   acceptance. That is already the statutory burden after acceptance, not a
   § 309 Nr. 12 shift. The clause was replaced by one that imposes on the customer
   the burden of proving the contractor's **malfreie Herstellung** and excludes the
   contractor's burden — the prohibited element under § 309 Nr. 12 lit. a/b BGB.

## Effect

Both corrections preserve the 80 traps / 80 controls structure and the measured
result (80/80 exact, 0/80 FP, 13 justified multi-findings). The frozen baseline
(48/80 exact, 12/80 FP) remains the pre-fix measurement and is compared unchanged.
The scorecard and every generated report use the corrected corpus hash above.

No other clause was changed in this erratum.
