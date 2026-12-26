# Payload frame v2 — specification

**Status:** implemented in the working tree (the v2 reslice of 0.2.7; the package version is not
bumped in this pass). Supersedes the 48-symbol frame in
`docs/PAYLOAD-FORMAT.md` for emission; the old frame remains **detectable** (see §4).

This document is normative. If the code and this document disagree, the code is wrong.

---

## 1. Frame geometry

A v2 frame carries **80 symbols**, one bit each, laid out in five fields:

| offset (bits) | width | field | value / meaning |
| ---: | ---: | :--- | :--- |
| 0 | 8 | `version` | `0x02` |
| 8 | 16 | `keyId` | first 16 bits of the operator key fingerprint |
| 24 | 8 | `namespace` | tenant label; `0x00` when unused |
| 32 | 32 | `payloadId` | the 32-bit identifier being embedded |
| 64 | 16 | `crc` | CRC-16/CCITT over bytes 0–7 |

`8 + 16 + 8 + 32 + 16 = 80`.

The symbols are transmitted one per **slot**. Geometry is derived from the sample rate and the
frame is kept at approximately one second regardless of the symbol count:

```
bits     = 80
slotLen  = max(1, round(1.0 * sampleRate / bits))     // ~12.5 ms at 44.1 kHz
maxSlot  = floor(perChannelSamples / bits)
slotLen  = min(slotLen, maxSlot)
chipLen  = max(8, floor(slotLen / 24))   // v1 used a floor of 4
slotLen  = chipLen * 24
frameLen = slotLen * bits                             // ~1.00 s at 44.1 kHz
reps     = floor(perChannelSamples / frameLen)         // frames repeated across the file
```

Because the frame is defined in **time**, not in samples, a 48 kHz file, a 44.1 kHz file and an
88.2 kHz file carry the same 80 bits in the same order; only `slotLen`, `chipLen` and `frameLen`
change. Audio shorter than one frame (`reps < 1`) is rejected rather than partially marked.

Each slot is built from 24 **chips**. A chip is a Hann-windowed carrier burst at the band centre:

```
carrier[i] = hann(chipLen)[i] * sin(2π * centerHz * i / sampleRate)
symbol(bit b, chip c) = PN(key, b, c) ∈ {-1, +1}
template[b * slotLen + c * chipLen + i] = symbol(b, c) * carrier[i]
```

`PN(key, b, c)` is the existing xorshift generator seeded with `"<key>|bit<b>"`, so the template is
a deterministic function of the key and the bit index. The template is normalised per slot
(`slotNorms[b]`), which is what makes the detector's soft value a correlation rather than an
energy.

### Why 80 bits and not 48

The 48-symbol frame had no room for a version, a key identifier or a tenant label. Adding them
grows the frame by 32 symbols. The frame stays one second long, so `reps` is unchanged; what
changes is energy per symbol (32 fewer chips per slot at the same `amp`), which is measured in
`docs/evidence/CODEC-MATRIX.md` rather than assumed.

---

## 2. Symbol mapping

### 2.1 Fields to bytes

Fields are packed **most-significant bit first**, in the order of §1, with no padding:

```
byte 0      = 0x02
bytes 1..2  = keyId        (big-endian)
byte 3      = namespace
bytes 4..7  = payloadId    (big-endian)
bytes 8..9  = crc16(bytes[0..7])   (big-endian, poly 0x1021, init 0xFFFF)
```

### 2.2 Bytes to symbols

For each byte, bit 7 first:

```
symbol[i] = (byte >> (7 - (i % 8))) & 1 ? +1 : -1
```

So symbol index 0 is the MSB of `version`, symbol 79 is the LSB of the CRC.

### 2.3 Key identifier

```
keyId = crc16(utf8(baseKey)) & 0xffff
baseKey = key with a trailing "|side" removed
```

The side channel is an implementation detail of the stereo embedding, not a separate key, so both
channels carry the same `keyId`. The function is CRC-16, not a cryptographic hash, because the
browser engine has no `node:crypto`; it is a **discriminator** for an operator's own key set, not
a security boundary. A wrong key cannot produce a valid frame anyway: the template itself is
key-derived, so a wrong key decorrelates every symbol.

### 2.4 Error control

v2 carries a CRC-16 and **no forward error correction**. A symbol-level FEC was evaluated and
rejected for this version: at 80 symbols, a code able to correct the errors seen after 128 kbps
MP3 would spend 25–40 % of the payload on parity, reducing the symbols available per second and
therefore the repetition the detector relies on. The measured matrix shows the binding constraint
is per-symbol SNR, not correctable bit errors. FEC is a v3 question, and the version byte is what
makes asking it possible.

Blind mode does **not** attempt the 1-bit / 2-bit repair sweep that v1 used: with a versioned
frame and a CRC gate, brute-forcing the CRC widens the accept set for no benefit.

**Verify mode** (the caller supplied `payloadId`) allows a single-symbol CRC-guided repair.
The payload is already known, so the repair can only confirm the ID being tested; it cannot
invent a different recipient, and it is reported as `details.bitsCorrected`. It exists because
one hostile-host case leaves exactly one symbol wrong (see DEV/MILESTONE-RUN.md M4), and one
flip over 80 candidates costs 80/65536 of a false accept per hypothesis against a frame that
must also carry the requested ID. Blind mode never repairs.

---

## 3. Synchronisation and detection

### 3.1 Preamble

Each frame is preceded by a one-slot chirp sweeping the carrier band (`lowHz → highHz`) with a
key-derived starting phase (`"<key>|sync_chirp"`). The detector correlates the received audio
against the in-phase and quadrature chirps over a coarse stride of 8 samples, then refines ±16
samples around the best coarse offset. If the normalised envelope exceeds the band's floor
(0.005 mid, 0.015 high) the five offsets around the peak are tested as candidates.

### 3.2 Coarse alignment

When no preamble is found (heavy filtering, a crop that removed the start), the detector also
tries the fractional frame offsets `0, ±1/16, ±2/16, ±4/16` of a frame. `reps` frames are folded
modulo `frameLen`; for files shorter than one frame the fold is circular with per-position hit
counts, which is what makes 3 s crops detectable.

### 3.3 Soft decision

For each bit `b`, with `template` and `slotNorms[b]` from §1 and folded signal `folded`:

```
soft[b] = Σ_n folded[b*slotLen + n] * template[b*slotLen + n]
          / (reps * channels * slotNorms[b])
hard[b] = soft[b] >= 0 ? +1 : -1
```

On stereo input the detector computes `soft` twice — once from the mid fold `L+R` against the
key template, once from the side fold `L-R` against the `"<key>|side"` template — and uses their
average. The two channels carry the same symbols with independent host noise, so this is an
equal-gain diversity combiner worth up to 3 dB; mono input uses the single estimate. The
level the emitter delivers is scaled by `sqrt(80/48) ≈ 1.291` relative to v1 so that sharing the
one-second frame between 67 % more symbols does not cost per-symbol SNR.

**Verify mode** has an expected frame: `mu = mean(soft[b] * ref[b])` over the 80 bits, the
z-score uses the spread of `soft[b] * ref[b]` around `mu`, and confidence is
`clamp((z - 3) / (30 - 3), 0, 1)`. A detection requires `crc` valid, the expected `payloadId`,
`version == 2`, `keyId` equal to `keyId16(key)`, and confidence ≥ 0.35.

**Blind mode** has no `ref`. The statistic is the same matched-filter z, but it is *scored
against a measured null* instead of a guessed threshold. With `ref = hard`, `mu = mean(|soft|)`
is positive by construction, so the z is not a Gaussian deviate on unmarked audio: host
leakage gives it a mean near 9 and a right tail. The old 0.35 line (z = 12.45) was never
checked against that null and accepted 3 of 44 real masters.

`docs/evidence/FALSE-ACCEPT.md` records the null measured on 10,000 unmarked detection units.
`BLIND_Z_THRESHOLD` is its extreme quantile, and the decision object carries the z, the gate,
the p-value and alpha from a Gumbel fit to the tail, plus a 95% interval, so the verdict can
be re-derived from the report. A blind detection requires `crc` valid and
`z >= BLIND_Z_THRESHOLD`; the CRC repair sweep never runs in blind mode (§3.4).

### 3.4 Order of attempts

1. **v2 pass** at 80 bits. If a frame with `version == 2` and a valid CRC is found, it wins.
2. **v1 pass** at 48 bits, only if the v2 pass did not detect. This is how files written
   before the reslice remain readable. The CRC repair sweep runs only when an expected
   `payloadId` was supplied: in blind mode it would widen the accept set to 1,177 of 65,536
   codewords per hypothesis and let unmarked audio name a recipient.
3. Resampling to 44.1/48 kHz, then speed/pitch drift rake, only if neither pass detected.

A v1 frame is never reinterpreted as v2: the v1 bit stream would have to produce `0x02` in its
first byte *and* a matching CRC over the following 72 bits, and the v1 pass runs at a different
`slotLen`, so the templates do not alias.

### 3.5 What the detector reports

`details.frameVersion` is `2` or `1`; `details.legacy` is true for v1; `details.keyId` and
`details.namespace` are present for v2; `details.bitsCorrected` names the symbol repaired in
verify mode, or is `null`. A report generated from a v1 file therefore states that
it is a legacy frame instead of pretending it was written by the current engine.

Blind mode reports `ber: null` with `details.berBasis: "verify-only"`: without an expected
codeword there is nothing to compare bit decisions with, and a 0 would read like a perfect
match. `recoveredPayloadId` is only present when the decision accepted the file. `decision`
carries `{mode, statistic, score, scoreCi95, threshold, pValue, alpha, crcOk, idMatches,
accepted, bits, bandsTried, frameVersion}`, so a third party can re-derive the verdict with
`evaluateDecision(decision)` without re-running the detector.

---

## 4. Backward compatibility

* **v1 is detected, never emitted.** The emitter writes v2 only. There is no flag to write v1.
* The frozen regression fixture `test/fixtures/v1-legacy-44100-mono.wav` was produced by engine
  **0.2.7** (the v1 emitter) on 2026-11-29, before the reslice. It is deliberately not
  regenerable from this tree: a fixture produced by the current code could not prove backward
  compatibility. Its provenance and SHA-256 are in `test/fixtures/README.md`.
* The legacy pass costs one extra hypothesis sweep only for files that fail the v2 pass, so v2
  files pay nothing for it.
* Detection now runs two frame hypotheses in the worst case. That doubles the blind-mode
  false-accept opportunities; the false-accept budget is an **M5** item and is not claimed here.

---

## 5. Golden vector

The normed test vector is `test/fixtures/frame-v2-golden.json`:

* `payloadId`: `305419896` (`0x12345678`)
* `key`: `golden-key`
* `namespace`: `0`

The test (`test/frame.test.js`) recomputes the bytes and the 80 symbols and compares them to the
committed file. Any change to field order, bit order, CRC polynomial or key-ID derivation changes
that diff, which is the point: the frame cannot be changed silently.
