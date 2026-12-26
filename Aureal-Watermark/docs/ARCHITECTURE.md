# Aural Watermark — Architecture

**Version:** 0.2.8 · ESM · Node ≥ 18 · zero npm dependencies (browser-safe core)

## Module map

```
bin/auralwatermark.js          CLI: gen / embed / detect
src/
  signal.js     deterministic DSP primitives:
                  hashSeed (FNV-1a), makeRng (xorshift128),
                  makeSymbolStream(key,label) → ±1,
                  hannWindow(n) cached,
                  BAND_PRESETS {high, mid}, resolveBand, bandList,
                  deriveGeometry(sampleRate, perChannelSamples) → slot/chip/frame/reps,
                  buildTemplate({key,sampleRate,geometry,band}) → template+slotNorms
  payload.js    packCodeword/unpackCodeword: uint32 ID ↔ 48 BPSK symbols (v1, decode-only)
  frame.js      packFrameV2/unpackFrameV2: frame fields ↔ 80 BPSK symbols (v2, emitted)
                with CRC-16/CCITT-FALSE; isValidPayloadId (uint32)
  embed.js      embedWatermark(pcm, fmt, opts) → new Float32Array + watermarkMeta
                validateFmt (shared with detect)
  detect.js     detectWatermark(pcm, fmt, opts): fold → resync → matched filter
                → CRC decode (+1-bit, then 2-bit correction) → z-statistic confidence
  decision.js   verdict object: accepted = crcOk && idMatches && score >= threshold
  dither.js     seeded TPDF dither for bit-depth reduction
  ledger.js     signed, hash-chained embedding ledger
  signing.js    Ed25519 report and ledger signing/verification
  license.js    Polar.sh licence activation and offline validation
  resample.js   bandlimited windowed-sinc resampling
  tardos.js     standalone Tardos codebook/scoring (not in the embed pipeline)
  wav.js        parseWav/writeWav (buffers), readWavFile/writeWavFile (async fs)
  synth.js      synthesizeSpeechLike({seconds, sampleRate, channels})
  index.js      public API re-exports
  service/
    auth.js     bearer tokens + per-tenant route authorisation
    batch.js    resumable batch jobs with atomic JSON state
    cors.js     explicit Origin allow-list
    dsp-worker.js  one DSP worker thread
    log.js      structured JSON logs with secret redaction
    metrics.js  Prometheus counters, latency histogram and gauges
    pool.js     bounded DSP worker pool with 503 backpressure
  browser/
    aural-watermark-verify.js   verifyWav(arrayBuffer, expectedId, key, opts)
                                DataView RIFF parser, PCM 8/16/24/32-int + float32
docker/
  server.js     REST service over the core (auth, batch, metrics, pool)
site/
  studio.html / verifier.html  offline browser studio & verifier (pure client-side)
```

The `test/` directory holds the `node --test` suite: payload/CRC, WAV I/O, embed/detect round-trip and band handling, the forensic seal, the CLI contract, the REST service, the generated browser engine plus page adapters, and the batch-distribution/leak-audit scripts. It does not contain the historical benchmark fixtures, so the survival figures quoted in [TECHNICAL_SPECIFICATIONS.md](TECHNICAL_SPECIFICATIONS.md) were measured by running the documented commands manually against local synthetic fixtures.

## Embedding pipeline

```
opts {payloadId(uint32), key, strength=0.5, band="high"|"mid"|"dual"|{lowHz,highHz}}
  │
  ├─ validateFmt: sampleRate 8k..768k int, channels 1..8, length divisible
  ├─ bands = bandList(band)            dual → presets that fit, else the requested band
  ├─ amp = strength × MAX_AMPLITUDE(0.0085); multi-band ⇒ ×0.85 each, mid band ⇒ ×0.42
  │    (amp is a nominal per-band level, not a peak bound)
  ├─ geometry = deriveGeometry(rate, perChannel, { bits: 80, minChipLen: 8 }):
  │    frameSeconds 1.0 → slotLen ≈ rate/80 rounded to a chip multiple
  │    chipLen = max(8, ⌊slotLen/24⌋), frameLen = slotLen×80, reps = ⌊len/frameLen⌋ ≥ 1
  ├─ codeword = packFrameV2({ payloadId, key, namespace })   // 80 bits incl. CRC-16
  ├─ wmMid = synthesizeWatermarkFrame(key, ...)
  ├─ wmSide = channels >= 2 ? synthesizeWatermarkFrame(key + "|side", ...) : null
  ├─ Orthogonal Channel Mixing:
  │    channels >= 2:
  │      W_L = (wmMid + wmSide) / √2
  │      W_R = (wmMid - wmSide) / √2
  │    channels == 1:
  │      W_Mono = wmMid
  ▼
out = pcm ⊕ wm applied per-channel with psychoacoustic masking; no global limiter
      (the master is never rescaled; the caller is told how much exceeds the ceiling)
+ non-enumerable watermarkMeta {payloadId, key, strength, amplitude,
  energyScale, peakWatermark, peakOut, overCeilingSamples, band(s),
  frameVersion, frameBits, keyId, namespace, geometry}
```

### Orthogonal Mid/Side Channel Mixing Matrix
In stereo files (channels $\ge 2$), embedding identical in-phase watermarks on $L$ and $R$ creates a vulnerability to "vocal remover" processing ($L - R$ channel subtraction), which cancels $W_L - W_R = 0$.

Aureal eliminates this with an orthogonal unitary mixing matrix:
$$\begin{pmatrix} W_L \\ W_R \end{pmatrix} = \frac{1}{\sqrt{2}} \begin{pmatrix} 1 & 1 \\ 1 & -1 \end{pmatrix} \begin{pmatrix} W_{\text{mid}} \\ W_{\text{side}} \end{pmatrix}$$

* **Mono Downmix ($L + R$):** Yields $\sqrt{2} W_{\text{mid}}$ (+3 dB processing gain).
* **Vocal Remover ($L - R$):** Yields $\sqrt{2} W_{\text{side}}$ (+3 dB processing gain).
* **Single-Channel Extraction ($L$ or $R$ only):** Contains both components at $1/\sqrt{2}$ amplitude.
Both attack vectors and downmix modes are mathematically immune to cancellation.

For a mono result, verify-mode detection tries the base key and then the derived side key, so an
$L-R$ or phase-inverted file that contains only $W_{\text{side}}$ remains recoverable.

Carrier construction (`buildTemplate`): each slot's chips are Hann-windowed
sine bursts at the band centre, sign-flipped by the keyed PN symbol → energy
stays inside the configured band; embed and detect build bit-identical
templates from `(key, sampleRate, geometry, band)` alone.

## Detection pipeline

```
opts {key, payloadId?, band="high"|"mid"|"dual"|"auto"|{lowHz,highHz}}
  │
  ├─ keysToTry = [key, key + "|side"]     // tests both Mid and Side channels
  ├─ bands = bandList(band); "auto"/"dual" try both presets that fit
  │
  │ for each key in keysToTry:
  │   for each band:
  │     detect sync preamble chirps via fine IQ-correlation
  │     fold frames (sequential or circular modulo for short <2s crops)
  │     soft[b] = ⟨folded_b, template_b⟩ / (reps·channels·slotNorm_b)
  │     hard = sign(soft); decoded = unpackCodeword(hard)
  │     if !CRC && verify: 2-bit soft-decision sweep (28 candidates)
  │     refBits = expected codeword (verify) or own decision (blind)
  │     mu = mean(soft·refBits); z = mu/denom
  │     confidence = clamp((z−3)/27, 0, 1)
  │     keep best-confidence hypothesis
  │ winner = max over keys and bands
  ▼
verify: detected ⇔ crcOk ∧ idMatches ∧ confidence ≥ 0.35
blind:  detected ⇔ crcOk ∧ z ≥ BLIND_Z_THRESHOLD
        (the gate is the measured null quantile, not 0.35 — docs/evidence/FALSE-ACCEPT.md)

If undetected:
  1. Polyphase Resampling Sweep (44.1k ↔ 48k)
  2. Speed / Pitch Drift Rake Sweep: normalizes micro-drift factors
     (±0.2%, ±0.5%, ±1.0%) to invert analog speed changes and recover chip phase.
result.details {mode, z, bandUsed, bandsTried, driftFactor, resyncShiftSamples, …}
```

### Circular Modulo Frame Folding
For arbitrary unaligned crops between 1.0s and 2.0s, a cut can bisect a 1.0s frame boundary, leaving partial fragments before and after the preamble. Standard block segmentation would reject these clips with `reps < 1`.

Aureal uses circular modulo folding:
$$\text{slot\_index} = (i - \text{startOffset}) \pmod{\text{frameLen}}$$
All available samples wrap into their exact respective symbol slots with uniform per-slot normalization, allowing complete 80-bit frames to be reconstructed from sub-2-second crops.

Scale invariance: soft values are normalized by the template norm, so gain
changes cancel exactly.

## Band presets

| Preset | lowHz–highHz | center | Rationale |
|---|---|---|---|
| `high` | 17000–19500 | 18250 | near-ultrasonic; audibility is source-dependent (ABX not measured); tested on lossless/high-bitrate fixtures |
| `mid` | 4500–13500 | 9000 | can survive encoder low-passes; a hard cutoff inside the band can remove it; A-weighted for transparent masking |

Custom bands via `{lowHz, highHz}` are honoured as the only band and clamped by
`resolveBand()` to `[1000 Hz, sampleRate/2 − 100 Hz]`; a range that cannot fit
under Nyquist (or is narrower than 200 Hz) throws a `RangeError` instead of
collapsing to a tone. When a preset cannot fit (e.g. the 17–19.5 kHz high band
below ~32 kHz), a single wide fallback band in the available spectrum is used,
and `dual` degrades to whichever presets fit.

## Browser verifier

`src/browser/aural-watermark-verify.js` imports only browser-safe modules
(no fs/Buffer anywhere in the graph). It re-implements WAV parsing on
DataView (RIFF walk, fmt/data chunks, WAVE_FORMAT_EXTENSIBLE aware) and
decodes PCM 8/16/24/32-bit integer and 32-bit float to interleaved
Float32Array, then calls the *same* `detectWatermark`.

```js
import { verifyWav } from "./src/browser/aural-watermark-verify.js";
const r = verifyWav(arrayBuffer, 1234567, "key", { band: "auto" });
// { detected, confidence, ber, bandUsed, reps }
```

`site/verifier.html` is a zero-build static page using this module — works
from `file://`, all processing stays in the tab.

## CLI

```
gen    out.wav --seconds 30 [--rate 44100] [--channels 1] [--bits 16]
embed  in.wav out.wav --id <uint32> [--key s] [--strength 0..1]
       [--band high|mid|dual|lowHz:highHz]         # default: dual
detect in.wav [--id <uint32>] [--key s] [--json]
       [--band auto|high|mid|dual|lowHz:highHz]    # default: auto
```

Exit codes: `0` success/detected · `1` not detected · `2` hard error.
`detect --json` prints the full result incl. details (z, bandUsed, reps).

## Design decisions

1. **Keyed templates, not hidden data:** the audio carries ±PN patterns;
   without the key no correlator can be built. Keys are obfuscation-grade —
   documented honestly (see WHITEPAPER §6).
2. **Redundancy over cleverness:** same codeword in both bands beats exotic
   modulation; either band independently suffices for detection.
3. **Determinism everywhere:** seeded PRNG (FNV/xorshift), cached windows,
   fixed grids → identical results across platforms/runs, fully testable.
4. **One codebase, two runtimes:** the detection core never touches Node APIs,
   so the browser bundle cannot drift from the CLI behavior.
