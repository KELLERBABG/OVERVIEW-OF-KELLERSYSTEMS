// decision.js — the detection decision, as data.
//
// A detection result carries everything needed to re-derive its own verdict:
//
//   accepted = crcOk && idMatches && score >= threshold
//
// The score is in the units of the mode's own statistic, and both the p-value and
// the acceptance level come from that statistic's null:
//
//   verify  z-score of the matched filter against the expected frame;
//           null = standard normal (the z is built as a normal deviate).
//   blind   the same matched-filter z as verify mode, but with no expected frame;
//           null = Gumbel fitted to the 10,000-unit unmarked corpus
//           (docs/evidence/FALSE-ACCEPT.md). A Gaussian tail would be far too
//           optimistic: host leakage gives the statistic a heavy right tail.
//
// The stored score is rounded to six decimals, and `accepted` is evaluated on that
// stored value. A report is therefore internally consistent: `evaluateDecision(report.decision)`
// always reproduces the verdict the report states.

/** One-sided standard-normal survival function, Φ̄(z). */
export function normalSurvival(z) {
  if (!Number.isFinite(z)) return z > 0 ? 0 : 1;
  // Abramowitz & Stegun 26.2.17, |error| < 7.5e-8.
  const x = Math.abs(z);
  const t = 1 / (1 + 0.2316419 * x);
  const poly =
    t *
    (0.319381530 +
      t * (-0.356563782 + t * (1.781477937 + t * (-1.821255978 + t * 1.330274429))));
  const tail = 0.3989422804014327 * Math.exp(-0.5 * x * x) * poly;
  return z >= 0 ? tail : 1 - tail;
}

/** Gumbel (maxima) survival: P(X > x) for location mu and scale beta. */
export function gumbelSurvival(x, mu, beta) {
  if (!Number.isFinite(x)) return x > 0 ? 0 : 1;
  // expm1 keeps the far tail representable: 1 - exp(-1e-23) is 0 in doubles.
  return -Math.expm1(-Math.exp(-(x - mu) / beta));
}

/** The one rule both modes use. Kept separate so a report can be re-checked. */
export function evaluateDecision(decision) {
  if (!decision || typeof decision !== "object") {
    throw new TypeError("decision object required");
  }
  const { crcOk, idMatches, score, threshold } = decision;
  if (!Number.isFinite(score) || !Number.isFinite(threshold)) {
    throw new TypeError("decision requires finite score and threshold");
  }
  return Boolean(crcOk && idMatches && score >= threshold);
}

/** Build the reportable decision, including the interval, the p-value and alpha. */
export function makeDecision({
  mode,
  statistic,
  score,
  threshold,
  scoreCi95,
  pValue,
  alpha,
  crcOk,
  idMatches,
  extra = {},
}) {
  // Six decimals: three was coarse enough that a raw 18.9996 displayed as 19.0 and
  // re-deriving the verdict from the report flipped `accepted` (M7 audit).
  const round = (v) => Number(Number(v).toFixed(6));
  const decision = {
    mode,
    statistic,
    score: round(score),
    scoreCi95: [round(scoreCi95[0]), round(scoreCi95[1])],
    threshold: round(threshold),
    pValue: Number(Number(pValue).toExponential(3)),
    alpha: Number(Number(alpha).toExponential(3)),
    crcOk: Boolean(crcOk),
    idMatches: Boolean(idMatches),
    ...extra,
  };
  decision.accepted = evaluateDecision(decision);
  return decision;
}
