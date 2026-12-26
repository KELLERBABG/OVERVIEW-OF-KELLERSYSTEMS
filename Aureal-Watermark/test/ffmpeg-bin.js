// test/ffmpeg-bin.js — one resolver for every ffmpeg-dependent test.
//
// FFMPEG_BIN is an exclusive override: when it is set, only that binary is considered, so a
// deliberately bad override suppresses resolution and exercises the skip path honestly. With no
// override, the optional ffmpeg-static package is preferred, then `ffmpeg` on PATH. A candidate
// counts only if it actually runs `-version` successfully, and a PATH hit is resolved to its full
// path: callers copy the binary (test/transcode-failing.test.js), which needs a real file, not a
// bare command name.

import { execFileSync } from "node:child_process";
import { statSync } from "node:fs";
import { createRequire } from "node:module";
import { delimiter, isAbsolute, join, resolve } from "node:path";

const require = createRequire(import.meta.url);

export const FFMPEG_SKIP_REASON =
  "no ffmpeg-capable binary resolved (FFMPEG_BIN, ffmpeg-static or PATH)";

const PROBE_TIMEOUT_MS = 10_000;

const PATH_EXTS =
  process.platform === "win32"
    ? (process.env.PATHEXT || ".EXE;.CMD;.BAT;.COM").split(";").filter(Boolean)
    : [""];

export function isFfmpegCapable(bin) {
  if (typeof bin !== "string" || bin.length === 0) return false;
  try {
    execFileSync(bin, ["-version"], {
      stdio: "ignore",
      timeout: PROBE_TIMEOUT_MS,
      windowsHide: true,
    });
    return true;
  } catch {
    return false;
  }
}

// Resolve a bare command name (e.g. `ffmpeg`) to the absolute file PATH would execute.
// Node has no `which`, and CI's runner directories can contain spaces, so scan PATH directly
// instead of shelling out to which/where.
function resolveOnPath(command) {
  if (isAbsolute(command)) {
    try {
      return statSync(command).isFile() ? command : null;
    } catch {
      return null;
    }
  }

  const exts = /\.[^./\\]+$/.test(command) ? [""] : ["", ...PATH_EXTS];
  for (const dir of (process.env.PATH || "").split(delimiter)) {
    if (!dir) continue;
    for (const ext of exts) {
      const candidate = join(dir, command + ext);
      try {
        if (statSync(candidate).isFile()) return resolve(candidate);
      } catch {}
    }
  }
  return null;
}

export function resolveFfmpeg() {
  const configured = process.env.FFMPEG_BIN;
  if (configured) return isFfmpegCapable(configured) ? configured : null;

  try {
    const bundled = require("ffmpeg-static");
    if (bundled && isFfmpegCapable(bundled)) return bundled;
  } catch {}

  const onPath = resolveOnPath("ffmpeg");
  return onPath && isFfmpegCapable(onPath) ? onPath : null;
}
