# Security questionnaire (pre-filled)

Answers for Aureal Watermark 0.2.8, self-hosted deployment, as of 2026-11-30. Every answer names
where it comes from in this repository so a reviewer can check it instead of trusting it. Where
the honest answer is "not held", it says so; owner-only items are marked with their
owner-action reference and are not claimed.

Scope: the engine, CLI, Studio, verifier and the Docker REST service. The marketing site and
payments are third-party hosted and are called out as such.

| # | Question | Answer and source |
| :-- | :-- | :-- |
| 1 | What customer data does the product process? | Audio is processed in memory. Batch `detect` writes no audio; `embed` batches write watermarked copies to `AUREAL_BATCH_OUTPUT_DIR`, and the state file never contains inline uploads. Source: `docs/SERVICE.md`, `src/service/batch.js`. |
| 2 | Is audio written to logs? | No. Logs are structured JSON and a redactor drops secret-named fields and typed audio buffers. Source: `src/service/log.js`, `test/service.test.js` ("structured logs carry no audio and no key"). |
| 3 | Is there telemetry or phone-home? | No telemetry, analytics or health pings. The only outbound request is optional licence validation against Polar.sh when a commercial key is entered. Source: `site/legal/privacy.html`. |
| 4 | Is data encrypted at rest by the service? | No. Batch state and embed outputs are written mode 0600 on POSIX in plain form; volume encryption is left to the operator. Source: `docs/SERVICE.md`, `src/service/batch.js`. |
| 5 | Is data encrypted in transit by the service? | The service speaks plain HTTP and does not terminate TLS. Put it behind a TLS-terminating gateway; `HOST` defaults to loopback. Source: `docs/SERVICE.md`. |
| 6 | How are users authenticated? | Bearer tokens configured in `AUREAL_TENANTS`. Only SHA-256 digests are kept and compared with `timingSafeEqual`; missing or unknown token is 401. Source: `src/service/auth.js`. |
| 7 | How is authorisation enforced? | Each tenant has an explicit route list (`embed`, `detect`, `batch`, `metrics`); a known token without the route gets 403. Source: `test/service.test.js` ("a tenant without the route gets 403"). |
| 8 | How are tenants isolated? | A batch belongs to the tenant that created it; another tenant gets 404, not 403. Interactive requests carry no server-side state. Source: `src/service/batch.js`, `test/service.test.js`. |
| 9 | Where do secrets live? | In the process environment (`AUREAL_TENANTS`, watermark keys per request). Tokens and audio are never logged; the compose development token logs `security.devToken` until rotated. Source: `src/service/auth.js`, `src/service/log.js`. |
| 10 | Does the service store watermark keys? | It can: a batch that was given a `key` must store it to resume. The batch directory is created 0700 and the file 0600 on POSIX, and is documented as sensitive. Source: `docs/SERVICE.md`. |
| 11 | What cryptography is used? | Ed25519 signatures over forensic reports, SHA-256 token digests and file hashes, SHA-512 in report hashes. No home-grown cipher. Source: `src/signing.js`, `src/report.js`. |
| 12 | Who are the sub-processors? | Polar.sh (merchant of record and licence validation) and Cloudflare Pages (website hosting and access logs). No SaaS processor handles audio. Source: `site/legal/privacy.html`. |
| 13 | What is the retention period? | No audio retention by the service beyond the configured batch input/output directories. Inline uploads are memory-only and never written to state; batch state and output files remain until the operator deletes them. Website access logs follow Cloudflare's policy. Source: `site/legal/privacy.html`, `docs/SERVICE.md`. |
| 14 | Are backups provided? | No. Backing up `AUREAL_BATCH_DIR` and the signing key is the operator's responsibility. Source: `docs/SERVICE.md`. |
| 15 | What monitoring exists? | Prometheus `/metrics` (requests, DSP histogram, queue depth, workers, RSS, uptime) and JSON request logs with `X-Request-Id`. No APM or external monitoring is bundled. Source: `docs/SERVICE.md`. |
| 16 | What availability is promised? | None. The service is self-hosted; measured latency and throughput are published instead of an uptime SLA. Source: `docs/SERVICE-LEVELS.md`. |
| 17 | What throughput should we expect? | Measured on the reference machine: 124 embed files/min for 3-minute 48 kHz masters, 49 verify/min, 1 blind detection per 44.9 s, four workers. Source: `docs/SERVICE-LEVELS.md`. |
| 18 | What happens under overload? | The queue is bounded at 64; a full queue returns 503 with `Retry-After: 1`. A job over 180 s returns 504 with `Retry-After: 5` and the worker is replaced. Source: `docs/SERVICE.md`. |
| 19 | What is the false-positive rate? | Zero accepted of 10,000 unmarked detection units; the gate models a tail of 3.32e-7, published as a budget below 1 in 10^6. Source: `docs/evidence/FALSE-ACCEPT.md`. |
| 20 | What dependencies are shipped? | None at runtime; the CLI is a zero-dependency bundle and the only dev dependency is `rcedit`. Source: `package.json`, `README.md`. |
| 21 | How is the code tested? | 232 tests, 232 pass, 0 fail, 0 ffmpeg-gated skips; service behaviour is tested over real HTTP against the real engine, including compressed-input/output transcoding, 11 codec round-trips, the audit_leak MP3 case and a 25-case adversarial suite (including L−R/phase inversion) against a resolved ffmpeg. Source: `test/service.test.js`, `test/transcode.test.js`, `test/codec.test.js`, `test/adversarial_suite.js`. |
| 22 | Is there a vulnerability disclosure process? | Yes: a reporting channel, scope, safe harbour and a response commitment in `SECURITY.md`. No bug bounty and no formal bounty programme. Source: `SECURITY.md`. |
| 23 | Is there an incident-response runbook? | No formal IR runbook is held; `SECURITY.md` defines the reporting channel, not an incident process. Breach-notification wording is an outstanding owner action (O7), not claimed here. Source: `SECURITY.md`. |
| 24 | Which certifications are held? | None. No ISO 27001, SOC 2 or equivalent is claimed. Source: `SECURITY.md`. |
| 25 | Has a third party tested the product? | No external penetration test has been commissioned, and no certification is claimed. Source: `SECURITY.md`. |
| 26 | Does this make us AI Act compliant or C2PA conformant? | No. The product makes no compliance or C2PA claim; it embeds a keyed identifier and reports it. Source: `docs/COMMERCIAL_LICENSING.md`, `README.md`. |
| 27 | What are the secure defaults? | Loopback bind, auth required to start, empty CORS allow-list, 100 MB body cap, whole-file only, bounded queue and timeouts. Source: `docs/SERVICE.md`, `docker/docker-compose.yml`. |
| 28 | What legal documents exist? | Commercial EULA, terms of sale, privacy policy and impressum. A signed DPA and breach-notification commitment are owner actions O7 and are not claimed as done. Source: `legal/COMMERCIAL_EULA.md`, `site/legal/terms.html`. |
| 29 | Who signs a DPA and where is the VAT ID? | Not supplied yet. The entity is named in the EULA; VAT ID, signatory and DPA signature are owner action O7. Source: `docs/PROCUREMENT.md`. |
| 30 | What happens to a report in a legal dispute? | A report is a technical record signed by the tool. It is not a legal opinion, an expert determination, or proof of authorship; the liability position is in `docs/COMMERCIAL_LICENSING.md`. Source: `docs/COMMERCIAL_LICENSING.md`. |
