// src/service/dsp-worker.js — one DSP worker thread.
//
// Receives {id, op, pcm, fmt, opts} and answers {id, ok, result}. The PCM buffer is
// transferred in and (for embed) back out, so a three-minute master is not copied twice.

import { parentPort } from "node:worker_threads";
import { embedWatermark } from "../embed.js";
import { detectWatermark } from "../detect.js";

parentPort.on("message", ({ id, op, pcm, fmt, opts }) => {
  try {
    if (op === "embed") {
      const out = embedWatermark(pcm, fmt, opts);
      const meta = out.watermarkMeta ?? null;
      if (out.buffer && out.buffer.byteLength) {
        parentPort.postMessage({ id, ok: true, result: { pcm: out, meta } }, [out.buffer]);
      } else {
        parentPort.postMessage({ id, ok: true, result: { pcm: out, meta } });
      }
      return;
    }
    if (op === "detect") {
      const result = detectWatermark(pcm, fmt, opts);
      parentPort.postMessage({ id, ok: true, result });
      return;
    }
    parentPort.postMessage({ id, ok: false, error: `unknown DSP op '${op}'` });
  } catch (err) {
    parentPort.postMessage({ id, ok: false, error: err?.message || String(err) });
  }
});
