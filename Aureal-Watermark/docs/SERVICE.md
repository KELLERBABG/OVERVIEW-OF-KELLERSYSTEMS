# REST service contract (M6)

`docker/server.js` is the deployable service. This page is the contract a gateway, an SDK or
a platform team can build against; the measured numbers live in
[`docs/evidence/LOAD-TEST.md`](evidence/LOAD-TEST.md) and
[`docs/evidence/BATCH-10000.md`](evidence/BATCH-10000.md).

## Authentication

Every endpoint except `GET /v1/health` and `GET /` requires a bearer token:

```
Authorization: Bearer <token>
```

Tokens are configured with `AUREAL_TENANTS`, a JSON array:

```json
[
  { "id": "acme", "token": "<32+ random chars>", "routes": ["embed", "detect", "batch", "metrics"] },
  { "id": "reader", "token": "<32+ random chars>", "routes": ["detect"] }
]
```

- The token maps to one tenant; the tenant's `routes` decide what it may call.
- Missing or unknown token → `401` with `WWW-Authenticate: Bearer realm="aureal"`.
- Known token without the route → `403` (the caller is authenticated, just not allowed).
- Tokens are compared by SHA-256 digest with `timingSafeEqual`; the raw token is not kept in
  memory after startup and is never logged. Tokens shorter than 8 characters are rejected at
  startup; use at least 32 random characters in production.
- The service refuses to start without `AUREAL_TENANTS`. `docker/docker-compose.yml` starts
  with a development token (`dev-token-change-me`) so a clean checkout runs; the service logs
  `security.devToken` at startup while that tenant exists. Rotate it before exposing the port.

### Gateway contract

Auth is built in, so a gateway is optional. If you put one in front:

- Forward `Authorization` unchanged; do not strip or rewrite it, and do not treat the gateway
  as the only authenticator — the service checks the token itself.
- Rate limiting and TLS terminate at the gateway; the service publishes its own queue and
  latency metrics (below) for the gateway's upstream health check.
- Do not add a trusted-tenant header: there is no header that bypasses `Authorization`.
- `GET /v1/health` is public by design (orchestration probes), and it is the only route a
  load balancer needs.

## Endpoints

| Method | Path | Route permission | Notes |
| :-- | :-- | :-- | :-- |
| GET | `/v1/health` | public | status, workers, batch queue, ffmpeg |
| GET | `/` | public | endpoint directory |
| POST | `/v1/embed` | `embed` | binary audio or JSON `{audioBase64, id, ...}`; returns audio or JSON |
| POST | `/v1/detect` | `detect` | same inputs; `report=true` adds a signed forensic report |
| POST | `/v1/batch` | `batch` | creates a job, `202` with `batchId` |
| GET | `/v1/batch/:id` | `batch` | status; `?results=1` adds per-item results |
| POST | `/v1/batch/:id/cancel` | `batch` | stops the job after in-flight items |
| GET | `/metrics` | `metrics` | Prometheus text exposition |

A batch is owned by the tenant that created it. Another tenant gets `404` (not `403`), so a
batch id cannot be used to probe for existence across tenants.

## Whole-file contract

`POST /v1/embed`, `/v1/detect` and `/v1/batch` process one complete file per request:

- `Content-Length` is required. A chunked upload gets `411 Length Required` rather than being
  buffered, because the DSP needs the whole file before it can fold frames.
- Bodies are capped by `MAX_BODY_SIZE_MB` (default 100 MB); larger bodies get `413`.
- If you need to stream a corpus, use the batch API instead of chunked HTTP: it is resumable
  and does not hold a connection for the length of the job.

## Concurrency and backpressure

- DSP runs on `AUREAL_WORKERS` worker threads (default: cores − 1, capped at 4). The HTTP
  thread only parses and routes, so `/v1/health` answers while a three-minute master is being
  processed.
- `AUREAL_MAX_QUEUE` (default 64) bounds the queue. When it is full the answer is
  `503` with `Retry-After: 1`; the request is not accepted.
- `AUREAL_DSP_TIMEOUT_MS` (default 180000) bounds one job. A job over the limit gets `504`
  with `Retry-After: 5`; the stuck worker is terminated and replaced. The default is about
  four times the measured blind detection time for a 3-minute master (~47 s at 44.1 kHz, see
  `docs/evidence/LOAD-TEST.md`): a tighter limit would reject honest work.
- Batch jobs use `max(1, workers − 1)` threads, leaving at least one worker for interactive
  requests.

## Batch API

```bash
# Create (items are server-side names under AUREAL_BATCH_INPUT_DIR, or inline base64)
curl -s -X POST http://localhost:8080/v1/batch \
  -H "Authorization: Bearer $AUREAL_TOKEN" -H "Content-Type: application/json" \
  -d '{"op":"detect","items":[{"name":"master-0001.wav"},{"name":"master-0002.wav"}]}'
# -> 202 {"batchId":"...","status":"queued","total":2,"poll":"/v1/batch/..."}

# Poll
curl -s "http://localhost:8080/v1/batch/<batchId>" -H "Authorization: Bearer $AUREAL_TOKEN"
curl -s "http://localhost:8080/v1/batch/<batchId>?results=1" -H "Authorization: Bearer $AUREAL_TOKEN"

# Cancel
curl -s -X POST "http://localhost:8080/v1/batch/<batchId>/cancel" -H "Authorization: Bearer $AUREAL_TOKEN"
```

- State is one JSON file per batch under `AUREAL_BATCH_DIR`, written with an atomic rename.
  A restart (including a crash) reloads queued/running batches and continues from the first
  unfinished item; the client keeps its `batchId`.
- File-backed items must be bare names inside `AUREAL_BATCH_INPUT_DIR`; paths are rejected at
  creation with `400`.
- `op:"embed"` requires `AUREAL_BATCH_OUTPUT_DIR`. Each watermarked WAV is written to
  `<outputDir>/<batchId>/<index>-<name>` (inline items: `item-<index>.wav`), mode `0600` on
  POSIX, and the result carries `output` (path relative to the output directory) and `bytes`.
  There is no HTTP download endpoint: mount the directory to retrieve the files. Without the
  variable the API rejects the batch with `400` instead of acknowledging work it would discard.
- Inline `audioBase64` items are held in memory only and are never written to the state file.
  After a restart such an item fails with `inline audio is not retained across a restart` and
  the rest of the batch continues; file-backed items are the resumable path.
- `results` is `[{index, ok, detected, recoveredPayloadId, confidence, crcOk, score, ms}]` for
  `op:"detect"`, `[{index, ok, output, bytes, ms}]` for `op:"embed"`, or `[{index, ok:false, error}]`
  for a failed item; a failed item does not stop the batch.
- The state file contains the batch `key` when one was supplied, because a resumed job must be
  able to finish. The directory is created `0700` and the file is written `0600` on POSIX;
  treat `/data` as sensitive and do not back it up to shared storage.

## Observability

- One JSON log line per event on stdout (`AUREAL_LOG_LEVEL` = debug|info|warn|error).
  `http.request` carries `requestId`, `method`, `route`, `path`, `status`, `ms`, `tenant`,
  `origin`. Audio, watermark keys and tokens are never logged; `src/service/log.js` redacts
  secret-named fields as a second line of defence.
- `X-Request-Id` is echoed (or generated) on every response.
- `/metrics` exposes:

| metric | type | meaning |
| :-- | :-- | :-- |
| `aureal_http_requests_total{route,status}` | counter | requests by route and status |
| `aureal_dsp_seconds_{bucket,sum,count}{op}` | histogram | DSP time per operation |
| `aureal_dsp_queue_depth` | gauge | jobs waiting for a worker |
| `aureal_dsp_workers_busy` / `_pending` | gauge | pool occupancy |
| `aureal_process_resident_memory_bytes` | gauge | RSS |
| `aureal_uptime_seconds` | gauge | process age |

## Configuration

| variable | default | meaning |
| :-- | :-- | :-- |
| `AUREAL_TENANTS` | — (required) | tenant directory JSON |
| `AUREAL_CORS_ORIGINS` | empty | comma-separated allowed browser origins |
| `AUREAL_WORKERS` | cores − 1, max 4 | DSP worker threads |
| `AUREAL_MAX_QUEUE` | 64 | waiting jobs before `503` |
| `AUREAL_DSP_TIMEOUT_MS` | 180000 | per-job limit before `504` |
| `AUREAL_BATCH_DIR` | `$TMP/aureal-batches` | batch state |
| `AUREAL_BATCH_INPUT_DIR` | `$TMP/aureal-batch-input` | file-backed batch items |
| `AUREAL_BATCH_OUTPUT_DIR` | unset | watermarked WAVs from `op:"embed"`; required for embed batches |
| `AUREAL_REQUEST_TIMEOUT_MS` | 600000 | socket request timeout |
| `AUREAL_LOG_LEVEL` | info | log verbosity |
| `MAX_BODY_SIZE_MB` | 100 | request body cap |
| `HOST` / `PORT` | `127.0.0.1` / 8080 | bind address; compose sets `0.0.0.0` |

`HOST` defaults to loopback so a bare `node docker/server.js` is not exposed by accident; the
container sets `HOST=0.0.0.0` because that is what a container must do.

## Verified

`test/service.test.js` covers 401/403, the origin allow-list, non-blocking health during DSP,
queue backpressure, timeouts, the whole-file contract, the batch lifecycle, restart resume,
tenant isolation, metrics and log redaction — all over real HTTP against the real engine.
`test/transcode.test.js` drives the async FFmpeg path with a resolved binary: MP3/AAC/FLAC/OGG
uploads, WAV plus MP3/FLAC/AAC/M4A/OGG outputs, re-detection after an MP3 round-trip, a bounded
415 for malformed audio, and a `< 250 ms` health bound during a slow decode.
`test/transcode-missing.test.js` and `test/transcode-failing.test.js` assert bounded errors for an
absent or failing binary. All ffmpeg-dependent tests share the resolver in `test/ffmpeg-bin.js`:
`FFMPEG_BIN` when set (exclusively), otherwise ffmpeg-static, otherwise `ffmpeg` on PATH, with a
`-version` probe. With ffmpeg-static resolved, `test/codec.test.js` runs 11 MP3/AAC round-trips
across high, mid and dual bands, and `test/automation.test.js` runs its `audit_leak` MP3
transcode case, instead of skipping. `test/adversarial_suite.js` also runs against the resolved
binary and passes 25/25, including L−R mid/side subtraction and 0.5L−0.5R phase inversion. Those
attacks produce mono output carrying only the side watermark; `src/detect.js` now tries the
`key|side` hypothesis after the base key for mono verify input, while normal mono still stops at
the base key. The full suite is **232 tests, 232 pass, 0 fail, 0 ffmpeg skips**; with `FFMPEG_BIN`
unresolvable it is **222 tests, 211 pass, 0 fail, 11 skips**. These tests skip only when no
ffmpeg-capable binary resolves.
`npm run evidence:load` and `npm run evidence:batch` regenerate the published measurements.
