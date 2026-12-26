// test/no-telemetry.test.js — the M1 capability claim behind site/legal/privacy.html:
// "the CLI, the executable and Studio perform no telemetry, phone-home checks or analytics
// calls; the only outbound request any of them can make is the optional Polar.sh licence
// validation".
//
// A privacy promise is a capability claim, so it gets a check rather than a paragraph. This
// scans every shipped browser surface and every shipped source file for a request that leaves
// the user's machine, and fails on any host except the licence endpoint.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");

/** The only outbound host the product may contact, and only for licence validation. */
const ALLOWED_HOSTS = new Set(["api.polar.sh"]);

const TRACKERS = [
  "googletagmanager",
  "google-analytics",
  "googleapis.com/css",
  "fonts.gstatic.com",
  "gtag(",
  "analytics.js",
  "plausible.io",
  "posthog",
  "mixpanel",
  "segment.io",
  "hotjar",
  "clarity.ms",
  "matomo",
  "umami",
];

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    return entry.isDirectory() ? walk(path) : [path];
  });
}

function shippedFiles() {
  const files = ["index.html", "404.html"];
  for (const dir of ["site", "lexicon", "assets", "src", "bin"]) {
    for (const file of walk(join(ROOT, dir))) {
      if (/\.(?:html|js|mjs|cjs)$/.test(file)) files.push(relative(ROOT, file).split("\\").join("/"));
    }
  }
  return files;
}

/** Every absolute URL the page or script would actually request. */
function requestUrls(text) {
  const urls = [];
  const push = (url) => {
    if (/^https?:\/\//i.test(url)) urls.push(url);
    if (/^wss?:\/\//i.test(url)) urls.push(url);
  };

  // Tags that fetch a resource. Anchors and canonical/alternate links are navigation, not
  // requests, so only loading rels and script/img/iframe/source srcs are inspected.
  for (const tag of text.matchAll(/<(script|link|img|iframe|source|video|audio)\b([^>]*)>/gi)) {
    const name = tag[1].toLowerCase();
    const attrs = tag[2];
    const src = /\bsrc\s*=\s*["']([^"']+)["']/i.exec(attrs);
    if (src) push(src[1]);
    const href = /\bhref\s*=\s*["']([^"']+)["']/i.exec(attrs);
    const rel = /\brel\s*=\s*["']([^"']+)["']/i.exec(attrs);
    if (name === "link" && href && rel && /(?:stylesheet|preload|prefetch|preconnect|dns-prefetch|modulepreload|icon)/i.test(rel[1])) {
      push(href[1]);
    }
  }

  // Calls that send data, including any `open()` of an XHR.
  for (const match of text.matchAll(/\bfetch\s*\(\s*["'`]([^"'`]+)["'`]/g)) push(match[1]);
  for (const match of text.matchAll(/\.open\s*\(\s*["'][A-Z]+["']\s*,\s*["']([^"']+)["']/g)) push(match[1]);
  for (const match of text.matchAll(/\bsendBeacon\s*\(\s*["']([^"']+)["']/g)) push(match[1]);
  for (const match of text.matchAll(/new\s+WebSocket\s*\(\s*["'`]([^"'`]+)["'`]/g)) push(match[1]);

  return urls;
}

test("no shipped surface sends a request to anything but the licence endpoint", () => {
  const files = shippedFiles();
  assert.ok(files.length >= 14, `expected the shipped surfaces, found ${files.length}`);

  const violations = [];
  for (const file of files) {
    const text = readFileSync(join(ROOT, file), "utf8");
    for (const url of requestUrls(text)) {
      let host = "";
      try {
        host = new URL(url.replace(/^wss:/, "https:")).hostname;
      } catch {
        continue;
      }
      if (!ALLOWED_HOSTS.has(host)) violations.push(`${file} → ${host}`);
    }
  }

  assert.deepEqual(violations, [], `outbound request(s) that are not licence validation:\n${violations.join("\n")}`);
});

test("no analytics or font-CDN provider is referenced anywhere shipped", () => {
  const hits = [];
  for (const file of shippedFiles()) {
    const text = readFileSync(join(ROOT, file), "utf8");
    for (const marker of TRACKERS) {
      if (text.includes(marker)) hits.push(`${file} → ${marker}`);
    }
  }
  assert.deepEqual(hits, [], `analytics/CDN marker(s) found:\n${hits.join("\n")}`);
});
