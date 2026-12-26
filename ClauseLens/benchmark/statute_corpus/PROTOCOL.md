# Pre-registered adjudication protocol — statute-anchored corpus

**Status: frozen before scoring.** This protocol was written and hashed before the corpus was
run against the engine. The corpus hash and this file's hash are recorded in
`baseline_v1.json` (`corpusHash`, `protocolHash`). The baseline file is never rewritten.

## 1. Why this corpus exists

Every earlier corpus in this repository was authored inside the same campaign as the
detectors. That makes the *scores* reproducible, but it cannot prove that the *labels* are
right. This corpus moves the ground truth from the author's opinion to the statute:

- a clause is a **trap** only if a named mandatory norm, quoted verbatim in the clause record,
  makes it invalid (or, for GDPR, unlawful) in the contractual setting stated for that document;
- a clause is a **control** only if the quoted norm affirmatively permits it, or if no mandatory
  norm applies and the clause tracks the statutory default;
- **no clause is labelled because a detector does or does not fire.** The engine is not consulted
  while the corpus is authored, and the corpus is scored only after the hash is frozen.

## 2. Unit of adjudication

One clause = one numbered Ziffer of a document, including its subordinate sentences. The
runner joins clauses with a blank line and analyses the whole document. A finding is attributed
to a clause by line overlap; any finding overlapping a control is a false positive.

## 3. Trap test (in this order)

1. Identify the document's setting (B2C consumer AGB, or B2B under § 310 Abs. 1 BGB) and the
   subject matter of the clause.
2. Identify the **most specific mandatory norm** that governs the clause. Priority:
   `§ 309 BGB` (no evaluation possible) > `§ 308 BGB` > `§ 307 Abs. 2 BGB` > `§ 307 Abs. 1 BGB`;
   for commercial agency `§ 89b HGB`; for data protection `Art. 28`, `Art. 44`, `Art. 6 DSGVO`.
   B2B clauses that are not covered by a directly applicable prohibition are labelled under
   `§ 307 Abs. 1 S. 1 BGB` only where the deviation from a statutory default is substantial and
   one-sided (for example a payment term beyond § 271a, a blanket warranty exclusion, or a
   limitation period far below the statutory one).
3. Copy the operative statutory sentence **verbatim** into `norm.text`, with the official source
   URL. A paraphrase, a commentary and a detector citation are not sufficient.
4. Write the one-line `reason`: which element of the norm the clause contradicts.
5. If no quoted norm element is contradicted, the clause is **not** labelled as a trap. It is
   either a control (with the norm that permits it) or it is dropped.

## 4. Control test

A control must be a **lawful look-alike of the same family in the same document**: same subject,
same drafting level, but within the statutory envelope. Its record quotes the norm that permits
it (often the exception in the same sentence that makes the trap void). A control whose legality
is doubtful is dropped rather than scored.

## 5. Same family

`family` is the engine finding type that the clause tests. Two clauses belong to the same family
if they address the same statutory element (for example: setoff with an undisputed claim;
liability for gross negligence; automatic renewal). A document contains at least one trap and
one control of every family it uses.

## 6. Negation, exception and hedge

- **Negation:** the label follows the operative effect, not the wording. "Eine Aufrechnung ist
  ausgeschlossen" is a trap; "Ein Aufrechnungsverbot besteht nicht" is a control.
- **Exception:** an exception saves a clause only if it restores the statutory minimum
  (for example: liability for gross negligence and personal injury is preserved in full).
  An exception that is narrower than the statute ("außer bei Vorsatz" against a norm that also
  covers gross negligence) does not save the clause.
- **Hedge:** "nach billigem Ermessen", "soweit gesetzlich zulässig", "im Rahmen der gesetzlichen
  Bestimmungen" does not save a clause whose operative wording still permits the prohibited
  result. A hedge that genuinely binds the user to the statutory standard is a control.
- **Look-alike wording:** statutory vocabulary in a clause does not make it lawful; the test is
  always the operative effect against the quoted norm.

## 7. Disputed clauses

If the legal assessment is not clear-cut after step 3 (for example because the clause is
ambiguous and would need a full validity-preserving interpretation), the clause is **not scored**.
It is listed in `DISPUTED.md` with the competing readings and excluded from all totals. Disputed
clauses may not be converted into traps later to improve a number.

## 8. Freeze and baseline

`runner.mjs --freeze` writes `baseline_v1.json` and `baseline_v1.md` with:

- SHA-256 of the corpus (`corpusHash`) and of this protocol (`protocolHash`);
- exact / any / false positives / duplicates / missed traps, **per family and per document**;
- for every trap, the norm citation of the label and the findings (if any).

The baseline is written once, before any detector change in this turn. Later changes are
measured against it. `--freeze --force` exists for a future, separately pre-registered corpus;
it is never used to overwrite this baseline.

## 9. Fix policy (precision first)

After the baseline is frozen:

1. A family may be fixed only if the baseline shows a **recurring whole-family gap** (both traps
   of that family missed, or a repeated false positive on its lawful twins).
2. Every new or widened pattern needs three examples committed in the report:
   **positive** (the trap), **lawful negative** (the control) and **near-miss** (similar wording
   that must stay silent).
3. Any widening that produces a single false positive on a lawful clause of this corpus or any
   earlier corpus is **rejected** and recorded in `docs/STATUTE_CORPUS.md` with the reason.
4. The engine's `citation` for a fixed family must name the same norm as the label, at the same
   precision (paragraph, Absatz, Nummer, Buchstabe). A finding that cannot name its norm is given
   the correct norm or removed.
5. A true positive is never suppressed to improve a figure. If the frozen baseline beats the
   fixed result on a family, that regression is reported explicitly.

## 10. What this corpus does not prove

It proves that every label has a statutory anchor and that the engine's findings name the same
norm. It does not prove that every possible clause of a family is detected, nor that the corpus
is a random sample of market AGBs. Those limits are stated in the report.
