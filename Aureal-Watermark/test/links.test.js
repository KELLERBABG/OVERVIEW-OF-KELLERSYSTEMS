// test/links.test.js — M0 exit criterion 3.
//
// "No link in the README or site points at a file or page that does not exist in this
// repository. External checkout URLs are owner-owned (O1)."
//
// So: internal href/src targets must resolve on disk, resolved the way the deployment
// resolves them (Cloudflare Pages serves the repository root, see _redirects), and
// http(s)/mailto targets are out of scope because their availability is not ours to assert.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    return entry.isDirectory() ? walk(path) : [path];
  });
}

/** Every shipped page, plus the README that ships beside them. */
function shippedPages() {
  const pages = ["README.md", "index.html"];
  for (const dir of ["site", "lexicon"]) {
    for (const file of walk(join(ROOT, dir))) {
      if (file.endsWith(".html")) pages.push(relative(ROOT, file).split("\\").join("/"));
    }
  }
  return pages;
}

/** Candidate on-disk paths for one reference, or null when the reference is external. */
function candidates(page, raw) {
  const path = raw.split("#")[0].split("?")[0];
  if (path === "" || path === "/") return [join(ROOT, "index.html")];
  if (/^(?:mailto:|tel:|https?:|data:|javascript:|\/\/)/i.test(path)) return null;

  const bases = [];
  if (path.startsWith("/")) {
    const clean = path.replace(/^\//, "");
    // The deployed root is the repository root, but the pages live under site/ and the
    // public routes are served from there through _redirects.
    bases.push(join(ROOT, clean));
    bases.push(join(ROOT, `${clean}.html`));
    bases.push(join(ROOT, clean, "index.html"));
    bases.push(join(ROOT, "site", clean));
    bases.push(join(ROOT, "site", `${clean}.html`));
    bases.push(join(ROOT, "site", clean, "index.html"));
  } else {
    const dir = dirname(join(ROOT, page));
    bases.push(resolve(dir, path));
    bases.push(resolve(dir, `${path}.html`));
    bases.push(resolve(dir, path, "index.html"));
  }
  return bases;
}

test("no shipped page or README links to a file that does not exist (M0 criterion 3)", () => {
  const broken = [];
  let checked = 0;

  for (const page of shippedPages()) {
    const file = join(ROOT, page);
    assert.ok(existsSync(file), `${page} is listed but missing`);
    const text = readFileSync(file, "utf8");
    const refs = page.endsWith(".md")
      ? [...text.matchAll(/\]\(([^)\s]+)\)/g)].map((match) => match[1])
      : [...text.matchAll(/(?:href|src)\s*=\s*"([^"]*)"/g)].map((match) => match[1]);

    for (const ref of refs) {
      const options = candidates(page, ref);
      if (!options) continue;
      checked++;
      if (!options.some((option) => existsSync(option))) broken.push(`${page} -> ${ref}`);
    }
  }

  // A larger number than this is expected; the floor keeps a broken regex from passing
  // the test by scanning nothing.
  assert.ok(checked > 400, `expected the scan to cover the shipped pages, checked ${checked}`);
  assert.equal(broken.length, 0, `broken internal links:\n${broken.join("\n")}`);
});
