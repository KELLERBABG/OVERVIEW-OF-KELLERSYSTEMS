# Provenance Audit: Detectors vs. Scored Data

Generated: 2026-11-28 by `node tools/audit_provenance.mjs`

## What this audit proves

The evaluation corpora are only meaningful if the detectors encode legal substance
rather than the wording of the clauses they are scored on. This audit extracts every
literal word run from every detector pattern and severity guard, normalises it, and
searches for any run of **5–8 consecutive words** that also occurs in a scored clause of an
**independent** corpus. It separately scans for benchmark IDs, corpus paths, file names
and company names in detector code.

Audited sets:
- adversarial contract corpus: 139 clauses
- holdout corpus: 237 clauses
- blind real-world AGBs: 634 paragraphs
- statute-anchored adjudication corpus: 160 clauses (every label carries its norm)

The holdout and blind sets are independent of pattern authorship. The contract and
statute corpora were built in this campaign and the statute corpus was used to fix
recurring family gaps after its baseline was frozen; they are audited for **keying**
(copied wording, IDs, paths, company names), not presented as independent evidence.

The tuned set (`benchmark/fresh_agb`, 153 clauses) was written alongside the
rules and is therefore **not** evidence of independence; overlaps there are listed
separately and are not counted as a pass or a failure of this audit.

## Result

| Check | Findings |
|---|---|
| Copied wording (≥5 words) in audited corpora | 0 |
| Benchmark IDs / corpus paths in detector code | 0 |
| Company names in detector code | 0 |
| **Decisive violations** | **0** |

**PASS.** No detector is keyed to scored wording, IDs, file names or company names.

## Tuned-corpus overlap (informational)

Overlaps with the tuning corpus: **2**. These are expected where a
detector was written for a known clause family and are not used as evidence.

| Rule | Kind | Words | Overlap | Clause |
|---|---|---|---|---|
| `written_form_trap` | pattern | 6 | `schriftform kann seinerseits nur schriftlich abbedungen` | `wft-01` |
| `entire_agreement` | pattern | 5 | `dieser vertrag enthält alle vereinbarungen` | `ent-02` |

## Method notes and limits

- Literal runs are extracted after removing character classes, escapes and quantifiers,
  so a pattern's *structure* is not mistaken for copied text.
- Function words are dropped; the comparison is on content-word sequences, which makes
  the check stricter than raw substring matching for German legal prose.
- A six-word overlap can occur by chance in statutory phrasing (e.g. "soweit gesetzlich
  zulässig"). Such runs are reported, not silently excused; the rule then has to be
  rewritten or the overlap justified in this file.
