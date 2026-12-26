"use strict";

import { parentPort } from "node:worker_threads";
import { analyzeContract } from "./analyze.js";

/**
 * Worker boundary for server-side analysis. Keeping the engine import inside
 * the worker means a 100-page SPA no longer blocks the HTTP event loop while
 * the synchronous regex engine runs.
 */
parentPort.on("message", (message) => {
  if (!message || typeof message.id !== "number") return;
  try {
    const result = analyzeContract(message.text, message.options || {});
    parentPort.postMessage({ id: message.id, result });
  } catch (error) {
    parentPort.postMessage({
      id: message.id,
      error: error?.message || String(error),
      name: error?.name || "Error",
    });
  }
});
