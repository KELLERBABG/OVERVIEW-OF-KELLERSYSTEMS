#!/usr/bin/env node
// Measure the watermark level on the deterministic speech-like fixture that the
// technical docs quote. Prints peak and RMS of (marked - clean), in dBFS, so the
// published figures have a command behind them instead of a memory.
//
// Usage: node scripts/evidence/level-fixture.js [--strength 0.5] [--seconds 10]

import { synthesizeSpeechLike } from "../../src/synth.js";
import { embedWatermark } from "../../src/embed.js";

function arg(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  return i >= 0 ? Number(process.argv[i + 1]) : fallback;
}

const sampleRate = 44100;
const channels = 2;
const seconds = arg("seconds", 10);
const strength = arg("strength", 0.5);
const payloadId = 424242;

const clean = synthesizeSpeechLike({ seconds, sampleRate, channels });
const marked = embedWatermark(clean, { sampleRate, channels }, { payloadId, strength });

let peak = 0;
let acc = 0;
for (let i = 0; i < marked.length; i++) {
  const d = marked[i] - clean[i];
  peak = Math.max(peak, Math.abs(d));
  acc += d * d;
}
const rms = Math.sqrt(acc / marked.length);
const db = (x) => 20 * Math.log10(Math.max(1e-12, x));

console.log(
  JSON.stringify(
    {
      fixture: "synthesizeSpeechLike",
      seconds,
      sampleRate,
      channels,
      payloadId,
      strength,
      band: "dual",
      watermarkPeakDbfs: Number(db(peak).toFixed(2)),
      watermarkRmsDbfs: Number(db(rms).toFixed(2)),
    },
    null,
    2
  )
);
