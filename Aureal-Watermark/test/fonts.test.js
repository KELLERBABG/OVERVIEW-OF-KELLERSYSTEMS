// Every shipped page must load its fonts from this repository, and every font
// reference must resolve to a real WOFF2 file. This is the check that the
// self-hosting swap actually took effect — a page that still points at
// fonts.googleapis.com would pass a link check but leak the visitor's IP.
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");

function collectHtml(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    if (entry === "node_modules" || entry === ".git" || entry === "dist") continue;
    const p = join(dir, entry);
    const st = statSync(p);
    if (st.isDirectory()) collectHtml(p, out);
    else if (/\.html$/i.test(entry)) out.push(p);
  }
  return out;
}

// Pages that are actually shipped/opened: the root pages and everything under site/.
const pages = [
  ...["index.html", "404.html"].map((f) => join(ROOT, f)).filter(existsSync),
  ...collectHtml(join(ROOT, "site")),
];

function stylesheetHrefs(html) {
  const hrefs = [];
  for (const m of html.matchAll(/<link\b[^>]*>/gi)) {
    const tag = m[0];
    if (!/rel\s*=\s*["']stylesheet["']/i.test(tag)) continue;
    const href = tag.match(/href\s*=\s*["']([^"']+)["']/i);
    if (href) hrefs.push(href[1]);
  }
  return hrefs;
}

function resolveLocal(href, fromFile) {
  if (/^https?:\/\//i.test(href) || href.startsWith("//")) return null;
  if (href.startsWith("/")) return join(ROOT, href.replace(/^\/+/, ""));
  return resolve(dirname(fromFile), href);
}

test("no shipped page references a third-party font host", () => {
  const offenders = [];
  for (const page of pages) {
    const html = readFileSync(page, "utf8");
    if (/fonts\.googleapis\.com|fonts\.gstatic\.com|fonts\.bunny\.net|use\.typekit/i.test(html)) {
      offenders.push(relative(ROOT, page));
    }
  }
  assert.deepEqual(offenders, [], `pages still loading remote fonts: ${offenders.join(", ")}`);
});

test("every stylesheet a page loads exists in this repository", () => {
  const missing = [];
  for (const page of pages) {
    for (const href of stylesheetHrefs(readFileSync(page, "utf8"))) {
      const file = resolveLocal(href, page);
      if (file && !existsSync(file)) missing.push(`${relative(ROOT, page)} -> ${href}`);
    }
  }
  assert.deepEqual(missing, [], `unresolved stylesheets: ${missing.join(", ")}`);
});

test("every @font-face url resolves to a real WOFF2 file", () => {
  const seen = new Set();
  const problems = [];

  for (const page of pages) {
    for (const href of stylesheetHrefs(readFileSync(page, "utf8"))) {
      const cssPath = resolveLocal(href, page);
      if (!cssPath || !existsSync(cssPath)) continue;
      const css = readFileSync(cssPath, "utf8");
      const urls = [...css.matchAll(/url\(\s*["']?([^"')]+)["']?\s*\)/g)].map((m) => m[1]);
      for (const url of urls) {
        if (/^data:/i.test(url)) continue;
        const fontPath = resolveLocal(url, cssPath);
        const key = fontPath ?? url;
        if (seen.has(key)) continue;
        seen.add(key);
        if (!fontPath || !existsSync(fontPath)) {
          problems.push(`${relative(ROOT, cssPath)} -> ${url} (missing)`);
          continue;
        }
        const magic = readFileSync(fontPath).subarray(0, 4).toString("ascii");
        if (magic !== "wOF2") problems.push(`${relative(ROOT, fontPath)} is not a WOFF2 file (magic ${magic})`);
        if (!fontPath.startsWith(join(ROOT, "assets"))) {
          problems.push(`${relative(ROOT, fontPath)} is outside assets/`);
        }
      }
    }
  }

  assert.ok(seen.size > 0, "no @font-face URLs were found at all");
  assert.deepEqual(problems, [], problems.join("; "));
});

test("the self-hosted stylesheet declares both families and is used by every main page", () => {
  const cssPath = join(ROOT, "assets", "fonts", "fonts.css");
  assert.ok(existsSync(cssPath), "assets/fonts/fonts.css is missing");
  const css = readFileSync(cssPath, "utf8");
  assert.match(css, /font-family:\s*"Space Grotesk"/);
  assert.match(css, /font-family:\s*"JetBrains Mono"/);

  const mainPages = [join(ROOT, "index.html"), join(ROOT, "site", "index.html"), join(ROOT, "site", "docs.html"), join(ROOT, "site", "pricing.html")];
  for (const page of mainPages) {
    assert.match(
      readFileSync(page, "utf8"),
      /\/assets\/fonts\/fonts\.css/,
      `${relative(ROOT, page)} does not link the self-hosted stylesheet`
    );
  }
});
