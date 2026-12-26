/**
 * Inlines assets/fonts/fonts.css into a page with URLs that resolve from that
 * page's own directory.
 *
 * The stylesheet itself stores `url("./plex-…woff2")`, which is correct only
 * for a file sitting next to the woff2 files. Inlining it verbatim into
 * index.html looked for /plex-…woff2, and into /pricing/ for
 * /pricing/plex-…woff2; neither exists, so the fonts never loaded anywhere.
 *
 * `depth` is how many directories the page is below the repository root:
 * 0 for index.html, 1 for pricing/, 2 for legal/impressum/.
 */
import { readFileSync } from "node:fs";

const CSS_PATH = "assets/fonts/fonts.css";

export function fontStyleFor(depth = 0) {
  const prefix = "../".repeat(depth);
  const css = readFileSync(CSS_PATH, "utf8")
    .split("\n")
    .filter((line) => !/^\s*(\/\*|\*)/.test(line))
    .join("\n")
    .replace(/url\("\.\/([^"]+\.woff2)"\)/g, `url("${prefix}assets/fonts/$1")`)
    .trim();

  return `/* Self-hosted IBM Plex; see assets/fonts/OFL.txt */\n${css}\n`;
}
