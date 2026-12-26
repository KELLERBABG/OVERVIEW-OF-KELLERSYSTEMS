// test/service-defaults.test.js — makes the inventory's env-default row executable.
//
// docs/SERVICE.md publishes three defaults. This asserts they are the constants the server
// actually reads, so the doc cannot drift from the code without a failure.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const server = readFileSync(join(ROOT, "docker/server.js"), "utf8");
const docs = readFileSync(join(ROOT, "docs/SERVICE.md"), "utf8");

const DEFAULTS = [
  { name: "AUREAL_DSP_TIMEOUT_MS", value: "180000", code: /AUREAL_DSP_TIMEOUT_MS\)\s*\|\|\s*180_000/ },
  { name: "AUREAL_REQUEST_TIMEOUT_MS", value: "600000", code: /AUREAL_REQUEST_TIMEOUT_MS\)\s*\|\|\s*600_000/ },
  { name: "MAX_BODY_SIZE_MB", value: "100", code: /MAX_BODY_SIZE_MB\)\s*\|\|\s*100\)/ },
];

test("the documented service defaults are the ones docker/server.js reads", () => {
  for (const { name, value, code } of DEFAULTS) {
    assert.match(server, code, `docker/server.js no longer defaults ${name} to ${value}`);
    const row = new RegExp(`\\|\\s*\`${name}\`\\s*\\|\\s*${value}\\b`);
    assert.match(docs, row, `docs/SERVICE.md must document ${name} = ${value}`);
  }
});
