/**
 * Builds the engine the desktop app runs.
 *
 *   node scripts/build-desktop-sidecar.mjs [--sea] [--require-binary]
 *
 * The shell cannot execute JavaScript, and the alternative -- reimplementing the
 * rules in Rust -- is the drift this project has already been bitten by. So the
 * tested single-file build (dist/bauvisier.cjs, proven byte-identical to the
 * source CLI by scripts/smoke-bundle.mjs) is what ships.
 *
 * Two shapes matter:
 *   - `bauvisier.cjs`, staged as a Tauri resource. Running it needs Node on the
 *     machine, which is fine for development and for the published CLI, but not
 *     for an installer: a normal architect's Windows PC has no Node.
 *   - `bauvisier-sidecar[.exe]`, a Node single-executable (SEA). This is what
 *     makes the installer self-contained; lib.rs prefers it, and only falls
 *     back to `bauvisier.cjs` through Node when it is absent.
 *
 * `--require-binary` (used by .github/workflows/release.yml) turns a failed SEA
 * step into a build failure. Without it the script reports the failure and the
 * app still works in development through Node. Shipping an installer that
 * quietly still needs Node is the bug this flag exists to prevent.
 */
import {
  readFileSync,
  writeFileSync,
  copyFileSync,
  chmodSync,
  existsSync,
  mkdirSync,
  statSync,
} from "node:fs";
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";

const BUNDLE = "dist/bauvisier.cjs";
const STAGE = "desktop/src-tauri/resources";
const WANT_SEA = process.argv.includes("--sea");
const REQUIRE_BINARY = process.argv.includes("--require-binary");
const SIDE_NAME = process.platform === "win32" ? "bauvisier-sidecar.exe" : "bauvisier-sidecar";

function fail(msg) {
  console.error(`FAILED: ${msg}`);
  process.exit(1);
}

/* Always rebuild, so the sidecar cannot silently lag the sources. */
execFileSync(process.execPath, ["scripts/bundle.js"], { stdio: ["ignore", "ignore", "inherit"] });

if (!existsSync(BUNDLE)) fail(`${BUNDLE} was not produced`);

const size = statSync(BUNDLE).size;
if (size < 50 * 1024) fail(`${BUNDLE} is only ${size} bytes; the bundle looks wrong`);

/* The engine must answer before it is shipped. */
const handshake = execFileSync(process.execPath, [BUNDLE, "--rpc"], {
  input: '{"id":1,"method":"ping"}\n',
  encoding: "utf8",
  timeout: 30000,
});

const lines = handshake.trim().split("\n").map((line) => JSON.parse(line));
const ready = lines.find((l) => l.event === "ready");
const pong = lines.find((l) => l.id === 1);

if (!ready) fail("the engine did not announce itself");
if (!pong || pong.ok !== true) fail("the engine did not answer ping");

console.log(`engine build verified`);
console.log(`  product : ${ready.result.product} ${ready.result.version}`);
console.log(`  modules : ${ready.result.counts.total}`);

/* Stage the resource the shell falls back to. */
mkdirSync(STAGE, { recursive: true });
const staged = join(STAGE, "bauvisier.cjs");
copyFileSync(BUNDLE, staged);
console.log(`  staged  : ${staged} (${(statSync(staged).size / 1024).toFixed(0)} KiB)`);

/* --------------------------------------------------------------------------
 * Optional single-executable, for a self-contained installer.
 *
 * Node SEA injects the blob into a copy of the node binary, so one binary per
 * platform/architecture is produced and it is that architecture's Node. The
 * macOS universal build therefore needs both architectures: the host binary is
 * built from the running Node, the other one from the matching official Node
 * tarball, and `lipo` joins them.
 * ------------------------------------------------------------------------ */

const SEA_FUSE = "NODE_SEA_FUSE_fce680ab2cc467b6e072b8b5df1996b2";

function run(program, args, options = {}) {
  return execFileSync(program, args, { stdio: "inherit", ...options });
}

function seaBlob() {
  const config = join(STAGE, "sea-config.json");
  const blob = join(STAGE, "sea-prep.blob");
  writeFileSync(
    config,
    JSON.stringify({ main: BUNDLE, output: blob, disableExperimentalSEAWarning: true }),
    "utf8"
  );
  run(process.execPath, ["--experimental-sea-config", config]);
  return blob;
}

function inject(nodeBinary, target, blob) {
  if (process.platform === "darwin") {
    /* postject refuses (or corrupts) a signed Mach-O; the ad-hoc signature is
       removed, the blob injected, and the binary signed again. */
    try {
      run("codesign", ["--remove-signature", target], { stdio: "ignore" });
    } catch {
      /* unsigned already */
    }
    run("npx", ["--yes", "postject", target, "NODE_SEA_BLOB", blob, "--sentinel-fuse", SEA_FUSE, "--macho-segment-name", "NODE_SEA"]);
    run("codesign", ["--sign", "-", target]);
  } else {
    run("npx", ["--yes", "postject", target, "NODE_SEA_BLOB", blob, "--sentinel-fuse", SEA_FUSE], {
      shell: process.platform === "win32",
    });
  }
}

function verify(binary, label) {
  /* execFileSync resolves through PATH, and a relative path with separators is
     not a reliable program name on Windows - hand it an absolute one. */
  const out = execFileSync(resolve(binary), ["--help"], { encoding: "utf8", timeout: 60000 });
  const version = JSON.parse(readFileSync("package.json", "utf8")).version;
  if (!out.includes(`v${version}`)) fail(`${label} does not report v${version}`);
  return version;
}

function buildSea() {
  const blob = seaBlob();
  const target = join(STAGE, SIDE_NAME);
  copyFileSync(process.execPath, target);
  inject(process.execPath, target, blob);
  const version = verify(target, target);
  console.log(`  binary  : ${target} (verified, reports v${version})`);
  return target;
}

/** macOS universal: host slice plus the other architecture from official Node. */
function buildUniversalMac(blob) {
  const hostArch = process.arch;
  const otherArch = hostArch === "arm64" ? "x64" : "arm64";

  const hostSlice = join(STAGE, `bauvisier-sidecar-${hostArch}`);
  copyFileSync(process.execPath, hostSlice);
  inject(process.execPath, hostSlice, blob);

  const version = process.versions.node;
  const folder = `node-v${version}-darwin-${otherArch}`;
  const url = `https://nodejs.org/dist/v${version}/${folder}.tar.gz`;
  const work = join(tmpdir(), `bauvisier-sea-${otherArch}`);

  mkdirSync(work, { recursive: true });
  run("curl", ["-fsSL", "-o", join(work, "node.tar.gz"), url]);
  run("tar", ["-xzf", join(work, "node.tar.gz"), "-C", work]);

  const nodeBinary = join(work, folder, "bin", "node");
  if (!existsSync(nodeBinary)) fail(`the downloaded Node build has no ${nodeBinary}`);

  const otherSlice = join(STAGE, `bauvisier-sidecar-${otherArch}`);
  copyFileSync(nodeBinary, otherSlice);
  inject(nodeBinary, otherSlice, blob);

  const universal = join(STAGE, SIDE_NAME);
  run("lipo", ["-create", hostSlice, otherSlice, "-output", universal]);
  const reported = verify(universal, universal);
  console.log(`  binary  : ${universal} (universal ${hostArch}+${otherArch}, reports v${reported})`);

  for (const slice of [hostSlice, otherSlice]) {
    try {
      execFileSync("rm", ["-f", slice]);
    } catch {
      /* keep the artefacts rather than failing the build over cleanup */
    }
  }
}

if (WANT_SEA) {
  try {
    /* The blob is architecture-independent, so both macOS slices share it. */
    if (process.platform === "darwin") buildUniversalMac(seaBlob());
    else buildSea();
  } catch (error) {
    const message = String(error && error.message ? error.message : error).split("\n")[0];
    if (REQUIRE_BINARY) fail(`the self-contained sidecar could not be built: ${message}`);
    console.warn(`  binary  : skipped (${message})`);
    console.warn("            the app will use the staged bauvisier.cjs through Node instead");
  }
}

if (REQUIRE_BINARY && !existsSync(join(STAGE, SIDE_NAME))) {
  fail(`${join(STAGE, SIDE_NAME)} is missing; an installer built now would require Node`);
}

/* The native bundles ship their resources as-is, and an AppImage or a tarball
   copies file modes along: without the executable bit the shell can find the
   sidecar and still cannot start it. Windows has no mode bits to set. */
if (process.platform !== "win32" && existsSync(join(STAGE, SIDE_NAME))) {
  chmodSync(join(STAGE, SIDE_NAME), 0o755);
  console.log(`  mode    : ${SIDE_NAME} set to 0755`);
}

console.log(
  existsSync(join(STAGE, SIDE_NAME))
    ? "  self-contained: the installer ships its own engine binary"
    : "  note    : no engine binary staged; this build needs Node on the target machine"
);
