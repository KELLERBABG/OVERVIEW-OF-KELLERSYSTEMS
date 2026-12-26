/**
 * Reports package: one dispatch point for every lawyer-facing deliverable.
 * Branding (logo / letterhead / footer / colour) is validated here so the
 * PDF/A generator cannot silently receive a half-configured firm profile.
 */

import { generatePdfReport } from "../../../src/pdfreport.js";
import { generateHtmlReport } from "../../../src/htmlreport.js";
import { renderMarkdownReport } from "../../../src/report.js";
import { generateDocxRedline } from "../../../src/docxredline.js";
import { generateXlsxMatrix } from "../../../src/xlsxreport.js";
import { generateSarif } from "../../../src/sarif.js";

export const BRANDING_LIMITS = Object.freeze({
  firmName: 120,
  letterhead: 200,
  footer: 240,
  accent: 3,
});

const HEX = /^#[0-9a-f]{6}$/i;

export function validateBranding(input = {}) {
  const branding = {
    firmName: input.firmName || null,
    letterhead: input.letterhead || null,
    footer: input.footer || null,
    logoPath: input.logoPath || null,
    accentColor: input.accentColor || "#b8442c",
  };
  for (const [field, limit] of Object.entries(BRANDING_LIMITS)) {
    if (field === "accent") continue;
    if (branding[field] && String(branding[field]).length > limit) {
      throw new Error(`Branding-Feld ${field} überschreitet ${limit} Zeichen.`);
    }
  }
  if (!HEX.test(branding.accentColor)) {
    throw new Error("Branding.accentColor muss ein Hex-Wert wie #b8442c sein.");
  }
  if (branding.logoPath && !/\.(?:png|jpe?g)$/i.test(branding.logoPath)) {
    throw new Error("Branding.logoPath muss auf eine PNG- oder JPEG-Datei zeigen.");
  }
  return Object.freeze(branding);
}

export function renderReport(result, format, meta = {}) {
  const branding = meta.branding ? validateBranding(meta.branding) : null;
  const payload = { ...meta, branding };
  switch (format) {
    case "pdf":
      return { format, content: generatePdfReport(result, payload), binary: true };
    case "html":
      return { format, content: generateHtmlReport(result, payload), binary: false };
    case "markdown":
      return { format, content: renderMarkdownReport(result, payload), binary: false };
    case "sarif":
      return { format, content: generateSarif(result, payload), binary: false };
    case "xlsx":
      return { format, content: generateXlsxMatrix(result.documents || [result]), binary: true };
    case "docx-redline":
      throw new Error("DOCX-Redline benötigt das Originaldokument und wird über generateDocxRedline aufgerufen.");
    default:
      throw new Error(`Unbekanntes Report-Format: ${format}`);
  }
}

export {
  generatePdfReport,
  generateHtmlReport,
  renderMarkdownReport,
  generateDocxRedline,
  generateXlsxMatrix,
  generateSarif,
};
