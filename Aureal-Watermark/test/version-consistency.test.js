// test/version-consistency.test.js — the shipped pages must state the versions they ship.
//
// The verifier generates a certificate for every user; the docs page shows a captured sample.
// Both hard-code a version, so this ties them to package.json and the report schema constant
// instead of letting the next release re-stale them silently.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { REPORT_SCHEMA_VERSION } from "../src/report.js";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const { version } = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8"));

test("the docs sample labels the shipped engine, not only the capture", () => {
  for (const page of ["site/docs.html", "site/docs/index.html"]) {
    const text = readFileSync(join(ROOT, page), "utf8");
    assert.ok(text.includes(`shipped engine is v${version}`), `${page} must state the shipped engine version`);
    assert.ok(text.includes(`report schema is ${REPORT_SCHEMA_VERSION}`), `${page} must state the shipped schema`);
  }
});
