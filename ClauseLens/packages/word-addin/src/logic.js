/**
 * Pure task-pane logic, kept free of Office.js so it can be unit tested in Node.
 */

export const TRIAGE_STATES = Object.freeze(["open", "accepted", "waived", "escalate"]);

export const PILLAR_ORDER = Object.freeze(["invalidity", "economic", "regulatory", "playbook"]);

export const PILLAR_LABELS = Object.freeze({
  invalidity: "Unwirksamkeitsrisiko",
  economic: "Wirtschaftliches Risiko",
  regulatory: "Regulatorik / Missing Clauses",
  playbook: "Playbook-Abweichungen",
});

const INVALIDITY = new Set([
  "liability", "penalty", "auto_renewal", "notice_period", "jurisdiction",
  "unilateral_change", "warranty_exclusion", "non_compete", "written_form_trap",
]);
const REGULATORY = new Set([
  "data_grant", "data_lockin", "audit_rights", "subprocessor", "data_transfer",
  "privacy", "ai_transparency", "dora_exit", "dora_audit", "nis2_notification",
]);

export function pillarForFinding(finding) {
  if (finding?.pillar && PILLAR_ORDER.includes(finding.pillar)) return finding.pillar;
  if (Array.isArray(finding?.deviationTier)) return "playbook";
  if (finding?.deviationTier) return "playbook";
  if (REGULATORY.has(finding?.type)) return "regulatory";
  if (INVALIDITY.has(finding?.type)) return "invalidity";
  return "economic";
}

export function groupFindings(findings = [], options = {}) {
  const groups = Object.fromEntries(PILLAR_ORDER.map((id) => [id, []]));
  for (const finding of findings) {
    const pillar = pillarForFinding(finding);
    groups[pillar].push({ ...finding, triage: finding.triage || "open" });
  }
  for (const id of PILLAR_ORDER) {
    groups[id].sort((a, b) => severityRank(b.severity) - severityRank(a.severity));
  }
  return options.onlyOpen
    ? Object.fromEntries(Object.entries(groups).map(([id, list]) => [id, list.filter((f) => f.triage !== "waived")]))
    : groups;
}

function severityRank(severity) {
  return { hoch: 3, mittel: 2, niedrig: 1 }[severity] || 0;
}

export function nextTriage(current) {
  const index = TRIAGE_STATES.indexOf(current);
  if (index === -1) return "open";
  return TRIAGE_STATES[(index + 1) % TRIAGE_STATES.length];
}

export function validateMatterId(value) {
  const id = String(value || "").trim();
  if (!/^[A-Za-z0-9][A-Za-z0-9._/-]{1,63}$/.test(id)) {
    throw new Error("Mandat-ID: 2–64 Zeichen, Buchstaben/Ziffern/._/-.");
  }
  return id;
}

/**
 * Builds the payload for a Word tracked change + margin comment.
 * The selected tier decides which of the three drafting positions is inserted.
 */
export function buildRedline(finding, tier = "fallback") {
  const text = tier === "preferred"
    ? finding.preferred
    : tier === "walkAway"
    ? finding.walkAway
    : finding.fallback || finding.suggestion;
  if (!text) throw new Error(`Kein Redline-Text für Tier ${tier}.`);
  const citation = finding.citation || finding.knowledgeBaseId || "Norm nicht angegeben";
  const comment = [
    finding.titlePlainGerman || finding.title || finding.type,
    finding.why ? `Risiko: ${finding.why}` : null,
    `Norm: ${citation}`,
    finding.rationaleForCounterparty ? `Begründung für die Gegenseite: ${finding.rationaleForCounterparty}` : null,
    `Tier: ${tier}`,
  ].filter(Boolean).join("\n");
  return { text, comment, tier, citation };
}

export function buildAnalyzeRequest({ text, profile, context, matterId, playbook }) {
  const payload = { text, profile };
  if (context && Object.keys(context).length) payload.context = context;
  if (matterId) payload.matterId = validateMatterId(matterId);
  if (playbook) payload.playbook = playbook;
  return payload;
}
