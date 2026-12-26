// test/transcode.test.js — the server's real async FFmpeg path, over HTTP.
//
// These tests are skipped only when no ffmpeg-capable binary can be resolved. FFMPEG_BIN, when
// set, is the only candidate; otherwise the optional `ffmpeg-static` package (installed with
// --no-save for local runs) is preferred, then `ffmpeg` on PATH. The binary is wired into the
// server through FFMPEG_BIN, so the production code under test is the same
// createAurealServer()/execFile path that ships.

import test, { before, after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { performance } from "node:perf_hooks";

import { synthesizeSpeechLike } from "../src/synth.js";
import { parseWav, writeWav } from "../src/wav.js";
import { FFMPEG_SKIP_REASON, resolveFfmpeg } from "./ffmpeg-bin.js";

const FFMPEG = resolveFfmpeg();
if (FFMPEG) process.env.FFMPEG_BIN = FFMPEG;
const skip = FFMPEG ? false : FFMPEG_SKIP_REASON;

const { createAurealServer } = await import("../docker/server.js");
const { createLogger } = await import("../src/service/log.js");

const TOKEN = "transcode-token-0123456789";
const AUTH = { Authorization: `Bearer ${TOKEN}` };
const TENANTS = [{ id: "transcode", token: TOKEN, routes: ["embed", "detect", "batch", "metrics"] }];
const silent = createLogger({ sink: () => {} });

const servers = [];
const tempDirs = [];
const unhandled = [];

process.on("unhandledRejection", (err) => unhandled.push(err));

const SR = 44100;
const ID = 424242;
const CLIP_SECONDS = 12;
const ENCODERS = [
  ["mp3", ["-c:a", "libmp3lame", "-b:a", "128k"], "audio/mpeg"],
  ["aac", ["-c:a", "aac", "-b:a", "128k", "-f", "adts"], "audio/aac"],
  ["flac", ["-c:a", "flac"], "audio/flac"],
  ["ogg", ["-c:a", "libvorbis", "-q:a", "6"], "audio/ogg"],
];
const OUTPUTS = [
  ["mp3", "audio/mpeg"],
  ["flac", "audio/flac"],
  ["aac", "audio/aac"],
  ["m4a", "audio/mp4"],
  ["ogg", "audio/ogg"],
];

let dir;
let sourceWav;
let inputBytes = {};
let slowMp3;

async function start(opts = {}) {
  const base = mkdtempSync(join(tmpdir(), "aureal-transcode-"));
  tempDirs.push(base);
  const server = createAurealServer({
    tenants: TENANTS,
    logger: silent,
    poolSize: 2,
    batchDir: join(base, "batches"),
    batchInputDir: join(base, "input"),
    ...opts,
  });
  servers.push(server);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { server, baseUrl: `http://127.0.0.1:${server.address().port}`, dir: base };
}

function api(baseUrl, path, init = {}) {
  return fetch(`${baseUrl}${path}`, {
    ...init,
    headers: { ...AUTH, ...(init.headers || {}) },
    signal: init.signal ?? AbortSignal.timeout(60_000),
  });
}

function encodeTo(path, args) {
  execFileSync(
    FFMPEG,
    ["-y", "-v", "error", "-i", join(dir, "source.wav"), ...args, path],
    { stdio: ["ignore", "pipe", "pipe"] }
  );
}

before(() => {
  if (!FFMPEG) return;
  dir = mkdtempSync(join(tmpdir(), "aureal-transcode-fixtures-"));
  tempDirs.push(dir);

  const pcm = synthesizeSpeechLike({ seconds: CLIP_SECONDS, sampleRate: SR, channels: 1 });
  sourceWav = writeWav(pcm, { sampleRate: SR, channels: 1, bitDepth: 16 });
  writeFileSync(join(dir, "source.wav"), sourceWav);

  for (const [ext, args] of ENCODERS) {
    const path = join(dir, `input.${ext}`);
    encodeTo(path, args);
    inputBytes[ext] = readFileSync(path);
  }

  // A long input for the concurrency test: the decode (not the HTTP body) is slow.
  const slowPcm = synthesizeSpeechLike({ seconds: 300, sampleRate: SR, channels: 1, seed: "slow-transcode" });
  const slowWav = writeWav(slowPcm, { sampleRate: SR, channels: 1, bitDepth: 16 });
  writeFileSync(join(dir, "slow.wav"), slowWav);
  execFileSync(
    FFMPEG,
    ["-y", "-v", "error", "-i", join(dir, "slow.wav"), "-c:a", "libmp3lame", "-b:a", "128k", join(dir, "slow.mp3")],
    { stdio: ["ignore", "pipe", "pipe"] }
  );
  slowMp3 = readFileSync(join(dir, "slow.mp3"));
});

after(async () => {
  for (const server of servers) {
    if (server.listening) await new Promise((resolve) => server.close(resolve));
  }
  for (const base of tempDirs) {
    try {
      rmSync(base, { recursive: true, force: true });
    } catch {}
  }
  assert.deepEqual(unhandled, [], "no unhandled rejection may escape a transcode failure");
});

test("compressed uploads are decoded and watermarked end to end", { skip }, async () => {
  const { baseUrl } = await start();
  for (const [ext, , contentType] of ENCODERS) {
    const res = await api(baseUrl, `/v1/embed?id=${ID}&format=wav`, {
      method: "POST",
      headers: { "Content-Type": contentType },
      body: inputBytes[ext],
    });
    if (res.status !== 200) {
      assert.fail(`${ext} upload: HTTP ${res.status}: ${await res.text()}`);
    }
    assert.match(res.headers.get("content-type"), /^audio\/wav\b/, `${ext}: response must be WAV`);
    const bytes = Buffer.from(await res.arrayBuffer());
    assert.equal(Number(res.headers.get("content-length")), bytes.length, `${ext}: Content-Length`);

    const parsed = parseWav(bytes);
    assert.equal(parsed.sampleRate, SR, `${ext}: sample rate`);
    assert.equal(parsed.channels, 1, `${ext}: channels`);
    assert.ok(
      parsed.samples.length >= SR * (CLIP_SECONDS - 1),
      `${ext}: decoded ${parsed.samples.length} samples, expected ~${SR * CLIP_SECONDS}`
    );

    const detected = await api(baseUrl, `/v1/detect?id=${ID}`, {
      method: "POST",
      headers: { "Content-Type": "audio/wav" },
      body: bytes,
    });
    assert.equal(detected.status, 200, `${ext}: detect HTTP ${detected.status}`);
    const data = await detected.json();
    assert.equal(data.detected, true, `${ext}: watermark was not recovered after decode/embed`);
    assert.equal(data.recoveredPayloadId, ID, `${ext}: recovered payload id`);
  }
});

test("WAV input is returned in every compressed container", { skip }, async () => {
  const { baseUrl } = await start();
  for (const [fmt, contentType] of OUTPUTS) {
    const res = await api(baseUrl, `/v1/embed?id=${ID}&format=${fmt}`, {
      method: "POST",
      headers: { "Content-Type": "audio/wav" },
      body: sourceWav,
    });
    assert.equal(res.status, 200, `${fmt}: HTTP ${res.status}`);
    assert.equal(res.headers.get("content-type"), contentType, `${fmt}: content type`);
    const bytes = Buffer.from(await res.arrayBuffer());
    assert.equal(Number(res.headers.get("content-length")), bytes.length, `${fmt}: Content-Length`);
    assert.ok(bytes.length > 1000, `${fmt}: response is suspiciously small`);

    const encodedPath = join(dir, `out.${fmt}`);
    const decodedPath = join(dir, `out-${fmt}.wav`);
    writeFileSync(encodedPath, bytes);
    execFileSync(
      FFMPEG,
      ["-y", "-v", "error", "-i", encodedPath, "-c:a", "pcm_s16le", decodedPath],
      { stdio: ["ignore", "pipe", "pipe"] }
    );
    const decoded = parseWav(readFileSync(decodedPath));
    assert.equal(decoded.sampleRate, SR, `${fmt}: decoded sample rate`);
    assert.ok(
      decoded.samples.length >= SR * (CLIP_SECONDS - 1),
      `${fmt}: decoded ${decoded.samples.length} samples`
    );
  }
});

test("a compressed response can be submitted back and still detects", { skip }, async () => {
  const { baseUrl } = await start();
  const embedded = await api(baseUrl, `/v1/embed?id=${ID}&format=mp3`, {
    method: "POST",
    headers: { "Content-Type": "audio/wav" },
    body: sourceWav,
  });
  assert.equal(embedded.status, 200);
  const mp3 = Buffer.from(await embedded.arrayBuffer());

  const detected = await api(baseUrl, `/v1/detect?id=${ID}`, {
    method: "POST",
    headers: { "Content-Type": "audio/mpeg" },
    body: mp3,
  });
  assert.equal(detected.status, 200);
  const data = await detected.json();
  assert.equal(data.detected, true);
  assert.equal(data.recoveredPayloadId, ID);
});

test("malformed audio fails as a bounded 415, not a hang", { skip }, async () => {
  const { baseUrl } = await start();
  const started = performance.now();
  const res = await api(baseUrl, `/v1/embed?id=${ID}`, {
    method: "POST",
    headers: { "Content-Type": "application/octet-stream" },
    body: Buffer.from("this is not audio\n".repeat(256)),
    signal: AbortSignal.timeout(10_000),
  });
  const elapsed = performance.now() - started;
  assert.equal(res.status, 415);
  const data = await res.json();
  assert.match(data.error, /could not be decoded|invalid|parse/i);
  assert.ok(elapsed < 10_000, `malformed input took ${elapsed.toFixed(0)} ms`);
});

test("health stays responsive while a slow transcode is in flight", { skip, timeout: 120_000 }, async () => {
  const { baseUrl } = await start();
  // Warm the cached FFmpeg probe before measuring, so the first health call does not pay it.
  assert.equal((await api(baseUrl, "/v1/health")).status, 200);

  const started = performance.now();
  const embed = api(baseUrl, `/v1/embed?id=${ID}&format=wav`, {
    method: "POST",
    headers: { "Content-Type": "audio/mpeg" },
    body: slowMp3,
    signal: AbortSignal.timeout(120_000),
  });
  let settled = false;
  let response;
  let failure;
  embed.then(
    (r) => {
      settled = true;
      response = r;
    },
    (err) => {
      settled = true;
      failure = err;
    }
  );

  let probes = 0;
  let maxHealthMs = 0;
  const probeLatencies = [];
  while (!settled) {
    const t0 = performance.now();
    const health = await api(baseUrl, "/v1/health", { signal: AbortSignal.timeout(2_000) });
    const dt = performance.now() - t0;
    assert.equal(health.status, 200, "health must answer while a transcode runs");
    const data = await health.json();
    assert.equal(data.status, "ok");
    probes += 1;
    probeLatencies.push(Number(dt.toFixed(1)));
    maxHealthMs = Math.max(maxHealthMs, dt);
    await new Promise((resolve) => setTimeout(resolve, 10));
  }

  if (failure) throw failure;
  const elapsed = performance.now() - started;
  assert.equal(response.status, 200);
  assert.ok((await response.arrayBuffer()).byteLength > 0);
  assert.ok(elapsed > 500, `request finished in ${elapsed.toFixed(0)} ms; too fast to prove overlap`);
  assert.ok(probes >= 3, `only ${probes} health probes while the transcode ran`);
  assert.ok(
    maxHealthMs < 250,
    `health took up to ${maxHealthMs.toFixed(0)} ms while a transcode was in flight (probes: ${probeLatencies.join(", ")})`
  );
});
