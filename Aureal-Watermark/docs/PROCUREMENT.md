# Procurement path

This document describes how a buyer turns a quote into a purchase order and an invoice. It is the
engineering-side documentation of the path; the entity details, VAT ID and signature are owner
actions (O7) and are marked below rather than invented.

## Who the contract is with

**Lukas Negenborn, Aureal Watermark Software Development** — the Licensor named in
`legal/COMMERCIAL_EULA.md`, jurisdiction Stuttgart, Germany.

| field a buyer's procurement team asks for | status |
| :-- | :-- |
| legal entity name | named in `legal/COMMERCIAL_EULA.md` |
| registered address | in `site/legal/impressum.html` |
| VAT ID (USt-IdNr.) | **not yet supplied — O7** |
| named signatory | the Licensor is named; a countersignature block is **O7** |
| bank details / merchant of record | Polar.sh once self-serve checkout is live; direct invoice details are **O7** |

## Two paths

1. **Self-serve (Creator Studio, Promo Leak Suite).** When checkout is live, `/pricing` runs
   through Polar.sh as merchant of record. The buyer receives the licence key and a Polar
   invoice by email, and a PO number can be entered in the Polar checkout notes; Polar's
   invoice is the tax document. If checkout is not yet live, the page opens a sales email and
   the licence key is issued after payment.
2. **Quoted (Platform & API, Forensic).** Email `business@kellersystems.dev` with the scope,
   volume and term. A written quote follows. For a purchase order, the buyer issues the PO to the
   entity above once the VAT ID and signatory fields are filled (O7); the licence certificate is
   issued against the PO and the invoice is raised through the merchant of record or directly,
   as agreed.

## VAT and reverse charge

- When self-serve checkout is live, sales are B2B/B2C through Polar.sh, which handles VAT as merchant of record.
- A direct B2B invoice inside the EU is subject to the reverse-charge mechanism when the buyer
  supplies a valid VAT ID. That requires the Licensor's VAT ID on the invoice — **O7**. Until it
  exists, direct cross-border invoicing is not offered; use the sales email.
- When self-serve checkout is live, buyers outside the EU are invoiced without EU VAT under the merchant-of-record path.

## What the buyer gets

- A signed licence certificate naming the tier, term and licensee.
- The commercial EULA (`legal/COMMERCIAL_EULA.md`) and the security questionnaire
  (`docs/SECURITY-QUESTIONNAIRE.md`).
- The measured service levels (`docs/SERVICE-LEVELS.md`) and the false-accept evidence
  (`docs/evidence/FALSE-ACCEPT.md`) for technical due diligence.
- For Platform: the deployment contract (`docs/SERVICE.md`) and the air-gapped container.

## What is not offered

- No availability SLA and no support response target beyond the commercial agreement (O7).
- No professional indemnity cover is claimed; the position is stated in
  `docs/COMMERCIAL_LICENSING.md`.
- No certification (ISO 27001, SOC 2) and no legal admissibility claim for reports.

The three owner fields above are the only things between this documented path and exit criterion
2 of M7 ("a purchase order can be issued to one named legal entity with a VAT ID"). They are
tracked as O7, not as engineering work.
