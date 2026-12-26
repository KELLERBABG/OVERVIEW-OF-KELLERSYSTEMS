import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

/**
 * Frozen baselines are published next to the final figures. This script prints
 * them from the immutable baseline files so `tools/verify_all.mjs` can fence
 * every baseline number the docs cite, not just the current score.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const read = (p) => JSON.parse(readFileSync(path.join(ROOT, p), "utf8"));

const contract = read("benchmark/contract_corpus/baseline_v1.json");
const fresh = read("benchmark/fresh_agb/baseline.json");
const statute = read("benchmark/statute_corpus/baseline_v1.json");

const c = contract.totals;
const f = fresh.totals;
const s = statute.totals;

console.log(
  `Baselines: contract=${c.exact}/${c.traps} exact, ${c.any}/${c.traps} any, ${c.fp}/${c.controls} FP | ` +
    `fresh=${f.exact}/${f.traps} exact, ${f.any}/${f.traps} any, ${f.fp}/${f.benign} FP | ` +
    `statute=${s.exact}/${s.traps} exact, ${s.any}/${s.traps} any, ${s.fp}/${s.controls} FP | ` +
    `hash contract=${contract.corpusHash.slice(0, 12)} fresh=${fresh.corpusHash.slice(0, 12)} statute=${statute.corpusHash.slice(0, 12)} protocol=${statute.protocolHash.slice(0, 12)}`
);
