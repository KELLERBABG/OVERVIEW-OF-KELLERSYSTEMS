// test/transcode-failing.test.js — the binary answers the probe, then fails at transcode time.
//
// A real ffmpeg is copied to a temporary path and FFMPEG_BIN points at the copy. `/v1/health`
// makes hasFfmpeg() probe it and cache true; the copy is then deleted, so the next execFile
// fails. This exercises the production spawn-error branch with the real async call, not a stub.

import test, { after } from "node:test";
import assert from "node:assert/strict";
import { chmodSync, copyFileSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { performance } from "node:perf_hooks";

import { synthesizeSpeechLike } from "../src/synth.js";
import { writeWav } from "../src/wav.js";
import { FFMPEG_SKIP_REASON, resolveFfmpeg } from "./ffmpeg-bin.js";

const FFMPEG = resolveFfmpeg();
const skip = FFMPEG ? false : FFMPEG_SKIP_REASON;

const temp = mkdtempSync(join(tmpdir(), "aureal-transcode-failing-"));
const copy = join(temp, "ffmpeg-that-will-vanish.exe");
if (FFMPEG) {
  copyFileSync(FFMPEG, copy);
  // copyFileSync does not promise the execute bit on POSIX; CI runs Linux and macOS.
  if (process.platform !== "win32") chmodSync(copy, 0o755);
}
process.env.FFMPEG_BIN = FFMPEG ? copy : join(temp, "never-existed.exe");

const { createAurealServer } = await import("../docker/server.js");
const { createLogger } = await import("../src/service/log.js");

const TOKEN = "failing-ffmpeg-token-0123456789";
const AUTH = { Authorization: `Bearer ${TOKEN}` };
const TENANTS = [{ id: "failing", token: TOKEN, routes: ["embed", "detect", "batch", "metrics"] }];
const silent = createLogger({ sink: () => {} });
const unhandled = [];
process.on("unhandledRejection", (err) => unhandled.push(err));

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
  assert.deepEqual(unhandled, [], "no unhandled rejection may escape a failing-ffmpeg run");
  rmSync(temp, { recursive: true, force: true });
});

test("the probe sees a working binary before it fails", { skip }, async () => {
  const health = await api("/v1/health", { signal: AbortSignal.timeout(5_000) });
  assert.equal(health.status, 200);
  assert.equal((await health.json()).ffmpeg, true);
  rmSync(copy, { force: true });
});

test("a binary that fails at spawn rejects a compressed upload with a bounded 415", { skip }, async () => {
  const started = performance.now();
  const res = await api("/v1/embed?id=4242", {
    method: "POST",
    headers: { "Content-Type": "audio/mpeg" },
    body: fakeMp3,
    signal: AbortSignal.timeout(10_000),
  });
  const elapsed = performance.now() - started;
  assert.equal(res.status, 415);
  const data = await res.json();
  assert.match(data.error, /could not be decoded|invalid|parse/i);
  assert.ok(elapsed < 10_000, `failing ffmpeg took ${elapsed.toFixed(0)} ms`);
});

test("a binary that fails at spawn rejects a compressed output with a bounded 500", { skip }, async () => {
  const started = performance.now();
  const res = await api("/v1/embed?id=4242&format=mp3", {
    method: "POST",
    headers: { "Content-Type": "audio/wav" },
    body: wav,
    signal: AbortSignal.timeout(10_000),
  });
  const elapsed = performance.now() - started;
  assert.equal(res.status, 500);
  const data = await res.json();
  assert.match(data.error, /Output transcode to 'mp3' failed/i);
  assert.ok(elapsed < 10_000, `failing ffmpeg took ${elapsed.toFixed(0)} ms`);
});

test("the server remains healthy after a binary vanishes", { skip }, async () => {
  const health = await api("/v1/health", { signal: AbortSignal.timeout(2_000) });
  assert.equal(health.status, 200);
  assert.equal((await health.json()).status, "ok");
});
