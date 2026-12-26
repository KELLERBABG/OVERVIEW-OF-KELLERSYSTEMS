"use strict";

/**
 * Test-only entry point for the CLI: registers a Pro licence provider in-process
 * and then runs the real `main`. This replaces the old CLAUSELENS_TEST_ACCOUNT
 * environment bypass, which was honoured by shipped code on every desktop where
 * NODE_ENV happened to be unset.
 *
 * Tests that must observe an *unlicensed* machine spawn bin/clauselens.js
 * directly instead of this harness.
 */
import { setLicenseOverride } from "../../src/account.js";

setLicenseOverride(() => ({
  valid: true,
  tier: "pro",
  licensee: "harness@clauselens.local",
  expiresAt: null,
  error: null,
  seatId: "seat_harness",
  entitlements: {
    tier: "pro",
    displayName: "ClauseLens Professional",
    htmlReports: true,
    batchAnalysis: true,
    comparisonDiff: true,
    customConfig: true,
    restApi: true,
    maxBatchDocs: 50,
    seats: 1,
    exportJsonSchema: true,
  },
}));

// The test runner discovers every .mjs under test/ and executes it as a test
// file with no arguments; stay inert then so discovery is a no-op.
const cliArgs = process.argv.slice(2);
if (cliArgs.length > 0) {
  const { main } = await import("../../bin/clauselens.js");
  const code = await main(cliArgs);
  if (typeof code === "number") process.exitCode = code;
}
