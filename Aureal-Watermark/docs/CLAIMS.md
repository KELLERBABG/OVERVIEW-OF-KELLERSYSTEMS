# Claim inventory — M1

Every numeric and capability claim on the shipped surfaces, mapped to the test or
measurement that proves it. This is the artefact M1's first two exit criteria ask for:

1. a written inventory exists, and
2. every claim in it has a passing check, or has been removed.

It is enforced by `test/claims.test.js`, not by good intentions. That test extracts every
numeric token from the surfaces listed below and fails if a token is not classified here.
When a page gains a number, this file has to say where it comes from.

## How this is checked

```bash
node --test test/claims.test.js     # coverage + every cited proof exists
npm test                            # the proofs themselves
```

**Surfaces in scope** (the published commercial and technical surface):

- `README.md`, `index.html`, `llms.txt`, `llms-full.txt`
- `site/**/*.html` (index, pricing, docs, studio, verifier, legal)
- `lexicon/**/*.html` (the 31 published lexicon pages)
- `docs/*.md` (except this inventory), `legal/COMMERCIAL_EULA.md`

**What counts as a claim.** A statement a buyer could check: a measured quantity with a
unit, a count, a ratio, a performance figure, or a behavioural capability. A bare integer
that is an identifier, port, HTTP status code, postal address, section number, version
component, date or code sample is **not** a claim; those are listed in §4 so the census is
complete and auditable.

**What this does not prove.** The test proves that each row cites a file that exists and
that every published number is classified. It does not re-derive each measurement; that is
what the cited test or evidence file does. Rows marked *owner-set* are commercial terms, not
claims about the software.

## 1. Measured claims

| Claim | Published in | Proof | Numbers |
| :--- | :--- | :--- | :--- |
| Codec survival matrix, 10 real masters × first 30 s, verify mode: MP3 128 7/10, MP3 192 9/10, MP3 320 9/10, AAC 96 4/10, AAC 128 9/10, AAC 256 9/10, Opus 64 9/10, Opus 96 9/10, Opus 128 9/10, Vorbis q4 9/10 | README, docs/TECHNICAL_SPECIFICATIONS.md, docs/WHITEPAPER.md | `docs/evidence/CODEC-MATRIX.md`, `docs/evidence/codec-raw.json`, `test/codec.test.js`, `scripts/evidence/codec-matrix.js` | 7, 9, 4, 10, 30, 128, 192, 320, 96, 256, 64, 137 |
| Mean confidence per codec row (0.60, 0.90, 0.45, 0.87, 0.89) is the measured mean, not a target | docs/TECHNICAL_SPECIFICATIONS.md | `docs/evidence/codec-raw.json` | 0.60, 0.90, 0.45, 0.87, 0.89 |
| Integrated loudness delta ≤ 0.01 dB over 20 real masters; max 0.0024 dB | docs/TECHNICAL_SPECIFICATIONS.md | `docs/evidence/perceptual-raw.json`, `scripts/evidence/perceptual-report.js` | 20, 0.0024, 0.01 |
| Sample-peak delta on the float buffer: max 0.0789 dB, gate 0.1 dB, attenuation forbidden | docs/TECHNICAL_SPECIFICATIONS.md | `docs/evidence/perceptual-raw.json` | 0.0789, 0.1 |
| A 0 dBFS master's delivered integer peak is unchanged — exactly 0.000 dB; 32-bit float keeps the reported overshoot | docs/TECHNICAL_SPECIFICATIONS.md (headroom row) | `test/watermark.test.js` ("embedding never rescales the master") | 0 |
| Watermark level across 20 real masters: −53.21 to −60.62 dBFS RMS, published as a spread | README, docs/WHITEPAPER.md, docs/TECHNICAL_SPECIFICATIONS.md | `docs/evidence/perceptual-raw.json`, `scripts/evidence/level-fixture.js` | 53.21, 60.62, 53, 20 |
| Speech-like fixture at strength 0.5 dual band: −41.44 dBFS peak / −57.63 dBFS RMS | docs/PAYLOAD-FORMAT.md, docs/TECHNICAL_SPECIFICATIONS.md | `scripts/evidence/level-fixture.js` | 41.44, 57.63, 0.5 |
| Watermark is muted on silence at or below −54 dBFS | README, docs/PAYLOAD-FORMAT.md | `src/embed.js`, `test/watermark.test.js` | 54 |
| Watermark sits at least 32–36 dB below host audio at nominal strength | docs/PAYLOAD-FORMAT.md, docs/TECHNICAL_SPECIFICATIONS.md | `docs/evidence/perceptual-raw.json`, `src/embed.js` | 32, 36 |
| Crop sweep: on the named 12 s stereo fixture, 1.8 s excerpts recover at 42 of 93 start offsets (~50 %) | README, docs/TECHNICAL_SPECIFICATIONS.md | `scripts/evidence/crop-offsets.js` (`npm run evidence:crops`) | 42, 93, 1.8, 12, 50 |
| Low-pass sweep: 20, 18, 16, 9 and 8 kHz survive; 14, 12, 10, 7 and 5 kHz do not | README | `scripts/evidence/crop-offsets.js` (`npm run evidence:crops`) | 20, 18, 16, 9, 8, 14, 12, 10, 7, 5 |
| Anything shorter than one frame (~1 s at 44.1 kHz) is never recovered | README, docs/COMMERCIAL_LICENSING.md | `scripts/evidence/crop-offsets.js` | 1, 44.1 |
| Blind gate calibrated on 10,000 unmarked 2.2 s units: 0 accepted, modelled budget below 1 in 10^6 | site/docs.html, docs/FRAME-V2.md | `docs/evidence/FALSE-ACCEPT.md`, `docs/evidence/false-accept-raw.json`, `test/statistics.test.js` | 10,000, 2.2, 0, 1, 6 |
| The old blind line (z = 12.45, confidence 0.35) was never checked against the null and accepted 3 of 44 real masters | docs/FRAME-V2.md | `docs/evidence/FALSE-ACCEPT.md` | 12.45, 0.35, 3, 44 |
| CRC repair is verify-only: it would widen the accept set to 1,177 of 65,536 codewords per hypothesis | docs/FRAME-V2.md, docs/TECHNICAL_SPECIFICATIONS.md | `test/frame.test.js`, `test/statistics.test.js` | 1,177, 65,536, 65536 |
| Service levels at 44.1/48/96 kHz: embed p95 461.4 / 434.8 / 778.5 ms; verify p95 986.5 / 1251.9 / 2485.6 ms; blind max 46771.8 / 44892.4 / 96683.9 ms; health max 5.3 ms | docs/SERVICE-LEVELS.md, docs/SERVICE.md, docs/SECURITY-QUESTIONNAIRE.md | `docs/SERVICE-LEVELS.md` measured block, `docs/evidence/load-test-raw.json`, `test/commercial.test.js` | 461.4, 434.8, 778.5, 986.5, 1251.9, 2485.6, 46771.8, 44892.4, 96683.9, 5.3, 5.4, 51.1, 44.1, 48, 96 |
| Throughput at 44.1/48/96 kHz: 125 / 124 / 67 embed files per minute, 61 / 49 / 25 verify per minute, blind one per 46.8 / 44.9 / 96.7 s, RSS 510 / 539 / 922 MB | docs/SERVICE-LEVELS.md, docs/SECURITY-QUESTIONNAIRE.md | `docs/evidence/load-test-raw.json`, `test/commercial.test.js` | 125, 124, 67, 61, 49, 25, 46.8, 44.9, 96.7, 510, 539, 922 |
| Reference machine: 12 logical CPUs, Node 22.23.2, 4 DSP workers, 3-minute 48 kHz masters | docs/SERVICE-LEVELS.md | `docs/evidence/load-test-raw.json` | 12, 22.23, 4, 180 |
| 10,000-file batch: 3,177 processed before SIGKILL, 3,100 persisted, restart 4.3 → 4.9 s, 14.2 s total, 705.52 items/s, 0 failed / 0 duplicate | docs/SERVICE-LEVELS.md | `docs/evidence/BATCH-10000.md`, `docs/evidence/batch-10000-raw.json`, `test/commercial.test.js` | 10,000, 3,177, 3,100, 4.3, 4.9, 14.2, 705.52 |
| Health during a slow decode stays under 250 ms | docs/SERVICE.md | `test/service.test.js`, `test/transcode.test.js` | 250, 5 |
| Queue is bounded at 64; a full queue returns 503 and a job over 180 s returns 504 with a 5 s Retry-After | docs/SERVICE.md, docs/SECURITY-QUESTIONNAIRE.md, docs/SERVICE-LEVELS.md | `test/service.test.js`, `docs/SERVICE.md` | 64, 503, 504, 180, 5 |
| Whole-file body contract: 100 MB cap, 411 for chunked, 413 for oversize, 415 for malformed audio | docs/SERVICE.md, docs/SERVICE-LEVELS.md | `test/service.test.js`, `test/rest.test.js` | 100, 411, 413, 415 |
| Batch state is written 0600 in a 0700 directory on POSIX | docs/SERVICE.md, docs/SECURITY-QUESTIONNAIRE.md | `src/service/`, `test/service.test.js` | 0600, 0700 |
| CLI `--rate` accepts 44100, 48000 and 96000 Hz; `--channels` accepts 1 or 2 | site/docs.html, docs/USAGE.md | `bin/auralwatermark.js`, `test/cli.test.js` | 44100, 48000, 96000, 2 |
| v2 frame: 80 symbols, 8-sample chip floor, 16-bit CRC over 64 data symbols, level scale √(80/48) ≈ 1.291, 67 % more symbols per one-second frame | README, site/docs.html, docs/FRAME-V2.md, docs/PAYLOAD-FORMAT.md | `test/frame.test.js`, `docs/FRAME-V2.md`, `test/fixtures/frame-v2-golden.json` | 80, 8, 16, 64, 1.291, 67, 40, 95 |
| A frame is defined in time, so 44.1, 48 and 88.2 kHz carry the same 80 bits | docs/FRAME-V2.md | `test/frame.test.js` | 44.1, 48, 88.2, 80 |
| 32-bit payload space: 4,294,967,296 identifiers (0 to 4,294,967,295) | site/docs.html, site/studio.html, docs/TECHNICAL_SPECIFICATIONS.md, docs/USAGE.md | `test/payload.test.js`, `src/frame.js` | 4.29, 4,294,967,295, 4294967295, 4,294,967,296 |
| Carrier bands: high 17.0–19.5 kHz (centre 18.25 kHz), mid 4.5–13.5 kHz (centre 9.0 kHz), dual 8–19.5 kHz | site/index.html, site/verifier.html, site/docs.html, docs/ARCHITECTURE.md, docs/USAGE.md | `src/signal.js`, `test/band.test.js` | 17.0, 19.5, 18.25, 4.5, 13.5, 9.0, 8, 16.5, 17, 13, 20 |
| Confidence = clamp((z − 3.0) / 27.0, 0, 1), with z from the matched template | site/docs.html, docs/TECHNICAL_SPECIFICATIONS.md, docs/WHITEPAPER.md | `src/detect.js`, `test/statistics.test.js` | 3.0, 27.0, 1.0, 0.0 |
| The quietest fixture in the matrix (`get lost ending 137 synt.wav`) failed every codec row | README, docs/TECHNICAL_SPECIFICATIONS.md | `docs/evidence/codec-raw.json` | 137 |
| Studio engine runs in a Web Worker with no network calls | docs/COMMERCIAL_LICENSING.md, site/studio.html | `test/browser-engine.test.js`, `test/no-telemetry.test.js` | |
| The promo workflow is written for a 200-recipient mailing | site/index.html | `scripts/batch_distribute.js`, `test/distribution.test.js` | 200 |
| A 200-recipient batch yields 200 distinct IDs and a key-free manifest | internal acceptance | `test/distribution.test.js` ("a 200-recipient batch…") | 200 |
| Detection sweeps speed drift at 0.998/1.002, 0.995/1.005 and 0.99/1.01 when the native and 44.1/48 kHz attempts fail | lexicon/speed-drift.html, llms.txt, llms-full.txt | `src/detect.js` (drift factors), `test/adversarial_suite.js` | 0.998, 1.002, 0.995, 1.005, 0.99, 1.01 |
| Confidence below ~0.03–0.30 on unmarked material is expected noise, not a match | docs/WHITEPAPER.md | `docs/evidence/FALSE-ACCEPT.md`, `test/statistics.test.js` | 0.03, 0.30 |

## 2. Capability claims

| Claim | Published in | Proof | Numbers |
| :--- | :--- | :--- | :--- |
| Embedding never rescales the master; overshoot is reported (`peakOut`, `overCeilingSamples`), never limited | README, docs/TECHNICAL_SPECIFICATIONS.md | `test/watermark.test.js` | |
| Reports are Ed25519-signed; a third party verifies from the report alone plus the public key | README, site/docs.html, docs/SECURITY-QUESTIONNAIRE.md | `test/report.test.js` | |
| Editing any of 20 fields breaks verification | docs/SECURITY-QUESTIONNAIRE.md | `test/report.test.js` ("editing any of 20 fields…") | 20 |
| Verification never reads the system clock; the timestamp is signed but self-asserted (`timestamp.authority` null until O5) | README, docs/SECURITY-QUESTIONNAIRE.md | `test/report.test.js` ("verification never reads the system clock") | |
| Two tenants' reports cannot be confused; a forged or substituted key is rejected | internal acceptance | `test/report.test.js` | |
| Append-only ledger: entries chain, a pinned key is enforced, editing or deleting a line breaks verification | internal acceptance | `test/ledger.test.js` | |
| v1 frames are detected forever and never emitted | docs/FRAME-V2.md | `test/legacy.test.js`, `test/frame.test.js` | |
| The frame accepts nothing but its own version and key ID; key ID is CRC-16 of the key (16-bit) | docs/FRAME-V2.md | `test/frame.test.js` | 16 |
| Blind mode reports no BER; verify mode reports a real one | README, site/docs.html | `test/statistics.test.js` ("blind mode reports no BER…") | |
| A two-copy average does not name a recipient (collusion is not solved) | README, docs/COMMERCIAL_LICENSING.md | `test/statistics.test.js` | |
| No outbound telemetry: the CLI, the executable and Studio make no analytics calls; the only outbound request is optional licence validation | site/legal/privacy.html, README | `test/no-telemetry.test.js` | |
| The engine runs fully offline / air-gapped after install | README, site/index.html | `test/browser.test.js`, `test/license.test.js` | 100 |
| Docker service binds loopback by default and is configurable via `HOST` / `PORT` | docs/SERVICE.md, README | `docker/docker-compose.yml`, `test/service.test.js` | 127.0, 8080 |
| API auth: missing or unknown token is 401, a known token without the route is 403, another tenant's batch is 404 | docs/SERVICE.md, docs/SECURITY-QUESTIONNAIRE.md | `test/service.test.js` ("a tenant without the route gets 403"), `src/service/auth.js` | 401, 403, 404 |
| Batch creation returns 202 with a `batchId` | docs/SERVICE.md | `test/service.test.js` | 202, 400 |
| Env defaults: `AUREAL_DSP_TIMEOUT_MS` 180000, `AUREAL_REQUEST_TIMEOUT_MS` 600000, `MAX_BODY_SIZE_MB` 100 | docs/SERVICE.md | `test/service-defaults.test.js`, `docker/server.js` | 180000, 600000, 100 |
| Default band geometry is clamped to [1000 Hz, sampleRate/2 − 100 Hz] | docs/ARCHITECTURE.md, docs/PAYLOAD-FORMAT.md | `src/signal.js`, `test/band.test.js` | 1000, 4500, 13500, 17000, 19500, 18250, 9000 |
| Watermark amplitude: `max(0.001, strength) × 0.0085`, ×0.85 dual, ×0.42 mid; band floors 0.005 mid / 0.015 high; 23 chips per symbol, 47 PRNG slots | docs/PAYLOAD-FORMAT.md, docs/TECHNICAL_SPECIFICATIONS.md, docs/FRAME-V2.md | `src/embed.js`, `src/signal.js`, `test/payload.test.js` | 0.001, 0.0085, 0.85, 0.42, 0.005, 0.015, 23, 47, 28 |
| Strength accepts 0.01 to 1.0; default 0.5 | docs/USAGE.md, site/docs.html | `test/payload.test.js` | 0.01, 1.0, 0.5 |
| `payloadId` accepts 0 to 4294967295; 0x12345678 is the golden vector's ID | docs/USAGE.md, docs/FRAME-V2.md | `test/payload.test.js`, `test/fixtures/frame-v2-golden.json` | 305419896 |
| CRC-guided repair spends 28 trials over the 8 lowest-confidence symbols and is verify-only | docs/PAYLOAD-FORMAT.md | `test/statistics.test.js` ("CRC-guided repair is verify-only") | 28, 8 |
| Frame field widths: 32-bit payload, 16-bit CRC, 8-bit fields, 72-bit protected body | docs/FRAME-V2.md | `test/frame.test.js` | 32, 16, 8, 72 |
| Vorbis/Opus/AAC/MP3 are supported through FFmpeg when present; the suite skips rather than guesses when it is absent | README, docs/USAGE.md | `test/transcode-missing.test.js`, `test/codec.test.js` | |
| Watermark survives MP3 128 at 7/10 and AAC 96 at 4/10 — the honest floor | README, site/index.html | `docs/evidence/CODEC-MATRIX.md` | 128, 96 |
| Reports state what they prove (produced with key X at time T for recipient R) and what they do not (authorship, prior custody) | README, site/docs.html | `test/report.test.js`, `site/docs.html` | |

## 3. Commercial terms (amounts set by the owner)

| Term | Published in | Proof | Numbers |
| :--- | :--- | :--- | :--- |
| Creator Studio and Promo Leak Suite list at the monthly and yearly amounts shown on the pricing page; Platform is quoted per contract. Prices are quoted in US dollars (USD), and the checkout's currency, tax and total are authoritative. | site/pricing.html, site/docs.html, README, legal/COMMERCIAL_EULA.md, docs/COMMERCIAL_LICENSING.md | `site/pricing.html`, `test/commercial.test.js` ("every shipped price is in US dollars") | 9, 29, 89, 290 |
| 14-day money-back guarantee, refund through the merchant of record | site/legal/terms.html, legal/COMMERCIAL_EULA.md | `site/legal/terms.html` | 14 |
| Statutory withdrawal references: §§ 355 ff. and § 356 Abs. 4 BGB; GDPR rights Art. 15, 16, 17, 18, 21; § 19 UStG small-business rule | site/legal/terms.html, legal/COMMERCIAL_EULA.md, site/legal/privacy.html, site/legal/impressum.html | the named statute, not this repository | 355, 356, 15, 16, 17, 18, 21, 19 |
| EU AI Act Article 50 is described as transparency context, not a compliance claim | README | `README.md` | 50 |

## 4. Numbers that are not claims

Listed so the census is complete. None of these asserts a measured quantity.

| What it is | Why it is not a claim | Numbers |
| :--- | :--- | :--- |
| Section, step and list numbering | Structure, not a measurement | 1, 2, 3, 4, 5, 6, 01, 02, 03, 2.0, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 3.4, 3.5, 11, 15, 19, 21, 22, 23, 24, 25, 26, 27, 28, 29 |
| Version components and dates | Release metadata | 0.2, 2.0, 2026, 88.2, 22.23 |
| Postal addresses and phone-free contact blocks | Contact data | 101, 106, 70736, 94107 |
| HTML entity for the menu glyph | Markup, not content | 9776 |
| Ports, loopback addresses and env defaults in code samples | Configuration examples | 8080, 127.0, 180000, 600000 |
| ffmpeg arguments in the lexicon red-line examples (`alimiter=limit=0.9`, `-ss 7.4`, `asetrate=…*1.04`) | Command examples, not claims about the software | 0.9, 7.4, 1.04 |
| 8 kHz fallback band edges (roughly 2.1–3.9 kHz) | An implementation constant of the 8 kHz path, not a performance figure | 3.9 |
| Illustrative sample certificate figures (Eb/N0 +14.13 dB, SQNR +17.14 dB, z 33.49, confidence 100.0 %, BER 0.00 %, 0/48 bits) | A capture of a real v0.2.5 run, labelled as such on the page; not a performance claim about the shipped engine | 14.13, 17.14, 33.49, 100.0, 0.00, 0, 48 |
| Regulation (EU) 2024/1689 (incl. Article 3(60)), Articles 50/111(4) and RFC 3161 citations | Legal and standards citations | 2024, 1689, 111, 3161, 60 |

## 5. Run metadata and disclosures (not product claims)

Neither row asserts behaviour of the software, so neither is backed by a behavioural test.
They are listed here so the census stays complete without pretending a check exists.

| What it is | Why it is not a check | Proof of record | Numbers |
| :--- | :--- | :--- | :--- |
| Suite size: 232 tests, 232 pass, 0 fail, 0 skips; without ffmpeg, 222 tests with 211 pass and 11 skips | A measurement of one run, reprinted for procurement; `npm test` reproduces it | `package.json` (`npm test`) | 232, 222, 211, 11 |
| No ISO 27001, SOC 2 or equivalent certification is claimed | A negative disclosure about the company, not a behaviour of the software | `docs/SECURITY-QUESTIONNAIRE.md` | 27001, 2 |
| Example payload IDs, hashes and file sizes in sample output | Illustrative, labelled as a sample | 883921, 928401, 987654, 1234567, 3,452,192, 3,100, 3,177 |
| Golden-vector constants and field offsets | Fixture data | 305419896, 79, 65536, 65,536 |
| Formula and geometry constants restated in prose | Proven by the code and tests above | 0.001, 0.0085, 0.42, 0.85, 1.291, 0.005, 0.015, 3.0, 27.0, 23, 47, 8, 72, 80 |
| Sample certificate readouts repeated in a code comment, including its timestamp | Illustrative sample, proven above | 1.000, 1.0, 0.0, 100.0, 0.00, 14.13, 17.14, 33.49, 8000, 19500, 48, 00 |
| Schema and version strings | Version metadata | 2.1, 2.2 |
| Ratio denominators and ranges reprinted from the rows above | Covered by their own row | 93, 65,536, 44, 48, 96, 20, 30 |
