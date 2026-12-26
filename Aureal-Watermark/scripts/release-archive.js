// scripts/release-archive.js — the single source of truth for the archive customers
// download.
//
// The site serves downloads/<name>.zip straight from the repository (Cloudflare Pages
// publishes the repo root), and the GitHub release publishes the same file. Both used
// to be produced independently — the site copy committed by hand, the release copy
// rebuilt in CI — so the same version name shipped two different builds with two
// checksums. This script owns the archive: `npm run archive:build` writes it together
// with its .sha256, and `npm run archive:check` (CI + release) verifies the committed
// bytes still match the sources, so the archive can never quietly go stale.
//
// Zero dependencies: the ZIP writer/reader here is deliberately small so the build
// works on any runner without installing anything.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateRawSync, inflateRawSync } from "node:zlib";

const ROOT = dirname(dirname(fileURLToPath(import.meta.url)));
const require = createRequire(import.meta.url);
const { version } = require(join(ROOT, "package.json"));

const NAME = `aureal-watermark-v${version}-universal.zip`;
const OUT_ZIP = join("downloads", NAME);
const OUT_SUM = `${OUT_ZIP}.sha256`;
const CHECK = process.argv.includes("--check");

// What a customer gets. Directories are expanded recursively in sorted order, and
// files are added in the listed order, so a rebuild of unchanged sources is
// byte-identical. Keep this list and START-HERE.md in step with what the pricing page
// promises: the CLI, the offline Studio, the documentation and the licence texts.
const MANIFEST = [
  { from: "dist/aureal-watermark.cjs", to: "aureal-watermark.cjs" },
  { from: "downloads/START-HERE.md", to: "START-HERE.md" },
  { from: "package.json" },
  { from: "README.md" },
  { from: "LICENSE.md" },
  { from: "SECURITY.md" },
  { from: "_redirects" },
  { dir: "src" },
  { dir: "site" },
  { dir: "assets" },
  { dir: "docs" },
  { dir: "legal" },
  { from: "scripts/audit_leak.js" },
  { from: "scripts/batch_distribute.js" },
];

const abs = (p) => join(ROOT, p);
const toPosix = (p) => p.split("\\").join("/");

// The archive must be the same file on every machine, but a Windows checkout has
// CRLF where Linux has LF. Store text with LF and leave binary bytes alone.
const TEXT_EXT = new Set([".md", ".js", ".cjs", ".mjs", ".json", ".html", ".css", ".svg", ".txt", ".xml", ".yml", ".yaml", ".toml"]);

function canonical(path, data) {
  const base = path.split("/").pop();
  const dot = base.lastIndexOf(".");
  const ext = dot > 0 ? base.slice(dot).toLowerCase() : "";
  // No extension (e.g. _redirects) counts as text; a NUL byte means binary anyway.
  if (ext && !TEXT_EXT.has(ext)) return data;
  if (data.includes(0)) return data;
  const text = data.toString("utf8");
  return text.includes("\r\n") ? Buffer.from(text.replace(/\r\n/g, "\n"), "utf8") : data;
}

function walk(dir) {
  const out = [];
  for (const entry of readdirSync(abs(dir), { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const rel = `${dir}/${entry.name}`;
    if (entry.isDirectory()) out.push(...walk(rel));
    else if (entry.isFile()) out.push(rel);
  }
  return out;
}

/** [{ name, path, data }] — `name` is the archive entry, `path` the source file. */
function collect() {
  const entries = [];
  for (const item of MANIFEST) {
    const sources = item.dir ? walk(item.dir) : [item.from];
    for (const source of sources) {
      if (!existsSync(abs(source))) {
        throw new Error(
          `${source} is missing. Run \`npm run bundle\` and copy dist/cli.cjs to dist/aureal-watermark.cjs before building the archive.`
        );
      }
      // Directory entries keep their repository-relative path; single files can be
      // renamed (the built bundle is dist/aureal-watermark.cjs inside, plain
      // aureal-watermark.cjs for the customer).
      const name = item.dir ? toPosix(source) : item.to || item.from;
      entries.push({ name, path: source, data: canonical(source, readFileSync(abs(source))) });
    }
  }
  return entries;
}

// --- minimal ZIP -------------------------------------------------------------

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[i] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let crc = 0xffffffff;
  for (const byte of buf) crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}

// A fixed DOS timestamp (1980-01-01 00:00) keeps rebuilds reproducible; a real one
// would make every build of the same sources hash differently.
const DOS_TIME = 0;
const DOS_DATE = 0x0021;

function writeZip(entries) {
  const local = [];
  const central = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const nameBuf = Buffer.from(name, "utf8");
    const deflated = deflateRawSync(data, { level: 9 });
    const body = deflated.length < data.length ? deflated : data;
    const method = deflated.length < data.length ? 8 : 0;
    const crc = crc32(data);

    const header = Buffer.alloc(30);
    header.writeUInt32LE(0x04034b50, 0);
    header.writeUInt16LE(20, 4);
    header.writeUInt16LE(0x0800, 6); // UTF-8 names
    header.writeUInt16LE(method, 8);
    header.writeUInt16LE(DOS_TIME, 10);
    header.writeUInt16LE(DOS_DATE, 12);
    header.writeUInt32LE(crc, 14);
    header.writeUInt32LE(body.length, 18);
    header.writeUInt32LE(data.length, 22);
    header.writeUInt16LE(nameBuf.length, 26);
    local.push(header, nameBuf, body);

    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(20, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt16LE(0x0800, 8);
    cd.writeUInt16LE(method, 10);
    cd.writeUInt16LE(DOS_TIME, 12);
    cd.writeUInt16LE(DOS_DATE, 14);
    cd.writeUInt32LE(crc, 16);
    cd.writeUInt32LE(body.length, 20);
    cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(nameBuf.length, 28);
    cd.writeUInt32LE((0o100644 * 0x10000) >>> 0, 38); // regular file, 0644
    cd.writeUInt32LE(offset, 42);
    central.push(cd, nameBuf);

    offset += header.length + nameBuf.length + body.length;
  }

  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...local, directory, end]);
}

/** [{ name, data }] read back through the central directory. */
function readZip(buf) {
  const eocd = buf.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
  if (eocd < 0) throw new Error("archive has no end-of-central-directory record");
  const count = buf.readUInt16LE(eocd + 10);
  let cursor = buf.readUInt32LE(eocd + 16);
  const entries = [];
  for (let i = 0; i < count; i++) {
    if (buf.readUInt32LE(cursor) !== 0x02014b50) throw new Error("corrupt central directory");
    const method = buf.readUInt16LE(cursor + 10);
    const compSize = buf.readUInt32LE(cursor + 20);
    const nameLen = buf.readUInt16LE(cursor + 28);
    const extraLen = buf.readUInt16LE(cursor + 30);
    const commentLen = buf.readUInt16LE(cursor + 32);
    const localOffset = buf.readUInt32LE(cursor + 42);
    const name = buf.toString("utf8", cursor + 46, cursor + 46 + nameLen);

    const nameLenLocal = buf.readUInt16LE(localOffset + 26);
    const extraLenLocal = buf.readUInt16LE(localOffset + 28);
    const start = localOffset + 30 + nameLenLocal + extraLenLocal;
    const body = buf.subarray(start, start + compSize);
    entries.push({ name, data: method === 8 ? inflateRawSync(body) : Buffer.from(body) });
    cursor += 46 + nameLen + extraLen + commentLen;
  }
  return entries;
}

// --- build / check -----------------------------------------------------------

function checksum(buf) {
  return createHash("sha256").update(buf).digest("hex");
}

function build() {
  const entries = collect();
  const zip = writeZip(entries);
  const hash = checksum(zip);
  mkdirSync(abs("downloads"), { recursive: true });
  writeFileSync(abs(OUT_ZIP), zip);
  writeFileSync(abs(OUT_SUM), `${hash} *${NAME}\n`);
  console.log(`Wrote ${OUT_ZIP} (${entries.length} files, ${zip.length} bytes)`);
  console.log(`Wrote ${OUT_SUM} (${hash})`);
}

function check() {
  const problems = [];
  const zipPath = abs(OUT_ZIP);
  const sumPath = abs(OUT_SUM);

  if (!existsSync(zipPath)) {
    console.error(`FAIL: ${OUT_ZIP} is missing. Run \`npm run archive:build\` and commit it.`);
    process.exit(1);
  }
  if (!existsSync(sumPath)) {
    console.error(`FAIL: ${OUT_SUM} is missing. Run \`npm run archive:build\` and commit it.`);
    process.exit(1);
  }

  const zip = readFileSync(zipPath);
  const hash = checksum(zip);

  // The published checksum must describe the published archive.
  const sum = readFileSync(sumPath, "utf8").trim();
  const expectedSum = `${hash} *${NAME}`;
  if (sum !== expectedSum) {
    problems.push(`downloads/${NAME}.sha256 does not match the archive\n    expected: ${expectedSum}\n    found:    ${sum}`);
  }

  // Every entry must still be the bytes of its source, and nothing may be extra.
  const expected = collect();
  const expectedBy = new Map(expected.map((e) => [e.name, e]));
  const actual = readZip(zip);
  const actualBy = new Map(actual.map((e) => [e.name, e]));

  for (const [name, want] of expectedBy) {
    const got = actualBy.get(name);
    if (!got) {
      problems.push(`${name} is in ${want.path} but missing from the archive`);
    } else if (checksum(got.data) !== checksum(want.data)) {
      problems.push(`${name} in the archive differs from ${want.path}`);
    }
  }
  for (const name of actualBy.keys()) {
    if (!expectedBy.has(name)) problems.push(`${name} is in the archive but no longer in the sources`);
    else continue;
  }
  const order = actual.map((e) => e.name);
  if (order.length !== expectedBy.size || order.some((name, i) => name !== expected[i].name)) {
    problems.push("archive entries are not in manifest order");
  }

  if (existsSync(abs("dist/cli.cjs"))) {
    const bundled = readFileSync(abs("dist/cli.cjs"));
    if (!bundled.equals(readFileSync(abs("dist/aureal-watermark.cjs")))) {
      problems.push("dist/aureal-watermark.cjs is not a copy of a fresh dist/cli.cjs; re-copy it before checking");
    }
  }

  if (problems.length) {
    console.error(`FAIL: the committed archive in downloads/ is stale (${problems.length} problem(s)):`);
    for (const problem of problems) console.error(`  - ${problem}`);
    console.error(`Run \`npm run archive:build\` and commit downloads/${NAME} and its .sha256.`);
    process.exit(1);
  }

  console.log(`OK: ${OUT_ZIP} matches the sources, and ${OUT_SUM} matches the archive (${hash}).`);
}

try {
  if (CHECK) check();
  else build();
} catch (err) {
  console.error(`release-archive failed: ${err.message || err}`);
  process.exitCode = 1;
}
