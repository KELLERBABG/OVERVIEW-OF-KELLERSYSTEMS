// src/service/batch.js — resumable batch jobs.
//
// A batch is a list of items (server-side file names or inline base64) processed by the
// DSP pool. State lives in one JSON file per batch: progress, per-item results, status and
// the owning tenant. Every flush is an atomic rename, so a crash or a SIGKILL leaves the
// last consistent state behind, and the next process resumes from `next` — that is the
// "10,000 files unattended" path, not a client-side loop.
//
// Items named by file are confined to `inputDir` and matched against a strict name
// pattern: a batch must not be able to read /etc/passwd.

import { randomUUID } from "node:crypto";
import { readFileSync, writeFileSync, renameSync, mkdirSync, readdirSync, existsSync } from "node:fs";
import { join, resolve, basename } from "node:path";
import { parseWav, writeWav } from "../wav.js";

export const BATCH_OPS = Object.freeze(["embed", "detect"]);
const NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/;

export class BatchError extends Error {
  constructor(status, message) {
    super(message);
    this.name = "BatchError";
    this.status = status;
  }
}

function atomicWrite(path, value) {
  const tmp = `${path}.tmp-${process.pid}-${Math.random().toString(36).slice(2, 8)}`;
  // State files record the watermark key and (for file-backed jobs) the item names.
  // 0600 on POSIX is the documented contract; umask otherwise leaves 0644.
  writeFileSync(tmp, JSON.stringify(value), { mode: 0o600 });
  renameSync(tmp, path);
}

/**
 * State written to disk never contains inline audio. A crash cannot restore a payload
 * that was never persisted; the item is failed explicitly on resume instead of being
 * silently replayed or leaking customer audio into a long-lived file.
 */
function persistedItems(items) {
  return items.map((item) =>
    typeof item?.audioBase64 === "string"
      ? { inlineInput: true, bytes: Buffer.byteLength(item.audioBase64, "base64") }
      : item
  );
}

/**
 * Creates the batch store. `runner` is `{ run(op, payload) }` — the DSP pool — and
 * `inputDir` is the only directory file-backed items may come from.
 */
export function createBatchStore({
  dir,
  inputDir,
  outputDir = null,
  runner,
  concurrency = 1,
  flushEvery = 100,
  maxItems = 100_000,
  logger = null,
} = {}) {
  if (!dir) throw new Error("batch dir is required");
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  if (inputDir) mkdirSync(inputDir, { recursive: true, mode: 0o700 });
  if (outputDir) mkdirSync(outputDir, { recursive: true, mode: 0o700 });

  const batches = new Map(); // id -> live state
  const loops = new Map(); // id -> promise
  let closed = false;

  function pathFor(id) {
    return join(dir, `${id}.json`);
  }

  function flush(state) {
    state.updatedAt = new Date().toISOString();
    atomicWrite(pathFor(state.id), { ...state, items: persistedItems(state.items) });
  }

  function publicView(state, { results = false } = {}) {
    const view = {
      batchId: state.id,
      status: state.status,
      op: state.op,
      total: state.total,
      next: state.next,
      done: state.done,
      failed: state.failed,
      progress: state.total === 0 ? 1 : Number((state.next / state.total).toFixed(4)),
      createdAt: state.createdAt,
      updatedAt: state.updatedAt,
      error: state.error,
    };
    if (results) view.results = state.results;
    return view;
  }

  function itemPcm(item) {
    if (item?.inlineInput) {
      throw new BatchError(
        409,
        "inline audio is not retained across a restart; resubmit this item as a file-backed item"
      );
    }
    let bytes;
    if (typeof item?.name === "string") {
      const name = basename(item.name);
      if (!NAME_PATTERN.test(name)) throw new BatchError(400, `item name '${item.name}' is not allowed`);
      if (!inputDir) throw new BatchError(400, "this service has no batch input directory configured");
      const full = resolve(inputDir, name);
      if (!full.startsWith(resolve(inputDir))) throw new BatchError(400, "item path escapes the input directory");
      if (!existsSync(full)) throw new BatchError(400, `item '${name}' does not exist`);
      bytes = readFileSync(full);
    } else if (typeof item?.audioBase64 === "string") {
      bytes = Buffer.from(item.audioBase64, "base64");
      if (bytes.length === 0) throw new BatchError(400, "item audioBase64 is empty");
    } else {
      throw new BatchError(400, "each item must be {name} or {audioBase64}");
    }
    const wav = parseWav(bytes);
    return {
      pcm: wav.samples,
      fmt: { sampleRate: wav.sampleRate, channels: wav.channels },
      sourceBits: wav.bitsPerSample,
    };
  }

  async function processItem(state, item, index) {
    const { pcm, fmt, sourceBits } = itemPcm(item);
    const started = Date.now();
    if (state.op === "embed") {
      if (!outputDir) {
        throw new BatchError(409, "embed batches require an output directory");
      }
      const out = await runner.run("embed", { pcm, fmt, opts: state.params ?? {} });
      const batchOutput = join(outputDir, state.id);
      mkdirSync(batchOutput, { recursive: true, mode: 0o700 });
      const pad = String(index).padStart(5, "0");
      const named = typeof item?.name === "string";
      const fileName = named ? `${pad}-${basename(item.name)}` : `item-${pad}.wav`;
      const buffer = writeWav(out.pcm, {
        sampleRate: fmt.sampleRate,
        channels: fmt.channels,
        bitDepth: 16,
        dither: "auto",
        sourceBits,
      });
      writeFileSync(join(batchOutput, fileName), buffer, { mode: 0o600 });
      return {
        ok: true,
        output: `${state.id}/${fileName}`,
        bytes: buffer.length,
        ms: Date.now() - started,
      };
    }
    const result = await runner.run("detect", { pcm, fmt, opts: state.params ?? {} });
    return {
      ok: true,
      detected: Boolean(result.detected),
      recoveredPayloadId: result.recoveredPayloadId ?? null,
      confidence: result.confidence,
      crcOk: Boolean(result.crcOk),
      score: result.decision?.score ?? null,
      ms: Date.now() - started,
    };
  }

  async function runLoop(state) {
    if (closed || state.status === "cancelled") return;
    state.status = "running";
    flush(state);
    const inflight = new Set();
    // A resumed batch may have completed items at indices before `next` (results settle
    // in completion order, not index order). Skip those rather than re-running them.
    const settledIndices = new Set(state.results.map((r) => r.index));
    while (state.next < state.total && settledIndices.has(state.next)) state.next += 1;

    const launch = () => {
      // `results` settles in completion order, so with concurrency > 1 a crash can leave
      // a settled index ahead of `next`. Skip every settled index here, not only once
      // before the loop, or a resume launches the gap and re-runs the settled item after it.
      while (state.next < state.total && settledIndices.has(state.next)) state.next += 1;
      if (state.next >= state.total) return;
      const index = state.next;
      const item = state.items[index];
      state.next += 1;
      const task = (async () => {
        try {
          return { index, result: await processItem(state, item, index) };
        } catch (err) {
          return { index, error: err?.message || String(err) };
        }
      })();
      inflight.add(task);
      task.finally(() => inflight.delete(task));
    };

    while (state.next < state.total || inflight.size > 0) {
      if (closed || state.cancelRequested) break;
      while (inflight.size < concurrency && state.next < state.total && !state.cancelRequested) launch();
      if (inflight.size === 0) break;
      const settled = await Promise.race(inflight);
      settledIndices.add(settled.index);
      if (settled.error) {
        state.failed += 1;
        state.results.push({ index: settled.index, ok: false, error: settled.error });
      } else {
        state.done += 1;
        state.results.push({ index: settled.index, ...settled.result });
      }
      if (state.results.length % flushEvery === 0) flush(state);
    }

    // Drain anything still in flight when a cancel or shutdown interrupted the loop.
    if (inflight.size > 0) await Promise.allSettled([...inflight]);

    if (closed) {
      // Leave the batch resumable: the next process continues from `next`.
      state.status = "queued";
    } else if (state.cancelRequested) {
      state.status = "cancelled";
      // A terminal batch has no reason to keep inline audio in memory or on disk.
      state.items = persistedItems(state.items);
    } else {
      state.status = "completed";
      state.items = persistedItems(state.items);
    }
    flush(state);
    if (!closed) batches.delete(state.id);
    logger?.info("batch.finished", { batchId: state.id, status: state.status, done: state.done, failed: state.failed });
  }

  function schedule(state) {
    if (closed || loops.has(state.id)) return;
    const promise = runLoop(state)
      .catch((err) => {
        state.status = "failed";
        state.error = err?.message || String(err);
        flush(state);
        logger?.error("batch.failed", { batchId: state.id, error: state.error });
      })
      .finally(() => loops.delete(state.id));
    loops.set(state.id, promise);
  }

  return {
    /** Creates a batch and starts it. Returns the public view. */
    create({ tenantId, op, params = {}, items, name = null }) {
      if (closed) throw new BatchError(503, "service is shutting down");
      if (!BATCH_OPS.includes(op)) throw new BatchError(400, `op must be one of: ${BATCH_OPS.join(", ")}`);
      if (op === "embed" && !outputDir) {
        throw new BatchError(
          400,
          "embed batches require an output directory (set AUREAL_BATCH_OUTPUT_DIR); no output delivery is configured"
        );
      }
      if (!Array.isArray(items) || items.length === 0) throw new BatchError(400, "items must be a non-empty array");
      if (items.length > maxItems) throw new BatchError(413, `batch exceeds ${maxItems} items`);
      // Validate the manifest up front: a batch that is accepted and then fails every item
      // on a path is worse than a 400 at creation.
      items.forEach((item, index) => {
        if (typeof item?.name === "string") {
          if (item.name !== basename(item.name) || !NAME_PATTERN.test(item.name)) {
            throw new BatchError(400, `item ${index}: name must be a bare file name, not a path`);
          }
          return;
        }
        if (typeof item?.audioBase64 === "string") {
          if (item.audioBase64.length === 0) throw new BatchError(400, `item ${index}: audioBase64 is empty`);
          return;
        }
        throw new BatchError(400, `item ${index}: each item must be {name} or {audioBase64}`);
      });
      const state = {
        id: randomUUID(),
        name: typeof name === "string" ? name.slice(0, 120) : null,
        tenantId,
        op,
        params,
        items,
        status: "queued",
        total: items.length,
        next: 0,
        done: 0,
        failed: 0,
        results: [],
        error: null,
        cancelRequested: false,
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      };
      batches.set(state.id, state);
      flush(state);
      logger?.info("batch.created", { batchId: state.id, tenantId, op, total: state.total });
      schedule(state);
      return publicView(state);
    },

    /** Owner-only lookup. Returns null for unknown or foreign batches. */
    get(id, tenantId, opts = {}) {
      const state = batches.get(id) ?? loadFromDisk(id);
      if (!state || state.tenantId !== tenantId) return null;
      return publicView(state, opts);
    },

    cancel(id, tenantId) {
      const state = batches.get(id) ?? loadFromDisk(id);
      if (!state || state.tenantId !== tenantId) return null;
      state.cancelRequested = true;
      if (!loops.has(state.id)) {
        state.status = "cancelled";
        state.items = persistedItems(state.items);
        flush(state);
      }
      return publicView(state);
    },

    /** Reloads batches left running by a previous process and resumes them. */
    resumeAll() {
      if (!existsSync(dir)) return [];
      const resumed = [];
      for (const entry of readdirSync(dir)) {
        if (!entry.endsWith(".json")) continue;
        const id = entry.slice(0, -5);
        const state = loadFromDisk(id);
        if (!state) continue;
        if (state.status === "queued" || state.status === "running") {
          state.status = "queued";
          state.cancelRequested = false;
          // Rewind to the first unfinished item; the loop skips the ones in `results`.
          state.next = 0;
          schedule(state);
          resumed.push(state.id);
        }
      }
      if (resumed.length > 0) logger?.warn("batch.resumed", { batches: resumed.length });
      return resumed;
    },

    stats() {
      let queued = 0;
      let running = 0;
      for (const state of batches.values()) {
        if (state.status === "queued") queued += 1;
        if (state.status === "running") running += 1;
      }
      return { batches: batches.size, queued, running };
    },

    /** Stops scheduling and leaves in-flight batches resumable. */
    async close() {
      closed = true;
      await Promise.allSettled([...loops.values()]);
    },
  };

  function loadFromDisk(id) {
    if (!/^[0-9a-f-]{36}$/.test(id)) return null;
    const path = pathFor(id);
    if (!existsSync(path)) return null;
    try {
      const state = JSON.parse(readFileSync(path, "utf8"));
      if (!Array.isArray(state.items) || !Array.isArray(state.results) || typeof state.total !== "number") {
        return null;
      }
      batches.set(state.id, state);
      return state;
    } catch {
      return null;
    }
  }
}
