// scripts/bundle.js — zero-dependency single-file bundler for Aureal Watermark Desktop & CLI

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";

mkdirSync("dist", { recursive: true });

// A release artifact must not depend on how the repository was checked out: a
// Windows clone has CRLF where Linux has LF, which made the same sources produce
// two different bundles (and so two different archive hashes). Read text as LF.
const readText = (path) => readFileSync(path, "utf8").replace(/\r\n/g, "\n");
const readTextBase64 = (path) => Buffer.from(readText(path), "utf8").toString("base64");

function stripImportsAndExports(code) {
  return code
    .replace(/^#!.*(\r?\n)+/gm, "")
    .replace(/export\s+{[^}]+}\s+from\s+["'][^"']+["'];?/g, "")
    .replace(/import\s+{[^}]+}\s+from\s+["'][^"']+["'];?/g, "")
    .replace(/import\s+[^;]+from\s+["'][^"']+["'];?/g, "")
    .replace(/export\s+{[^}]+};?/g, "")
    .replace(/export\s+const\s+/g, "const ")
    .replace(/export\s+(async\s+)?function\s+/g, "$1function ")
    .replace(/export\s+class\s+/g, "class ")
    .replace(/export\s+default\s+/g, "")
    .trim();
}

let signalCode = stripImportsAndExports(readText("src/signal.js"));
let payloadCode = stripImportsAndExports(readText("src/payload.js"));
let frameCode = stripImportsAndExports(readText("src/frame.js"));
let resampleCode = stripImportsAndExports(readText("src/resample.js"));
let decisionCode = stripImportsAndExports(readText("src/decision.js"));
let embedCode = stripImportsAndExports(readText("src/embed.js"));
let detectCode = stripImportsAndExports(readText("src/detect.js"));
let wavCode = stripImportsAndExports(readText("src/wav.js"));
let synthCode = stripImportsAndExports(readText("src/synth.js"));
let licenseCode = stripImportsAndExports(readText("src/license.js"));
let signingCode = stripImportsAndExports(readText("src/signing.js"));
let ledgerCode = stripImportsAndExports(readText("src/ledger.js"));
let tsaCode = stripImportsAndExports(readText("src/tsa.js"));
let reportCode = stripImportsAndExports(readText("src/report.js"));
let cliCode = stripImportsAndExports(readText("bin/auralwatermark.js"));

embedCode = embedCode.replace(/const DEFAULT_KEY = [^;]+;/g, "");
detectCode = detectCode.replace(/const DEFAULT_KEY = [^;]+;/g, "");

// signing.js imports `sign` and `verify` from node:crypto; the bundle scope keeps
// them under the cryptoSign/cryptoVerify names to avoid any collision.
signingCode = signingCode
  .replace(/\bsign\(null,/g, "cryptoSign(null,")
  .replace(/\bverify\(null,/g, "cryptoVerify(null,");

wavCode = wavCode.replace(/const\s+{\s*readFile\s*}\s*=\s*await import\("node:fs\/promises"\);/g, "const { readFile } = fsp;");
wavCode = wavCode.replace(/const\s+{\s*writeFile\s*}\s*=\s*await import\("node:fs\/promises"\);/g, "const { writeFile } = fsp;");

// Embed complete HTML inside getStudioHtml() and getPricingHtml()
const rawStudioHtml = JSON.stringify(readText("site/studio.html"));
const rawPricingHtml = JSON.stringify(readText("site/pricing.html"));
const rawIconIcoBase64 = JSON.stringify(readFileSync("assets/icon.ico").toString("base64"));
const rawIconPngBase64 = JSON.stringify(readFileSync("assets/icon.png").toString("base64"));
const rawIconSvgBase64 = JSON.stringify(readTextBase64("assets/icon.svg"));
const rawFaviconSvgBase64 = JSON.stringify(readTextBase64("assets/favicon.svg"));
const rawEngineBase64 = JSON.stringify(readTextBase64("assets/aureal-engine.js"));
const rawLameBase64 = JSON.stringify(readTextBase64("assets/lame.min.js"));

cliCode = cliCode.replace(
  /function getStudioHtml\(\)\s*{[\s\S]*?return `[\s\S]*?`;\s*}/,
  `function getStudioHtml() { return ${rawStudioHtml}; }`
);
cliCode = cliCode.replace(
  /function getPricingHtml\(\)\s*{[\s\S]*?return "";\s*}/,
  `function getPricingHtml() { return ${rawPricingHtml}; }`
);
cliCode = cliCode.replace(
  /function writeEmbeddedIcons\(targetDir\)\s*{[\s\S]*?^}/m,
  `function writeEmbeddedIcons(targetDir) {
  try {
    const icoBuf = Buffer.from(${rawIconIcoBase64}, "base64");
    const pngBuf = Buffer.from(${rawIconPngBase64}, "base64");
    const iconSvgBuf = Buffer.from(${rawIconSvgBase64}, "base64");
    const svgBuf = Buffer.from(${rawFaviconSvgBase64}, "base64");
    writeFileSync(join(targetDir, "favicon.ico"), icoBuf);
    writeFileSync(join(targetDir, "icon.png"), pngBuf);
    writeFileSync(join(targetDir, "favicon.svg"), svgBuf);
    writeFileSync(join(targetDir, "icon.svg"), iconSvgBuf);
    const assetsDir = join(targetDir, "assets");
    if (!existsSync(assetsDir)) fs.mkdirSync(assetsDir, { recursive: true });
    writeFileSync(join(assetsDir, "icon.ico"), icoBuf);
    writeFileSync(join(assetsDir, "favicon.ico"), icoBuf);
    writeFileSync(join(assetsDir, "icon.png"), pngBuf);
    writeFileSync(join(assetsDir, "apple-touch-icon.png"), pngBuf);
    writeFileSync(join(assetsDir, "icon.svg"), iconSvgBuf);
    writeFileSync(join(assetsDir, "favicon.svg"), svgBuf);
    writeFileSync(join(assetsDir, "logo.svg"), iconSvgBuf);
    // The offline Studio loads its DSP engine and MP3 encoder from ./assets/.
    writeFileSync(join(assetsDir, "aureal-engine.js"), Buffer.from(${rawEngineBase64}, "base64"));
    writeFileSync(join(assetsDir, "lame.min.js"), Buffer.from(${rawLameBase64}, "base64"));
  } catch {}
}`
);

const cjsBundle = `#!/usr/bin/env node
const fs = require("node:fs");
const fsp = require("node:fs/promises");
const process = require("node:process");
const os = require("node:os");
const { spawn, exec, execSync } = require("node:child_process");
const { createServer } = require("node:http");
const { join, dirname } = require("node:path");
const path = require("node:path");
const { createHash, createHmac, randomBytes, createPrivateKey, createPublicKey, generateKeyPairSync, sign: cryptoSign, verify: cryptoVerify } = require("node:crypto");

const { argv, exit, stdin, stdout } = process;
const { readFile, writeFile } = fsp;
const { existsSync, readFileSync, writeFileSync, mkdtempSync, mkdirSync, copyFileSync, chmodSync, appendFileSync } = fs;
const { tmpdir, homedir } = os;

const DEFAULT_KEY = "aural-watermark-default-key";
void homedir;

${signalCode}

${payloadCode}

${frameCode}

${resampleCode}

${decisionCode}

${embedCode}

${detectCode}

${wavCode}

${synthCode}

${licenseCode}

${signingCode}

${ledgerCode}

${tsaCode}

${reportCode}

${cliCode}
`;

writeFileSync("dist/cli.cjs", cjsBundle, "utf8");
console.log("Successfully generated dist/cli.cjs with embedded Desktop App Studio!");
