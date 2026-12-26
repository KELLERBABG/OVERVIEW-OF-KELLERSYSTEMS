// test/transcode-missing.test.js — no ffmpeg binary at all.
//
// FFMPEG_BIN is fixed before docker/server.js is imported, so the production constant and
// hasFfmpeg() cache see the missing path. The server must answer a clean 4xx/501 quickly
// instead of hanging, and shut down without a leaked worker or unhandled rejection.

import test, { after } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { performance } from "node:perf_hooks";

import { synthesizeSpeechLike } from "../src/synth.js";
import { writeWav } from "../src/wav.js";

process.env.FFMPEG_BIN = join(tmpdir(), `aureal-no-such-ffmpeg-${process.pid}`, "ffmpeg.exe");

const { createAurealServer } = await import("../docker/server.js");
const { createLogger } = await import("../src/service/log.js");

const TOKEN = "missing-ffmpeg-token-0123456789";
const AUTH = { Authorization: `Bearer ${TOKEN}` };
const TENANTS = [{ id: "missing", token: TOKEN, routes: ["embed", "detect", "batch", "metrics"] }];
const silent = createLogger({ sink: () => {} });
const unhandled = [];
process.on("unhandledRejection", (err) => unhandled.push(err));

const temp = mkdtempSync(join(tmpdir(), "aureal-transcode-missing-"));
const server = createAurealServer({
  tenants: TENANTS,
  logger: silent,
  poolSize: 1,
  batchDir: join(temp, "batches"),
  batchInputDir: join(temp, "input"),
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const baseUrl = `http://127.0.0.1:${server.address().port}`;

const pcm = synthesizeSpeechLike({ seconds: 3, sampleRate: 44100, channels: 1 });
const wav = writeWav(pcm, { sampleRate: 44100, channels: 1, bitDepth: 16 });
const fakeMp3 = Buffer.from("ID3 this is not a decodable MPEG frame\n".repeat(128));

function api(path, init = {}) {
  return fetch(`${baseUrl}${path}`, {
    ...init,
    headers: { ...AUTH, ...(init.headers || {}) },
    signal: init.signal ?? AbortSignal.timeout(10_000),
  });
}

after(async () => {
  if (server.listening) await new Promise((resolve) => server.close(resolve));
  await server.aureal.shutdown();
  assert.equal(server.aureal.pool.stats().size, 0, "the DSP pool must be empty after shutdown");
  assert.deepEqual(unhandled, [], "no unhandled rejection may escape a missing-ffmpeg failure");
  rmSync(temp, { recursive: true, force: true });
});

test("a compressed upload without ffmpeg fails as a bounded 400", async () => {
  const started = performance.now();
  const res = await api("/v1/embed?id=4242", {
    method: "POST",
    headers: { "Content-Type": "audio/mpeg" },
    body: fakeMp3,
    signal: AbortSignal.timeout(10_000),
  });
  const elapsed = performance.now() - started;
  assert.equal(res.status, 400);
  const data = await res.json();
  assert.match(data.error, /could not be parsed|FFmpeg|decoded/i);
  assert.ok(elapsed < 10_000, `missing ffmpeg took ${elapsed.toFixed(0)} ms`);
});

test("a compressed output without ffmpeg fails as a bounded 501", async () => {
  const started = performance.now();
  const res = await api("/v1/embed?id=4242&format=mp3", {
    method: "POST",
    headers: { "Content-Type": "audio/wav" },
    body: wav,
    signal: AbortSignal.timeout(10_000),
  });
  const elapsed = performance.now() - started;
  assert.equal(res.status, 501);
  const data = await res.json();
  assert.match(data.error, /FFmpeg is required/i);
  assert.ok(elapsed < 10_000, `missing ffmpeg took ${elapsed.toFixed(0)} ms`);
});

test("the server remains healthy after the failed transcode requests", async () => {
  const health = await api("/v1/health", { signal: AbortSignal.timeout(2_000) });
  assert.equal(health.status, 200);
  const data = await health.json();
  assert.equal(data.status, "ok");
  assert.equal(data.ffmpeg, false);
});
