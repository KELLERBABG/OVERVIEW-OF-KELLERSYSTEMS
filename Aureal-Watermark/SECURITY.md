# Security policy

This policy covers the Aureal Watermark engine, the CLI and Studio, the report verifier and the
Docker REST service in this repository. It does not cover third-party services (Polar.sh as
merchant of record, Cloudflare Pages for this website) or a deployment's own infrastructure.

## Supported versions

The current `0.2.x` line is supported. Security fixes land on the latest release; there are no
long-term branches. The wire format is versioned (v2 is current, v1 still detects), so a fix that
changes the DSP can ship without breaking files already watermarked.

## Reporting a vulnerability

Do not open a public issue for a security problem.

Email **security@kellersystems.dev** with `[SECURITY]` in the subject.

Include the affected version, the entry point (CLI, Studio, verifier, `docker/server.js`), a
reproduction if you have one, and what impact you believe it has. Do not include customer audio
or live licence keys.

**Response commitment.** We acknowledge a report within **5 business days** and give an initial
assessment (accepted, needs more information, or out of scope) within **10 business days**. We
will tell you when a fix ships and credit you by name or handle unless you ask us not to. There
is no bug bounty. This is a best-effort engineering commitment, not a commercial SLA; the
contractual support terms, if any, are in the commercial agreement.

## In scope

- Authentication or authorisation bypass in `docker/server.js`, including cross-tenant batch
  access and origin-allow-list bypass.
- Path traversal or file disclosure through the batch API or any upload path.
- Report forgery, seal or signature bypass, or a way to make a report claim an ID it did not
  recover.
- Key or token disclosure through logs, responses, batch state or the public assets.
- Memory-safety or denial-of-service bugs in the WAV/MP3 parsers or the DSP pool that a remote
  caller can trigger with a normal request.
- A false declaration caused by a crafted input that makes the detector accept with no mark,
  beyond the published false-accept budget.

## Out of scope

- Attacks that require the watermark key (the key is the secret; whoever holds it can forge).
- Collusion and averaging attacks: they are documented properties of the scheme, not
  vulnerabilities (`docs/COMMERCIAL_LICENSING.md`).
- Recovery failures after lossy processing or deliberate signal destruction; the measured limits
  are published rather than promised away.
- Social engineering, physical access, and issues in a deployment's own reverse proxy, TLS or
  operating system.
- Volumetric denial of service against a deployment you control; the service documents its queue
  and timeout behaviour instead of claiming DDoS protection.

## Safe harbour

We will not pursue legal action against good-faith research that stays within this policy, does
not access other people's data, does not degrade a running service, and gives us reasonable time
to fix the issue before disclosure. Coordinate disclosure with us; we aim to publish an advisory
when a fix ships.

## What this repository does not claim

- No ISO 27001, SOC 2 or similar certification is held.
- No third-party penetration test has been commissioned.
- No formal incident-response runbook is held; the reporting channel above is not an incident
  process.
- The reports are technical records signed by the tool; they are not a legal opinion, a
  court-admissibility certification, or proof of authorship.
- The self-hosted service has no availability SLA. Its measured latency, throughput and
  backpressure behaviour are in `docs/SERVICE-LEVELS.md`.

A pre-filled security questionnaire, with a source for every answer, is in
`docs/SECURITY-QUESTIONNAIRE.md`. Owner-only items (status page,
entity and VAT details, signed DPA) are tracked as owner actions and are not claimed
here.
