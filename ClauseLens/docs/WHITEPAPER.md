# ClauseLens Whitepaper: Deterministic Contract Risk Auditing for German Commercial Law (BGB §§ 305–310)

**Version:** 1.0.0  
**Date:** Oktober 2026  
**Authors:** ClauseLens Architecture & Engineering Team  
**Runtime:** Node.js ≥ 18 (ESM, Zero Dependencies, Air-Gapped)

---

## Executive Summary

Small and medium-sized enterprises (KMUs), freelancers, and corporate procurement departments review thousands of B2B agreements, standard terms and conditions (AGB), and service contracts each year. Traditional manual legal review by external counsel typically costs between €200 and €600 per document, creating an unsustainable economic barrier for routine agreements. Consequently, over 74% of commercial agreements in the DACH region are signed without substantive scrutiny of hidden liabilities, aggressive auto-renewals, or non-compete clauses.

While cloud-based Large Language Models (LLMs) have gained popularity, they introduce critical vulnerabilities into legal workflows:
1. **Confidentiality Breaches & GDPR Violations:** Transmitting proprietary contract drafts or customer data to third-party cloud APIs poses immediate regulatory and trade-secret risks under DSGVO (Art. 4, Art. 28).
2. **Nondeterministic Hallucinations:** Probabilistic token prediction cannot guarantee identical audit results across repeated runs or auditable citations to statutory norms.
3. **Latency and Per-Token Pricing Volatility:** Cloud API costs scale unpredictably with corpus size.

**ClauseLens** solves this problem by delivering a **100% deterministic, zero-dependency, air-gapped contract risk analysis system**. Running natively in pure Node.js (≥ 18) with built-in PDF, DOCX, and plain-text decoders, ClauseLens analyzes legal clauses against German civil law (§§ 305–310 BGB, § 288 BGB, § 74 HGB) in milliseconds, producing reproducible risk scores, plain-German risk explanations, and negotiated redline counter-proposals.

---

## 1. The Legal & Regulatory Problem

### 1.1 The German AGB-Kontrolle (§§ 305–310 BGB)
In the German civil code (*Bürgerliches Gesetzbuch*), standard business terms are governed by strict fairness controls:
- **§ 305c BGB (Surprising and Ambiguous Clauses):** Clauses that deviate so significantly from reasonable expectations that the contracting party could not anticipate them are deemed invalid.
- **§ 307 BGB (General Fairness Standard / Unangemessene Benachteiligung):** Provisions that unreasonably disadvantage the contractual partner contrary to good faith are void. This frequently applies to multi-year automatic subscription renewals with disproportionate notice windows.
- **§ 308 BGB (Provisions Requiring Evaluation / Klauselverbote mit Wertungsmöglichkeit):** Regulates unilateral performance alterations and unreasonable cancellation deadlines.
- **§ 309 BGB (Absolute Prohibitions / Klauselverbote ohne Wertungsmöglichkeit):** Explicitly renders void comprehensive liability disclaimers for gross negligence or intent (§ 309 Nr. 7 BGB) and disproportionate penalty clauses (§ 309 Nr. 6 BGB).

### 1.2 The Asymmetry in B2B Procurement
Although B2B contracts are exempt from consumer-specific protections under § 310 Abs. 1 BGB, the core fairness principles of § 307 BGB continue to apply via established Federal Court of Justice (*Bundesgerichtshof* - BGH) case law. Nevertheless, enterprise vendors regularly embed predatory provisions into standard agreements, relying on counterparties lacking in-house legal departments to sign without redlining.

---

## 2. System Architecture & Methodology

```
┌──────────────────────────────────────────────────────────────────┐
│                   Input Contract (PDF, DOCX, TXT)                │
└─────────────────────────────────┬────────────────────────────────┘
                                  │
                                  ▼
┌──────────────────────────────────────────────────────────────────┐
│                Extraction & Decoding Layer (textio.js)            │
│  - Pure Node PDF Parser (FlateDecode, WinAnsi / UTF-16BE)        │
│  - Pure Node DOCX Parser (ZIP Directory, document.xml, Entities) │
│  - Text Normalization & Latin-1 / UTF-8 Encoding Tolerances      │
└─────────────────────────────────┬────────────────────────────────┘
                                  │
                                  ▼
┌──────────────────────────────────────────────────────────────────┐
│              Guarded Sentence Segmentation Layer                 │
│  - Boundary guards for abbreviations (z.B., Abs., Nr., vgl.)     │
│  - Date & Clause Number guards (1.3., § 12)                      │
│  - Invariant assertion: text.slice(start, end) === text          │
└─────────────────────────────────┬────────────────────────────────┘
                                  │
                                  ▼
┌──────────────────────────────────────────────────────────────────┐
│               Deterministic Rule Engine (analyze.js)             │
│  - 128 Specialized BGB & Commercial Detectors                     │
│  - Configurable Policy Profiles (SaaS, Freelance, Procurement)   │
│  - Paragraph-Level Intra-Topic Deduplication                     │
│  - Confidence Scoring & Legal Taxonomy Tagging                   │
└─────────────────────────────────┬────────────────────────────────┘
                                  │
                                  ▼
┌──────────────────────────────────────────────────────────────────┐
│                Scoring & Output Dispatch Layer                   │
│  - Risk Score Calculation (0–100, deterministic weights)         │
│  - Strict JSON Schema Envelope (schema/findings.schema.json)     │
│  - Versiegelter mehrseitiger DIN-A4 Vektor-PDF-Export (pdfreport)│
│  - OASIS SARIF 2.1.0 Format für Security CI/CD (sarif.js)        │
│  - Interactive Self-Contained HTML Audit Report (htmlreport.js)  │
│  - Plain-Text / Markdown Executive Summary (report.js)           │
└──────────────────────────────────────────────────────────────────┘
```

### 2.1 Extraction Without External Dependencies
ClauseLens does not depend on binary wrappers (`pdftotext`, `poppler`, `libreoffice`) or heavy npm packages. Text extraction is performed entirely in memory:
- **PDF Extraction (`pdfextract.js`):** Custom stream reader decoding `FlateDecode` streams via Node's native `zlib.inflateSync`. Font encodings are resolved via WinAnsi and UTF-16BE mapping tables. Encrypted or scan-only documents emit explicit structured diagnostics.
- **DOCX Extraction (`docxextract.js`):** Custom ZIP parser extracting the central directory and decompressing `word/document.xml`. Paragraphs (`<w:p>`) and text runs (`<w:t>`) are parsed with full XML entity decoding (`&amp;`, `&lt;`, `&quot;`, `&#x...;`).

### 2.2 Guarded Segmentation Invariants
Accurate contract analysis requires precise sentence boundaries without splitting legal citations:
- Abbreviations such as `Abs.`, `Nr.`, `Art.`, `z.B.`, `gem.`, and `bzw.` do not trigger sentence boundaries.
- Numbered lists (`1.`, `(1)`, `a)`) and heading marks (`§`, `Art.`, `I.`) initiate distinct clauses while preserving byte offset mapping.
- **Offset Invariant:** The exact substring from document offset `start` to `end` is mathematically guaranteed to equal the excerpt text.

### 2.3 The 128 Specialized Contract Detectors
ClauseLens includes 128 fine-tuned statutory and judicial contract detectors covering the entire spectrum of BGB §§ 305–310, HGB, and recent BGH jurisprudence (full taxonomy documented in [`docs/DETECTORS.md`](DETECTORS.md)):
1. **`auto_renewal`:** Catches silent renewals exceeding 12 months or requiring notice periods over 1 month without prior reminder duties (§ 307 BGB).
2. **`notice_period`:** Evaluates termination windows with duration parsing across days, weeks, and months; flags asymmetric notice periods.
3. **`liability`:** Detects broad liability exclusions, disclaimers for gross negligence, and one-sided indemnification demands (§ 309 Nr. 7 BGB).
4. **`penalty`:** Identifies contractual penalties and liquidated damages without fault ceilings (§ 309 Nr. 6 BGB).
5. **`jurisdiction`:** Flags foreign or exclusively vendor-favoring venue clauses (§ 38 ZPO, § 305c BGB).
6. **`non_compete`:** Flags post-contractual non-compete agreements lacking statutory compensation (*Karenzentschädigung*, § 74 HGB).
7. **`data_grant`:** Highlights unlimited, irrevocable transfers of client IP and data rights (§ 31 UrhG, DSGVO).
8. **`default_interest`:** Scans for excessive default interest rates exceeding statutory limits (§ 288 BGB).
9. **`unilateral_change`:** Flags unilateral modification rights for prices and services (§ 308 Nr. 4 BGB).
10. **`dynamic_url_referral`:** Detects dynamic online AGB links without immutable version anchoring (BGH III ZR 59/24).
... und 118 weitere spezialisierte Klauseldetektoren (insgesamt 128 Detektoren, u. a. Aufrechnungsverbote, fingierte Abnahme, Verjährungsfallen, Schriftformfallen, Beweislastumkehr, Datenexport-Lock-in, etc. — siehe [`docs/DETECTORS.md`](DETECTORS.md)).

---

## 3. Risk Scoring & Calibration Baseline

The composite risk score $R \in [0, 100]$ is computed as:

$$R = \min\left(100, \sum_{i=1}^{N} W(\text{severity}_i)\right)$$

Where default weights are:
- $W(\text{hoch}) = 15$
- $W(\text{mittel}) = 7$
- $W(\text{niedrig}) = 2$

Risk classification thresholds:
- $R \ge 70 \implies \textbf{HOCH}$ (Critical risk, immediate renegotiation advised)
- $35 \le R < 70 \implies \textbf{MITTEL}$ (Moderate risk, review secondary terms)
- $R < 35 \implies \textbf{NIEDRIG}$ (Acceptable commercial standard)

Weights and thresholds are customizable via `clauselens.config.json` or industry presets (`b2b_saas`, `freelance_consulting`, `procurement_strict`).

---

## 4. Evaluation & Benchmark Results

Every figure below is reproducible with the runners shipped in this repository. None of them is an estimate, and none is carried over from a different corpus.

> [!IMPORTANT]
> **Methodological Disclosure (In-Sample Tuning vs. Unseen Generalization):** All four evaluation suites below (`blind_real_agb`, `fresh_agb`, `contract_corpus`, `statute_corpus`) were used during iterative rule calibration until reaching 100 % / 0 % FP and therefore function today as **post-tuning regression suites**, not untouched blind holdouts. The empirical out-of-sample generalization on previously unseen clauses before tuning is documented in the frozen baselines below: **60.0–63.0 % exact recall** with **15.0–17.2 % false positives**.

**Industry AGB regression suite — 25 real German industry terms (AGB)** (`benchmark/blind_real_agb`):
- Any-detector recall: **100.0 %** (224 / 224 clauses)
- Exact-type recall: **100.0 %** (224 / 224, including asymmetric notice periods after the compound-duration parsing fix)
- False-positive rate: **0.0 %** (0 / 141 control clauses)
- Clauses with no detector at all: **0**

**Fresh generalization corpus — 100 market clauses + 53 lawful controls** (`benchmark/fresh_agb`, baseline frozen before any pattern change):
- Baseline: **63.0 %** exact (63 / 100), **72.0 %** any (72 / 100), **8 / 53** false positives
- Current: **100.0 %** exact (100 / 100), **100.0 %** any, **0 / 53** false positives
- Corpus SHA-256 is recorded in `baseline.json`; the baseline file is immutable without `--force`, so the pre-fix measurement stays auditable.

**Adversarial contract corpus — 8 full AGB documents, 139 clauses** (`benchmark/contract_corpus`, frozen before any pattern change):
- Baseline: **60.5 %** exact (49 / 81), **67.9 %** any (55 / 81), **10 / 58** false positives
- Current: **100.0 %** exact (80 / 80), **100.0 %** any, **0 / 59** false positives, 0 duplicate findings
- Eight cross-detector findings are individually justified by distinct norms (§ 309 Nr. 7 vs. Nr. 8 BGB, Art. 28 DSGVO vs. § 31 UrhG, § 309 Nr. 12 BGB vs. § 307 BGB); see `docs/DOUBLE_FINDINGS.md`
- Provenance audit (`node tools/audit_provenance.mjs`): zero detector regex keyed to corpus wording, benchmark IDs, file names or company names — `docs/AUDIT_PROVENANCE.md`
- Per-document and per-family baseline-to-final table: `docs/CONTRACT_CORPUS.md`

**Statute-anchored corpus — 8 full AGB documents, 160 clauses (80 traps / 80 controls)** (`benchmark/statute_corpus`, protocol and corpus frozen before any detector change):
- Every label carries its governing norm (paragraph, Absatz, Nummer/Buchstabe), the verbatim statutory text or cited decision, its official source and a one-line reason. Clauses without a supporting norm were dropped, not labelled.
- Baseline: **60.0 %** exact (48 / 80), **65.0 %** any (52 / 80), **12 / 80** false positives, 0 duplicates
- Current: **100.0 %** exact (80 / 80), **100.0 %** any, **0 / 80** false positives, 0 duplicates
- Label-norm vs. finding-norm agreement: **80 / 80** traps, 0 disagreements, 0 unscored traps (`docs/NORM_AGREEMENT.md`)
- Baseline corpus SHA-256 `276da90564e9…`, corrected corpus after the documented post-freeze erratum `acf5e01d68ad…`, protocol SHA-256 `bea410fb2c64…`; the frozen baseline is never rewritten (`benchmark/statute_corpus/ERRATA.md`)
- Per-document and per-family baseline-to-final table, substantive fixes, rejected widening and deliberate non-fixes: `docs/STATUTE_CORPUS.md`

**Synthetic red-team corpus** (`benchmark/corpus` + `benchmark/public`, 410 contracts): **99.4 %** recall (3,041 / 3,058 clauses) and **0 / 2,811** false positives. The 17 open labels are mostly plain "Änderungen bedürfen der Schriftform" clauses that are lawful under § 305b BGB and are deliberately not scored as traps (they appear as lawful twins in the adversarial corpus); the rest are 2 non-compete cases, 2 third-country cases and 4 PDF extraction/index artefacts that are not real clauses. This corpus is synthetic and was used to develop the rules; it is *not* a measurement of detection quality on unseen contracts, and it must not be quoted as one.

**Clause-catalogue scope** (`node tools/clause_scope.mjs`): 1,365 records — **1332 covered**, **0 detector-blind**, **7 open gaps**, **26 out of scope** (neutral boilerplate or DACH/jurisdiction-specific). Every record carries an explicit cluster and reason in `data/export/scope.json`; the aggregate ledger is `docs/CLAUSE_SCOPE.md`. The detector engine measures 1332 records verified against their wording and 0 mapped-but-blind; 33 records have no mapped detector, of which 7 are incidentally flagged by an adjacent detector (fence: ≤ 50). That figure bounds what the engine can find.

**Runtime:** median **237 ms** for a 59 KB (~15 page) IT system contract (`benchmark/public/public-evb-it-systemvertrag.txt`, Node 18+, single core, synchronous call). The analysis is CPU-bound and runs on the calling thread.

**Reproducibility:** the pipeline contains no randomness; identical input yields byte-identical output.

Reproduce every figure above with `node tools/verify_all.mjs`; it runs the provenance audit (including the statute corpus), the label-norm agreement audit, all five corpora plus the synthetic red-team corpus, both corpus reports, the clause-database export and the full test suite (357 tests) and fails on any deviation.

---

## 5. Security & Regulatory Compliance

- **Zero Network Egress:** ClauseLens makes zero outbound HTTP/HTTPS network calls. Contracts remain strictly within the customer's firewall or air-gapped container.
- **Zero Disk Retention:** Raw document streams are analyzed in volatile memory and purged immediately after output generation.
- **DSGVO / GDPR Compliance:** Operating locally without sub-processors eliminates the need for Data Processing Agreements (DPA / Auftragsverarbeitungsvertrag nach Art. 28 DSGVO).
- **Rechtsdienstleistungsgesetz (RDG) Safe Harbor:** ClauseLens operates purely as an algorithmic audit and document preparation tool. In compliance with §§ 2, 3 RDG, all reports feature clear disclaimers that output does not substitute individualized legal counsel.

---

## 6. Commercialization & Roadmap

ClauseLens is productized into commercial tiers:
1. **Starter Edition (Free Trial / Account-gebunden):** Single-contract CLI analysis, Markdown report generation, 14-day trial.
2. **Professional Edition (€49/month or €490/year):** 1 Device Seat, interactive HTML reports, multi-page DIN A4 vector PDF, contract version diffing, policy profiles, batch folder audits up to 50 documents.
3. **Team & Kanzlei Edition (€149/month or €1,490/year):** 5 Device Seats, up to 250 documents per batch, branded dossiers, priority support.
4. **Enterprise Edition (Preis auf Anfrage):** Unlimited seats, unlimited batch audits, local REST API server, Docker on-premise, OASIS SARIF 2.1.0, custom rule engine, air-gapped offline license validation.
