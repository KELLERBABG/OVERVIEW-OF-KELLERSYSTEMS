import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  FRAME_V2_BITS,
  LEGACY_V1_BITS,
  FRAME_V2_LAYOUT,
  frameV2Bytes,
  frameV2Hex,
  packFrameV2,
  unpackFrameV2,
  keyId16,
  isAcceptedFrameV2,
  crc16,
} from "../src/index.js";

const golden = JSON.parse(
  readFileSync(join(process.cwd(), "test/fixtures/frame-v2-golden.json"), "utf8")
);

function symbolsFromBytes(bytes) {
  const out = new Int8Array(bytes.length * 8);
  let i = 0;
  for (const byte of bytes) {
    for (let bit = 7; bit >= 0; bit--) out[i++] = (byte >>> bit) & 1 ? 1 : -1;
  }
  return out;
}

test("golden vector: the committed bytes and 80 symbols are reproduced exactly", () => {
  assert.equal(FRAME_V2_BITS, 80);
  assert.equal(LEGACY_V1_BITS, 48);

  const bytes = frameV2Bytes(golden.input);
  assert.equal(Buffer.from(bytes).toString("hex"), golden.bytesHex);
  assert.deepEqual(Array.from(bytes), golden.bytes);
  assert.equal(frameV2Hex(golden.input), golden.bytesHex);

  const symbols = Array.from(packFrameV2(golden.input));
  assert.equal(symbols.length, golden.symbolsLength);
  assert.equal(symbols.map((s) => (s > 0 ? "+" : "-")).join(""), golden.symbols);
  assert.equal(golden.keyId16, keyId16(golden.input.key));
});

test("golden vector decodes back to its inputs", () => {
  const frame = unpackFrameV2(packFrameV2(golden.input));
  assert.equal(frame.version, 2);
  assert.equal(frame.id, golden.input.payloadId);
  assert.equal(frame.payloadId, golden.input.payloadId);
  assert.equal(frame.namespace, golden.input.namespace);
  assert.equal(frame.keyId, golden.keyId16);
  assert.equal(frame.crcOk, true);
});

test("the layout in docs/FRAME-V2.md §1 is what the code packs", () => {
  assert.deepEqual(
    FRAME_V2_LAYOUT.map((f) => f.name),
    ["version", "keyId", "namespace", "payloadId", "crc"]
  );
  assert.deepEqual(
    FRAME_V2_LAYOUT.map((f) => f.bits),
    [8, 16, 8, 32, 16]
  );
  assert.equal(
    FRAME_V2_LAYOUT.reduce((sum, f) => sum + f.bits, 0),
    FRAME_V2_BITS
  );
  let offset = 0;
  for (const field of FRAME_V2_LAYOUT) {
    assert.equal(field.offset, offset, `${field.name} offset`);
    offset += field.bits;
  }
  const bytes = frameV2Bytes({ payloadId: 0x01020304, key: "layout-key", namespace: 0x0a });
  assert.equal(bytes[0], 0x02);
  assert.equal(bytes[3], 0x0a);
  assert.deepEqual(Array.from(bytes.subarray(4, 8)), [1, 2, 3, 4]);
});

test("round-trips arbitrary payloads, namespaces and keys", () => {
  const cases = [
    { payloadId: 0, key: "k1", namespace: 0 },
    { payloadId: 1, key: "k2", namespace: 255 },
    { payloadId: 0xffffffff, key: "a much longer operator key", namespace: 3 },
    { payloadId: 0x12345678, key: "ǝɹǝʌǝ", namespace: 17 },
  ];
  for (const opts of cases) {
    const frame = unpackFrameV2(packFrameV2(opts));
    assert.equal(frame.id, opts.payloadId, `id for ${JSON.stringify(opts)}`);
    assert.equal(frame.namespace, opts.namespace);
    assert.equal(frame.keyId, keyId16(opts.key));
    assert.equal(frame.crcOk, true);
  }
});

test("every one of the 64 data symbols is protected by the CRC", () => {
  const symbols = packFrameV2({ payloadId: 0xdeadbeef, key: "flip-key", namespace: 7 });
  for (let i = 0; i < 64; i++) {
    const trial = Int8Array.from(symbols);
    trial[i] = -trial[i];
    assert.equal(unpackFrameV2(trial).crcOk, false, `flip at symbol ${i} must fail the CRC`);
  }
});

test("every one of the 16 CRC symbols is protected too", () => {
  const symbols = packFrameV2({ payloadId: 0xdeadbeef, key: "flip-key", namespace: 7 });
  for (let i = 64; i < 80; i++) {
    const trial = Int8Array.from(symbols);
    trial[i] = -trial[i];
    assert.equal(unpackFrameV2(trial).crcOk, false, `flip at CRC symbol ${i}`);
  }
});

test("the acceptance gate rejects a valid frame of another version or key", () => {
  const input = { payloadId: 1, key: "gate-key", namespace: 0 };
  const frame = unpackFrameV2(packFrameV2(input));
  assert.equal(isAcceptedFrameV2(frame, "gate-key"), true);
  assert.equal(isAcceptedFrameV2(frame, "another-key"), false);

  const bytes = frameV2Bytes(input);
  bytes[0] = 3; // a correctly CRC'd v3 frame: valid checksum, wrong version
  const crc = crc16(bytes.subarray(0, 8));
  bytes[8] = (crc >>> 8) & 0xff;
  bytes[9] = crc & 0xff;
  const v3 = unpackFrameV2(symbolsFromBytes(bytes));
  assert.equal(v3.crcOk, true);
  assert.equal(v3.version, 3);
  assert.equal(isAcceptedFrameV2(v3, "gate-key"), false);
});

test("keyId16 is 16-bit, deterministic and shared by the side channel", () => {
  const id = keyId16("operator-key");
  assert.ok(Number.isInteger(id) && id >= 0 && id <= 0xffff);
  assert.equal(keyId16("operator-key"), id);
  assert.notEqual(keyId16("operator-key-2"), id);
  assert.equal(keyId16("operator-key|side"), id);
});

test("field validation rejects values that cannot be packed", () => {
  assert.throws(() => frameV2Bytes({ payloadId: -1, key: "k" }), TypeError);
  assert.throws(() => frameV2Bytes({ payloadId: 2 ** 32, key: "k" }), TypeError);
  assert.throws(() => frameV2Bytes({ payloadId: 1.5, key: "k" }), TypeError);
  assert.throws(() => frameV2Bytes({ payloadId: 1, key: "k", namespace: 256 }), RangeError);
  assert.throws(() => unpackFrameV2(new Int8Array(48)), RangeError);
});
