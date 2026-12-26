"use strict";

/**
 * Optional grounded local/EU LLM layer (MASTER_PLAN § 8.1).
 *
 * Off unless an operator explicitly configures an OpenAI-compatible endpoint.
 * Only customer-controlled endpoints are accepted by default: loopback / RFC1918
 * hosts, or hosts explicitly allowlisted by the operator. There is no default
 * cloud provider and no silent fallback to a remote API.
 *
 * Every returned finding is grounded programmatically:
 *  - `quote` must be a verbatim substring of the document (otherwise rejected),
 *  - `knowledgeBaseId` and `citation` must resolve in the versioned KB
 *    (otherwise rejected — the model may not invent a BGH docket),
 *  - party names in the redline must be defined terms of the contract.
 */

import { findNorm, findDocket, isKnownCitation } from "../packages/knowledge-base/src/index.js";

const SEVERITIES = new Set(["hoch", "mittel", "niedrig"]);
const ROLE_TERMS = [
  "Anbieter", "Auftragnehmer", "Auftraggeber", "Kunde", "Lieferant",
  "Lizenzgeber", "Lizenznehmer", "Verkäufer", "Käufer", "Verwender",
];

export class LlmGroundingError extends Error {
  constructor(message, rejected = []) {
    super(message);
    this.name = "LlmGroundingError";
    this.rejected = rejected;
  }
}

function isLoopbackHost(hostname) {
  const host = hostname.replace(/^\[|\]$/g, "").toLowerCase();
  return (
    host === "localhost" ||
    host === "127.0.0.1" ||
    host === "::1" ||
    host.endsWith(".localhost") ||
    /^10\./.test(host) ||
    /^192\.168\./.test(host) ||
    /^172\.(?:1[6-9]|2\d|3[01])\./.test(host)
  );
}

export function assertAllowedEndpoint(baseUrl, env = process.env) {
  let url;
  try {
    url = new URL(baseUrl);
  } catch {
    throw new LlmGroundingError(`Ungültige LLM-URL: ${baseUrl}`);
  }
  if (!["http:", "https:"].includes(url.protocol)) {
    throw new LlmGroundingError("LLM-Endpunkt muss http(s) sein.");
  }
  const allowlist = String(env.CLAUSELENS_LLM_ALLOWED_HOSTS || "")
    .split(",")
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean);
  if (!isLoopbackHost(url.hostname) && !allowlist.includes(url.hostname.toLowerCase())) {
    throw new LlmGroundingError(
      `LLM-Host ${url.hostname} ist nicht freigegeben. Setze CLAUSELENS_LLM_ALLOWED_HOSTS für einen kontrollierten EU-Endpunkt.`
    );
  }
  return url;
}

export function resolveLlmConfig(env = process.env) {
  const baseUrl = String(env.CLAUSELENS_LLM_URL || "").trim();
  const model = String(env.CLAUSELENS_LLM_MODEL || "").trim();
  if (!baseUrl || !model) {
    return { enabled: false, reason: "CLAUSELENS_LLM_URL und CLAUSELENS_LLM_MODEL sind nicht gesetzt." };
  }
  const url = assertAllowedEndpoint(baseUrl, env);
  return {
    enabled: true,
    baseUrl: url.toString().replace(/\/$/, ""),
    endpointHost: url.hostname,
    model,
    apiKey: env.CLAUSELENS_LLM_API_KEY || null,
    timeoutMs: Number(env.CLAUSELENS_LLM_TIMEOUT_MS) || 60000,
  };
}

export function buildPrompt({ text, document, playbook }) {
  const sections = document
    ? document.sections
        .map((s) => `## ${s.number || ""} ${s.heading || ""}\n${s.paragraphs.map((p) => p.text).join("\n")}`)
        .join("\n\n")
    : text.slice(0, 12000);
  const definitions = document?.definitions?.length
    ? document.definitions.map((d) => `- "${d.term}"`).join("\n")
    : "- (keine Definitionen erkannt)";
  const playbookText = playbook
    ? playbook.clauses.map((c) => `- ${c.id}: ${c.title}`).join("\n")
    : "- (kein Playbook)";

  return [
    "Du bist ein Vertragsanalyst. Antworte ausschließlich mit JSON.",
    "Jeder Befund MUSS ein wörtliches Zitat aus dem Dokument enthalten (exakte Zeichenfolge, keine Paraphrase).",
    "Jeder Befund MUSS eine knowledgeBaseId aus der Liste unten verwenden. Erfinde niemals Normen oder Aktenzeichen.",
    "Das Redline MUSS die im Vertrag definierten Parteibezeichnungen verwenden.",
    "",
    "Erlaubte knowledgeBaseIds: bgb_305, bgb_305b, bgb_305c, bgb_306, bgb_307, bgb_308, bgb_309, bgb_309_7, bgb_309_9b, bgb_288, bgb_271a, bgb_438, bgb_634a, bgb_640, zpo_38, hgb_74, dsgvo_28, dsgvo_28_3, dsgvo_32, dsgvo_33, dora_30, dora_29, data_act_25, data_act_23_31, ai_act_50, nis2_23, tzbfg_12, aueg_1, prkg_1",
    "",
    "Definierte Begriffe:",
    definitions,
    "",
    "Playbook-Positionen:",
    playbookText,
    "",
    "Antwortschema:",
    '{"findings":[{"type":"string","title":"string","severity":"hoch|mittel|niedrig","quote":"exakte Zeichenfolge","knowledgeBaseId":"string","why":"string","redline":"string"}]}',
    "",
    "Dokument:",
    sections,
  ].join("\n");
}

export async function chatCompletion(config, prompt, fetchImpl = globalThis.fetch) {
  if (typeof fetchImpl !== "function") throw new LlmGroundingError("Kein fetch verfügbar.");
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), config.timeoutMs || 60000);
  try {
    const response = await fetchImpl(`${config.baseUrl}/chat/completions`, {
      method: "POST",
      redirect: "error",
      headers: {
        "Content-Type": "application/json",
        ...(config.apiKey ? { Authorization: `Bearer ${config.apiKey}` } : {}),
      },
      body: JSON.stringify({
        model: config.model,
        temperature: 0,
        stream: false,
        response_format: { type: "json_object" },
        messages: [
          { role: "system", content: "Antworte nur mit gültigem JSON. Keine Erfindungen." },
          { role: "user", content: prompt },
        ],
      }),
      signal: controller.signal,
    });
    if (!response.ok) {
      throw new LlmGroundingError(`LLM-Endpunkt antwortet mit HTTP ${response.status}.`);
    }
    const data = await response.json();
    const content = data?.choices?.[0]?.message?.content;
    if (typeof content !== "string" || !content.trim()) {
      throw new LlmGroundingError("LLM-Antwort enthält keinen Inhalt.");
    }
    try {
      return JSON.parse(content);
    } catch {
      const start = content.indexOf("{");
      const end = content.lastIndexOf("}");
      if (start === -1 || end <= start) throw new LlmGroundingError("LLM-Antwort ist kein JSON.");
      return JSON.parse(content.slice(start, end + 1));
    }
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Programmatic anti-hallucination gate. Returns accepted findings and a full
 * rejection list with reasons; nothing is silently dropped.
 */
export function groundFindings(payload, { text, document }) {
  const findings = Array.isArray(payload?.findings) ? payload.findings : [];
  const accepted = [];
  const rejected = [];
  const definedTerms = new Set((document?.definitions || []).map((d) => d.term));
  const hasDefinitions = definedTerms.size > 0;

  for (let i = 0; i < findings.length; i++) {
    const finding = findings[i] || {};
    const reason = [];
    if (!finding.quote || typeof finding.quote !== "string") {
      reason.push("kein Zitat");
    } else if (!text.includes(finding.quote)) {
      reason.push("Zitat ist keine wörtliche Fundstelle");
    }
    const norm = findNorm(finding.knowledgeBaseId);
    const docket = findDocket(finding.knowledgeBaseId);
    if (!norm && !docket) {
      reason.push("knowledgeBaseId nicht in der KB");
    }
    if (finding.citation && !isKnownCitation(finding.citation)) {
      reason.push("Zitat nicht in der KB");
    }
    if (norm && finding.citation && !String(finding.citation).includes(norm.citation)) {
      reason.push("citation passt nicht zur knowledgeBaseId");
    }
    if (!SEVERITIES.has(finding.severity)) {
      reason.push("ungültige Schwere");
    }
    if (hasDefinitions && finding.redline) {
      const roles = ROLE_TERMS.filter((role) => new RegExp(`\\b${role}\\b`).test(finding.redline));
      for (const role of roles) {
        if (!definedTerms.has(role)) {
          reason.push(`Redline verwendet nicht definierten Parteibegriff "${role}"`);
        }
      }
    }
    if (reason.length) {
      rejected.push({ index: i, type: finding.type || null, reasons: reason });
      continue;
    }
    accepted.push({
      id: `llm-${i + 1}-${String(finding.type || "finding").replace(/[^\w-]/g, "")}`,
      type: `llm_${finding.type || "finding"}`,
      title: finding.title || "LLM-Befund",
      titlePlainGerman: finding.title || "LLM-Befund",
      severity: finding.severity,
      citation: norm ? norm.citation : docket.docket,
      knowledgeBaseId: finding.knowledgeBaseId,
      excerpt: finding.quote,
      why: finding.why || "",
      suggestion: finding.redline || "",
      engine: "llm-grounded",
      grounded: true,
    });
  }
  return { accepted, rejected };
}

/**
 * Runs the optional layer. The symbolic engine is never replaced; LLM findings
 * are additive and separately labelled.
 */
export async function analyzeWithLlm({ text, document, playbook = null, config, fetchImpl }) {
  if (!config?.enabled) {
    return { enabled: false, findings: [], rejected: [], reason: config?.reason || "LLM nicht konfiguriert." };
  }
  const payload = await chatCompletion(config, buildPrompt({ text, document, playbook }), fetchImpl);
  const grounded = groundFindings(payload, { text, document });
  return {
    enabled: true,
    model: config.model,
    endpointHost: config.endpointHost,
    findings: grounded.accepted,
    rejected: grounded.rejected,
  };
}

/**
 * Merges additive findings (e.g. grounded LLM or AST pack findings) into an
 * analysis result without duplicating existing type+excerpt pairs.
 */
export function mergeAdditiveFindings(result, extraFindings = []) {
  if (!result || !Array.isArray(extraFindings) || extraFindings.length === 0) return result;
  const seen = new Set(
    (result.findings || []).map((f) => `${f.type}::${String(f.excerpt || "").slice(0, 80)}`)
  );
  let added = 0;
  for (const f of extraFindings) {
    const key = `${f.type}::${String(f.excerpt || "").slice(0, 80)}`;
    if (seen.has(key)) continue;
    seen.add(key);
    result.findings.push(f);
    if (result.counts && f.severity && Object.prototype.hasOwnProperty.call(result.counts, f.severity)) {
      result.counts[f.severity] += 1;
    }
    added += 1;
  }
  if (added > 0 && result.counts) {
    result.counts.total = result.findings.length;
  }
  return result;
}
