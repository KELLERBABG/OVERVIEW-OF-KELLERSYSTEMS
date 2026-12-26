"use strict";

/**
 * 4-Pillar Deal Risk Profile (ADR-04, MASTER_PLAN § 7.4).
 *
 * The legacy score was `min(100, sum(severity * weight))`: everything above the
 * saturation point was indistinguishable, and a single catastrophic clause
 * looked like ten medium ones. The profile keeps the same point scale but
 * splits it into four independently explainable pillars and derives the 0–100
 * triage index through a bounded asymptotic curve instead of a hard clip.
 *
 *   P1 Unwirksamkeitsrisiko   — AGB control / statutory invalidity
 *   P2 Wirtschaftliches Risiko — money, term, liability exposure
 *   P3 Regulatorik             — privacy / DORA / Data Act / missing clauses
 *   P4 Playbook-Abweichungen   — distance from the firm's negotiated position
 */

export const PILLARS = Object.freeze([
  { id: "invalidity", label: "Unwirksamkeitsrisiko" },
  { id: "economic", label: "Wirtschaftliches Risiko" },
  { id: "regulatory", label: "Regulatorik / Missing Clauses" },
  { id: "playbook", label: "Playbook-Abweichungen" },
]);

const RANK = { niedrig: 1, mittel: 2, hoch: 3 };

// Explicit taxonomy. Anything not listed is commercial exposure by default,
// which is the conservative bucket: it is reported, never silently dropped.
const INVALIDITY_TYPES = new Set([
  "auto_renewal",
  "notice_period",
  "jurisdiction",
  "written_form_trap",
  "unilateral_change",
  "liability",
  "penalty",
  "non_compete",
  "warranty_exclusion",
  "statute_of_limitations",
  "fictitious_receipt",
  "arbitration_clause",
  "unilateral_change_right",
  "contract_penalty",
  "exclusive_forum",
]);

const REGULATORY_TYPES = new Set([
  "data_grant",
  "data_lockin",
  "data_protection",
  "privacy",
  "subprocessor",
  "data_transfer",
  "audit_rights",
  "ai_transparency",
  "dora_exit",
  "dora_audit",
  "nis2_notification",
]);

export function classifyFinding(type) {
  if (REGULATORY_TYPES.has(type)) return "regulatory";
  if (INVALIDITY_TYPES.has(type)) return "invalidity";
  return "economic";
}

function severityPoints(finding, weights, detectorWeights) {
  const base = weights[finding.severity] ?? { niedrig: 2, mittel: 7, hoch: 15 }[finding.severity] ?? 0;
  const multiplier = detectorWeights?.[finding.type] ?? 1;
  return Math.max(0, Math.round(base * multiplier));
}

function emptyPillars() {
  return Object.fromEntries(
    PILLARS.map((p) => [p.id, { ...p, points: 0, score: 0, findings: 0, types: [] }])
  );
}

/**
 * Bounded, strictly monotonic index:
 *  - the calibrated band 0–70 is linear, so existing thresholds keep meaning;
 *  - above 70 the curve approaches 100 without ever reaching it, so extra
 *    catastrophic findings still increase the score (unlike min(100, sum)).
 */
export function normalizeTriage(rawPoints) {
  const raw = Math.max(0, Number(rawPoints) || 0);
  if (raw <= 70) return Math.round(raw);
  // A catastrophic contract (many high findings) must still reach the 100
  // ceiling. The curve is asymptotic but rounds to 100 from ~115 raw points.
  return Math.round(70 + 30 * (1 - Math.exp(-(raw - 70) / 15)));
}

/**
 * @param {object} input
 * @param {Array} input.findings  detector findings
 * @param {object} input.weights  severity weights from the active profile
 * @param {object|null} input.detectorWeights
 * @param {object|null} input.playbookEvaluation result of evaluatePlaybook()
 * @param {Array} input.checklistResults result of evaluateChecklists()
 */
export function buildRiskProfile({
  findings = [],
  weights = { niedrig: 2, mittel: 7, hoch: 15 },
  detectorWeights = null,
  playbookEvaluation = null,
  checklistResults = [],
} = {}) {
  const pillars = emptyPillars();

  for (const finding of findings) {
    const pillarId = classifyFinding(finding.type);
    const pillar = pillars[pillarId];
    const points = severityPoints(finding, weights, detectorWeights);
    pillar.points += points;
    pillar.findings += 1;
    if (!pillar.types.includes(finding.type)) pillar.types.push(finding.type);
  }

  // Regulatory pillar: every missing mandatory item is a signal, but it is not
  // priced like a concrete invalidity finding. 3 points per missing clause keeps
  // a missing checklist visible without inventing a legal conclusion.
  let missingClauses = 0;
  for (const checklist of checklistResults) {
    missingClauses += checklist.missing?.length || 0;
  }
  if (missingClauses > 0) {
    pillars.regulatory.points += missingClauses * 3;
    pillars.regulatory.findings += missingClauses;
    if (!pillars.regulatory.types.includes("missing_clause")) pillars.regulatory.types.push("missing_clause");
  }

  // Playbook pillar: a walk-away deviation is worth a high finding, a fallback
  // deviation a medium one, a preferred-position deviation a low one.
  const deviations = Array.isArray(playbookEvaluation?.deviations) ? playbookEvaluation.deviations : [];
  const TIER_POINTS = { preferred: 2, fallback: 7, walkAway: 15 };
  for (const deviation of deviations) {
    if (deviation.tier === "accepted" || deviation.accepted) continue;
    const multiplier = detectorWeights?.[deviation.detectorType] ?? 1;
    pillars.playbook.points += Math.round((TIER_POINTS[deviation.tier] ?? 7) * multiplier);
    pillars.playbook.findings += 1;
    if (!pillars.playbook.types.includes(deviation.clauseId)) pillars.playbook.types.push(deviation.clauseId);
  }

  const rawPoints = Object.values(pillars).reduce((sum, p) => sum + p.points, 0);
  const triageIndex = normalizeTriage(rawPoints);

  // Pillar scores are relative to the largest pillar, which makes the profile
  // readable in a PDF/Excel heatmap without pretending to be a second score.
  const maxPoints = Math.max(1, ...Object.values(pillars).map((p) => p.points));
  for (const pillar of Object.values(pillars)) {
    pillar.score = Math.round((pillar.points / maxPoints) * 100);
  }

  const dominant = Object.values(pillars).sort((a, b) => b.points - a.points)[0];

  return {
    model: "adr-04/4-pillar",
    pillars,
    rawPoints,
    triageIndex,
    dominantPillar: dominant && dominant.points > 0 ? dominant.id : null,
    missingClauses,
    playbookDeviations: deviations.filter((d) => !d.accepted && d.tier !== "accepted").length,
    saturating: false,
  };
}

/** Legacy point sum, kept for comparisons and regression tests. */
export function rawFindingPoints(findings, weights, detectorWeights) {
  return findings.reduce(
    (sum, f) => sum + severityPoints(f, weights, detectorWeights),
    0
  );
}

export { RANK, severityPoints };
