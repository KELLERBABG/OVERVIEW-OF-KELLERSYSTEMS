# Aureal Watermark — Commercial Licensing & Platform Terms

Aureal Watermark provides audio watermarking software for embedding and detecting keyed identifiers in supported audio workflows. 

While personal, hobby, and academic research use is completely free under the **PolyForm Noncommercial License 1.0.0**, commercial software integrations, commercial music releases, SaaS render loops, and enterprise platforms require a **Commercial Production License**.

---

## Commercial Licensing Matrix

| License Tier | Target Audience | Key Features Included | Price |
| :--- | :--- | :--- | :--- |
| **Creator Studio** | Independent producers, artists, mixing engineers | • Unrestricted commercial rights on all personal releases & beats<br>• Full access to Universal CLI (`aureal-watermark.cjs`)<br>• Offline Web Studio with a Web Worker engine<br>• Lifetime updates on major v0.x releases | **$89 / yr** *(or $9 / mo)* |
| **Promo Leak Suite** | Record labels, artist managers, DJ promo pools | • Everything in Creator Studio<br>• Automated Promo Leak Batch Generator (`batch_distribute.js`)<br>• One-Click Forensic Leak Audit Inspector (`audit_leak.js`)<br>• `recipients.json` distribution manifest with per-file SHA-256 (unsigned JSON that also records the watermark key)<br>• Support terms per the commercial agreement | **$290 / yr** *(or $29 / mo)* |
| **Platform & API** | Beat marketplaces, stem distribution, stock libraries | • Headless Node.js backend integration rights<br>• Commercial export hook with measured service levels<br>• Unlimited automated watermarking loops<br>• Dual-band heavy lossy compression resilience | **Custom (annual)** |
| **Voice AI & Speech Platform** | Text-to-Speech (TTS), AI voice cloning, AI podcasting | • Custom technical integration support<br>• Audio watermark embedding and detection workflows<br>• No regulatory or C2PA certification is included | **Custom (annual)** |
| **Audio Forensics & Legal Lab** | Digital forensic labs, copyright lawyers, expert witnesses | • Client-side offline forensic audit suite (`verifier.html`)<br>• Raw $E_b/N_0$ and SQNR signal-to-noise ratio reports<br>• Custom branding & white-label verification inspector<br>• Detection reports for independent review; no court-admissibility claim | **Custom (annual)** |

Prices are quoted in US dollars (USD); the checkout shows the currency it charges.

---

## Regulatory and C2PA Context (No Compliance Certification)

### 1. EU AI Act Article 50 Context (No Compliance Certification)
Article 50 of the European Union AI Act establishes transparency obligations for certain providers and deployers. This software does not provide legal advice or certify that an implementation complies with the Act.
* **The Vulnerability of Metadata:** Traditional metadata (ID3 tags, WAV RIFF chunks, C2PA manifest envelopes) is routinely stripped when audio is uploaded to TikTok, Instagram Reels, YouTube Shorts, WhatsApp, or compressed via lossy codecs.
* **Aureal's role:** Aureal embeds a keyed identifier in audio. Detection depends on the source audio, codec, and processing; this is not a compliance determination.

### 2. The C2PA Content Credentials Persistence Bridge
Aureal does not create, validate, or recover C2PA manifests. Its ID may be used as an application-level lookup value alongside independently maintained provenance records; the repository example is illustrative, not a certified C2PA implementation.

---

## License Enforcement & Air-Gapped Operation

Commercial licenses do not require continuous internet connectivity or intrusive DRM phone-home servers. Enterprise clients operating in secure, air-gapped mastering facilities can run Aureal completely offline.

Revocation is checked, not assumed: `~/.aureal/license.json` stores the licence key because it is the only credential Polar accepts for a re-check. The file is created with mode `0600` on platforms that support POSIX permissions; Windows does not apply that mode, so there the file relies on the account's own profile permissions. When the CLI status command or the Studio runs and the cached licence is older than seven days, it revalidates the key with Polar. Only a `404` (Polar's documented not-found, revoked, disabled or expired answer) or an explicit revoked/disabled status clears the record back to Community Evaluation at that check; other HTTP errors and a network failure keep the cached rights, so a machine that stays offline keeps working. Audio processing itself never contacts the network. A record cached by an older version, before key retention, cannot be revalidated until the key is activated on that machine again.

---

## Liability and Insurance Position

The forensic tier produces signed technical records. It does not provide an expert opinion, a
legal determination, or a guarantee of admissibility, and the Licensor does not hold professional
indemnity insurance that would underwrite such a role. Liability is limited by
`legal/COMMERCIAL_EULA.md`. A buyer that needs an insured expert-witness or chain-of-custody
process should use its own provider alongside the report; buying professional indemnity cover is
an owner decision (O7), not a property of this software.

## Free Tier, Service Levels and Procurement

- What the free licence is for, and its boundary: [`docs/FREE-TIER.md`](FREE-TIER.md).
- Measured latency, throughput and backpressure (measurements, not a contractual promise):
  [`docs/SERVICE-LEVELS.md`](SERVICE-LEVELS.md).
- Purchase-order, VAT and signature path: [`docs/PROCUREMENT.md`](PROCUREMENT.md).
- Security policy and questionnaire: [`SECURITY.md`](../SECURITY.md),
  [`docs/SECURITY-QUESTIONNAIRE.md`](SECURITY-QUESTIONNAIRE.md).

## Known Limitations

These apply to every tier; they are properties of the watermark, not of the licence.

* **Collusion / averaging attacks defeat recovery.** The product does not implement collusion-resistant fingerprinting: `batch_distribute.js` embeds only the per-recipient payload ID (there is no per-recipient codeword), and `src/tardos.js` is a standalone scoring utility that the embed/detect pipeline does not feed. Averaging copies from several recipients erases the recovered ID (measured).
* **Very short excerpts are never recovered.** Anything shorter than one frame (~1 s at 44.1 kHz) cannot decode, and ~1.8 s excerpts recover for roughly half of the start offsets swept on our fixture.
* **The reported carrier band can be wrong after filtering.** Both band hypotheses reuse the same spreading sequence, so a filtered signal may be attributed to the wrong band in the result and in the forensic report.

---

## Purchasing & Commercial Inquiry

To purchase a commercial license, discuss enterprise terms, or request a custom integration pilot:

1. **Email:** Licensing inquiries can be submitted directly to **[business@kellersystems.dev](mailto:business@kellersystems.dev)** (Founder / Licensing Desk).
2. **Checkout:** Solo and Label tiers are purchased through the [Pricing Page](https://aureal.kellersystems.dev/pricing). Where self-serve checkout is not yet live, the page opens a sales email and the licence key is issued after payment.
3. **Invoicing:** Wire transfer, Stripe invoice, and corporate purchase orders (PO) are accepted; the path and the owner-supplied fields (VAT ID, signatory) are documented in [`docs/PROCUREMENT.md`](PROCUREMENT.md).
