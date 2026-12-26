# Agent Handoff

## Goal
Harden `generateSarif(result, meta = {})` in `src/sarif.js` for edge cases and Windows paths, and add unit tests in `test/sarif.test.js`.

## Target Files & Line Ranges
- `src/sarif.js` (lines 16-93):
  1. Guard `result` safely (`const findings = Array.isArray(result?.findings) ? result.findings : [];`) so passing `null`, `undefined`, or `{}` does not throw.
  2. Normalize Windows backslashes to forward slashes in `sourceName` (`String(meta.sourceName || meta.source || "contract.txt").replace(/\\/g, "/")`) for valid SARIF `artifactLocation.uri`.
  3. Allow `meta.version` (default `"1.0.0"`) for `runs[0].tool.driver.semanticVersion`.
- `test/sarif.test.js` (after line 56):
  1. Add a test verifying `generateSarif(null)` and `generateSarif({})` return valid SARIF 2.1.0 JSON with `results: []`.
  2. Add a test verifying Windows backslashes in `meta.sourceName` (e.g. `"contracts\\2026\\nda.txt"`) are normalized to `"contracts/2026/nda.txt"` and `meta.version` overrides `semanticVersion`.

## Contracts, Types & Invariants
- Keep existing ESM exports (`generateSarif`, `writeSarif`) and existing `sarif.test.js` tests unchanged.
- `generateSarif` must continue returning a formatted JSON string (`JSON.stringify(sarif, null, 2)`).

## Verification Command
```bash
node --test test/sarif.test.js
```

## Done Criteria
- [ ] All 3 improvements in `src/sarif.js` implemented without breaking existing behavior
- [ ] Both new unit tests added in `test/sarif.test.js`
- [ ] `node --test test/sarif.test.js` passes with 0 failures
