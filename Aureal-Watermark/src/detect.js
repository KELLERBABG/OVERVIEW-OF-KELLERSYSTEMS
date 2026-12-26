import {
  deriveGeometry,
  buildTemplate,
  buildSyncPreamble,
  bandList,
} from "./signal.js";
import { packCodeword, unpackCodeword, isValidPayloadId } from "./payload.js";
import { FRAME_V2_BITS, LEGACY_V1_BITS, packFrameV2, unpackFrameV2, isAcceptedFrameV2 } from "./frame.js";
import { validateFmt } from "./embed.js";
import { resamplePcm } from "./resample.js";
import { makeDecision, normalSurvival, gumbelSurvival } from "./decision.js";

const DEFAULT_KEY = "aural-watermark-default-key";
const Z_FLOOR = 3.0;
const Z_FULL = 30.0;
// Verify mode keeps the documented 0.35 confidence line (z = 12.45).
const VERIFY_Z_THRESHOLD = Z_FLOOR + 0.35 * (Z_FULL - Z_FLOOR);
// Blind mode has no expected frame, so its z has no closed-form null: it is fitted
// from the 10,000-unit unmarked corpus recorded in docs/evidence/FALSE-ACCEPT.md
// (see DEV/MILESTONE-RUN.md M5). The gate is that fit's extreme quantile, not the
// 0.35 line, which was never calibrated against unmarked audio.
//
// The statistic itself is the same matched-filter z in both modes. The old defect was
// not the z — it is duration-invariant on unmarked audio (~8–10) and grows with
// repetition on marked audio — but that nobody had measured its null tail, so the
// 0.35 threshold (z = 12.45) accepted 3 of 44 real masters.
export const BLIND_NULL_MEAN = 9.743;
export const BLIND_NULL_SD = 3.947;
// Gumbel fit (location, scale) to the top 5% of the same null; the decision's p-value
// and alpha come from this fit, not from a Gaussian.
export const BLIND_NULL_MU = 14.072;
export const BLIND_NULL_BETA = 0.33;
// 1e-6, the stated budget: the fit gives 3.3e-7 at 19, zero of 10,000 observed
// exceed (max 16.27), and a 2.2 s marked tone sits at z ~82.
export const BLIND_Z_THRESHOLD = 19.0;

const RESYNC_FRACTIONS = [0, 1 / 16, 2 / 16, 4 / 16, -1 / 16, -2 / 16, -4 / 16];

function foldRepetitions(pcm, channels, frameLen, startOffset, totalSamples, isSide = false) {
  const folded = new Float64Array(frameLen);
  let count = 0;
  for (
    let base = startOffset;
    base + frameLen <= totalSamples;
    base += frameLen
  ) {
    let idx = base * channels;
    for (let n = 0; n < frameLen; n++) {
      if (isSide && channels >= 2) {
        folded[n] += pcm[idx] - pcm[idx + 1];
      } else {
        let acc = 0;
        for (let ch = 0; ch < channels; ch++) acc += pcm[idx + ch];
        folded[n] += acc;
      }
      idx += channels;
    }
    count++;
  }

  // Circular modulo frame folding for unaligned crops (when totalSamples >= frameLen but count is 0)
  if (count === 0 && totalSamples >= frameLen) {
    const hits = new Uint16Array(frameLen);
    for (let i = 0; i < totalSamples; i++) {
      const pos = ((i - startOffset) % frameLen + frameLen) % frameLen;
      const idx = i * channels;
      if (isSide && channels >= 2) {
        folded[pos] += pcm[idx] - pcm[idx + 1];
      } else {
        let acc = 0;
        for (let ch = 0; ch < channels; ch++) acc += pcm[idx + ch];
        folded[pos] += acc;
      }
      hits[pos]++;
    }
    let allCovered = true;
    for (let n = 0; n < frameLen; n++) {
      if (hits[n] === 0) {
        allCovered = false;
        break;
      }
      folded[n] /= hits[n];
    }
    if (allCovered) {
      count = 1;
    }
  }

  return { folded, reps: count };
}

function findPreambleOffsets(pcm, channels, sampleRate, geometry, key, band) {
  const { frameLen } = geometry;
  const { chirpI, chirpQ, syncLen, norm } = buildSyncPreamble({ key, sampleRate, geometry, band });
  const perChannel = Math.floor(pcm.length / channels);
  const searchLen = Math.min(frameLen, perChannel - syncLen);
  if (searchLen <= 0) return [];

  const mono = new Float32Array(searchLen + syncLen);
  const isSide = String(key).endsWith("|side");
  for (let i = 0; i < searchLen + syncLen; i++) {
    if (isSide && channels >= 2) {
      mono[i] = (pcm[i * channels] - pcm[i * channels + 1]) / 2;
    } else {
      let sum = 0;
      for (let ch = 0; ch < channels; ch++) sum += pcm[i * channels + ch];
      mono[i] = sum / channels;
    }
  }

  const stride = 8;
  let maxEnvSq = -Infinity;
  let coarseIdx = 0;

  for (let i = 0; i < searchLen; i += stride) {
    let dotI = 0, dotQ = 0;
    for (let k = 0; k < syncLen; k++) {
      const s = mono[i + k];
      dotI += s * chirpI[k];
      dotQ += s * chirpQ[k];
    }
    const envSq = dotI * dotI + dotQ * dotQ;
    if (envSq > maxEnvSq) {
      maxEnvSq = envSq;
      coarseIdx = i;
    }
  }

  let fineIdx = coarseIdx;
  let fineMaxEnvSq = maxEnvSq;
  const fineStart = Math.max(0, coarseIdx - stride * 2);
  const fineEnd = Math.min(searchLen - 1, coarseIdx + stride * 2);

  for (let i = fineStart; i <= fineEnd; i++) {
    let dotI = 0, dotQ = 0;
    for (let k = 0; k < syncLen; k++) {
      const s = mono[i + k];
      dotI += s * chirpI[k];
      dotQ += s * chirpQ[k];
    }
    const envSq = dotI * dotI + dotQ * dotQ;
    if (envSq > fineMaxEnvSq) {
      fineMaxEnvSq = envSq;
      fineIdx = i;
    }
  }

  const envNorm = Math.sqrt(fineMaxEnvSq) / norm;
  const isMid = band && band.lowHz < 14000;
  const minEnv = isMid ? 0.005 : 0.015;
  if (envNorm > minEnv) {
    const offsets = [];
    for (let delta = -2; delta <= 2; delta++) {
      const candidate = fineIdx + delta;
      if (candidate >= 0 && candidate < frameLen) {
        offsets.push({ shift: candidate, isSyncPreamble: true });
      }
    }
    return offsets;
  }
  return [];
}

function scoreHypothesis(pcm, fmt, { key, payloadId, sampleRate, band, bits, namespace, allowRepair }) {
  const { channels } = fmt;
  const perChannel = Math.floor(pcm.length / channels);
  const geometry = deriveGeometry(sampleRate, perChannel, {
    bits,
    minChipLen: bits === FRAME_V2_BITS ? 8 : 4,
  });
  const { slotLen, frameLen } = geometry;

  const candidates = [];
  const preambleOffsets = findPreambleOffsets(pcm, channels, sampleRate, geometry, key, band);
  for (const c of preambleOffsets) {
    candidates.push(c);
  }

  const maxShift = Math.floor(frameLen / 4);
  for (const f of RESYNC_FRACTIONS) {
    const shift = Math.round(f * frameLen);
    const clamped = Math.max(0, Math.min(maxShift, shift));
    if (!candidates.some((c) => c.shift === clamped)) candidates.push({ shift: clamped, isSyncPreamble: false });
  }

  // The stereo embedder puts the same frame in the mid (L+R) and side (L-R)
  // channels with independent host noise. Combining both estimates (equal-gain
  // diversity) is worth up to 3 dB and costs one extra correlation pass.
  const isSideOnly = String(key).endsWith("|side");
  const baseKeyStr = isSideOnly ? String(key).slice(0, -5) : String(key);
  const useSide = channels >= 2;

  let best = null;
  for (const { shift, isSyncPreamble } of candidates) {
    const main = foldRepetitions(pcm, channels, frameLen, shift, perChannel, false);
    if (main.reps < 1 || perChannel < frameLen) continue;
    const side = useSide ? foldRepetitions(pcm, channels, frameLen, shift, perChannel, true) : null;

    // A mono stream produced by an L-R / phase-inversion attack contains only the side
    // watermark. `isSideOnly` remains the right switch for it; the template must then be
    // the side template, because there is no separate side fold to correlate in mono.
    const mainTpl = buildTemplate({
      key: isSideOnly ? `${baseKeyStr}|side` : baseKeyStr,
      sampleRate,
      geometry,
      band,
    });
    const correlate = (folded, tpl) => {
      const out = new Float64Array(bits);
      for (let b = 0; b < bits; b++) {
        let dot = 0;
        const off = b * slotLen;
        for (let n = 0; n < slotLen; n++) dot += folded[off + n] * tpl.template[off + n];
        out[b] = dot / (main.reps * channels * tpl.slotNorms[b]);
      }
      return out;
    };

    const reps = main.reps;
    let soft;
    if (isSideOnly) {
      soft = useSide
        ? correlate(side.folded, buildTemplate({ key: baseKeyStr + "|side", sampleRate, geometry, band }))
        : correlate(main.folded, mainTpl);
    } else if (useSide) {
      const s = correlate(side.folded, buildTemplate({ key: baseKeyStr + "|side", sampleRate, geometry, band }));
      const m = correlate(main.folded, mainTpl);
      soft = new Float64Array(bits);
      for (let b = 0; b < bits; b++) soft[b] = (m[b] + s[b]) / 2;
    } else {
      soft = correlate(main.folded, mainTpl);
    }

    let hard = new Int8Array(bits);
    for (let b = 0; b < bits; b++) hard[b] = soft[b] >= 0 ? 1 : -1;

    let decoded;
    let correctedBits = [];

    if (bits === FRAME_V2_BITS) {
      // v2: the CRC is the gate. In blind mode no repair is attempted — brute-forcing
      // the CRC widens the accept set (docs/FRAME-V2.md §2.4, M5). In verify mode the
      // payload is already supplied, so a single-symbol CRC-guided repair is allowed and
      // reported in details.bitsCorrected: it can only confirm the ID being tested.
      let frame = unpackFrameV2(hard);
      if (!isAcceptedFrameV2(frame, baseKeyStr) && allowRepair) {
        const order = Array.from({ length: bits }, (_, i) => i).sort(
          (a, b) => Math.abs(soft[a]) - Math.abs(soft[b])
        );
        for (const i of order) {
          const trial = Int8Array.from(hard);
          trial[i] = -trial[i];
          const t = unpackFrameV2(trial);
          if (isAcceptedFrameV2(t, baseKeyStr)) {
            hard = trial;
            frame = t;
            correctedBits = [i];
            break;
          }
        }
      }
      decoded = {
        id: frame.id,
        version: 2,
        keyId: frame.keyId,
        namespace: frame.namespace,
        crcOk: isAcceptedFrameV2(frame, baseKeyStr),
      };
    } else {
      const absSorted = [...soft].map((v, i) => [Math.abs(v), i]).sort((a, b) => a[0] - b[0]);
      let legacy = unpackCodeword(hard);
      if (!legacy.crcOk && allowRepair) {
        // Step 1: 1-bit flip sweep over sorted soft candidates
        for (const [, i] of absSorted) {
          const trial = Int8Array.from(hard);
          trial[i] = -trial[i];
          const t = unpackCodeword(trial);
          if (t.crcOk) {
            hard = trial;
            legacy = t;
            correctedBits = [i];
            break;
          }
        }

        // Step 2: 2-bit permutation sweep on the 8 lowest-confidence symbols (28 trials)
        if (!legacy.crcOk) {
          const topCandidates = absSorted.slice(0, 8);
          outer2Bit: for (let p = 0; p < topCandidates.length; p++) {
            for (let q = p + 1; q < topCandidates.length; q++) {
              const i1 = topCandidates[p][1];
              const i2 = topCandidates[q][1];
              const trial = Int8Array.from(hard);
              trial[i1] = -trial[i1];
              trial[i2] = -trial[i2];
              const t = unpackCodeword(trial);
              if (t.crcOk) {
                hard = trial;
                legacy = t;
                correctedBits = [i1, i2];
                break outer2Bit;
              }
            }
          }
        }
      }
      decoded = { id: legacy.id, crcOk: legacy.crcOk, version: 1, keyId: null, namespace: 0 };
    }

    const refBits =
      payloadId !== undefined
        ? (bits === FRAME_V2_BITS
            ? packFrameV2({ payloadId, key: baseKeyStr, namespace })
            : packCodeword(payloadId))
        : hard;
    let mu = 0;
    let berCount = 0;
    for (let b = 0; b < bits; b++) {
      mu += soft[b] * refBits[b];
      if ((hard[b] > 0) !== (refBits[b] > 0)) berCount++;
    }
    mu /= bits;
    let varAcc = 0;
    let maxAbs = 0;
    for (let b = 0; b < bits; b++) {
      const a = soft[b] * refBits[b] - mu;
      varAcc += a * a;
      maxAbs = Math.max(maxAbs, Math.abs(soft[b]));
    }
    const sd = Math.sqrt(varAcc / bits);
    const denom = sd / Math.sqrt(bits) + 1e-3 * maxAbs + 1e-12;
    const z = mu / denom;

    // The statistic is the matched-filter z in both modes. Blind mode's z has no
    // closed-form null (host audio leaks into the correlations), so the gate is
    // calibrated from the measured null instead of assumed (docs/evidence/FALSE-ACCEPT.md).
    const score = z;
    const confidence = Math.min(1, Math.max(0, (z - Z_FLOOR) / (Z_FULL - Z_FLOOR)));
    const ebN0 = mu > 0 && sd > 0 ? (mu / sd) ** 2 : 1e-4;
    const ebN0Db = Number((10 * Math.log10(Math.max(1e-4, ebN0))).toFixed(2));
    const sqnrDb = Number((10 * Math.log10(Math.max(1e-4, ebN0 * reps))).toFixed(2));

    // Compare z, not the confidence display value: confidence is clamped at 1.0
    // (z >= 30), so two candidates at z = 35 and z = 80 would tie.
    const isWinner =
      !best ||
      (decoded.crcOk && !best.decoded.crcOk) ||
      (decoded.crcOk === best.decoded.crcOk && z > best.z);

    if (isWinner) {
      best = {
        soft,
        hard,
        decoded,
        correctedBits,
        mu,
        sd,
        z,
        score,
        confidence,
        ebN0Db,
        sqnrDb,
        ber: berCount / bits,
        reps,
        shiftUsed: shift,
        isSyncPreamble: isSyncPreamble || false,
      };
    }
  }
  return best;
}

/**
 * One pass over every key/band hypothesis at a fixed frame size.
 * Returns null when the audio cannot hold even one frame at this size.
 */
function attemptPass(pcm, validated, opts, bits, allowRepair) {
  const key = opts.key;
  const namespace = opts.namespace ?? 0;
  // The scorer fuses mid and side for stereo. A mono file can itself be the output of an
  // L-R / phase-inversion attack, in which case it carries only the side watermark; in
  // verify mode the expected payload lets us test that derived key as a second hypothesis.
  // The base hypothesis runs first, so a normal mono file still stops at the first key.
  const keysToTry = [key];
  if (
    validated.channels === 1 &&
    opts.payloadId !== undefined &&
    !String(key).endsWith("|side")
  ) {
    keysToTry.push(`${key}|side`);
  }
  // CRC-guided repair is a verify-mode tool only. Blind mode must not brute-force the
  // CRC: it widens the accept set to 1,177 of 65,536 per hypothesis (M5).
  const repair = allowRepair && opts.payloadId !== undefined;

  const bands = bandList(opts.band, validated.sampleRate);
  const blind = opts.payloadId === undefined;
  let winner = null;
  let winnerBand = null;

  for (const currentKey of keysToTry) {
    for (const band of bands) {
      const r = scoreHypothesis(pcm, validated, {
        key: currentKey,
        payloadId: opts.payloadId,
        sampleRate: validated.sampleRate,
        band,
        bits,
        namespace,
        allowRepair: repair,
      });
      if (r) {
        const isBandWinner =
          !winner ||
          (r.decoded.crcOk && !winner.decoded.crcOk) ||
          (r.decoded.crcOk === winner.decoded.crcOk && r.z > winner.z);
        if (isBandWinner) {
          winner = r;
          winnerBand = band;
        }
      }
    }
    const gate = blind ? BLIND_Z_THRESHOLD : VERIFY_Z_THRESHOLD;
    if (winner && winner.decoded.crcOk && winner.z >= gate) break;
  }

  if (!winner) return null;

  const idMatches = blind || winner.decoded.id === opts.payloadId;
  const score = winner.z;
  const threshold = blind ? BLIND_Z_THRESHOLD : VERIFY_Z_THRESHOLD;
  const blindTail = (x) => gumbelSurvival(x, BLIND_NULL_MU, BLIND_NULL_BETA);
  // ±1.96 is a 95% interval only on a unit-variance statistic. The blind z has a
  // measured null SD of 3.947, so its interval uses that scale.
  const ciHalfWidth = blind ? 1.96 * BLIND_NULL_SD : 1.96;
  const decision = makeDecision({
    mode: blind ? "blind" : "verify",
    statistic: "z",
    score,
    threshold,
    scoreCi95: [score - ciHalfWidth, score + ciHalfWidth],
    pValue: blind ? blindTail(score) : normalSurvival(score),
    alpha: blind ? blindTail(threshold) : normalSurvival(threshold),
    crcOk: winner.decoded.crcOk,
    idMatches,
    extra: { bits, bandsTried: bands.length, frameVersion: bits === FRAME_V2_BITS ? 2 : 1 },
  });

  return {
    winner,
    winnerBand,
    bandsTried: bands.length,
    detected: decision.accepted,
    decision,
    bits,
  };
}

function buildResult(attempt, validated, opts, pcmLength) {
  const { winner, winnerBand } = attempt;
  const frameVersion = attempt.bits === FRAME_V2_BITS ? 2 : 1;
  const legacy = frameVersion === 1;

  const blind = opts.payloadId === undefined;
  return {
    detected: attempt.decision.accepted,
    confidence: winner.confidence,
    // BER needs an expected codeword. In blind mode there is none, so the field is
    // null instead of the 0 that used to be printed as if it meant a perfect match.
    ber: blind ? null : winner.ber,
    ebN0Db: winner.ebN0Db,
    sqnrDb: winner.sqnrDb,
    recoveredPayloadId:
      winner.decoded.crcOk && (!blind || attempt.decision.accepted)
        ? winner.decoded.id
        : null,
    crcOk: winner.decoded.crcOk,
    reps: winner.reps,
    amplitude: winner.mu,
    frameVersion,
    legacy,
    decision: attempt.decision,
    details: {
      mode: blind ? "blind" : "verify",
      frameVersion,
      legacy,
      keyId: winner.decoded.keyId ?? null,
      namespace: winner.decoded.namespace ?? 0,
      z: winner.z,
      berBasis: blind ? "verify-only" : "expected-codeword",
      ebN0Db: winner.ebN0Db,
      sqnrDb: winner.sqnrDb,
      meanAlignedAmplitude: winner.mu,
      amplitudeSpread: winner.sd,
      bitsCorrected: winner.correctedBits && winner.correctedBits.length > 0 ? winner.correctedBits : null,
      singleBitCorrected: winner.correctedBits && winner.correctedBits.length === 1 ? winner.correctedBits[0] : null,
      band: attempt.bandsTried > 1 ? opts.band : winnerBand,
      bandUsed: winnerBand,
      bandsTried: attempt.bandsTried,
      resyncShiftSamples: winner.shiftUsed,
      syncMethod: winner.isSyncPreamble ? "preamble" : "fractional_grid",
      sampleRate: validated.sampleRate,
      channels: validated.channels,
      perChannelSamples: Math.floor(pcmLength / validated.channels),
      bits: attempt.bits,
      softSymbols: winner.soft ? Array.from(winner.soft) : null,
    },
  };
}

export function detectWatermark(pcm, fmt, opts = {}) {
  const validated = validateFmt(fmt, pcm.length);
  const key = typeof opts.key === "string" && opts.key.length ? opts.key : DEFAULT_KEY;
  if (opts.payloadId !== undefined && !isValidPayloadId(opts.payloadId)) {
    throw new TypeError(`bad payloadId ${opts.payloadId}`);
  }
  const namespace = Number.isInteger(opts.namespace) ? opts.namespace & 0xff : 0;
  const passOpts = { ...opts, key, namespace };

  let shortError = null;
  const run = (bits, allowRepair) => {
    try {
      return attemptPass(pcm, validated, passOpts, bits, allowRepair);
    } catch (err) {
      shortError = shortError ?? err;
      return null;
    }
  };

  // 1. v2 first. 2. Legacy v1 only if v2 did not produce a valid frame.
  const v2Attempt = run(FRAME_V2_BITS, true);
  let result = v2Attempt ? buildResult(v2Attempt, validated, passOpts, pcm.length) : null;

  if (!result || !result.detected) {
    const legacyAttempt = run(LEGACY_V1_BITS, true);
    if (legacyAttempt) {
      const legacyResult = buildResult(legacyAttempt, validated, passOpts, pcm.length);
      if (!result || legacyResult.detected || legacyResult.confidence > result.confidence) {
        result = legacyResult;
      }
    }
  }

  if (!result) {
    throw shortError ?? new RangeError("audio too short for watermarking at this sample rate");
  }

  // Resampling Invariance: If native detection fails, try canonical sample rates
  if (!result.detected && opts.resample !== false) {
    const candidateRates = [44100, 48000].filter((r) => r !== validated.sampleRate);
    for (const targetRate of candidateRates) {
      const perChannel = Math.floor(pcm.length / validated.channels);
      if (perChannel < validated.sampleRate * 0.9) continue;

      const resampledPcm = resamplePcm(pcm, validated.channels, validated.sampleRate, targetRate);
      const resampledFmt = { ...validated, sampleRate: targetRate };
      const subResult = detectWatermark(resampledPcm, resampledFmt, { ...opts, resample: false });
      if (subResult.detected) {
        subResult.resampled = true;
        subResult.originalSampleRate = validated.sampleRate;
        subResult.normalizedSampleRate = targetRate;
        subResult.details.resampled = true;
        subResult.details.originalSampleRate = validated.sampleRate;
        subResult.details.normalizedSampleRate = targetRate;
        return subResult;
      }
    }
  }

  // Speed / Pitch Drift Invariance: If native detection fails, try micro-drift rake sweep
  if (!result.detected && opts.drift !== false) {
    const driftFactors = [1.002, 0.998, 1.005, 0.995, 1.01, 0.99];
    for (const factor of driftFactors) {
      const outRate = Math.round(validated.sampleRate * factor);
      const resampledPcm = resamplePcm(pcm, validated.channels, validated.sampleRate, outRate);
      const subResult = detectWatermark(
        resampledPcm,
        validated,
        { ...opts, drift: false, resample: false }
      );
      if (subResult.detected) {
        subResult.driftFactor = factor;
        subResult.details.driftFactor = factor;
        return subResult;
      }
    }
  }

  return result;
}
