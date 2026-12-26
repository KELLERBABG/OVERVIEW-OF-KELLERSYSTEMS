"use strict";

import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const OCR_HELPER = fileURLToPath(new URL("./ocr_client.mjs", import.meta.url));

/**
 * Optional local OCR sidecar. The engine deliberately does not bundle
 * Tesseract/PaddleOCR: those are native services. An operator starts one
 * (for example a Tesseract 5 `deu+eng` container) and points
 * CLAUSELENS_OCR_URL at it. Without that variable scanned PDFs keep the
 * explicit "OCR required" diagnosis.
 */
export function ocrConfigured() {
  return Boolean(process.env.CLAUSELENS_OCR_URL);
}

export function ocrPdf(buf) {
  if (!ocrConfigured()) return null;
  const child = spawnSync(process.execPath, [OCR_HELPER, process.env.CLAUSELENS_OCR_URL], {
    input: buf,
    encoding: "utf8",
    maxBuffer: 128 * 1024 * 1024,
    timeout: 120_000,
    windowsHide: true,
    env: {
      ...process.env,
      // The helper only needs the URL; avoid passing unrelated secrets to a
      // child that talks to a local sidecar.
      CLAUSELENS_OCR_URL: process.env.CLAUSELENS_OCR_URL,
    },
  });
  if (child.error || child.status !== 0 || !child.stdout) return null;
  try {
    const parsed = JSON.parse(child.stdout);
    const text = typeof parsed === "string" ? parsed : parsed.text;
    return typeof text === "string" && text.trim() ? text.trim() : null;
  } catch {
    return null;
  }
}

/** Heuristic for legacy CMaps that decode to control/replacement gibberish. */
export function looksGarbled(text) {
  if (!text || text.length < 20) return false;
  let suspicious = 0;
  for (const ch of text) {
    const cp = ch.codePointAt(0);
    if (ch === "\uFFFD" || (cp < 0x20 && ch !== "\n" && ch !== "\r" && ch !== "\t")) suspicious++;
  }
  return suspicious / text.length > 0.02;
}
