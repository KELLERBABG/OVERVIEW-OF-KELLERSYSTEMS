// src/service/pool.js — bounded DSP worker pool.
//
// DSP no longer runs on the HTTP thread: each job is handed to a worker_threads worker,
// so a three-minute master cannot stall /v1/health, and two requests cannot queue behind
// each other on the event loop. The queue is bounded: when it is full the service answers
// 503 with Retry-After instead of accepting work it cannot start.
//
// A job that exceeds `timeoutMs` is abandoned: the worker is terminated and replaced, so a
// pathological input cannot wedge a thread. The caller gets a 504.

import { Worker } from "node:worker_threads";

export class PoolBusyError extends Error {
  constructor(message = "DSP queue is full") {
    super(message);
    this.name = "PoolBusyError";
    this.status = 503;
    this.retryAfter = 1;
  }
}

export class PoolTimeoutError extends Error {
  constructor(message = "DSP job exceeded its time limit") {
    super(message);
    this.name = "PoolTimeoutError";
    this.status = 504;
    this.retryAfter = 5;
  }
}

export class PoolClosedError extends Error {
  constructor(message = "DSP pool is shutting down") {
    super(message);
    this.name = "PoolClosedError";
    this.status = 503;
    this.retryAfter = 5;
  }
}

const WORKER_URL = new URL("./dsp-worker.js", import.meta.url);

export function createDspPool({ size = 2, maxQueue = 64, timeoutMs = 60_000 } = {}) {
  const workers = [];
  const queue = [];
  let nextId = 1;
  let closed = false;
  const counters = { completed: 0, failed: 0, timeouts: 0, submitted: 0, rejected: 0 };

  function spawn() {
    const worker = new Worker(WORKER_URL);
    const slot = { worker, task: null, timer: null, died: false };
    worker.on("message", (message) => {
      const task = slot.task;
      if (!task || message.id !== task.id) return;
      clearTask(slot);
      if (message.ok) {
        counters.completed += 1;
        task.resolve(message.result);
      } else {
        counters.failed += 1;
        task.reject(Object.assign(new Error(message.error || "DSP job failed"), { status: 422 }));
      }
      pump();
    });
    worker.on("error", (err) => failSlot(slot, err));
    worker.on("exit", (code) => {
      if (code !== 0 && !slot.died) failSlot(slot, new Error(`DSP worker exited with code ${code}`));
    });
    workers.push(slot);
    return slot;
  }

  function clearTask(slot) {
    if (slot.timer) clearTimeout(slot.timer);
    slot.timer = null;
    slot.task = null;
  }

  function failSlot(slot, err) {
    if (slot.died) return;
    slot.died = true;
    const task = slot.task;
    clearTask(slot);
    const index = workers.indexOf(slot);
    if (index >= 0) workers.splice(index, 1);
    try {
      slot.worker.terminate();
    } catch {}
    if (task) {
      counters.failed += 1;
      task.reject(Object.assign(err instanceof Error ? err : new Error(String(err)), { status: 500 }));
    }
    if (!closed) spawn();
    pump();
  }

  function dispatch(slot, task) {
    slot.task = task;
    task.startedAt = Date.now();
    slot.timer = setTimeout(() => {
      counters.timeouts += 1;
      const pending = slot.task;
      clearTask(slot);
      // The worker may be stuck in a long DSP loop; replace it rather than reusing it.
      slot.died = true;
      const index = workers.indexOf(slot);
      if (index >= 0) workers.splice(index, 1);
      try {
        slot.worker.terminate();
      } catch {}
      if (!closed) spawn();
      if (pending) pending.reject(new PoolTimeoutError());
      pump();
    }, timeoutMs);
    slot.timer.unref?.();
    slot.worker.postMessage(task.message, task.transfer);
  }

  function pump() {
    if (closed) return;
    while (queue.length > 0) {
      const slot = workers.find((w) => !w.task && !w.died);
      if (!slot) return;
      const task = queue.shift();
      dispatch(slot, task);
    }
  }

  // Start the workers eagerly so the first request does not pay thread startup.
  for (let i = 0; i < Math.max(1, size); i++) spawn();

  return {
    /** Runs one DSP job. Throws PoolBusyError synchronously when the queue is full. */
    run(op, { pcm, fmt, opts }, { transfer = [] } = {}) {
      if (closed) throw new PoolClosedError();
      if (queue.length >= maxQueue) {
        counters.rejected += 1;
        throw new PoolBusyError();
      }
      counters.submitted += 1;
      const id = nextId++;
      const message = { id, op, pcm, fmt, opts };
      const transfers = [...transfer];
      if (pcm && pcm.buffer && pcm.buffer.byteLength && !transfers.includes(pcm.buffer)) {
        transfers.push(pcm.buffer);
      }
      return new Promise((resolve, reject) => {
        queue.push({ id, message, transfer: transfers, resolve, reject });
        pump();
      });
    },
    stats() {
      return {
        size: workers.length,
        busy: workers.filter((w) => w.task).length,
        queued: queue.length,
        timeoutMs,
        ...counters,
      };
    },
    /** Terminates every worker and rejects queued jobs. */
    async destroy() {
      closed = true;
      const pending = queue.splice(0);
      for (const task of pending) task.reject(new PoolClosedError("DSP pool shut down"));
      await Promise.all(
        workers.map(async (slot) => {
          clearTask(slot);
          slot.died = true;
          try {
            await slot.worker.terminate();
          } catch {}
        })
      );
      workers.length = 0;
    },
  };
}
