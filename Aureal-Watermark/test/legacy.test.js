// Backward compatibility: audio marked by engine 0.2.7 (the 48-symbol v1 frame) must
// keep importing through the real file reader and the real CLI, and must be reported
// as a legacy frame rather than silently reinterpreted as v2.
//
// The fixture predates the reslice and is deliberately not regenerable from this tree.

import test from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";
import { readWavFile, detectWatermark, embedWatermark, keyId16 } from "../src/index.js";
import { runCli, tone } from "./helpers.js";

const FIXTURE = join(process.cwd(), "test/fixtures/v1-legacy-44100-mono.wav");
const LEGACY_ID = 305419896; // 0x12345678
const LEGACY_KEY = "legacy-v1-key";

test("the frozen v1 fixture imports through the production reader and detects as legacy", async () => {
  const wav = await readWavFile(FIXTURE);
  assert.equal(wav.sampleRate, 44100);
  assert.equal(wav.channels, 1);
  assert.ok(wav.durationSec >= 5.9, `duration ${wav.durationSec}`);

  const res = detectWatermark(
    wav.samples,
    { sampleRate: wav.sampleRate, channels: wav.channels },
    { payloadId: LEGACY_ID, key: LEGACY_KEY }
  );

  assert.equal(res.detected, true, "the legacy frame must still be detected");
  assert.equal(res.recoveredPayloadId, LEGACY_ID, "the ID must round-trip exactly");
  assert.equal(res.crcOk, true);
  assert.equal(res.frameVersion, 1);
  assert.equal(res.legacy, true);
  assert.equal(res.details.frameVersion, 1);
  assert.equal(res.details.bits, 48);
  assert.ok(res.reps >= 5, `reps ${res.reps}`);
});

test("the CLI detect command (the production import path) reads the v1 fixture as legacy", async () => {
  const res = await runCli([
    "detect", FIXTURE, "--id", String(LEGACY_ID), "--key", LEGACY_KEY, "--json",
  ]);
  assert.equal(res.code, 0, res.stderr);

  const parsed = JSON.parse(res.stdout);
  assert.equal(parsed.detected, true);
  assert.equal(parsed.recoveredPayloadId, LEGACY_ID);
  assert.equal(parsed.frameVersion, 1);
  assert.equal(parsed.legacy, true);
  assert.equal(parsed.details.bits, 48);
});

test("the CLI human output names the frame as legacy v1", async () => {
  const res = await runCli(["detect", FIXTURE, "--id", String(LEGACY_ID), "--key", LEGACY_KEY]);
  assert.equal(res.code, 0, res.stderr);
  assert.match(res.stdout, /frame: *v1/);
  assert.match(res.stdout, /legacy/i);
});

test("newly embedded audio is v2, and the detector reports it as such", () => {
  const fmt = { sampleRate: 44100, channels: 1 };
  const pcm = tone(6, 44100, 1, "v2-after-reslice");
  const marked = embedWatermark(pcm, fmt, { payloadId: 424242, key: "fresh-key" });

  assert.equal(marked.watermarkMeta.frameVersion, 2);
  assert.equal(marked.watermarkMeta.frameBits, 80);
  assert.equal(marked.watermarkMeta.keyId, keyId16("fresh-key"));

  const res = detectWatermark(marked, fmt, { payloadId: 424242, key: "fresh-key" });
  assert.equal(res.detected, true);
  assert.equal(res.recoveredPayloadId, 424242);
  assert.equal(res.frameVersion, 2);
  assert.equal(res.legacy, false);
  assert.equal(res.details.bits, 80);
  assert.equal(res.details.keyId, keyId16("fresh-key"));
});
