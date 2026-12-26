# What the free tier is for

The free tier is an **evaluation and non-commercial licence**, not a smaller copy of the product.
It exists so a buyer can prove the watermark survives *their* pipeline before paying, and so
personal, academic and research users can use the engine without a purchase.

The full engine is in the free download on purpose. A crippled evaluation would not answer the
only question a label or a platform actually has: does the mark survive my mastering chain,
encoder and delivery platform? Hiding that behind a trial would make the paid tiers look like
unlock keys for code the buyer has not been able to test.

## The boundary

| | Free (evaluation) | Paid (Creator / Promo / Platform) |
| :-- | :-- | :-- |
| Engine, CLI, Studio, verifier | Yes | Yes |
| Personal, academic, non-commercial use | Yes, PolyForm Noncommercial 1.0.0 | — |
| Commercial releases and client delivery | **No** | Yes, per tier |
| Promo-pool distribution and leak audit | **No** | Promo Leak Suite |
| Automated / backend integration rights | **No** | Platform |
| Named counterparty, invoice, purchase order | **No** | Yes |
| Support terms | **None** | Per the commercial agreement |
| Use of reports in a commercial dispute | **No** | Per the commercial agreement |

The free licence is non-commercial only (`LICENSE.md`, PolyForm Noncommercial 1.0.0). A label
cannot put that licence into a client contract, cannot get an invoice against it, and cannot name
a counterparty to its legal team. That is the invoice's argument: the paid tiers sell **rights,
accountability and an integration path**, not extra DSP.

## What this decision changes

- The pricing page states the free tier's purpose and boundary instead of only saying it is free.
- The README, the commercial licensing page and the docs table use the same wording.
- No technical gate is added in this milestone: the free/paid boundary is a licence term, and the
  current build reports its licence state rather than blocking the engine. Enforcement is a
  separate decision; M3's ledger and M8's purchase-to-activation check are where it would live.

## What it does not claim

- It is not a trial: there is no expiry and no feature timer.
- It is not a support channel and carries no response commitment.
- It does not include the right to distribute watermarked audio commercially, or to present a
  report as an expert opinion in a dispute. Reports are technical records; see
  `docs/SECURITY-QUESTIONNAIRE.md` and `docs/COMMERCIAL_LICENSING.md`.

Owner decision O7 (entity, VAT, DPA, insurance, contractual support) is what turns the paid side
into a purchase order a large buyer can issue; this document only fixes what the free side is for.
