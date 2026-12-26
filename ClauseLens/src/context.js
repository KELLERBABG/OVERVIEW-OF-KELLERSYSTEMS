"use strict";

/**
 * 5-axis analysis context (DEV/MASTER_PLAN.md, Milestone 2 Workstream C).
 *
 * The axes are legal characterisations, not user preferences:
 *   regime       b2b | b2c | employment | public
 *   agbStatus    agb | individual
 *   contractType general | saas | it_project_werk | consulting_dienst |
 *                purchase_kauf | commercial_lease | employment | ma_spa |
 *                dpa_avv | nda
 *   partyRole    customer | vendor | neutral_dd
 *   jurisdiction DE | AT | CH | EN
 *
 * Statutory basis of the gates:
 *   - B2B/B2C: § 14 BGB (Unternehmer), § 13 BGB (Verbraucher), § 310 Abs. 1
 *     BGB (eingeschränkte AGB-Kontrolle im B2B-Verkehr).
 *   - agb/individual: §§ 305 Abs. 1, 305b BGB; individually negotiated terms
 *     are not AGB and are not measured against §§ 308–309 BGB.
 *   - jurisdiction: § 38 ZPO (Gerichtsstand bei Kaufleuten), Art. 6 Rom I-VO
 *     (Verbraucherverträge).
 *   - employment: §§ 611a, 622 BGB, § 74 HGB, § 110 GewO.
 */

export const CONTEXT_AXES = Object.freeze({
  regime: Object.freeze(["b2b", "b2c", "employment", "public"]),
  agbStatus: Object.freeze(["agb", "individual"]),
  contractType: Object.freeze([
    "general",
    "saas",
    "it_project_werk",
    "consulting_dienst",
    "purchase_kauf",
    "commercial_lease",
    "employment",
    "ma_spa",
    "dpa_avv",
    "nda",
  ]),
  partyRole: Object.freeze(["customer", "vendor", "neutral_dd"]),
  jurisdiction: Object.freeze(["DE", "AT", "CH", "EN"]),
});

export const DEFAULT_CONTEXT = Object.freeze({
  regime: "b2b",
  agbStatus: "agb",
  contractType: "general",
  partyRole: "customer",
  jurisdiction: "DE",
});

const CONTRACT_TYPES = [
  ["employment", /(?:arbeitsvertrag|anstellungsvertrag|arbeitsverh(?:ä|ae)ltnis|arbeitnehmer|arbeitgeber)/i],
  ["ma_spa", /(?:unternehmenskauf|share\s+purchase|asset\s+purchase|\bspa\b|m\s*&\s*a|due\s+diligence)/i],
  ["dpa_avv", /(?:auftragsverarbeitung|data\s+processing\s+agreement|\bavv\b|\bdpa\b|art\.?\s*28\s*dsgvo)/i],
  ["nda", /(?:geheimhaltungsvereinbarung|non[-\s]?disclosure|\bnda\b|vertraulichkeitsvereinbarung)/i],
  ["saas", /(?:\bsaas\b|software\s+as\s+a\s+service|cloud[-\s]?(?:dienst|service|plattform)|abonnement|subscription)/i],
  ["it_project_werk", /(?:werkvertrag|softwareentwicklung|entwicklungsvertrag|projektvertrag|abnahme|meilenstein)/i],
  ["consulting_dienst", /(?:beratungsvertrag|consulting|freelance|dienstvertrag|beratungsleistung)/i],
  ["purchase_kauf", /(?:kaufvertrag|einkauf|liefervertrag|zuliefer|warenlieferung)/i],
  ["commercial_lease", /(?:gewerbemiete|mietvertrag|leasing|pachtvertrag|mieter)/i],
];

function detectContractType(text) {
  // Arbeitnehmerüberlassung is a B2B service, not an employment contract; the
  // mere mention of "Arbeitnehmer" or "Entleiher" must not flip the document.
  if (/(?:arbeitnehmer(?:ü|ue)berlassung|zeitarbeit|personaldienstleist|entleiher|überlassungsvertrag)/i.test(text)) {
    return "general";
  }
  for (const [type, re] of CONTRACT_TYPES) if (re.test(text)) return type;
  return null;
}

function detectRegime(text) {
  // Employment and public-law status are mandatory-law categories and take
  // precedence over the generic B2B/B2C distinction. Staffing/leasing is a
  // B2B service even though its wording necessarily mentions employees.
  if (/(?:arbeitnehmer(?:ü|ue)berlassung|zeitarbeit|personaldienstleist|entleiher|überlassungsvertrag)/i.test(text)) {
    return null;
  }
  if (/(?:arbeitsvertrag|anstellungsvertrag|arbeitsverh(?:ä|ae)ltnis|arbeitnehmer|arbeitgeber|k(?:ü|ue)ndigung\s+des\s+arbeitsverh(?:ä|ae)ltnisses)/i.test(text)) {
    return "employment";
  }
  if (/(?:(?:ö|oe)ffentliche[rsn]?\s+auftraggeber|vergabestelle|vergabeverfahren|(?:ö|oe)ffentliche[rsn]?\s+ausschreibung|submissionsbedingungen)/i.test(text)) {
    return "public";
  }
  if (/(?:verbraucher(?:in|innen)?|privatkunde|endkunde|widerrufsrecht\s+des\s+verbrauchers)/i.test(text)) {
    return "b2c";
  }
  return null;
}

function detectB2B(text) {
  // Positive commercial cues only. "Kunde" alone is neutral (consumers are
  // customers too); a company form, merchant status or commercial purpose is a
  // reliable enough B2B signal to let § 310 Abs. 1 BGB control the analysis.
  return /(?:unternehmer(?:in)?\b|gesch(?:ä|ae)ftskunde|gewerblich(?:e|er|es|en)?\b|kaufm(?:ä|ae)nnisch(?:e|er|es|en)?\b|selbst(?:ä|ae)ndig(?:e|er|es|en)?\b|juristische\s+person|\b(?:gmbh|ug|ag|kg|ohg|gbr|se|e\.k\.)\b|im\s+rahmen\s+(?:ihrer|seiner)\s+gewerblichen|f(?:ü|ue)r\s+gesch(?:ä|ae)ftliche\s+zwecke)/i.test(text)
    ? "b2b"
    : null;
}

function detectAgbStatus(text) {
  if (/(?:individualvereinbarung|einzeln\s+(?:ausgehandelt|verhandelt)|individuell\s+(?:ausgehandelt|vereinbart)|nicht\s+formularm(?:ä|ae)(?:ß|ss)ig)/i.test(text)) {
    return "individual";
  }
  return null;
}

function detectPartyRole(text) {
  if (/(?:due\s+diligence|datenraum|data\s+room|pr(?:ü|ue)fungsbericht|neutraler\s+pr(?:ü|ue)fer)/i.test(text)) {
    return "neutral_dd";
  }
  if (/(?:wir\s+(?:als|sind)\s+(?:der\s+)?anbieter|unsere\s+leistungen\s+als\s+anbieter|wir\s+behalten\s+uns\s+vor|unsere\s+haftung\s+als\s+anbieter)/i.test(text)) {
    return "vendor";
  }
  return null;
}

function detectJurisdiction(text) {
  if (/(?:english\s+law|laws?\s+of\s+england|england\s+and\s+wales|governed\s+by\s+the\s+laws?\s+of\s+england)/i.test(text)) return "EN";
  if (/(?:schweizer\s+recht|swiss\s+law|laws?\s+of\s+switzerland|recht\s+der\s+schweiz)/i.test(text)) return "CH";
  if (/(?:(?:ö|oe)sterreichisches?\s+recht|austrian\s+law|laws?\s+of\s+austria|recht\s+(?:der\s+republik\s+)?(?:ö|oe)sterreich)/i.test(text)) return "AT";
  if (/(?:deutsches\s+recht|german\s+law|laws?\s+of\s+(?:the\s+federal\s+republic\s+of\s+)?germany|recht\s+der\s+bundesrepublik\s+deutschland)/i.test(text)) return "DE";
  return null;
}

/**
 * Infers document-level axes. Absent a positive cue the conservative default
 * is the B2B commercial AGB context; this deliberately avoids turning every
 * document that merely mentions a "Kunde" into consumer law.
 */
export function inferDocumentContext(text) {
  return inferDocumentContextDetailed(text).context;
}

/**
 * Inference plus provenance. `high` means the document itself contains a
 * positive cue for that axis; `default` means no cue was found. Only high
 * confidence (or an explicit CLI/API/profile value) may change a rule's legal
 * outcome. This prevents the harmless B2B default from silently reclassifying
 * a consumer contract that never mentions a consumer.
 */
export function inferDocumentContextDetailed(text) {
  const source = String(text || "");
  const regimeCue = detectRegime(source) || detectB2B(source);
  const agbCue = detectAgbStatus(source);
  const typeCue = detectContractType(source);
  const roleCue = detectPartyRole(source);
  const jurisdictionCue = detectJurisdiction(source);
  return {
    context: {
      regime: regimeCue || DEFAULT_CONTEXT.regime,
      agbStatus: agbCue || DEFAULT_CONTEXT.agbStatus,
      contractType: typeCue || DEFAULT_CONTEXT.contractType,
      partyRole: roleCue || DEFAULT_CONTEXT.partyRole,
      jurisdiction: jurisdictionCue || DEFAULT_CONTEXT.jurisdiction,
    },
    confidence: {
      regime: regimeCue ? "high" : "default",
      agbStatus: agbCue ? "high" : "default",
      contractType: typeCue ? "high" : "default",
      partyRole: roleCue ? "high" : "default",
      jurisdiction: jurisdictionCue ? "high" : "default",
    },
  };
}

/** Validates and returns only the explicitly supplied axes. */
export function normalizeContext(input = {}) {
  if (input === null || input === undefined) return {};
  if (typeof input !== "object" || Array.isArray(input)) {
    throw new TypeError("context muss ein Objekt mit den Achsen regime, agbStatus, contractType, partyRole und jurisdiction sein.");
  }
  const out = {};
  for (const [axis, allowed] of Object.entries(CONTEXT_AXES)) {
    const value = input[axis];
    if (value === undefined || value === null || value === "") continue;
    if (!allowed.includes(value)) {
      throw new TypeError(
        `Ungültiger context.${axis} "${value}". Erlaubt: ${allowed.join(", ")}.`
      );
    }
    out[axis] = value;
  }
  return out;
}

/** Resolves inferred document context plus explicit/profile overrides. */
export function buildAnalysisContext(text, explicit = {}) {
  const inferred = inferDocumentContextDetailed(text);
  const supplied = normalizeContext(explicit);
  const context = { ...inferred.context, ...supplied };
  const confidence = { ...inferred.confidence };
  for (const axis of Object.keys(supplied)) confidence[axis] = "explicit";
  Object.defineProperty(context, "_confidence", { value: confidence, enumerable: false });
  return context;
}

/**
 * Clause-level view. The document remains the surrounding structure; a clause
 * may only narrow the axes where its own wording supplies a clear cue (e.g. a
 * consumer venue clause inside a mixed B2B/B2C set of terms). No cue means the
 * document context is inherited unchanged.
 */
export function contextForClause(documentContext, clauseText) {
  const text = String(clauseText || "");
  const out = { ...documentContext };
  const confidence = { ...(documentContext?._confidence || {}) };
  const regime = detectRegime(text) || detectB2B(text);
  if (regime) {
    out.regime = regime;
    confidence.regime = "high";
  }
  const agbStatus = detectAgbStatus(text);
  if (agbStatus) {
    out.agbStatus = agbStatus;
    confidence.agbStatus = "high";
  }
  const contractType = detectContractType(text);
  if (contractType) {
    out.contractType = contractType;
    confidence.contractType = "high";
  }
  const partyRole = detectPartyRole(text);
  if (partyRole) {
    out.partyRole = partyRole;
    confidence.partyRole = "high";
  }
  const jurisdiction = detectJurisdiction(text);
  if (jurisdiction) {
    out.jurisdiction = jurisdiction;
    confidence.jurisdiction = "high";
  }
  Object.defineProperty(out, "_confidence", { value: confidence, enumerable: false });
  return out;
}

/**
 * Generic rule gate. A rule declares the contexts in which it is legally
 * meaningful, e.g. `context: { regime: ["b2b", "b2c"] }` or
 * `context: { agbStatus: ["agb"] }`. All declared axes must match.
 */
export function contextAllows(rule, context) {
  const requirements = rule && rule.context;
  if (!requirements) return true;
  for (const [axis, allowed] of Object.entries(requirements)) {
    if (!Array.isArray(allowed) || !allowed.includes(context?.[axis])) return false;
  }
  return true;
}
