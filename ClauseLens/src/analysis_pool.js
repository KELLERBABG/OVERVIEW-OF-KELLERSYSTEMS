"use strict";

import { Worker } from "node:worker_threads";
import { analyzeContract } from "./analyze.js";

/**
 * Small lazy worker pool for the HTTP server. The worker count is deliberately
 * bounded: contract analysis is CPU-bound and two workers keep a local Studio
 * responsive without turning a batch upload into an unbounded fork bomb.
 */
let pool = null;
let sequence = 0;
const pending = new Map();

function workerCount() {
  const configured = Number(process.env.CLAUSELENS_ANALYSIS_WORKERS || 2);
  return Number.isFinite(configured) && configured > 0 ? Math.min(4, Math.floor(configured)) : 2;
}

function ensurePool() {
  if (pool) return pool;
  pool = [];
  for (let i = 0; i < workerCount(); i++) {
    const worker = new Worker(new URL("./analysis_worker.js", import.meta.url));
    // The HTTP listener keeps a live server process alive; the pool itself must
    // not keep short-lived test or CLI processes hanging after close().
    worker.unref();
    const state = { worker, ids: new Set(), index: i };
    worker.on("message", (message) => {
      const waiter = pending.get(message.id);
      if (!waiter) return;
      pending.delete(message.id);
      state.ids.delete(message.id);
      if (message.error) {
        const error = new Error(message.error);
        error.name = message.name || "Error";
        waiter.reject(error);
      } else {
        waiter.resolve(message.result);
      }
    });
    worker.on("error", (error) => {
      for (const id of state.ids) {
        const waiter = pending.get(id);
        if (waiter) {
          pending.delete(id);
          waiter.reject(error);
        }
      }
      state.ids.clear();
    });
    worker.on("exit", (code) => {
      const index = pool ? pool.indexOf(state) : -1;
      if (index !== -1) pool.splice(index, 1);
      if (code !== 0) {
        const error = new Error(`Analyse-Worker wurde mit Code ${code} beendet.`);
        for (const id of state.ids) {
          const waiter = pending.get(id);
          if (waiter) {
            pending.delete(id);
            waiter.reject(error);
          }
        }
        state.ids.clear();
      }
    });
    pool.push(state);
  }
  return pool;
}

export async function shutdownAnalysisPool() {
  const current = pool;
  pool = null;
  pending.clear();
  if (!current) return;
  await Promise.all(
    current.map((state) => state.worker.terminate().catch(() => {}))
  );
}

export function analyzeOffThread(text, options = {}) {
  // Emergency/offline switch for environments that cannot create workers.
  if (process.env.CLAUSELENS_SYNC_ANALYZE === "1") {
    return Promise.resolve(analyzeContract(text, options));
  }
  const workers = ensurePool();
  if (!workers.length) return Promise.resolve(analyzeContract(text, options));
  const state = workers[sequence++ % workers.length];
  const id = sequence;
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    state.ids.add(id);
    try {
      state.worker.postMessage({ id, text, options });
    } catch (error) {
      pending.delete(id);
      state.ids.delete(id);
      reject(error);
    }
  });
}
