import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { join } from "node:path";
import {
  appendLedgerEntry,
  verifyLedger,
  generateSigningKey,
  loadOrCreateInstallationKey,
  loadSigningKey,
} from "../src/index.js";
import { tempDir } from "./helpers.js";

function seed(path, key, n = 3) {
  const entries = [];
  for (let i = 0; i < n; i++) {
    entries.push(
      appendLedgerEntry(
        path,
        {
          file: { name: `promo-${i}.wav`, sha256: String(i).repeat(64).slice(0, 64), bytes: 1000 + i },
          payloadId: 100 + i,
          recipient: `recipient-${i}`,
          engine: "0.2.7",
        },
        key
      )
    );
  }
  return entries;
}

test("entries chain, sign and verify; seq starts at 1", () => {
  const { dir, cleanup } = tempDir();
  try {
    const key = generateSigningKey();
    const path = join(dir, "ledger.jsonl");
    const entries = seed(path, key, 3);
    assert.deepEqual(entries.map((e) => e.seq), [1, 2, 3]);
    assert.equal(entries[0].prev, null);
    assert.match(entries[1].prev, /^[0-9a-f]{64}$/);
    assert.equal(entries[0].keyId, key.keyId);

    const res = verifyLedger(path);
    assert.equal(res.valid, true, res.reason);
    assert.equal(res.entries, 3);
  } finally {
    cleanup();
  }
});

test("a pinned key is enforced", () => {
  const { dir, cleanup } = tempDir();
  try {
    const key = generateSigningKey();
    const other = generateSigningKey();
    const path = join(dir, "ledger.jsonl");
    seed(path, key, 2);

    assert.equal(verifyLedger(path, { publicKey: key.publicKey, keyId: key.keyId }).valid, true);
    const wrong = verifyLedger(path, { publicKey: other.publicKey, keyId: other.keyId });
    assert.equal(wrong.valid, false);
    assert.match(wrong.reason, /pinned/);
  } finally {
    cleanup();
  }
});

test("editing one field of one entry breaks verification", () => {
  const { dir, cleanup } = tempDir();
  try {
    const path = join(dir, "ledger.jsonl");
    seed(path, generateSigningKey(), 3);
    const lines = readFileSync(path, "utf8").trim().split("\n");
    const entry = JSON.parse(lines[1]);
    entry.recipient = "someone else";
    lines[1] = JSON.stringify(entry);
    writeFileSync(path, lines.join("\n") + "\n");

    const res = verifyLedger(path);
    assert.equal(res.valid, false);
    assert.equal(res.brokenAt, 2);
    assert.match(res.reason, /signature is invalid/);
  } finally {
    cleanup();
  }
});

test("removing a line breaks the chain", () => {
  const { dir, cleanup } = tempDir();
  try {
    const path = join(dir, "ledger.jsonl");
    seed(path, generateSigningKey(), 3);
    const lines = readFileSync(path, "utf8").trim().split("\n");
    writeFileSync(path, [lines[0], lines[2]].join("\n") + "\n");

    const res = verifyLedger(path);
    assert.equal(res.valid, false);
    assert.match(res.reason, /seq|chain/);
  } finally {
    cleanup();
  }
});

test("an empty or missing ledger is reported honestly", () => {
  const { dir, cleanup } = tempDir();
  try {
    const path = join(dir, "ledger.jsonl");
    const res = verifyLedger(path);
    assert.equal(res.valid, true);
    assert.equal(res.entries, 0);
  } finally {
    cleanup();
  }
});

test("the installation key is created once and reused", () => {
  const { dir, cleanup } = tempDir();
  const old = process.env.AUREAL_KEY_DIR;
  process.env.AUREAL_KEY_DIR = dir;
  try {
    const a = loadOrCreateInstallationKey();
    const file = join(dir, "installation.json");
    assert.ok(existsSync(file));
    const b = loadOrCreateInstallationKey();
    assert.equal(a.keyId, b.keyId);
    const onDisk = JSON.parse(readFileSync(file, "utf8"));
    assert.equal(onDisk.keyId, a.keyId);
    assert.equal(onDisk.algorithm, "Ed25519");
  } finally {
    if (old === undefined) delete process.env.AUREAL_KEY_DIR;
    else process.env.AUREAL_KEY_DIR = old;
    cleanup();
  }
});

test("a key file whose keyId does not match its public key is refused", () => {
  const { dir, cleanup } = tempDir();
  try {
    const key = generateSigningKey();
    const bad = join(dir, "bad.json");
    mkdirSync(dir, { recursive: true });
    writeFileSync(bad, JSON.stringify({ ...key, keyId: "0000000000000000" }));
    assert.throws(() => loadSigningKey(bad), /keyId/);
  } finally {
    cleanup();
  }
});
