"use strict";

/**
 * Minimal TrueType reader for PDF embedding.
 *
 * Reads exactly what a PDF/A font descriptor and a Type0/CIDFontType2 need:
 * glyph count, advance widths, metrics, PostScript name and the Unicode cmap.
 * It does not rasterise, shape or subset; the full font program is embedded.
 */

import { readFileSync } from "node:fs";

function readTableDirectory(buf) {
  if (buf.length < 12) throw new Error("TTF: Datei zu kurz.");
  const version = buf.readUInt32BE(0);
  if (version !== 0x00010000 && version !== 0x74727565 && version !== 0x4f54544f) {
    throw new Error("TTF: unbekannte sfnt-Version.");
  }
  const numTables = buf.readUInt16BE(4);
  const tables = {};
  for (let i = 0; i < numTables; i++) {
    const off = 12 + i * 16;
    const tag = buf.toString("latin1", off, off + 4);
    tables[tag] = {
      offset: buf.readUInt32BE(off + 8),
      length: buf.readUInt32BE(off + 12),
    };
  }
  return tables;
}

function tableSlice(buf, tables, tag) {
  const entry = tables[tag];
  if (!entry) throw new Error(`TTF: Tabelle ${tag} fehlt.`);
  return buf.subarray(entry.offset, entry.offset + entry.length);
}

function parseCmap(buf, tables) {
  const cmap = tableSlice(buf, tables, "cmap");
  const numTables = cmap.readUInt16BE(2);
  let best = null;
  for (let i = 0; i < numTables; i++) {
    const off = 4 + i * 8;
    const platform = cmap.readUInt16BE(off);
    const encoding = cmap.readUInt16BE(off + 2);
    const subtable = cmap.readUInt32BE(off + 4);
    const format = cmap.readUInt16BE(subtable);
    if (![4, 12].includes(format)) continue;
    if (platform === 3 && (encoding === 1 || encoding === 10)) {
      best = { subtable, format };
      if (format === 12) break;
    } else if (!best && platform === 0) {
      best = { subtable, format };
    }
  }
  if (!best) throw new Error("TTF: kein Unicode-cmap (Format 4/12).");

  const map = new Map();
  if (best.format === 4) {
    const base = best.subtable;
    const segCountX2 = cmap.readUInt16BE(base + 6);
    const segCount = segCountX2 / 2;
    const endOff = base + 14;
    const startOff = endOff + segCount * 2 + 2;
    const deltaOff = startOff + segCount * 2;
    const rangeOff = deltaOff + segCount * 2;
    for (let s = 0; s < segCount; s++) {
      const end = cmap.readUInt16BE(endOff + s * 2);
      const start = cmap.readUInt16BE(startOff + s * 2);
      const delta = cmap.readInt16BE(deltaOff + s * 2);
      const rangeOffset = cmap.readUInt16BE(rangeOff + s * 2);
      if (start === 0xffff && end === 0xffff) continue;
      for (let c = start; c <= end && c !== 0xffff; c++) {
        let gid;
        if (rangeOffset === 0) {
          gid = (c + delta) & 0xffff;
        } else {
          const address = rangeOff + s * 2 + rangeOffset + (c - start) * 2;
          if (address + 2 > cmap.length) continue;
          gid = cmap.readUInt16BE(address);
          if (gid !== 0) gid = (gid + delta) & 0xffff;
        }
        if (gid !== 0 && !map.has(c)) map.set(c, gid);
      }
    }
  } else {
    const base = best.subtable;
    const nGroups = cmap.readUInt32BE(base + 12);
    for (let g = 0; g < nGroups; g++) {
      const off = base + 16 + g * 12;
      const start = cmap.readUInt32BE(off);
      const end = cmap.readUInt32BE(off + 4);
      const startGid = cmap.readUInt32BE(off + 8);
      const count = Math.min(end - start, 0x2ffff);
      for (let c = start; c <= start + count; c++) {
        const gid = startGid + (c - start);
        if (gid !== 0 && !map.has(c)) map.set(c, gid);
      }
    }
  }
  return map;
}

function parseName(buf, tables) {
  try {
    const name = tableSlice(buf, tables, "name");
    const count = name.readUInt16BE(2);
    const stringOffset = name.readUInt16BE(4);
    let postScript = null;
    let family = null;
    for (let i = 0; i < count; i++) {
      const off = 6 + i * 12;
      const platform = name.readUInt16BE(off);
      const nameId = name.readUInt16BE(off + 6);
      const length = name.readUInt16BE(off + 8);
      const offset = name.readUInt16BE(off + 10);
      if (![1, 6].includes(nameId)) continue;
      const raw = name.subarray(stringOffset + offset, stringOffset + offset + length);
      let value;
      if (platform === 0 || platform === 3) {
        const swapped = Buffer.from(raw);
        swapped.swap16();
        value = swapped.toString("utf16le").replace(/\u0000/g, "");
      } else {
        value = raw.toString("latin1");
      }
      if (!value) continue;
      if (nameId === 6 && !postScript) postScript = value;
      if (nameId === 1 && !family) family = value;
    }
    return { postScript: postScript || family, family };
  } catch {
    return { postScript: null, family: null };
  }
}

export function loadTrueType(fileOrBuffer) {
  const buf = Buffer.isBuffer(fileOrBuffer) ? fileOrBuffer : readFileSync(fileOrBuffer);
  const tables = readTableDirectory(buf);

  const head = tableSlice(buf, tables, "head");
  const unitsPerEm = head.readUInt16BE(18) || 1000;
  const bbox = [
    head.readInt16BE(36),
    head.readInt16BE(38),
    head.readInt16BE(40),
    head.readInt16BE(42),
  ];

  const hhea = tableSlice(buf, tables, "hhea");
  const ascent = hhea.readInt16BE(4);
  const descent = hhea.readInt16BE(6);
  const numberOfHMetrics = hhea.readUInt16BE(34);

  const maxp = tableSlice(buf, tables, "maxp");
  const numGlyphs = maxp.readUInt16BE(4);
  if (!numGlyphs) throw new Error("TTF: keine Glyphen.");

  const hmtx = tableSlice(buf, tables, "hmtx");
  const advances = new Uint16Array(numGlyphs);
  let lastAdvance = 0;
  for (let gid = 0; gid < numGlyphs; gid++) {
    if (gid < numberOfHMetrics) {
      lastAdvance = hmtx.readUInt16BE(gid * 4);
      advances[gid] = lastAdvance;
    } else {
      advances[gid] = lastAdvance;
    }
  }

  let weight = 400;
  let capHeight = Math.round((ascent * 1000) / unitsPerEm);
  try {
    const os2 = tableSlice(buf, tables, "OS/2");
    weight = os2.readUInt16BE(4) || 400;
    const version = os2.readUInt16BE(0);
    if (version >= 2 && os2.length >= 90) {
      const cap = os2.readInt16BE(88);
      if (cap > 0) capHeight = Math.round((cap * 1000) / unitsPerEm);
    }
  } catch {
    // OS/2 is optional in older fonts; the hhea ascent is a valid fallback.
  }

  const cmap = parseCmap(buf, tables);
  const names = parseName(buf, tables);
  const glyphToUnicode = new Map();
  for (const [codePoint, gid] of cmap) {
    if (!glyphToUnicode.has(gid)) glyphToUnicode.set(gid, codePoint);
  }

  const fallbackGlyph = cmap.get(0x20) || cmap.get(0x3f) || 1;

  return {
    buffer: buf,
    unitsPerEm,
    numGlyphs,
    advances,
    bbox,
    ascent: Math.round((ascent * 1000) / unitsPerEm),
    descent: Math.round((descent * 1000) / unitsPerEm),
    capHeight,
    weight,
    postScriptName: (names.postScript || "EmbeddedFont").replace(/[^\w-]/g, ""),
    hasGlyph(codePoint) {
      return cmap.has(codePoint);
    },
    glyphFor(codePoint) {
      return cmap.get(codePoint) || fallbackGlyph;
    },
    unicodeFor(gid) {
      return glyphToUnicode.get(gid) || 0;
    },
    widthFor(gid) {
      const advance = advances[gid] || advances[fallbackGlyph] || 500;
      return Math.round((advance * 1000) / unitsPerEm);
    },
    encode(text) {
      let hex = "";
      for (const ch of String(text)) {
        const gid = cmap.get(ch.codePointAt(0)) || fallbackGlyph;
        hex += gid.toString(16).padStart(4, "0");
      }
      return hex;
    },
  };
}
