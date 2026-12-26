// test/commercial.test.js — M7: the commercial surface a buyer actually receives.
//
// These read the shipped files (pages, policy, questionnaire, service levels) and check them
// against the measured evidence. Nothing is mocked: the numbers must equal the M6 artefacts.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(path, "utf8");

const MARKETING = [
  "README.md",
  "index.html",
  "site/index.html",
  "site/pricing.html",
  "site/docs.html",
  "site/studio.html",
  "site/pricing/index.html",
  "site/docs/index.html",
  "docs/COMMERCIAL_LICENSING.md",
];

test("the commercial surface makes no SLA claim", () => {
  for (const file of MARKETING) {
    const text = read(file);
    const hits = text.match(/\bSLAs?\b/g) ?? [];
    assert.equal(hits.length, 0, `${file} still claims an SLA (${hits.length} occurrence(s))`);
    assert.ok(!/same-day/i.test(text), `${file} promises same-day issuance`);
  }
});

test("the published service levels are the measured ones", () => {
  const doc = read("docs/SERVICE-LEVELS.md");
  const block = /<!-- measured-levels\r?\n([\s\S]*?)-->/.exec(doc);
  assert.ok(block, "SERVICE-LEVELS.md must carry the measured-levels block");

  const levels = Object.fromEntries(
    block[1]
      .trim()
      .split(/\r?\n/)
      .map((line) => {
        const [key, value] = line.split("=");
        return [key.trim(), Number(value)];
      })
  );

  const load = JSON.parse(read("docs/evidence/load-test-raw.json"));
  const batch = JSON.parse(read("docs/evidence/batch-10000-raw.json"));
  const expected = {
    "embed.p95.44100": load.rates["44100"].embed.p95,
    "embed.p95.48000": load.rates["48000"].embed.p95,
    "embed.p95.96000": load.rates["96000"].embed.p95,
    "verify.p95.44100": load.rates["44100"].detectVerify.p95,
    "verify.p95.48000": load.rates["48000"].detectVerify.p95,
    "verify.p95.96000": load.rates["96000"].detectVerify.p95,
    "blind.max.44100": load.rates["44100"].detectBlind.max,
    "blind.max.48000": load.rates["48000"].detectBlind.max,
    "blind.max.96000": load.rates["96000"].detectBlind.max,
    "health.max.48000": load.rates["48000"].healthDuringBlindMs,
    "batch.itemsPerSecond": batch.itemsPerSecond,
  };

  for (const [key, value] of Object.entries(expected)) {
    assert.equal(levels[key], value, `${key} differs from the measured evidence`);
  }

  // The document must point at the exact evidence revision it quotes, and say what it is not.
  assert.match(load.serviceSha256, /^[0-9a-f]{64}$/);
  assert.ok(doc.includes(load.serviceSha256), "SERVICE-LEVELS.md must quote the measured source hash");
  assert.match(doc, /not a contractual/i);
  assert.ok(
    doc.includes(String(batch.itemsPerSecond)),
    "the batch throughput must appear in the document body"
  );
  assert.equal(batch.outputFiles, batch.count, "every batch embed must have produced an output file");
});

test("the security questionnaire is complete and every answer is sourced", () => {
  const doc = read("docs/SECURITY-QUESTIONNAIRE.md");
  assert.ok(doc.length > 3000, "the questionnaire is too short to answer a real review");
  assert.ok(
    !/\b(TBD|TODO|FIXME|placeholder|lorem)\b/i.test(doc),
    "the questionnaire still contains a placeholder"
  );

  const rows = doc.split(/\r?\n/).filter((line) => /^\| \d+ \|/.test(line));
  assert.ok(rows.length >= 25, `expected at least 25 answered questions, got ${rows.length}`);

  for (const row of rows) {
    const cells = row
      .split("|")
      .slice(1, -1)
      .map((cell) => cell.trim());
    assert.equal(cells.length, 3, `malformed row: ${row.slice(0, 70)}`);
    assert.ok(
      /(`|docs\/|SECURITY\.md|legal\/|src\/|test\/|package\.json|README\.md|DEV\/)/.test(cells[2]),
      `answer has no source: ${row.slice(0, 70)}`
    );
  }
});

test("SECURITY.md publishes a reporting channel and a response window", () => {
  const doc = read("SECURITY.md");
  assert.match(doc, /security@kellersystems\.dev/);
  assert.match(doc, /within \*\*5 business days\*\*/);
  assert.match(doc, /within \*\*10 business days\*\*/);
  assert.match(doc, /SECURITY-QUESTIONNAIRE\.md/);
  assert.match(doc, /safe harbour/i);
});

test("the free tier has a stated purpose and a visible boundary", () => {
  const doc = read("docs/FREE-TIER.md");
  assert.match(doc, /evaluation/i);
  assert.match(doc, /non-commercial/i);
  assert.match(doc, /no technical gate/i);

  const pricing = read("site/pricing.html");
  assert.match(pricing, /id="free-tier"/);
  assert.match(pricing, /\/docs#licensing-sla/);
  assert.match(pricing, /no commercial-use right/i);
  assert.match(read("README.md"), /docs\/FREE-TIER\.md/);
});

test("the procurement path names the PO, VAT and signatory and flags the owner fields", () => {
  const doc = read("docs/PROCUREMENT.md");
  for (const pattern of [/purchase order/i, /reverse[- ]charge/i, /VAT ID/i, /signatory/i, /O7/]) {
    assert.match(doc, pattern);
  }
  assert.match(doc, /not yet supplied/);
});

test("no shipped file points at a retired Polar checkout", () => {
  const retired = [
    "polar_cl_8GNdKaiazCaCLqwFuDS5noS1SrupHxSK9nxr34Iohvq",
    "polar_cl_yJRWpGLnbQTA8xrpZcnxaqssxDdjegF3RGkea1ClCZG",
  ];
  for (const file of ["bin/auralwatermark.js", ...MARKETING]) {
    const text = read(file);
    for (const id of retired) {
      assert.ok(!text.includes(id), `${file} still points at a retired checkout link`);
    }
  }
});

test("checkout CTAs point at the two live Polar products", () => {
  const pricing = read("site/pricing.html");
  const anchors = pricing.match(/<a [^>]*class="btn-tier btn-checkout"[^>]*>/g) ?? [];
  assert.equal(anchors.length, 2, "expected two checkout CTAs on the pricing page");

  // Each Polar product carries both billing intervals as radio options inside the checkout,
  // so the page links one product per tier and does not switch URLs with a toggle.
  // The Creator link pins the USD-only annual product: that forces the checkout session into
  // USD, otherwise the monthly price renders in the buyer's local currency (e.g. EUR 9).
  const CREATOR_USD_PRICE_ANCHOR = "7a187e68-9cfb-465f-ba26-2b9b5c10e971";
  const expected = {
    "cta-creator": `https://buy.polar.sh/polar_cl_426gL6ROOCsezt4yCRZbr3cH89eisQfG48tFq0xBYaz?product_id=${CREATOR_USD_PRICE_ANCHOR}`,
    "cta-promo": "https://buy.polar.sh/polar_cl_wMPvvwjKHuA67GY3bpAkEyJkYijJYGgmVAxle2AplAw",
  };
  for (const anchor of anchors) {
    const id = /id="([^"]+)"/.exec(anchor)?.[1];
    assert.ok(expected[id], `unexpected checkout CTA: ${anchor.slice(0, 80)}`);
    assert.equal(/href="([^"]+)"/.exec(anchor)?.[1], expected[id], `${id} href`);
    assert.match(anchor, /target="_blank"/, `${id} must open the checkout in a new tab`);
    assert.match(anchor, /rel="noopener noreferrer"/, `${id} rel`);
    assert.doesNotMatch(anchor, /mailto:|data-checkout|data-sales-href/, `${id} still carries a fallback`);
  }
  assert.doesNotMatch(pricing, /data-checkout|pricing-toggle/, "the page must not switch interval URLs itself");
});

test("every shipped price is in US dollars", () => {
  const priced = [
    ...MARKETING,
    "site/legal/terms.html",
    "legal/COMMERCIAL_EULA.md",
    "docs/COMMERCIAL_LICENSING.md",
    "docs/CLAIMS.md",
  ];

  // O12: the owner chose USD for a US-facing product. No surface may quote another
  // currency, and every surface that names an amount must use the dollar sign.
  for (const file of priced) {
    assert.doesNotMatch(read(file), /€|\bEUR\b|\beuro\b/i, `${file} still quotes a non-USD currency`);
  }

  const pricing = read("site/pricing.html");
  for (const amount of ["$9", "$29", "$89", "$290"]) {
    assert.ok(pricing.includes(amount), `the pricing page lost ${amount}`);
  }
  assert.match(pricing, /US dollars \(USD\)/, "the pricing page must state its currency");
  // A dollar sign is not enough: every quoted amount must be one of the four
  // owner-set prices (plus $0 for the free tier).
  const allowed = new Set([0, 9, 29, 89, 290]);
  for (const file of priced) {
    for (const match of read(file).matchAll(/\$(\d[\d,]*)/g)) {
      const amount = Number(match[1].replace(/,/g, ""));
      assert.ok(allowed.has(amount), `${file} quotes an unplanned price ${match[0]}`);
    }
  }

  for (const file of [
    "README.md",
    "site/pricing.html",
    "site/docs.html",
    "site/studio.html",
    "site/legal/terms.html",
    "legal/COMMERCIAL_EULA.md",
    "docs/COMMERCIAL_LICENSING.md",
  ]) {
    assert.match(read(file), /\$\d/, `${file} states a price without a dollar sign`);
  }
});

test("the forensic tier has a written insurance position", () => {
  const doc = read("docs/COMMERCIAL_LICENSING.md");
  assert.match(doc, /Liability and Insurance Position/);
  assert.match(doc, /professional\s+indemnity/i);
  assert.match(doc, /does not provide an expert opinion/i);
});
