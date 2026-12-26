/**
 * Stages the public website into dist-site/.
 *
 *   node scripts/build-public.mjs
 *
 * Cloudflare Pages deployed the repository root, so /src/licensing.js,
 * /site.config.json, /ROADMAP.md and even the Rust shell source were served
 * publicly. Making the repository private did not change that. This script
 * copies an explicit allowlist and refuses to finish if anything that belongs to
 * the source tree ends up in the output.
 *
 * The Pages build output directory must point at dist-site/ (Settings -> Build
 * configuration -> Build output directory).
 */
import { cpSync, mkdirSync, rmSync, existsSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

const OUT = "dist-site";

/* Generated pages plus everything they reference at runtime. */
/* studio.html is the retired in-browser studio: the product ships as a desktop
   app, and the page still writes plan data into browser storage. Publishing it
   would keep a second, unmaintained entry point alive in the public docs. */
const FILES = [
  "index.html",
  "docs.html",
  "404.html",
  "robots.txt",
  "sitemap.xml",
  "llms.txt",
  "_redirects",
];
const DIRS = ["assets", "pricing", "downloads", "legal", "checkout"];

/* Extensions that must never reach the public host. */
const FORBIDDEN = /\.(js|mjs|cjs|json|md|rs|ts|tsx|map|toml|lock)$/i;

rmSync(OUT, { recursive: true, force: true });
mkdirSync(OUT, { recursive: true });

let files = 0;
let bytes = 0;

for (const file of FILES) {
  if (!existsSync(file)) {
    console.error(`FAILED: ${file} is missing - run the site build first`);
    process.exit(1);
  }
  cpSync(file, join(OUT, file));
  files += 1;
  bytes += statSync(file).size;
}

for (const dir of DIRS) {
  if (!existsSync(dir)) continue;
  cpSync(dir, join(OUT, dir), { recursive: true });
}

const walk = (dir) => {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) walk(path);
    else {
      files += 1;
      bytes += statSync(path).size;
      if (FORBIDDEN.test(entry.name)) {
        console.error(`FAILED: ${path} would be published; it belongs to the source tree`);
        process.exit(1);
      }
    }
  }
};
walk(OUT);

/* The generated pages are the only HTML that may be published; if a template or
   a fixture ever lands here, the allowlist above is wrong. */
console.log(`public site -> ${OUT}`);
console.log(`  files : ${files}`);
console.log(`  size  : ${(bytes / 1024 / 1024).toFixed(1)} MiB`);
console.log("  note  : point the Pages build output directory at dist-site/");
