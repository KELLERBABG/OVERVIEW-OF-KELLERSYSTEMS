#!/usr/bin/env node
// Writes test/fixtures/frame-v2-golden.json from src/frame.js.
//
// Run this ONLY when the frame definition in docs/FRAME-V2.md changes on purpose.
// The resulting diff is the visible record of that change: test/frame.test.js
// fails whenever the committed vector no longer matches the code, so a frame
// change cannot land silently.

import { writeFileSync, mkdirSync } from "node:fs";
import { frameV2Hex, packFrameV2, frameV2Bytes, keyId16 } from "../src/frame.js";

const input = { payloadId: 305419896, key: "golden-key", namespace: 0 }; // 0x12345678
const bytes = Array.from(frameV2Bytes(input));
const symbols = Array.from(packFrameV2(input)).map((s) => (s > 0 ? "+" : "-"));

const fixture = {
  comment:
    "Normative golden vector for the v2 frame. Regenerate only via scripts/make-frame-vector.mjs when docs/FRAME-V2.md changes.",
  input,
  keyId16: keyId16(input.key),
  bytesHex: frameV2Hex(input),
  bytes,
  symbols: symbols.join(""),
  symbolsLength: symbols.length,
};

mkdirSync("test/fixtures", { recursive: true });
const path = "test/fixtures/frame-v2-golden.json";
writeFileSync(path, JSON.stringify(fixture, null, 2) + "\n", "utf8");
console.log(`wrote ${path}`);
console.log(`  keyId16 : ${fixture.keyId16}`);
console.log(`  bytesHex: ${fixture.bytesHex}`);
console.log(`  symbols : ${symbols.join("").slice(0, 32)}... (${symbols.length})`);
