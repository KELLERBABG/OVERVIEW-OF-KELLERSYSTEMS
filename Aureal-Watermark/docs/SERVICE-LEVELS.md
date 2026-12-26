# Measured service levels

These are **measurements, not a contractual SLA**. They describe what the self-hosted service in
`docker/server.js` did on the reference machine, so a platform team can size a deployment and a
buyer can see the difference between a measured capability and a promise. Contractual support or
availability terms are owner actions (O7); nothing on the website or in
this document creates one.

Every number below comes from `docs/evidence/LOAD-TEST.md` and
`docs/evidence/BATCH-10000.md`, generated against the engine at
source sha256 `c71125522278e0bbe8740b26c45b0c588bdde69ec62de1c50fd60acd8629ace9`
(recorded in `docs/evidence/load-test-raw.json`). Re-run `npm run evidence:load` and
`npm run evidence:batch` to replace them. Both runs were made on the current working tree with
`FFMPEG_BIN` resolved to the bundled ffmpeg-static binary.

## Request latency and throughput — 3-minute stereo masters

Reference machine: 12 logical CPUs, Node 22.23.2, Windows, 4 DSP workers, loopback HTTP,
synthesized 180 s 16-bit WAV per rate. `files/min` is measured wall throughput of a sequential
request loop, not `1000/p95`. Verify mode supplies the expected payload id; blind mode does not.

| rate | embed p95 | embed files/min | verify p95 | verify files/min | blind max | health during blind | peak RSS |
| :-- | --: | --: | --: | --: | --: | --: | --: |
| 44.1 kHz | 461.4 ms | 125 | 986.5 ms | 61 | 46.8 s | 51.1 ms | 510 MB |
| **48 kHz** | **434.8 ms** | **124** | **1251.9 ms** | **49** | **44.9 s** | **5.3 ms** | **539 MB** |
| 96 kHz | 778.5 ms | 67 | 2485.6 ms | 25 | 96.7 s | 5.4 ms | 922 MB |

Blind detection is a whole-file fold and is the expensive path; it is why the batch API exists.
"health during blind" is the worst of ten `/v1/health` probes issued from the client while a blind
detection occupied a worker, which is the evidence that the HTTP thread never waits for DSP.

## Operational behaviour

These are enforced by the service, not measured once:

| behaviour | value | source |
| :-- | :-- | :-- |
| authentication | bearer token required on every route except `/v1/health` and `/` | `docs/SERVICE.md` |
| per-tenant authorisation | 403 when the tenant lacks the route | `docs/SERVICE.md` |
| queue backpressure | 503 + `Retry-After: 1` when 64 jobs are waiting | `docs/SERVICE.md` |
| per-job timeout | 180 s, then 504 + `Retry-After: 5` and the worker is replaced | `docs/SERVICE.md` |
| body contract | whole files only, 411 for chunked, 100 MB cap | `docs/SERVICE.md` |
| batch restart | at-least-once for the last flush window (100 items) | `docs/SERVICE.md` |

## Batch — 10,000 files with a crash

10,000 × 2 s 8 kHz mono WAV, embedded through the HTTP batch API with 4 workers; the process was
SIGKILLed at ~30 % and restarted on the same batch directory. Each watermarked WAV is written to
the output directory, so the throughput includes 10,000 file writes (320 MB):

| measurement | value |
| :-- | --: |
| items | 10,000 |
| processed before SIGKILL | 3,177 |
| results persisted at kill | 3,100 |
| kill → healthy restart | 4.3 s → 4.9 s |
| completed | 14.2 s total |
| throughput including crash, restart and output writes | 705.52 items/s |
| failed / duplicate results | 0 / 0 |
| output files written | 10,000 |

## What is not promised

- **No availability or uptime SLA.** The service is self-hosted; uptime is the operator's
  infrastructure.
- **No support response target here.** Contractual support terms are O7.
- **No performance guarantee on other hardware.** The table is one machine; container and cloud
  numbers will differ.
- **No detection-power guarantee.** The false-accept budget is measured (M5); the miss rate at a
  given duration and strength is still an open measurement gap.
- **No claim of a queue of servers.** Batch state is single-node; horizontal scaling needs
  sticky batch ownership.

<!-- measured-levels
embed.p95.44100=461.4
embed.p95.48000=434.8
embed.p95.96000=778.5
verify.p95.44100=986.5
verify.p95.48000=1251.9
verify.p95.96000=2485.6
blind.max.44100=46771.8
blind.max.48000=44892.4
blind.max.96000=96683.9
health.max.48000=5.3
batch.itemsPerSecond=705.52
-->
