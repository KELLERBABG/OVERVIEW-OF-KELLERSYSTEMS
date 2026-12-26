"use strict";

/**
 * Browser-safe core of the playbook engine (no node:fs, no crypto).
 * `src/playbook.js` adds filesystem loading on top of this module.
 */

import { evaluateChecklists } from "./checklists.js";

export class PlaybookError extends Error {}

const RANK = { niedrig: 1, mittel: 2, hoch: 3 };
const TIERS = new Set(["preferred", "fallback", "walkAway"]);
const ESCALATION_TARGETS = new Set(["Partner", "Knowledge Lawyer", "Legal Counsel"]);

function asArray(value) {
  return Array.isArray(value) ? value : [];
}

function assertString(value, label, min = 1) {
  if (typeof value !== "string" || value.trim().length < min) {
    throw new PlaybookError(`${label} muss ein String mit mindestens ${min} Zeichen sein.`);
  }
}

function validateCondition(condition, label) {
  if (!condition || typeof condition !== "object") {
    throw new PlaybookError(`${label} muss ein Objekt sein.`);
  }
  const keys = Object.keys(condition);
  if (keys.length === 0) throw new PlaybookError(`${label} darf nicht leer sein.`);
  for (const key of keys) {
    if (!["excerptMatches", "whyMatches", "severityAtLeast", "countAtLeast"].includes(key)) {
      throw new PlaybookError(`${label}: unbekannte Bedingung "${key}".`);
    }
  }
  if (condition.severityAtLeast && !RANK[condition.severityAtLeast]) {
    throw new PlaybookError(`${label}.severityAtLeast ist ungültig.`);
  }
  if (condition.countAtLeast !== undefined && (!Number.isInteger(condition.countAtLeast) || condition.countAtLeast < 1)) {
    throw new PlaybookError(`${label}.countAtLeast muss eine positive Ganzzahl sein.`);
  }
  for (const key of ["excerptMatches", "whyMatches"]) {
    if (condition[key] !== undefined) {
      try {
        new RegExp(condition[key], "i");
      } catch (err) {
        throw new PlaybookError(`${label}.${key} ist kein gültiger regulärer Ausdruck: ${err.message}`);
      }
    }
  }
  return Object.freeze({ ...condition });
}

export function validatePlaybook(input) {
  if (!input || typeof input !== "object" || Array.isArray(input)) {
    throw new PlaybookError("Playbook muss ein JSON-Objekt sein.");
  }
  if (!/^[a-z0-9][a-z0-9_-]{2,63}$/.test(String(input.id || ""))) {
    throw new PlaybookError("Playbook.id ist ungültig.");
  }
  if (!/^\d+\.\d+\.\d+$/.test(String(input.version || ""))) {
    throw new PlaybookError("Playbook.version muss SemVer sein (z. B. 1.0.0).");
  }
  assertString(input.title, "Playbook.title", 3);
  if (!Array.isArray(input.clauses) || input.clauses.length === 0) {
    throw new PlaybookError("Playbook.clauses muss mindestens eine Klauselposition enthalten.");
  }

  const seen = new Set();
  const clauses = input.clauses.map((clause, index) => {
    const label = `clauses[${index}]`;
    if (!clause || typeof clause !== "object") throw new PlaybookError(`${label} muss ein Objekt sein.`);
    if (!/^[a-z0-9][a-z0-9_-]{1,63}$/.test(String(clause.id || ""))) {
      throw new PlaybookError(`${label}.id ist ungültig.`);
    }
    if (seen.has(clause.id)) throw new PlaybookError(`Doppelte Klausel-ID "${clause.id}".`);
    seen.add(clause.id);
    assertString(clause.title, `${label}.title`, 3);
    for (const field of ["preferred", "fallback", "walkAway"]) {
      assertString(clause[field], `${label}.${field}`, 10);
    }
    if (!Array.isArray(clause.detectorTypes) || clause.detectorTypes.length === 0) {
      throw new PlaybookError(`${label}.detectorTypes muss mindestens einen Detektor nennen.`);
    }
    const tierOnMatch = clause.tierOnMatch || "fallback";
    if (!TIERS.has(tierOnMatch)) throw new PlaybookError(`${label}.tierOnMatch ist ungültig.`);

    const escalateIf = asArray(clause.escalateIf).map((rule, i) => {
      if (!rule || !ESCALATION_TARGETS.has(rule.to)) {
        throw new PlaybookError(`${label}.escalateIf[${i}].to muss Partner, Knowledge Lawyer oder Legal Counsel sein.`);
      }
      assertString(rule.reason, `${label}.escalateIf[${i}].reason`, 5);
      return Object.freeze({
        when: validateCondition(rule.when, `${label}.escalateIf[${i}].when`),
        to: rule.to,
        reason: rule.reason,
      });
    });

    const walkAwayIf = asArray(clause.walkAwayIf).map((condition, i) =>
      validateCondition(condition, `${label}.walkAwayIf[${i}]`)
    );

    return Object.freeze({
      id: clause.id,
      title: clause.title,
      detectorTypes: Object.freeze([...clause.detectorTypes]),
      citation: clause.citation || null,
      preferred: clause.preferred,
      fallback: clause.fallback,
      walkAway: clause.walkAway,
      rationaleForCounterparty: clause.rationaleForCounterparty || null,
      tierOnMatch,
      acceptedCarveOuts: Object.freeze(asArray(clause.acceptedCarveOuts)),
      escalateIf: Object.freeze(escalateIf),
      walkAwayIf: Object.freeze(walkAwayIf),
    });
  });

  return Object.freeze({
    id: input.id,
    version: input.version,
    title: input.title,
    jurisdiction: input.jurisdiction || "DE",
    reviewStatus: input.reviewStatus || "draft_pending_volljurist",
    context: input.context ? Object.freeze({ ...input.context }) : null,
    checklists: Object.freeze(asArray(input.checklists)),
    clauses: Object.freeze(clauses),
  });
}

function matchesCondition(finding, condition, allFindings) {
  if (condition.severityAtLeast && RANK[finding.severity] < RANK[condition.severityAtLeast]) return false;
  if (condition.countAtLeast && allFindings.length < condition.countAtLeast) return false;
  if (condition.excerptMatches && !new RegExp(condition.excerptMatches, "i").test(finding.excerpt || "")) return false;
  if (condition.whyMatches && !new RegExp(condition.whyMatches, "i").test(finding.why || "")) return false;
  return true;
}

function isAccepted(finding, clause) {
  const excerpt = finding.excerpt || "";
  return clause.acceptedCarveOuts.some((pattern) => new RegExp(pattern, "i").test(excerpt));
}

function walkAwayFor(clause, openFindings, own) {
  return clause.walkAwayIf.some((condition) =>
    openFindings.some((finding) => matchesCondition(finding, condition, own))
  );
}

/** Small deterministic FNV-1a hash for the version stamp (browser-safe). */
export function playbookHash(playbook) {
  const text = JSON.stringify({ id: playbook.id, version: playbook.version, clauses: playbook.clauses });
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16).padStart(8, "0");
}

/**
 * Evaluates a validated playbook against one analysis result.
 */
export function evaluatePlaybook({ text = "", result = {}, playbook }) {
  if (!playbook || !Array.isArray(playbook.clauses)) {
    throw new PlaybookError("evaluatePlaybook erwartet ein validiertes Playbook.");
  }
  const findings = Array.isArray(result.findings) ? result.findings : [];
  const deviations = [];
  const escalations = [];
  const accepted = [];
  const unmatchedFindings = new Set(findings.map((f) => f.id));

  for (const clause of playbook.clauses) {
    const own = findings.filter((f) => clause.detectorTypes.includes(f.type));
    if (own.length === 0) continue;
    for (const finding of own) unmatchedFindings.delete(finding.id);

    const openFindings = own.filter((finding) => !isAccepted(finding, clause));
    for (const finding of own) {
      if (isAccepted(finding, clause)) {
        accepted.push({ clauseId: clause.id, findingId: finding.id, detectorType: finding.type });
      }
    }
    if (openFindings.length === 0) continue;

    const walkAway = walkAwayFor(clause, openFindings, own);
    const tier = walkAway ? "walkAway" : clause.tierOnMatch;
    const primary = openFindings[0];

    deviations.push({
      clauseId: clause.id,
      clauseTitle: clause.title,
      detectorType: primary.type,
      findingIds: openFindings.map((f) => f.id),
      tier,
      severity: primary.severity,
      citation: clause.citation || primary.citation || null,
      excerpt: primary.excerpt || "",
      preferred: clause.preferred,
      fallback: clause.fallback,
      walkAway: clause.walkAway,
      rationaleForCounterparty: clause.rationaleForCounterparty,
      playbookId: playbook.id,
      playbookVersion: playbook.version,
      reviewStatus: playbook.reviewStatus,
      accepted: false,
    });

    for (const rule of clause.escalateIf) {
      if (openFindings.some((finding) => matchesCondition(finding, rule.when, own))) {
        escalations.push({
          clauseId: clause.id,
          findingIds: openFindings.map((f) => f.id),
          to: rule.to,
          reason: rule.reason,
          severity: primary.severity,
        });
      }
    }

    if (walkAway && !escalations.some((e) => e.clauseId === clause.id)) {
      escalations.push({
        clauseId: clause.id,
        findingIds: openFindings.map((f) => f.id),
        to: "Partner",
        reason: "Walk-away-Schwelle des Playbooks erreicht.",
        severity: primary.severity,
      });
    }
  }

  const checklistResults = evaluateChecklists(text, playbook.checklists);
  const missingTotal = checklistResults.reduce((sum, c) => sum + c.missing.length, 0);

  return {
    playbookId: playbook.id,
    title: playbook.title,
    version: playbook.version,
    versionHash: playbookHash(playbook),
    reviewStatus: playbook.reviewStatus,
    deviations,
    accepted,
    escalations,
    unmatchedFindings: [...unmatchedFindings],
    checklists: checklistResults,
    summary: {
      deviations: deviations.length,
      walkAway: deviations.filter((d) => d.tier === "walkAway").length,
      fallback: deviations.filter((d) => d.tier === "fallback").length,
      preferred: deviations.filter((d) => d.tier === "preferred").length,
      accepted: accepted.length,
      escalations: escalations.length,
      missingClauses: missingTotal,
    },
  };
}
