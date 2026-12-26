// test/service.test.js — M6: deployable service.
//
// Every test drives createAurealServer() over real HTTP against the real DSP, so auth,
// the worker pool, the batch store and the metrics are exercised as deployed.

import { test, after } from "node:test";
import assert from "node:assert/strict";
import { request as httpRequest } from "node:http";
import { mkdtempSync, rmSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { randomUUID } from "node:crypto";

import { createAurealServer } from "../docker/server.js";
import { synthesizeSpeechLike } from "../src/synth.js";
import { parseWav, writeWav } from "../src/wav.js";
import { createLogger, redact } from "../src/service/log.js";

const TENANTS = [
  { id: "acme", token: "acme-token-0123456789", routes: ["embed", "detect", "batch", "metrics"] },
  { id: "reader", token: "reader-token-0123456789", routes: ["detect"] },
  { id: "other", token: "other-token-0123456789", routes: ["batch"] },
];
const ACME = { Authorization: "Bearer acme-token-0123456789" };
const READER = { Authorization: "Bearer reader-token-0123456789" };
const OTHER = { Authorization: "Bearer other-token-0123456789" };

const silent = createLogger({ sink: () => {} });
const servers = [];
const tempDirs = [];

function tempDir(prefix) {
  const dir = mkdtempSync(join(tmpdir(), `aureal-${prefix}-`));
  tempDirs.push(dir);
  return dir;
}

async function start(opts = {}) {
  const batchDir = opts.batchDir ?? tempDir("batches");
  const batchInputDir = opts.batchInputDir ?? tempDir("input");
  const server = createAurealServer({
    tenants: TENANTS,
    logger: silent,
    batchDir,
    batchInputDir,
    poolSize: 2,
    ...opts,
  });
  servers.push(server);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  return {
    server,
    batchDir,
    batchInputDir,
    batchOutputDir: server.aureal.batchOutputDir,
    baseUrl: `http://127.0.0.1:${port}`,
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

after(async () => {
  for (const server of servers) {
    if (server.listening) await new Promise((resolve) => server.close(resolve));
  }
  for (const dir of tempDirs) {
    try {
      rmSync(dir, { recursive: true, force: true });
    } catch {}
  }
});

let clipCache = null;
function clip(seconds = 3, rate = 44100, channels = 1) {
  const key = `${seconds}-${rate}-${channels}`;
  if (!clipCache?.has(key)) {
    clipCache ??= new Map();
    const pcm = synthesizeSpeechLike({ seconds, sampleRate: rate, channels });
    clipCache.set(key, writeWav(pcm, { sampleRate: rate, channels, bitDepth: 16 }));
  }
  return clipCache.get(key);
}

function api(baseUrl, path, { token, headers = {}, ...init } = {}) {
  return fetch(`${baseUrl}${path}`, {
    ...init,
    headers: {
      ...(token ? { Authorization: `Bearer ${token}` } : {}),
      ...headers,
    },
  });
}

test("health and the API root stay public; every other route needs a bearer token", async () => {
  const { baseUrl } = await start();
  assert.equal((await fetch(`${baseUrl}/v1/health`)).status, 200);
  assert.equal((await fetch(`${baseUrl}/`)).status, 200);

  for (const path of ["/v1/embed", "/v1/detect", "/metrics", "/v1/batch"]) {
    const res = await api(baseUrl, path, { method: path === "/v1/batch" ? "POST" : "GET" });
    assert.equal(res.status, 401, `${path} must be 401 without a token`);
    assert.match(res.headers.get("www-authenticate") || "", /Bearer/);
  }
  const batch = await api(baseUrl, `/v1/batch/${randomUUID()}`, { method: "GET" });
  assert.equal(batch.status, 401);

  const bad = await api(baseUrl, "/v1/health", { token: "wrong-token-000000" });
  assert.equal(bad.status, 200, "health is public even with a bad token");
  const wrong = await api(baseUrl, "/metrics", { token: "wrong-token-000000" });
  assert.equal(wrong.status, 401);
});

test("a tenant without the route gets 403, not 401", async () => {
  const { baseUrl } = await start();
  const res = await api(baseUrl, "/v1/embed?id=1", {
    method: "POST",
    token: "reader-token-0123456789",
    headers: { "Content-Type": "audio/wav" },
    body: clip(),
  });
  assert.equal(res.status, 403);
  assert.match((await res.json()).error, /not authorised/);

  const ok = await api(baseUrl, "/v1/detect", {
    method: "POST",
    token: "reader-token-0123456789",
    headers: { "Content-Type": "audio/wav" },
    body: clip(),
  });
  assert.equal(ok.status, 200);
  assert.equal((await ok.json()).detected, false);
});

test("a foreign Origin is rejected before auth; the allow-list is echoed, never *", async () => {
  const { baseUrl } = await start({ corsOrigins: "https://studio.test" });

  const foreign = await api(baseUrl, "/v1/detect", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "audio/wav", Origin: "https://evil.test" },
    body: clip(),
  });
  assert.equal(foreign.status, 403, "a foreign-origin mutation is 403 even with a valid token");

  const allowed = await api(baseUrl, "/v1/detect", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "audio/wav", Origin: "https://studio.test" },
    body: clip(),
  });
  assert.equal(allowed.status, 200);
  assert.equal(allowed.headers.get("access-control-allow-origin"), "https://studio.test");
  assert.equal(allowed.headers.get("vary"), "Origin");

  const noCors = await api(baseUrl, "/", { headers: { Origin: "https://evil.test" } });
  assert.equal(noCors.status, 403, "GET from a foreign origin is rejected too");
  assert.equal(noCors.headers.get("access-control-allow-origin"), null);

  const preflight = await fetch(`${baseUrl}/v1/embed`, {
    method: "OPTIONS",
    headers: { Origin: "https://studio.test", "Access-Control-Request-Method": "POST" },
  });
  assert.equal(preflight.status, 204);
  assert.equal(preflight.headers.get("access-control-allow-origin"), "https://studio.test");

  const badPreflight = await fetch(`${baseUrl}/v1/embed`, {
    method: "OPTIONS",
    headers: { Origin: "https://evil.test", "Access-Control-Request-Method": "POST" },
  });
  assert.equal(badPreflight.status, 403);
});

test("DSP runs off the HTTP thread: health answers while a long job is in flight", async () => {
  const { baseUrl, server } = await start({ poolSize: 2 });
  const long = clip(45, 48000, 2);

  const heavy = api(baseUrl, "/v1/detect", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "audio/wav" },
    body: long,
  });

  // Let the body arrive and the job dispatch, then time health probes from the client.
  // Timed from here, not from a server-side flag: if DSP blocked the event loop the
  // request itself would sit in the kernel queue and the probe would take as long as the job.
  await new Promise((r) => setTimeout(r, 100));
  const latencies = [];
  await Promise.all(
    Array.from({ length: 5 }, async () => {
      const t = Date.now();
      const res = await fetch(`${baseUrl}/v1/health`);
      latencies.push(Date.now() - t);
      assert.equal(res.status, 200);
      assert.equal((await res.json()).dsp, "active");
    })
  );
  const max = Math.max(...latencies);
  assert.ok(max < 1500, `health must not wait for DSP; worst probe was ${max}ms`);
  assert.ok(server.aureal.pool.stats().busy >= 1, "the job must still be running while the probes return");

  const heavyRes = await heavy;
  assert.equal(heavyRes.status, 200);
  await heavyRes.arrayBuffer();
});

test("a full queue answers 503 with Retry-After instead of accepting work", async () => {
  const { baseUrl, server } = await start({ poolSize: 1, maxQueue: 1 });
  const body = clip(15, 48000, 2);
  const opts = {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "audio/wav" },
    body,
  };

  // Fill the worker and the single queue slot deterministically, then knock.
  const running = api(baseUrl, "/v1/detect", opts);
  const queued = api(baseUrl, "/v1/detect", opts);
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    const stats = server.aureal.pool.stats();
    if (stats.busy === 1 && stats.queued === 1) break;
    await new Promise((r) => setTimeout(r, 10));
  }
  const stats = server.aureal.pool.stats();
  assert.equal(stats.busy, 1);
  assert.equal(stats.queued, 1);

  const rejected = await api(baseUrl, "/v1/detect", opts);
  assert.equal(rejected.status, 503);
  assert.ok(Number(rejected.headers.get("retry-after")) >= 1);
  await rejected.arrayBuffer();
  for (const pending of [running, queued]) {
    const r = await pending;
    await r.arrayBuffer();
  }
});

test("a job that exceeds its time limit is 504 with Retry-After and the pool recovers", async () => {
  const { baseUrl, server } = await start({ poolSize: 1, dspTimeoutMs: 15 });
  const res = await api(baseUrl, "/v1/detect", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "audio/wav" },
    body: clip(5, 44100, 2),
  });
  assert.equal(res.status, 504);
  assert.ok(Number(res.headers.get("retry-after")) >= 1);
  await res.arrayBuffer();

  // The stuck worker was terminated and replaced: the pool is whole again and the
  // timeout is counted, so a monitoring system can alert on it.
  const health = await fetch(`${baseUrl}/v1/health`);
  const data = await health.json();
  assert.equal(data.workers.size, 1, "the timed-out worker must be replaced");
  assert.equal(server.aureal.pool.stats().timeouts, 1);
});

test("whole-file contract: a chunked upload is rejected with 411", async () => {
  const { baseUrl } = await start();
  const url = new URL(`${baseUrl}/v1/detect`);
  const status = await new Promise((resolve, reject) => {
    const req = httpRequest(
      {
        hostname: url.hostname,
        port: url.port,
        path: url.pathname,
        method: "POST",
        headers: {
          Authorization: "Bearer acme-token-0123456789",
          "Content-Type": "audio/wav",
          "Transfer-Encoding": "chunked",
        },
      },
      (res) => {
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      }
    );
    req.on("error", reject);
    req.write(clip().subarray(0, 128));
    req.end();
  });
  assert.equal(status, 411);
});

test("batch: create, poll to completion, read results, tenant isolation", async () => {
  const { baseUrl } = await start({ poolSize: 2, batchConcurrency: 2 });
  const wav = clip(2, 8000, 1).toString("base64");

  const created = await api(baseUrl, "/v1/batch", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      op: "detect",
      items: [{ audioBase64: wav }, { audioBase64: wav }, { audioBase64: wav }],
    }),
  });
  assert.equal(created.status, 202);
  const job = await created.json();
  assert.match(job.batchId, /^[0-9a-f-]{36}$/);
  assert.equal(job.total, 3);

  let view;
  const deadline = Date.now() + 30_000;
  do {
    await new Promise((r) => setTimeout(r, 100));
    const res = await api(baseUrl, `/v1/batch/${job.batchId}`, { token: "acme-token-0123456789" });
    assert.equal(res.status, 200);
    view = await res.json();
  } while (view.status !== "completed" && Date.now() < deadline);

  assert.equal(view.status, "completed");
  assert.equal(view.done, 3);
  assert.equal(view.failed, 0);
  assert.equal(view.next, 3);

  const withResults = await api(baseUrl, `/v1/batch/${job.batchId}?results=1`, {
    token: "acme-token-0123456789",
  });
  const full = await withResults.json();
  assert.equal(full.results.length, 3);
  for (const result of full.results) {
    assert.equal(result.ok, true);
    assert.equal(result.detected, false, "an unmarked clip must not detect");
    assert.ok(typeof result.ms === "number");
  }

  // A tenant with the batch route but not ownership must not see it.
  const foreign = await api(baseUrl, `/v1/batch/${job.batchId}`, { token: "other-token-0123456789" });
  assert.equal(foreign.status, 404);
  const noRoute = await api(baseUrl, `/v1/batch/${job.batchId}`, { token: "reader-token-0123456789" });
  assert.equal(noRoute.status, 403);
});

test("batch: a restart resumes a job from its state file and finishes it", async () => {
  const first = await start({ poolSize: 1, batchConcurrency: 1 });
  // Resume is proven on the supported path: file-backed items. Inline base64 payloads
  // are deliberately not persisted (they would put customer audio in the state file),
  // so they cannot be resumed and are failed explicitly instead.
  const names = Array.from({ length: 6 }, (_, index) => `resume-${index}.wav`);
  for (const name of names) writeFileSync(join(first.batchInputDir, name), clip(3, 44100, 1));
  const created = await api(first.baseUrl, "/v1/batch", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      op: "detect",
      items: names.map((name) => ({ name })),
    }),
  });
  assert.equal(created.status, 202);
  const job = await created.json();
  await first.close();
  await first.server.aureal.shutdown();

  // createAurealServer() resumes queued/running batches itself; the test only restarts it.
  const second = await start({ poolSize: 2, batchConcurrency: 2, batchDir: first.batchDir, batchInputDir: first.batchInputDir });
  assert.equal(second.server.aureal.batches.stats().queued + second.server.aureal.batches.stats().running, 1);

  let view;
  const deadline = Date.now() + 60_000;
  do {
    await new Promise((r) => setTimeout(r, 100));
    const res = await api(second.baseUrl, `/v1/batch/${job.batchId}`, { token: "acme-token-0123456789" });
    view = await res.json();
  } while (view.status !== "completed" && Date.now() < deadline);

  assert.equal(view.status, "completed");
  assert.equal(view.done + view.failed, 6);
  assert.equal(view.failed, 0);

  const full = await (
    await api(second.baseUrl, `/v1/batch/${job.batchId}?results=1`, { token: "acme-token-0123456789" })
  ).json();
  assert.equal(full.results.length, 6, "every item must have exactly one result after the resume");
  assert.equal(new Set(full.results.map((r) => r.index)).size, 6, "no item may be duplicated");
});

test("batch: closing the server leaves an in-flight batch queued, and a restart resumes it", async (t) => {
  // Regression test for the keep-alive / shutdown ordering bug: the store has to start
  // stopping when close() is called, not after it resolves. server.close() waits for open
  // connections, and a batch that keeps running inside that window is recorded as
  // "completed" instead of resumable — so a restart finds nothing to resume.
  const first = await start({ poolSize: 1, batchConcurrency: 1 });
  // Enough items that the batch cannot finish while the test sets up the held request:
  // one 5 s clip takes about a second to detect here.
  const names = Array.from({ length: 8 }, (_, index) => `shutdown-${index}.wav`);
  for (const name of names) writeFileSync(join(first.batchInputDir, name), clip(5, 44100, 1));

  const created = await api(first.baseUrl, "/v1/batch", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ op: "detect", items: names.map((name) => ({ name })) }),
  });
  assert.equal(created.status, 202);
  const job = await created.json();
  const stateFile = join(first.batchDir, `${job.batchId}.json`);
  const stateOf = () => JSON.parse(readFileSync(stateFile, "utf8"));

  // Wait for one finished item: that proves the loop is live, so the "queued" state
  // asserted below cannot just be the state the job was created with. The live view is
  // read over HTTP because the state file only flushes every 100 results.
  let progress;
  const progressDeadline = Date.now() + 30_000;
  do {
    await new Promise((r) => setTimeout(r, 20));
    const res = await api(first.baseUrl, `/v1/batch/${job.batchId}`, { token: "acme-token-0123456789" });
    progress = await res.json();
  } while (progress.done === 0 && Date.now() < progressDeadline);

  assert.ok(progress.done > 0, "the batch must start before the server is closed");
  assert.ok(progress.done < names.length, "the batch must still have work left when the server closes");
  assert.equal(stateOf().status, "running");

  // Hold one ACTIVE request open, so close() has to wait on every Node version. Node 19+
  // closes idle keep-alive sockets itself, which would let close() resolve instantly and
  // hide the bug this test exists to catch. An unfinished request body keeps the
  // connection active.
  let held = null;
  // A failing assertion must not leave this socket open, or the run never exits:
  // the server's keep-alive timer (120 s) would hold the process on Node 18.
  t.after(() => {
    held?.destroy();
    first.server.closeAllConnections?.();
  });
  held = httpRequest(`${first.baseUrl}/v1/batch`, {
    method: "POST",
    headers: {
      Authorization: ACME.Authorization,
      "Content-Type": "application/json",
      "Content-Length": "4096",
    },
  });
  held.on("error", () => {});
  held.write("{"); // send the opening byte and never the rest
  await new Promise((resolve) =>
    held.once("socket", (socket) => (socket.connecting ? socket.once("connect", resolve) : resolve()))
  );
  await new Promise((r) => setTimeout(r, 100)); // let the server parse it into an active request

  const closed = first.close();
  let state;
  const deadline = Date.now() + 30_000;
  do {
    await new Promise((r) => setTimeout(r, 50));
    state = stateOf();
  } while (state.status === "running" && Date.now() < deadline);

  assert.equal(
    state.status,
    "queued",
    "closing the server must leave the batch resumable, not run it to completion"
  );
  assert.ok(state.done + state.failed < state.total, "the batch must not finish while close() is still draining");
  assert.ok(state.next < state.total, "the next process must still have work to do");

  held.destroy();
  await closed;
  assert.equal(stateOf().status, "queued", "the state file the next process reads must still say queued");

  const second = await start({
    poolSize: 2,
    batchConcurrency: 2,
    batchDir: first.batchDir,
    batchInputDir: first.batchInputDir,
  });
  const resumed = second.server.aureal.batches.stats();
  assert.equal(resumed.queued + resumed.running, 1, "the restarted server must pick the batch up again");

  let view;
  const resumeDeadline = Date.now() + 60_000;
  do {
    await new Promise((r) => setTimeout(r, 100));
    const res = await api(second.baseUrl, `/v1/batch/${job.batchId}?results=1`, { token: "acme-token-0123456789" });
    view = await res.json();
  } while (view.status !== "completed" && Date.now() < resumeDeadline);

  assert.equal(view.status, "completed");
  assert.equal(view.failed, 0);
  assert.equal(view.done, names.length);
  assert.equal(view.results.length, names.length, "every item must have exactly one result after the resume");
  assert.equal(new Set(view.results.map((r) => r.index)).size, names.length, "no item may be duplicated");
});

test("batch: file-name items are confined to the input directory", async () => {
  const { baseUrl } = await start();
  const res = await api(baseUrl, "/v1/batch", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ op: "detect", items: [{ name: "../../etc/passwd" }] }),
  });
  assert.equal(res.status, 400);
  assert.match((await res.json()).error, /bare file name/);
});

test("GET /metrics exposes request, DSP and queue series", async () => {
  const { baseUrl, server } = await start();
  await api(baseUrl, "/v1/detect", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "audio/wav" },
    body: clip(),
  });

  const res = await api(baseUrl, "/metrics", { token: "acme-token-0123456789" });
  assert.equal(res.status, 200);
  assert.match(res.headers.get("content-type"), /text\/plain/);
  const text = await res.text();
  assert.match(text, /aureal_http_requests_total\{route="detect",status="200"\} \d+/);
  assert.match(text, /aureal_dsp_seconds_count\{op="detect"\} \d+/);
  assert.match(text, /aureal_dsp_seconds_bucket\{op="detect",le="0\.5"\} \d+/);
  assert.match(text, /aureal_dsp_queue_depth \d+/);
  assert.match(text, /aureal_process_resident_memory_bytes \d+/);
  // The gauges must carry real values; a key mismatch used to leave queue and pending at 0.
  const gauge = (name) => Number(new RegExp(`^${name} (\\d+)$`, "m").exec(text)?.[1]);
  assert.equal(gauge("aureal_dsp_workers_pending"), server.aureal.pool.stats().size);
  assert.equal(gauge("aureal_dsp_workers_busy"), 0);
  assert.equal(gauge("aureal_dsp_queue_depth"), 0);
});

test("structured logs carry no audio and no key", async () => {
  const lines = [];
  const logger = createLogger({ sink: (line) => lines.push(line) });
  const { baseUrl } = await start({ logger });

  const wav = clip();
  const marked = await api(baseUrl, "/v1/embed?id=424242", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "audio/wav", "X-Aureal-Key": "super-secret-key" },
    body: wav,
  });
  assert.equal(marked.status, 200);
  await marked.arrayBuffer();

  const requestLine = lines.find((line) => line.event === "http.request" && line.route === "embed");
  assert.ok(requestLine, "an embed request must be logged");
  assert.equal(requestLine.status, 200);
  assert.ok(typeof requestLine.ms === "number");
  assert.equal(requestLine.tenant, "acme");
  const serialised = JSON.stringify(lines);
  assert.ok(!serialised.includes("super-secret-key"), "the watermark key must never reach a log line");
  assert.ok(!serialised.includes("audioBase64"), "audio must never reach a log line");

  // Keys, tokens and audio buffers are dropped entirely; typed arrays under other names
  // are described by type and length so a caller cannot leak samples by renaming a field.
  assert.deepEqual(redact({ key: "k", token: "t", pcm: new Float32Array(8), samples: new Float32Array(4), ok: 1 }), {
    key: "[redacted]",
    token: "[redacted]",
    pcm: "[redacted]",
    samples: { type: "Float32Array", length: 4 },
    ok: 1,
  });
});

test("tenant directory validation refuses to start with a weak or duplicated token", async () => {
  assert.throws(() => createAurealServer({ tenants: [{ id: "a", token: "short", routes: ["detect"] }], logger: silent }), /at least 8/);
  assert.throws(
    () =>
      createAurealServer({
        tenants: [
          { id: "a", token: "0123456789", routes: ["detect"] },
          { id: "b", token: "0123456789", routes: ["detect"] },
        ],
        logger: silent,
      }),
    /duplicate token/
  );
  assert.throws(
    () => createAurealServer({ tenants: [{ id: "a", token: "0123456789", routes: ["everything"] }], logger: silent }),
    /unknown route/
  );
});

test("batch state is persisted atomically, carries the owner and never stores inline audio", async () => {
  const { baseUrl, batchDir } = await start();
  const inline = clip(2, 8000, 1).toString("base64");
  const created = await api(baseUrl, "/v1/batch", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ op: "detect", items: [{ audioBase64: inline }] }),
  });
  const job = await created.json();
  const statePath = join(batchDir, `${job.batchId}.json`);
  const state = JSON.parse(readFileSync(statePath, "utf8"));
  assert.equal(state.tenantId, "acme");
  assert.equal(state.total, 1);
  assert.ok(!JSON.stringify(state).includes("audioBase64"), "the state file must not carry an inline payload key");
  assert.ok(!JSON.stringify(state).includes(inline.slice(0, 64)), "the state file must not carry inline audio");
  assert.equal(state.items[0].inlineInput, true);
  assert.ok(state.items[0].bytes > 0);
  if (process.platform !== "win32") {
    assert.equal(statSync(statePath).mode & 0o777, 0o600, "batch state must be 0600 on POSIX");
  }
  assert.deepEqual(readdirSyncTemp(batchDir), [], "atomic writes must leave no .tmp files behind");
});

test("batch embed writes deliverable WAVs to the configured output directory", async () => {
  const { baseUrl, batchOutputDir } = await start({
    batchConcurrency: 1,
    batchOutputDir: tempDir("batch-output"),
  });
  const inline = clip(2, 8000, 1).toString("base64");
  const created = await api(baseUrl, "/v1/batch", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ op: "embed", id: 424242, items: [{ audioBase64: inline }] }),
  });
  assert.equal(created.status, 202);
  const job = await created.json();

  let view;
  const deadline = Date.now() + 30_000;
  do {
    await new Promise((r) => setTimeout(r, 100));
    view = await (await api(baseUrl, `/v1/batch/${job.batchId}?results=1`, { token: "acme-token-0123456789" })).json();
  } while (view.status !== "completed" && Date.now() < deadline);

  assert.equal(view.status, "completed");
  assert.equal(view.done, 1);
  const result = view.results[0];
  assert.equal(result.ok, true);
  assert.match(result.output, new RegExp(`^${job.batchId}/item-00000\\.wav$`));
  assert.ok(result.bytes > 0);
  const written = readFileSync(join(batchOutputDir, result.output));
  assert.equal(written.length, result.bytes);
  assert.equal(parseWav(written).samples.length, parseWav(clip(2, 8000, 1)).samples.length);
});

test("batch embed is rejected when no output directory is configured", async () => {
  const { baseUrl } = await start({ batchOutputDir: null });
  const res = await api(baseUrl, "/v1/batch", {
    method: "POST",
    token: "acme-token-0123456789",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ op: "embed", id: 424242, items: [{ audioBase64: clip(1, 8000, 1).toString("base64") }] }),
  });
  assert.equal(res.status, 400);
  assert.match((await res.json()).error, /output directory/);
});

function readdirSyncTemp(dir) {
  return readdirSync(dir).filter((name) => name.includes(".tmp-"));
}
