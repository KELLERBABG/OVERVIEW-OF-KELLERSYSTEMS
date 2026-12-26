// docker/server.js — HTTP REST microservice for Aureal Watermark.
//
// M6 (DEV/MILESTONE-RUN.md):
//   - bearer auth with per-tenant route permissions on every route except /v1/health and /
//   - explicit CORS allow-list; a foreign Origin is rejected before auth
//   - DSP runs on a bounded worker_threads pool, so the HTTP thread never blocks; a full
//     queue answers 503 + Retry-After, an over-time job answers 504 + Retry-After
//   - whole-file only (Content-Length required, chunked rejected) plus a resumable batch
//     API with job IDs (POST /v1/batch, GET /v1/batch/:id, POST /v1/batch/:id/cancel)
//   - request/body limits, per-job timeouts, structured JSON logs without audio or keys,
//     and Prometheus /metrics
//
// SECURITY: every external process is spawned with execFile(program, args[]) / execFileSync
// so no caller-controlled value is ever parsed by a shell. Output formats are allow-listed.
// FFmpeg runs asynchronously: a compressed upload or a transcoded response must not block
// the HTTP thread (and with it /v1/health) for the duration of the child process.

import { createServer } from "node:http";
import { execFile, execFileSync } from "node:child_process";
import { promisify } from "node:util";
import { cpus, tmpdir } from "node:os";
import { join } from "node:path";
import { writeFileSync, readFileSync, unlinkSync, existsSync, mkdirSync } from "node:fs";
import { randomBytes, randomUUID } from "node:crypto";

import { writeWav, parseWav } from "../src/wav.js";
import { generateForensicReport, formatForensicReportText } from "../src/report.js";
import { loadSigningKey } from "../src/signing.js";
import { createDspPool, PoolBusyError, PoolTimeoutError } from "../src/service/pool.js";
import { createBatchStore, BatchError, BATCH_OPS } from "../src/service/batch.js";
import { createMetrics } from "../src/service/metrics.js";
import { createLogger } from "../src/service/log.js";
import {
  authenticate,
  isAuthorised,
  loadTenantsFromEnv,
  normalizeTenants,
} from "../src/service/auth.js";
import { parseOrigins, originAllowed, applyCorsHeaders } from "../src/service/cors.js";

const DEFAULT_KEY = "aural-watermark-default-key";
const MAX_BODY_BYTES = (Number(process.env.MAX_BODY_SIZE_MB) || 100) * 1024 * 1024;
const FFMPEG_TIMEOUT_MS = Number(process.env.FFMPEG_TIMEOUT_MS) || 120_000;
const FFMPEG_BIN = process.env.FFMPEG_BIN || "ffmpeg";
const execFileAsync = promisify(execFile);
const CORS_ALLOW_HEADERS =
  "Authorization, Content-Type, X-Aureal-Payload-Id, X-Aureal-Key, X-Aureal-Strength, X-Aureal-Band, X-Aureal-Format, X-Aureal-Report, X-Request-Id";

/** Output container allow-list. Anything else is rejected with 400. */
export const OUTPUT_FORMATS = Object.freeze(["wav", "mp3", "flac", "aac", "m4a", "ogg"]);

/** Error carrying the HTTP status the handler should return. */
export class HttpError extends Error {
  constructor(status, message, headers = {}) {
    super(message);
    this.name = "HttpError";
    this.status = status;
    this.headers = headers;
  }
}

let cachedFfmpeg = null;
export function hasFfmpeg() {
  if (cachedFfmpeg !== null) return cachedFfmpeg;
  try {
    execFileSync(FFMPEG_BIN, ["-version"], { stdio: "ignore", timeout: 15_000 });
    cachedFfmpeg = true;
  } catch {
    cachedFfmpeg = false;
  }
  return cachedFfmpeg;
}

/**
 * Normalise a caller-supplied output format. Returns a member of OUTPUT_FORMATS or null.
 * Only this allow-list value is ever used to build a filename or an ffmpeg argument.
 */
export function normalizeOutputFormat(value) {
  const raw = String(value ?? "wav").trim().toLowerCase().replace(/^\./, "");
  return OUTPUT_FORMATS.includes(raw) ? raw : null;
}

/** Transcode arbitrary audio buffer to in-memory 16-bit PCM WAV (async: never blocks the event loop). */
export async function transcodeToWavBuffer(inputBuffer, ext = ".audio") {
  if (!hasFfmpeg()) {
    throw new HttpError(415, "FFmpeg is required to process compressed audio formats in this microservice.");
  }
  const id = randomBytes(8).toString("hex");
  const safeExt = /^\.[a-z0-9]{1,8}$/.test(String(ext)) ? String(ext) : ".audio";
  const tempIn = join(tmpdir(), `aureal_srv_in_${id}${safeExt}`);
  const tempOut = join(tmpdir(), `aureal_srv_out_${id}.wav`);

  try {
    writeFileSync(tempIn, inputBuffer);
    await execFileAsync(FFMPEG_BIN, ["-y", "-v", "error", "-i", tempIn, "-vn", "-acodec", "pcm_s16le", tempOut], {
      timeout: FFMPEG_TIMEOUT_MS,
    });
    return readFileSync(tempOut);
  } catch (err) {
    throw new HttpError(415, `Audio input could not be decoded: ${err.message.split("\n")[0]}`);
  } finally {
    try { if (existsSync(tempIn)) unlinkSync(tempIn); } catch {}
    try { if (existsSync(tempOut)) unlinkSync(tempOut); } catch {}
  }
}

/** Transcode WAV buffer to a target container. `targetFormat` is allow-listed. */
export async function transcodeFromWavBuffer(wavBuffer, targetFormat = "wav") {
  const fmt = normalizeOutputFormat(targetFormat);
  if (!fmt) {
    throw new HttpError(400, `Unsupported output format. Use one of: ${OUTPUT_FORMATS.join(", ")}.`);
  }
  if (fmt === "wav") return { buffer: wavBuffer, contentType: "audio/wav" };

  if (!hasFfmpeg()) {
    throw new HttpError(501, `FFmpeg is required to transcode output to '${fmt}'.`);
  }

  const id = randomBytes(8).toString("hex");
  const tempWav = join(tmpdir(), `aureal_srv_trans_${id}.wav`);
  const tempOut = join(tmpdir(), `aureal_srv_trans_${id}.${fmt}`);

  const CODECS = {
    mp3: [["-c:a", "libmp3lame", "-b:a", "320k"], "audio/mpeg"],
    flac: [["-c:a", "flac"], "audio/flac"],
    aac: [["-c:a", "aac", "-b:a", "256k"], "audio/aac"],
    m4a: [["-c:a", "aac", "-b:a", "256k"], "audio/mp4"],
    ogg: [["-c:a", "libvorbis", "-q:a", "7"], "audio/ogg"],
  };
  const [codecArgs, contentType] = CODECS[fmt];

  try {
    writeFileSync(tempWav, wavBuffer);
    await execFileAsync(FFMPEG_BIN, ["-y", "-v", "error", "-i", tempWav, "-vn", ...codecArgs, tempOut], {
      timeout: FFMPEG_TIMEOUT_MS,
    });
    return { buffer: readFileSync(tempOut), contentType };
  } catch (err) {
    throw new HttpError(500, `Output transcode to '${fmt}' failed: ${err.message.split("\n")[0]}`);
  } finally {
    try { if (existsSync(tempWav)) unlinkSync(tempWav); } catch {}
    try { if (existsSync(tempOut)) unlinkSync(tempOut); } catch {}
  }
}

function parseBandParam(band) {
  if (!band) return "dual";
  if (typeof band === "object") {
    const low = Number(band.lowHz);
    const high = Number(band.highHz);
    if (Number.isFinite(low) && Number.isFinite(high) && high > low && low > 0) return { lowHz: low, highHz: high };
    throw new HttpError(400, "band object must be {lowHz, highHz} with 0 < lowHz < highHz.");
  }
  const s = String(band).trim().toLowerCase();
  if (s === "high" || s === "mid" || s === "dual" || s === "auto") return s;
  const parts = s.split(":").map(Number);
  if (parts.length === 2 && parts.every(Number.isFinite) && parts[0] > 0 && parts[1] > parts[0]) {
    return { lowHz: parts[0], highHz: parts[1] };
  }
  throw new HttpError(400, "band must be high|mid|dual|auto or lowHz:highHz (0 < low < high).");
}

function sendJson(res, statusCode, data, headers = {}) {
  const body = JSON.stringify(data, null, 2);
  res.writeHead(statusCode, {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": Buffer.byteLength(body),
    ...headers,
  });
  res.end(body);
}

function sendText(res, statusCode, text, contentType = "text/plain; charset=utf-8") {
  res.writeHead(statusCode, { "Content-Type": contentType, "Content-Length": Buffer.byteLength(text) });
  res.end(text);
}

function readRequestBody(req) {
  return new Promise((resolve, reject) => {
    const declared = Number(req.headers["content-length"]);
    if (Number.isFinite(declared) && declared > MAX_BODY_BYTES) {
      reject(new HttpError(413, `Payload exceeds maximum size of ${MAX_BODY_BYTES / (1024 * 1024)}MB`));
      return;
    }
    const chunks = [];
    let bytes = 0;
    let settled = false;
    req.on("data", (chunk) => {
      if (settled) return;
      bytes += chunk.length;
      if (bytes > MAX_BODY_BYTES) {
        settled = true;
        chunks.length = 0;
        req.pause();
        reject(new HttpError(413, `Payload exceeds maximum size of ${MAX_BODY_BYTES / (1024 * 1024)}MB`));
      } else {
        chunks.push(chunk);
      }
    });
    req.on("end", () => { if (!settled) { settled = true; resolve(Buffer.concat(chunks)); } });
    req.on("error", (err) => { if (!settled) { settled = true; reject(err); } });
  });
}

function parseJsonBody(rawBody) {
  try {
    return JSON.parse(rawBody.toString("utf8"));
  } catch {
    throw new HttpError(400, "Request body is not valid JSON.");
  }
}

function numberParam(raw, name) {
  if (raw === undefined || raw === null || raw === "") return null;
  const n = Number(raw);
  if (!Number.isFinite(n)) throw new HttpError(400, `'${name}' must be a number, got '${raw}'.`);
  return n;
}

/**
 * Whole-file contract: the endpoint processes one complete file per request, so the length
 * must be known up front. Chunked uploads are rejected rather than buffered.
 */
function requireWholeFile(req) {
  const transfer = String(req.headers["transfer-encoding"] || "").toLowerCase();
  if (transfer.includes("chunked")) {
    throw new HttpError(411, "Content-Length is required: this endpoint accepts whole files, not streaming uploads.");
  }
  const length = Number(req.headers["content-length"]);
  if (!Number.isFinite(length) || length <= 0) {
    throw new HttpError(411, "Content-Length is required: this endpoint accepts whole files, not streaming uploads.");
  }
}

function validatePayloadId(value, label = "id") {
  if (!Number.isInteger(value) || value < 0 || value > 0xFFFFFFFF) {
    throw new HttpError(400, `'${label}' must be an unsigned 32-bit integer (0..4294967295).`);
  }
  return value;
}

async function parseInputAudio(audioBytes) {
  try {
    return parseWav(audioBytes);
  } catch (err) {
    if (hasFfmpeg()) return parseWav(await transcodeToWavBuffer(audioBytes));
    throw new HttpError(400, `Audio input could not be parsed: ${err.message}`);
  }
}

/** Which tenant route a request path needs. */
export function routeForRequest(method, pathname) {
  if (pathname === "/v1/embed") return "embed";
  if (pathname === "/v1/detect") return "detect";
  if (pathname === "/metrics") return "metrics";
  if (pathname === "/v1/batch" || pathname.startsWith("/v1/batch/")) return "batch";
  return "other";
}

/**
 * Creates the service. `tenants` is required: pass a tenant list, or set AUREAL_TENANTS.
 * Every other option has an environment-variable equivalent for container use.
 */
export function createAurealServer(options = {}) {
  const tenants = options.tenants ? normalizeTenants(options.tenants) : loadTenantsFromEnv();
  const corsOrigins = parseOrigins(options.corsOrigins ?? process.env.AUREAL_CORS_ORIGINS);
  const poolSize =
    options.poolSize ??
    (Number(process.env.AUREAL_WORKERS) || Math.max(1, Math.min(4, cpus().length - 1)));
  const maxQueue = options.maxQueue ?? (Number(process.env.AUREAL_MAX_QUEUE) || 64);
  // Blind detection of a 3-minute master measures ~55 s at 44.1 kHz (docs/evidence/LOAD-TEST.md),
  // so the per-job limit is three times that; a tighter default would 504 honest work.
  const dspTimeoutMs = options.dspTimeoutMs ?? (Number(process.env.AUREAL_DSP_TIMEOUT_MS) || 180_000);
  const batchDir = options.batchDir ?? process.env.AUREAL_BATCH_DIR ?? join(tmpdir(), "aureal-batches");
  const batchInputDir =
    options.batchInputDir ?? process.env.AUREAL_BATCH_INPUT_DIR ?? join(tmpdir(), "aureal-batch-input");
  // Embed batches write their watermarked WAVs here. Without a directory the API rejects
  // `op: "embed"` rather than acknowledging a job whose output nobody can retrieve.
  const batchOutputDir = options.batchOutputDir ?? process.env.AUREAL_BATCH_OUTPUT_DIR ?? null;
  const batchConcurrency = options.batchConcurrency ?? Math.max(1, poolSize - 1);

  mkdirSync(batchDir, { recursive: true, mode: 0o700 });
  mkdirSync(batchInputDir, { recursive: true, mode: 0o700 });
  if (batchOutputDir) mkdirSync(batchOutputDir, { recursive: true, mode: 0o700 });

  const logger = options.logger ?? createLogger({ level: process.env.AUREAL_LOG_LEVEL || "info" });
  const metrics = options.metrics ?? createMetrics();
  const pool = createDspPool({ size: poolSize, maxQueue, timeoutMs: dspTimeoutMs });
  const batches = createBatchStore({
    dir: batchDir,
    inputDir: batchInputDir,
    outputDir: batchOutputDir,
    runner: pool,
    concurrency: batchConcurrency,
    logger,
  });
  // A previous process may have died mid-batch. Resuming here is the production path:
  // the job ids the client already has keep making progress after a restart.
  batches.resumeAll();

  const startTime = Date.now();
  for (const tenant of tenants) {
    if (tenant.devDefault) {
      logger.warn("security.devToken", {
        tenant: tenant.id,
        message: "tenant uses the docker-compose development token; rotate it before production",
      });
    }
  }

  const server = createServer((req, res) => {
    handle(req, res).catch((err) => {
      // handle() has its own error path; this is the last resort for a bug in it.
      try { sendJson(res, 500, { error: err?.message || "Internal server error" }); } catch {}
    });
  });

  async function handle(req, res) {
    const started = Date.now();
    const requestId = String(req.headers["x-request-id"] || randomUUID()).slice(0, 64);
    res.setHeader("X-Request-Id", requestId);
    let status = 0;
    const originalWriteHead = res.writeHead.bind(res);
    res.writeHead = (code, ...args) => {
      status = code;
      return originalWriteHead(code, ...args);
    };

    const parsed = new URL(req.url, "http://localhost");
    const pathname = parsed.pathname || "/";
    const query = Object.fromEntries(parsed.searchParams.entries());
    const origin = req.headers.origin;
    const route = routeForRequest(req.method, pathname);
    let tenant = null;

    try {
      if (!originAllowed(origin, corsOrigins)) {
        throw new HttpError(403, "This origin is not on the CORS allow-list.");
      }
      applyCorsHeaders(res, origin, corsOrigins);

      if (req.method === "OPTIONS") {
        res.writeHead(204);
        return res.end();
      }

      // 1. Health probe (public: orchestration must not need a tenant token).
      if (req.method === "GET" && pathname === "/v1/health") {
        return sendJson(res, 200, {
          status: "ok",
          service: "aureal-watermark-microservice",
          version: "0.2.8",
          uptimeSeconds: Math.floor((Date.now() - startTime) / 1000),
          dsp: "active",
          ffmpeg: hasFfmpeg(),
          auth: "required",
          workers: pool.stats(),
          batch: batches.stats(),
        });
      }

      // 2. API root (public).
      if (req.method === "GET" && pathname === "/") {
        return sendJson(res, 200, {
          name: "Aureal Watermark Microservice",
          version: "0.2.8",
          auth: "Bearer token required on every endpoint except /v1/health and /",
          endpoints: {
            "GET /v1/health": "Health and readiness probe (public)",
            "POST /v1/embed": "Embed acoustic watermark (whole file; binary audio or JSON)",
            "POST /v1/detect": "Detect and extract watermark (whole file; binary audio or JSON)",
            "POST /v1/batch": "Create a batch job (embed or detect) and return a job id",
            "GET /v1/batch/:id": "Batch status and per-item results (?results=1)",
            "POST /v1/batch/:id/cancel": "Cancel a batch job",
            "GET /metrics": "Prometheus metrics",
          },
          documentation: "https://aureal.kellersystems.dev",
        });
      }

      // 3. Everything below needs a tenant.
      tenant = authenticate(req.headers, tenants);
      if (!tenant) {
        throw new HttpError(401, "A valid bearer token is required.", {
          "WWW-Authenticate": 'Bearer realm="aureal"',
        });
      }
      // Unknown paths fall through to 404: the caller is authenticated, there is simply
      // no such endpoint, and a route permission has nothing to gate.
      if (route !== "other" && !isAuthorised(tenant, route)) {
        throw new HttpError(403, `Tenant '${tenant.id}' is not authorised for '${route}'.`);
      }

      if (req.method === "GET" && pathname === "/metrics") {
        return sendText(res, 200, metrics.render(), "text/plain; version=0.0.4; charset=utf-8");
      }

      if (req.method === "POST" && pathname === "/v1/embed") {
        const t0 = Date.now();
        requireWholeFile(req);
        const rawBody = await readRequestBody(req);
        const contentType = req.headers["content-type"] || "";
        let audioBytes = rawBody;
        let payloadId = query.id ? Number(query.id) : req.headers["x-aureal-payload-id"] ? Number(req.headers["x-aureal-payload-id"]) : null;
        let key = query.key || req.headers["x-aureal-key"] || DEFAULT_KEY;
        let strength = query.strength ? Number(query.strength) : req.headers["x-aureal-strength"] ? Number(req.headers["x-aureal-strength"]) : 0.5;
        let bandParam = query.band || req.headers["x-aureal-band"] || "dual";
        let outputFormat = query.format || req.headers["x-aureal-format"] || "wav";
        let isJsonMode = false;

        if (contentType.includes("application/json")) {
          isJsonMode = true;
          const json = parseJsonBody(rawBody);
          if (!json.audioBase64) return sendJson(res, 400, { error: "Missing required 'audioBase64' in JSON payload." });
          audioBytes = Buffer.from(String(json.audioBase64), "base64");
          if (json.id !== undefined) payloadId = Number(json.id);
          if (json.key !== undefined) key = String(json.key);
          if (json.strength !== undefined) strength = numberParam(json.strength, "strength");
          if (json.band !== undefined) bandParam = json.band;
          if (json.format !== undefined) outputFormat = json.format;
        }

        if (payloadId === null) {
          return sendJson(res, 400, { error: "Query parameter, header, or JSON field 'id' must be an unsigned 32-bit integer (0..4294967295)." });
        }
        validatePayloadId(payloadId);
        if (!Number.isFinite(strength)) {
          return sendJson(res, 400, { error: "'strength' must be a number between 0.01 and 1." });
        }
        const outFormat = normalizeOutputFormat(outputFormat);
        if (!outFormat) {
          return sendJson(res, 400, { error: `Unsupported output format. Use one of: ${OUTPUT_FORMATS.join(", ")}.` });
        }

        const wav = await parseInputAudio(audioBytes);
        const band = parseBandParam(bandParam);
        const { pcm, meta } = await pool.run("embed", {
          pcm: wav.samples,
          fmt: { sampleRate: wav.sampleRate, channels: wav.channels },
          opts: { payloadId, key, strength, band },
        });
        metrics.observeDsp("embed", (Date.now() - t0) / 1000);

        const markedWavBuffer = writeWav(pcm, {
          sampleRate: wav.sampleRate,
          channels: wav.channels,
          bitDepth: wav.bitsPerSample === 24 ? 24 : wav.bitsPerSample === 32 ? 32 : 16,
          // A 24/32-bit source reduced to 16-bit must be dithered, exactly as the CLI does.
          dither: "auto",
          sourceBits: wav.bitsPerSample,
        });
        const { buffer: finalBuffer, contentType: outContentType } = await transcodeFromWavBuffer(markedWavBuffer, outFormat);

        if (isJsonMode) {
          return sendJson(res, 200, {
            success: true,
            payloadId,
            format: outFormat,
            durationSec: wav.durationSec,
            sampleRate: wav.sampleRate,
            channels: wav.channels,
            bitDepth: wav.bitsPerSample,
            audioBase64: finalBuffer.toString("base64"),
            metadata: meta,
          });
        }

        res.writeHead(200, {
          "Content-Type": outContentType,
          "Content-Length": finalBuffer.length,
          "X-Aureal-Payload-Id": String(payloadId),
          "X-Aureal-Duration-Sec": String(wav.durationSec.toFixed(2)),
          "X-Aureal-Band": typeof band === "string" ? band : `${band.lowHz}:${band.highHz}`,
        });
        return res.end(finalBuffer);
      }

      if (req.method === "POST" && pathname === "/v1/detect") {
        const t0 = Date.now();
        requireWholeFile(req);
        const rawBody = await readRequestBody(req);
        const contentType = req.headers["content-type"] || "";
        let audioBytes = rawBody;
        let expectedId = query.id ? Number(query.id) : req.headers["x-aureal-payload-id"] ? Number(req.headers["x-aureal-payload-id"]) : null;
        let key = query.key || req.headers["x-aureal-key"] || DEFAULT_KEY;
        let bandParam = query.band || req.headers["x-aureal-band"] || "auto";
        let withReport = query.report === "true" || req.headers["x-aureal-report"] === "true";

        if (contentType.includes("application/json")) {
          const json = parseJsonBody(rawBody);
          if (!json.audioBase64) return sendJson(res, 400, { error: "Missing required 'audioBase64' in JSON payload." });
          audioBytes = Buffer.from(String(json.audioBase64), "base64");
          if (json.id !== undefined) expectedId = Number(json.id);
          if (json.key !== undefined) key = String(json.key);
          if (json.band !== undefined) bandParam = json.band;
          if (json.report !== undefined) withReport = Boolean(json.report);
        }

        if (expectedId !== null) validatePayloadId(expectedId);
        const wav = await parseInputAudio(audioBytes);
        const band = parseBandParam(bandParam);
        const detection = await pool.run("detect", {
          pcm: wav.samples,
          fmt: { sampleRate: wav.sampleRate, channels: wav.channels },
          opts: { key, payloadId: expectedId !== null ? expectedId : undefined, band },
        });
        metrics.observeDsp("detect", (Date.now() - t0) / 1000);

        const responseData = {
          fileFormat: wav.format,
          durationSec: wav.durationSec,
          sampleRate: wav.sampleRate,
          channels: wav.channels,
          ...detection,
        };

        if (withReport) {
          const forensicReport = generateForensicReport({
            detectionResult: detection,
            audioBytes,
            audioMetadata: {
              durationSec: wav.durationSec,
              sampleRate: wav.sampleRate,
              channels: wav.channels,
              format: wav.format,
            },
            expectedPayloadId: expectedId,
            recipient: null,
            signingKey: process.env.AUREAL_SIGNING_KEY_FILE
              ? loadSigningKey(process.env.AUREAL_SIGNING_KEY_FILE)
              : undefined,
          });
          responseData.forensicReport = forensicReport;
          responseData.forensicCertificateText = formatForensicReportText(forensicReport);
        }

        return sendJson(res, 200, responseData);
      }

      // 4. Batch API.
      if (req.method === "POST" && pathname === "/v1/batch") {
        requireWholeFile(req);
        const body = parseJsonBody(await readRequestBody(req));
        const op = String(body.op ?? "");
        if (!BATCH_OPS.includes(op)) {
          throw new HttpError(400, `'op' must be one of: ${BATCH_OPS.join(", ")}.`);
        }
        if (!Array.isArray(body.items) || body.items.length === 0) {
          throw new HttpError(400, "'items' must be a non-empty array of {name} or {audioBase64}.");
        }
        const params = {};
        if (body.key !== undefined) params.key = String(body.key);
        if (body.band !== undefined) params.band = parseBandParam(body.band);
        if (body.id !== undefined) params.payloadId = validatePayloadId(Number(body.id), "id");
        if (body.strength !== undefined) {
          const strength = numberParam(body.strength, "strength");
          if (!Number.isFinite(strength) || strength <= 0 || strength > 1) {
            throw new HttpError(400, "'strength' must be in (0, 1].");
          }
          params.strength = strength;
        }
        if (op === "embed" && params.payloadId === undefined) {
          throw new HttpError(400, "embed batches require an 'id'.");
        }
        const view = batches.create({ tenantId: tenant.id, op, params, items: body.items, name: body.name });
        return sendJson(res, 202, { ...view, poll: `/v1/batch/${view.batchId}` });
      }

      const batchMatch = /^\/v1\/batch\/([0-9a-f-]{36})(\/cancel)?$/.exec(pathname);
      if (batchMatch) {
        const id = batchMatch[1];
        if (req.method === "GET" && !batchMatch[2]) {
          const view = batches.get(id, tenant.id, { results: query.results === "1" || query.results === "true" });
          if (!view) return sendJson(res, 404, { error: "Batch not found." });
          return sendJson(res, 200, view);
        }
        if (req.method === "POST" && batchMatch[2]) {
          const view = batches.cancel(id, tenant.id);
          if (!view) return sendJson(res, 404, { error: "Batch not found." });
          return sendJson(res, 200, view);
        }
      }

      return sendJson(res, 404, { error: `Endpoint not found: ${req.method} ${pathname}` });
    } catch (err) {
      const isHttp = err instanceof HttpError || err instanceof BatchError;
      const statusCode = isHttp
        ? err.status
        : err instanceof PoolBusyError
          ? 503
          : err instanceof PoolTimeoutError
            ? 504
            : err instanceof RangeError
              ? 400
              : Number.isInteger(err?.status) && err.status >= 400 && err.status < 500
                ? err.status
                // Worker errors carry 422 for bad audio; only 4xx are passed through.
                : 500;
      const headers = {};
      if (err?.retryAfter) headers["Retry-After"] = String(err.retryAfter);
      if (err instanceof HttpError && err.headers) Object.assign(headers, err.headers);
      if (statusCode >= 500) {
        logger.error("http.error", { requestId, route, error: err?.message || String(err) });
      }
      if (!res.headersSent) {
        return sendJson(res, statusCode, { error: err?.message || "Internal server error", requestId }, headers);
      }
      try { res.end(); } catch {}
    } finally {
      const stats = pool.stats();
      // pool.stats() names these `queued` / `busy` / `size`; metrics expects
      // `queue` / `busy` / `pending`. Passing the object straight through left both
      // gauges at zero (M7 audit).
      metrics.setGauges({ queue: stats.queued, busy: stats.busy, pending: stats.size });
      metrics.observeRequest(route, status || 200, Date.now() - started);
      logger.info("http.request", {
        requestId,
        method: req.method,
        route,
        path: pathname,
        status: status || 200,
        ms: Date.now() - started,
        tenant: tenant?.id ?? null,
        origin: origin ?? null,
      });
    }
  }

  // A blocked job must not reset a client that reuses a keep-alive connection.
  server.keepAliveTimeout = 120_000;
  server.headersTimeout = 125_000;
  server.requestTimeout = Number(process.env.AUREAL_REQUEST_TIMEOUT_MS) || 600_000;

  // Stop scheduling new batch items, let in-flight DSP settle, then stop the workers.
  // Exposed so tests (and a supervisor) can await a clean stop instead of racing it.
  // Idempotent: close() and an explicit shutdown() may overlap.
  let stopping = null;
  const shutdown = () =>
    (stopping ??= (async () => {
      await batches.close().catch(() => {});
      await pool.destroy().catch(() => {});
    })());
  // Stopping the store has to begin when close() starts, not when it finishes. close() waits
  // for open keep-alive sockets (up to keepAliveTimeout), and an in-flight batch would finish
  // inside that window and be recorded as completed instead of resumable.
  const closeServer = server.close.bind(server);
  server.close = (callback) => {
    void shutdown();
    server.closeIdleConnections?.();
    return closeServer(callback);
  };
  server.on("close", () => void shutdown());

  server.aureal = { pool, batches, tenants, corsOrigins, batchDir, batchInputDir, batchOutputDir, metrics, shutdown };
  return server;
}

// Start standalone daemon if executed directly.
if (process.argv[1] && process.argv[1].replace(/\\/g, "/").endsWith("docker/server.js")) {
  const port = Number(process.env.PORT) || 8080;
  // Containers must listen on 0.0.0.0 to be reachable; the default is loopback so a
  // bare `node docker/server.js` on a laptop is not exposed to the network by accident.
  const host = process.env.HOST || "127.0.0.1";
  let server;
  try {
    server = createAurealServer();
  } catch (err) {
    // A misconfigured tenant directory must be a one-line startup failure, not a stack trace.
    console.error(`aureal: refusing to start: ${err.message}`);
    process.exit(1);
  }
  const { tenants, metrics, pool } = server.aureal;

  server.listen(port, host, () => {
    console.log(`\n======================================================`);
    console.log(`  Aureal Watermark REST Microservice`);
    console.log(`  Version:     0.2.8 (Air-gapped ready)`);
    console.log(`  Listening:   http://${host}:${port}`);
    console.log(`  Healthcheck: http://${host}:${port}/v1/health`);
    console.log(`  Auth:        ${tenants.length} tenant(s), bearer token required`);
    console.log(`  Workers:     ${pool.stats().size}`);
    console.log(`  FFmpeg:      ${hasFfmpeg() ? "Available (transcoding enabled)" : "Not found (WAV only)"}`);
    console.log(`======================================================\n`);
    void metrics;
  });

  const shutdown = () => {
    console.log("Shutting down microservice daemon...");
    server.close(() => process.exit(0));
    setTimeout(() => process.exit(1), 10_000).unref();
  };
  process.on("SIGINT", shutdown);
  process.on("SIGTERM", shutdown);
}
