// dither.js — TPDF dither for bit-depth reduction.
//
// Why: rounding float samples to 16-bit without dither produces quantisation
// distortion that is correlated with the programme material (it is a function of
// the signal, not noise). TPDF dither decorrelates it at the cost of ~3 dB of
// noise floor. That trade is standard mastering practice and is what this module
// implements, deterministically, so a re-run produces byte-identical output.
//
// Spec (asserted in test/dither.test.js):
//   * 2 LSB peak-to-peak triangular PDF (sum of two independent uniform values)
//   * RMS = 1/sqrt(6) LSB ≈ 0.4082 LSB
//       - 16-bit: 1.2459e-5 full scale = -98.09 dBFS
//       - 24-bit: 4.8657e-8 full scale = -146.26 dBFS
//   * total error after rounding + dither = 0.5 LSB RMS (1/√12 quantisation
//     plus 1/√6 dither)
//
// Dither is only meaningful when the target bit depth is LOWER than the source
// precision. writeWav() gates on that (`dither: "auto"` + `sourceBits`), so an
// already-quantised 16-bit file is never dithered a second time.

/** Peak-to-peak amplitude of the triangular PDF, in LSB. */
export const TPDF_PEAK_TO_PEAK_LSB = 2;

/** RMS of a 2 LSB peak-to-peak TPDF. */
export const TPDF_RMS_LSB = 1 / Math.sqrt(6);

/** One quantisation step in normalised float units for a given integer depth. */
export function lsbFor(bitDepth) {
  if (bitDepth === 16) return 1 / 32767;
  if (bitDepth === 24) return 1 / 8388607;
  if (bitDepth === 32) return 1 / 2147483647;
  throw new RangeError(`no integer LSB defined for ${bitDepth} bits`);
}

/** RMS of the dither noise, in dBFS, at a given depth. */
export function ditherRmsDbfs(bitDepth = 16) {
  return 20 * Math.log10(TPDF_RMS_LSB * lsbFor(bitDepth));
}

/** Deterministic PRNG (mulberry32) so dither is reproducible. */
export function mulberry32(seed = 0x9e3779b9) {
  let a = seed >>> 0;
  return function next() {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * Return a copy of `samples` with TPDF dither added, in normalised units.
 * An all-zero buffer is returned unchanged: digital silence stays digital
 * silence, and no dither is generated for a silent deliverable.
 *
 * @param {Float32Array|Float64Array|number[]} samples
 * @param {{bitDepth?: number, seed?: number}} [opts]
 * @returns {Float64Array}
 */
export function addTpdfDither(samples, opts = {}) {
  const bitDepth = opts.bitDepth ?? 16;
  const lsb = lsbFor(bitDepth);
  const out = new Float64Array(samples.length);
  let anySignal = false;
  for (let i = 0; i < samples.length; i++) {
    out[i] = samples[i];
    if (samples[i] !== 0) anySignal = true;
  }
  if (!anySignal) return out;

  const rand = mulberry32(opts.seed ?? 0x9e3779b9);
  for (let i = 0; i < out.length; i++) {
    // Two uniforms in [0,1) sum to a triangular distribution on [0,2);
    // shift to [-1,1) LSB so the PDF is symmetric around zero.
    out[i] += (rand() + rand() - 1) * lsb;
  }
  return out;
}
