/**
 * AST rule engine. Rules receive the paragraph subtree (including chapeau and
 * list items) instead of a flat sentence stream, which is what removes the
 * sentence-isolated carve-out false positives of the legacy engine.
 */

import { liabilityRules } from "./liability.js";
import { terminationRules } from "./termination.js";
import { ipDataRules } from "./ip-data.js";
import { paymentRules } from "./payment.js";
import { privacyAvvRules } from "./privacy-avv.js";
import { doraRules } from "./dora.js";
import { euDataActRules } from "./eu-data-act.js";
import { employmentRules } from "./employment.js";
import { maSpaRules } from "./ma-spa.js";
import { aiActRules } from "./ai-act.js";
import { enLawRules } from "./en-law.js";
import { citationFor, findNorm } from "../../knowledge-base/src/index.js";

export const DOMAINS = Object.freeze({
  liability: liabilityRules,
  termination: terminationRules,
  ipData: ipDataRules,
  payment: paymentRules,
  privacyAvv: privacyAvvRules,
  dora: doraRules,
  euDataAct: euDataActRules,
  employment: employmentRules,
  maSpa: maSpaRules,
  aiAct: aiActRules,
  enLaw: enLawRules,
});

export const PACKS = Object.freeze({
  base: ["liability", "termination", "ipData", "payment"],
  avv: ["privacyAvv", "ipData"],
  dora: ["dora", "privacyAvv", "euDataAct"],
  eu_data_act: ["euDataAct", "privacyAvv"],
  ma_spa: ["maSpa", "liability", "ipData"],
  employment: ["employment", "liability"],
  ai_act: ["aiAct", "ipData", "liability"],
  en_law_msa_sow_dpa: ["enLaw", "liability", "ipData", "privacyAvv"],
});

export function rulesForPack(pack = "base") {
  const domains = PACKS[pack];
  if (!domains) throw new Error(`Unbekanntes Praxis-Pack: ${pack}`);
  return domains.flatMap((domain) => DOMAINS[domain] || []);
}

function findingFromRule(rule, section, paragraph, hit, index) {
  const norm = findNorm(rule.knowledgeBaseId);
  return {
    id: `ast-${rule.id}-${section.id}-${paragraph.id}-${index}`,
    type: rule.id,
    title: rule.title,
    titlePlainGerman: rule.title,
    severity: rule.severity,
    citation: norm ? norm.citation : citationFor(rule.knowledgeBaseId),
    knowledgeBaseId: rule.knowledgeBaseId,
    excerpt: (hit.excerpt || paragraph.text).slice(0, 420),
    why: hit.why || "",
    suggestion: hit.suggestion || "",
    sectionId: section.id,
    paragraphId: paragraph.id,
    sectionNumber: section.number,
    lineNumbers: null,
    engine: "ast",
    reviewStatus: norm?.reviewStatus || "pending_volljurist",
  };
}

/**
 * Evaluates all rules of a pack over every paragraph. A rule fires at most once
 * per paragraph; findings carry the AST address so a viewer can highlight the
 * exact subtree.
 */
export function evaluateRules(doc, options = {}) {
  const rules = options.rules || rulesForPack(options.pack || "base");
  const findings = [];
  for (const section of doc.sections) {
    for (const paragraph of section.paragraphs) {
      let index = 0;
      for (const rule of rules) {
        if (typeof rule.match !== "function") continue;
        const hit = rule.match({ paragraph, section, doc });
        if (!hit) continue;
        findings.push(findingFromRule(rule, section, paragraph, hit, index++));
      }
    }
  }
  return {
    engine: "ast-rules",
    pack: options.pack || "base",
    findings,
    counts: findings.reduce(
      (acc, f) => ({ ...acc, [f.severity]: (acc[f.severity] || 0) + 1 }),
      { hoch: 0, mittel: 0, niedrig: 0 }
    ),
  };
}

export function listRules() {
  return Object.entries(DOMAINS).flatMap(([domain, rules]) =>
    rules.map((rule) => ({
      domain,
      id: rule.id,
      title: rule.title,
      severity: rule.severity,
      knowledgeBaseId: rule.knowledgeBaseId,
    }))
  );
}
