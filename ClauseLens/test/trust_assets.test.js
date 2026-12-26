"use strict";

/**
 * Shipped-asset egress guard for the M6 trust pack.
 *
 * `trust/zero-egress-architektur.md` promises that the pages ClauseLens ships load
 * no third-party resource: fonts are self-hosted, there is no CDN, no tracker and
 * no QR service. That promise is only worth something if CI enforces it, so this
 * test walks every page `src/server.js` is allowed to serve and fails on any
 * resource-loading attribute that points at another origin.
 *
 * Navigational links (<a href>) and <link rel="canonical"> are allowed: they do
 * not fetch anything when the page is opened.
 */

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = path.resolve(fileURLToPath(new URL("..", import.meta.url)));

// Mirrors PUBLIC_FILES / PUBLIC_DIR_EXTENSIONS in src/server.js.
const ROOT_PAGES = [
  "index.html",
  "studio.html",
  "pricing.html",
  "docs.html",
  "trust.html",
  "impressum.html",
  "privacy.html",
  "terms.html",
];
const PAGE_DIRS = ["klauseln", "bgb", "branchen", "vertraege", "tools"];

// rel values that describe the page rather than fetch a resource.
const NON_FETCHING_RELS = new Set(["canonical", "alternate"]);

const EXTERNAL = /^\s*(?:https?:)?\/\//i;

function shippedPages() {
  const pages = ROOT_PAGES.map((name) => path.join(ROOT, name));
  for (const dir of PAGE_DIRS) {
    const abs = path.join(ROOT, dir);
    if (!existsSync(abs)) continue;
    for (const entry of readdirSync(abs)) {
      if (entry.toLowerCase().endsWith(".html")) pages.push(path.join(abs, entry));
    }
  }
  return pages.filter((p) => existsSync(p));
}

function stripHtmlComments(html) {
  return html.replace(/<!--[\s\S]*?-->/g, "");
}

function attr(tag, name) {
  const m = tag.match(new RegExp(`\\b${name}\\s*=\\s*("([^"]*)"|'([^']*)')`, "i"));
  return m ? (m[2] ?? m[3] ?? "") : null;
}

function tags(html, name) {
  return html.match(new RegExp(`<${name}\\b[^>]*>`, "gi")) || [];
}

test("shipped pages load no third-party resources", () => {
  const pages = shippedPages();
  assert.ok(pages.length > 50, `expected the shipped page set, found only ${pages.length}`);

  const violations = [];
  for (const page of pages) {
    const rel = path.relative(ROOT, page).split("\\").join("/");
    const html = stripHtmlComments(readFileSync(page, "utf8"));

    for (const tag of tags(html, "script")) {
      const src = attr(tag, "src");
      if (src && EXTERNAL.test(src)) violations.push(`${rel}: <script src="${src}">`);
    }

    for (const tag of tags(html, "link")) {
      const href = attr(tag, "href");
      const rels = String(attr(tag, "rel") || "")
        .toLowerCase()
        .split(/\s+/)
        .filter(Boolean);
      if (!href || !EXTERNAL.test(href)) continue;
      if (rels.some((r) => NON_FETCHING_RELS.has(r))) continue;
      violations.push(`${rel}: <link rel="${rels.join(" ")}" href="${href}">`);
    }

    // Media and embedding attributes that make the browser fetch something.
    for (const tagName of ["img", "iframe", "source", "video", "audio", "embed", "object"]) {
      for (const tag of tags(html, tagName)) {
        for (const attribute of ["src", "srcset", "data", "poster"]) {
          const value = attr(tag, attribute);
          if (value && EXTERNAL.test(value.split(",")[0])) {
            violations.push(`${rel}: <${tagName} ${attribute}="${value}">`);
          }
        }
      }
    }

    for (const tag of tags(html, "form")) {
      const action = attr(tag, "action");
      if (action && EXTERNAL.test(action)) violations.push(`${rel}: <form action="${action}">`);
    }

    // Inline CSS: url(...) and @import of another origin.
    if (/url\(\s*["']?\s*(?:https?:)?\/\//i.test(html)) {
      violations.push(`${rel}: CSS url() points to another origin`);
    }
    if (/@import\s+(?:url\(\s*)?["']?\s*(?:https?:)?\/\//i.test(html)) {
      violations.push(`${rel}: CSS @import from another origin`);
    }
  }

  assert.deepEqual(violations, [], `third-party resource loads found:\n${violations.join("\n")}`);
});

test("no page references a third-party font CDN", () => {
  const hits = [];
  for (const page of shippedPages()) {
    const rel = path.relative(ROOT, page).split("\\").join("/");
    const raw = readFileSync(page, "utf8");
    if (/fonts\.(googleapis|gstatic)\.com|use\.typekit|fontawesome\.com\/.*\.css/i.test(raw)) {
      hits.push(rel);
    }
  }
  assert.deepEqual(hits, [], `pages reference a third-party font CDN: ${hits.join(", ")}`);
});

test("webfonts are self-hosted and complete", () => {
  const cssPath = path.join(ROOT, "assets", "fonts.css");
  assert.ok(existsSync(cssPath), "assets/fonts.css is missing");

  const css = readFileSync(cssPath, "utf8");
  assert.equal(
    /https?:\/\//i.test(css),
    false,
    "assets/fonts.css must not reference a remote origin"
  );

  const faces = css.match(/@font-face\s*{[^}]*}/gi) || [];
  assert.ok(faces.length >= 3, `expected @font-face rules for all families, found ${faces.length}`);

  const referenced = new Set();
  for (const face of faces) {
    for (const match of face.matchAll(/url\(\s*["']?([^"')]+\.woff2?)/gi)) {
      referenced.add(match[1].replace(/^\.?\//, "").split("?")[0]);
    }
  }
  assert.ok(referenced.size > 0, "assets/fonts.css declares no local font file");

  const missing = [...referenced].filter(
    (file) => !existsSync(path.join(ROOT, "assets", "fonts", path.basename(file)))
  );
  assert.deepEqual(missing, [], `font files referenced but missing: ${missing.join(", ")}`);
});

test("analysis and report generation perform no network egress (runtime guard)", () => {
  // The attestation promises "zero egress". A static scan of pages cannot show
  // that: the engine could still open a socket at runtime. This test loads a
  // guard that makes net/dns/http/https/tls/fetch throw, then runs the real
  // analysis and every report writer in a child process. The sentinel proves the
  // child reached the end, the positive control proves the guard can trip.
  const guard = pathToFileURL(path.join(ROOT, "tools/no_egress_guard.mjs")).href;
  const script = [
    'import { analyzeContract } from "./src/analyze.js";',
    'import { generatePdfReport } from "./src/pdfreport.js";',
    'import { generateHtmlReport } from "./src/htmlreport.js";',
    'import { generateSarif } from "./src/sarif.js";',
    'import { compareTexts } from "./src/compare.js";',
    'import { readFileSync } from "node:fs";',
    'const dirty = readFileSync("test/fixtures/sample_agb.txt", "utf8");',
    'const clean = readFileSync("test/fixtures/clean_contract.txt", "utf8");',
    "const dirtyResult = analyzeContract(dirty);",
    "const cleanResult = analyzeContract(clean);",
    "const pdf = generatePdfReport(dirtyResult, { sourceName: \"sample_agb.txt\" });",
    "const html = generateHtmlReport(dirtyResult, { sourceName: \"sample_agb.txt\" });",
    "const sarif = JSON.parse(generateSarif(dirtyResult, { sourceName: \"sample_agb.txt\" }));",
    "const diff = compareTexts(dirty, clean);",
    "if (!pdf || pdf.length < 1000) throw new Error(\"pdf report too small\");",
    "if (!html || html.length < 1000) throw new Error(\"html report too small\");",
    "if (!sarif.version || !sarif.runs[0].results.length) throw new Error(\"sarif report missing\");",
    "if (!diff || !diff.delta || typeof diff.delta.deltaScore !== \"number\") throw new Error(\"compare produced no delta\");",
    "console.log(JSON.stringify({ findings: dirtyResult.findings.length, clean: cleanResult.findings.length, pdf: pdf.length, html: html.length }));",
    'console.log("EGRESS_GUARD_OK");',
  ].join("\n");

  const run = spawnSync(process.execPath, ["--import", guard, "--input-type=module", "-e", script], {
    cwd: ROOT,
    encoding: "utf8",
  });
  assert.equal(run.status, 0, `analysis hit the egress guard or failed:\n${run.stderr}`);
  assert.doesNotMatch(run.stderr, /EGRESS_GUARD_TRIPPED/);
  assert.match(run.stdout, /EGRESS_GUARD_OK/, "the guarded child must run to completion");
  const summary = JSON.parse(run.stdout.trim().split("\n")[0]);
  assert.ok(summary.findings > 0, "the dirty fixture must still produce findings under the guard");
  assert.equal(summary.clean, 0, "the clean fixture must stay at zero findings under the guard");

  // Positive control: without this the test would also pass if the guard failed
  // to load and no interception happened at all.
  const probe = spawnSync(
    process.execPath,
    ["--import", guard, "--input-type=module", "-e", 'await fetch("http://127.0.0.1:9/");'],
    { cwd: ROOT, encoding: "utf8" }
  );
  assert.notEqual(probe.status, 0, "the guard must trip when code attempts egress");
  assert.match(probe.stderr, /EGRESS_GUARD_TRIPPED: fetch/, "the guard must name the blocked primitive");

  // The promise-based DNS API is a separate object; UDP and HTTP/2 are separate
  // modules. All three need their own control, or a gap there stays invisible.
  const dnsProbe = spawnSync(
    process.execPath,
    [
      "--import",
      guard,
      "--input-type=module",
      "-e",
      'import dns from "node:dns/promises"; await dns.lookup("example.com");',
    ],
    { cwd: ROOT, encoding: "utf8" }
  );
  assert.notEqual(dnsProbe.status, 0, "async DNS must be blocked too");
  assert.match(dnsProbe.stderr, /EGRESS_GUARD_TRIPPED: dns\.promises\.lookup/);

  const namedDnsProbe = spawnSync(
    process.execPath,
    [
      "--import",
      guard,
      "--input-type=module",
      "-e",
      'import { lookup } from "node:dns/promises"; await lookup("example.com");',
    ],
    { cwd: ROOT, encoding: "utf8" }
  );
  assert.notEqual(namedDnsProbe.status, 0, "named ESM imports of async DNS must be blocked too");
  assert.match(namedDnsProbe.stderr, /EGRESS_GUARD_TRIPPED: dns\.promises\.lookup/);
});

test("Dockerfile ships every served page and its runtime dependencies", () => {
  // The image is the on-prem deliverable named in the trust pack. A missing page
  // is a 404 for the customer; a missing node_modules breaks PDF extraction and
  // with it the one workflow the image exists for.
  const dockerfile = readFileSync(path.join(ROOT, "Dockerfile"), "utf8");
  const server = readFileSync(path.join(ROOT, "src/server.js"), "utf8");
  const block = server.match(/const PUBLIC_FILES = new Set\(\[([\s\S]*?)\]\)/);
  assert.ok(block, "PUBLIC_FILES not found in src/server.js");
  const pages = [...block[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(pages.length >= 10, `expected the full page list, got ${pages.length}`);
  for (const page of pages) {
    assert.ok(dockerfile.includes(page), `Dockerfile does not copy ${page}`);
  }
  assert.match(dockerfile, /COPY package\.json package-lock\.json/, "package-lock.json must enter the image");
  assert.match(
    dockerfile,
    /npm ci --omit=dev --ignore-scripts/,
    "runtime dependencies (pdfjs-dist) must be installed in the image"
  );
  assert.doesNotMatch(
    dockerfile,
    /no external runtime dependencies/i,
    "the header must not claim dependency-free runtime while shipping pdfjs-dist"
  );
});

test("trust pack exists and names the external gates it cannot close", () => {
  const docs = [
    "trust/README.md",
    "trust/vertraulichkeitsvereinbarung-43e-brao-203-stgb.md",
    "trust/avv-art-28-dsgvo.md",
    "trust/zero-processing-attestation.md",
    "trust/toms-art-32-dsgvo.md",
    "trust/eu-ai-act-risikoklassifizierung.md",
    "trust/zero-egress-architektur.md",
    "trust/pentest-scope-owasp-asvs-l2.md",
    "trust/iso-27001-readiness.md",
  ];
  for (const doc of docs) {
    assert.ok(existsSync(path.join(ROOT, doc)), `${doc} is missing from the M6 trust pack`);
  }

  // The readiness audit must not claim a certification that does not exist.
  const iso = readFileSync(path.join(ROOT, "trust/iso-27001-readiness.md"), "utf8");
  assert.match(iso, /nicht zertifiziert/i);

  // The public Trust Center (MASTER_PLAN M6, § 10.2) must exist, must be
  // reachable as a served page, and must not imply a certificate or a testate.
  const centerPath = path.join(ROOT, "trust.html");
  assert.ok(existsSync(centerPath), "trust.html (Trust Center) is missing");
  const center = readFileSync(centerPath, "utf8");
  assert.match(center, /Keine Zertifizierung/i, "Trust Center must state that no certification exists");
  assert.match(center, /externer Penetrationstest/i, "Trust Center must name the outstanding pen test");
  assert.match(center, /info@kellersystems\.dev/, "Trust Center must name a procurement contact");
  const server = readFileSync(path.join(ROOT, "src/server.js"), "utf8");
  assert.match(server, /"trust\.html"/, "trust.html must be listed in PUBLIC_FILES or it is not served");
  const sitemap = readFileSync(path.join(ROOT, "sitemap.xml"), "utf8");
  assert.match(sitemap, /<loc>https:\/\/clause\.kellersystems\.dev\/trust\.html<\/loc>/, "trust.html must be in sitemap.xml");

  // MASTER_PLAN M6 § 10.2 asks the zero-egress attestation to ship a
  // Kubernetes NetworkPolicy. The manifest must actually deny egress — an
  // empty egress list is what makes the claim checkable in a cluster.
  const policyPath = path.join(ROOT, "trust/zero-egress.networkpolicy.yaml");
  assert.ok(existsSync(policyPath), "trust/zero-egress.networkpolicy.yaml is missing");
  const policy = readFileSync(policyPath, "utf8");
  assert.match(policy, /kind:\s*NetworkPolicy/);
  assert.match(policy, /policyTypes:\s*\n\s*-\s*Egress/);
  assert.match(policy, /^\s*egress:\s*\[\]\s*$/m, "NetworkPolicy must keep an empty (deny-all) egress list");
});
