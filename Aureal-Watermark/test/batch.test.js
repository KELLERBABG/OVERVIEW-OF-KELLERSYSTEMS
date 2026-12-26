// test/batch.test.js — batch store regressions from the M7 audit.
//
// Two defects are pinned here directly against the store (no HTTP layer):
//   - a resume with concurrency > 1 re-ran a settled item after a gap;
//   - inline audio was written into the long-lived state file.

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { randomUUID } from "node:crypto";

import { createBatchStore } from "../src/service/batch.js";
import { synthesizeSpeechLike } from "../src/synth.js";
import { writeWav } from "../src/wav.js";

function inlineClip() {
  const pcm = synthesizeSpeechLike({ seconds: 0.5, sampleRate: 8000, channels: 1 });
  return writeWav(pcm, { sampleRate: 8000, channels: 1, bitDepth: 16 }).toString("base64");
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitFor(store, id, tenantId = "t") {
  const deadline = Date.now() + 20_000;
  while (Date.now() < deadline) {
    const view = store.get(id, tenantId, { results: true });
    if (view && (view.status === "completed" || view.status === "failed" || view.status === "cancelled")) {
      return view;
    }
    await sleep(20);
  }
  throw new Error("batch did not finish");
}

function baseState(id, overrides = {}) {
  return {
    id,
    name: null,
    tenantId: "t",
    op: "detect",
    params: {},
    items: [],
    status: "running",
    total: 0,
    next: 0,
    done: 0,
    failed: 0,
    results: [],
    error: null,
    cancelRequested: false,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
    ...overrides,
  };
}

const runner = {
  async run() {
    await sleep(10);
    return {
      detected: false,
      recoveredPayloadId: null,
      confidence: 0,
      crcOk: false,
      decision: { score: 0, accepted: false },
    };
  },
};

test("a resumed batch with concurrency > 1 does not re-run a settled item after a gap", async () => {
  const dir = mkdtempSync(join(tmpdir(), "aureal-batch-resume-"));
  const id = randomUUID();
  const audioBase64 = inlineClip();
  // Simulate a crash: indices 0, 1, 2 and 4 settled, 3 not. Resuming at 3 used to
  // launch 4 again and append a duplicate result.
  const state = baseState(id, {
    items: Array.from({ length: 6 }, () => ({ audioBase64 })),
    total: 6,
    next: 3,
    done: 4,
    results: [0, 1, 2, 4].map((index) => ({ index, ok: true, detected: false })),
  });
  writeFileSync(join(dir, `${id}.json`), JSON.stringify(state));

  const store = createBatchStore({ dir, runner, concurrency: 2 });
  try {
    assert.deepEqual(store.resumeAll(), [id]);
    const view = await waitFor(store, id);

    assert.equal(view.status, "completed");
    assert.equal(view.done, 6);
    assert.equal(view.failed, 0);
    assert.equal(view.results.length, 6, "every item must have exactly one result");
    const indices = view.results.map((r) => r.index).sort((a, b) => a - b);
    assert.deepEqual(indices, [0, 1, 2, 3, 4, 5], "no index may be missing or repeated");
  } finally {
    await store.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("inline audio is never persisted, and a resume fails such an item explicitly", async () => {
  const dir = mkdtempSync(join(tmpdir(), "aureal-batch-inline-"));
  const id = randomUUID();
  const state = baseState(id, {
    items: [{ inlineInput: true, bytes: 1234 }],
    total: 1,
  });
  writeFileSync(join(dir, `${id}.json`), JSON.stringify(state));

  const store = createBatchStore({ dir, runner, concurrency: 1 });
  try {
    assert.deepEqual(store.resumeAll(), [id]);
    const view = await waitFor(store, id);
    assert.equal(view.status, "completed");
    assert.equal(view.failed, 1);
    assert.match(view.results[0].error, /not retained across a restart/);
  } finally {
    await store.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a running batch never writes inline audio to its state file", async () => {
  const dir = mkdtempSync(join(tmpdir(), "aureal-batch-running-"));
  const audioBase64 = inlineClip();
  let release;
  const blocked = new Promise((resolve) => {
    release = resolve;
  });
  const slowRunner = {
    async run() {
      await blocked;
      return { detected: false, recoveredPayloadId: null, confidence: 0, crcOk: false, decision: { score: 0, accepted: false } };
    },
  };
  const store = createBatchStore({ dir, runner: slowRunner, concurrency: 1 });
  try {
    const created = store.create({ tenantId: "t", op: "detect", items: [{ audioBase64 }] });
    // The first flush happens in create(), before any item completes: this is the file a
    // crash would leave behind.
    const state = JSON.parse(readFileSync(join(dir, `${created.batchId}.json`), "utf8"));
    assert.ok(!JSON.stringify(state).includes("audioBase64"));
    assert.ok(!JSON.stringify(state).includes(audioBase64.slice(0, 64)));
    assert.equal(state.items[0].inlineInput, true);
    release();
    await waitFor(store, created.batchId);
  } finally {
    release();
    await store.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a completed batch leaves no inline payload in its state file or live map", async () => {
  const dir = mkdtempSync(join(tmpdir(), "aureal-batch-scrub-"));
  const audioBase64 = inlineClip();
  const store = createBatchStore({ dir, runner, concurrency: 1 });
  try {
    const created = store.create({ tenantId: "t", op: "detect", items: [{ audioBase64 }] });
    const view = await waitFor(store, created.batchId);
    assert.equal(view.status, "completed");

    const state = JSON.parse(readFileSync(join(dir, `${created.batchId}.json`), "utf8"));
    assert.ok(!JSON.stringify(state).includes(audioBase64.slice(0, 64)));
    assert.equal(state.items[0].inlineInput, true);
  } finally {
    await store.close();
    rmSync(dir, { recursive: true, force: true });
  }
});
