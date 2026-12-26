"use strict";

/**
 * Strictly scoped public sandbox engine (MASTER_PLAN § 7.1 / apps/web).
 *
 * Only these five rules are shipped inside the public HTML. The full
 * 128-detector engine stays server-side and is reached through
 * `POST /api/v1/analyze`; when the page is served statically and the API is not
 * there, this sandbox is the honest fallback.
 */

const PUBLIC_SANDBOX_RULES = [
  {
    type: "auto_renewal",
    title: "Automatische Vertragsverlängerung",
    citation: "§ 309 Nr. 9 lit. b BGB",
    severity: "mittel",
    test: /verl(?:ä|ae)ngert\s+sich\s+automatisch|automatische\s+Verl(?:ä|ae)ngerung/i,
    why: "Die automatische Verlängerung bindet den Vertragspartner über die ursprüngliche Laufzeit hinaus.",
    suggestion: "Verlängerung nur mit ausdrücklicher Zustimmung oder mit Kündigungsfrist von drei Monaten zum Laufzeitende.",
  },
  {
    type: "liability",
    title: "Pauschale Haftungsfreizeichnung",
    citation: "§ 309 Nr. 7 BGB",
    severity: "hoch",
    test: /Haftung[^.]{0,120}(?:ausgeschlossen|nicht\s+gehaftet|keine\s+Haftung)/i,
    guard: /Vorsatz|grobe\s+Fahrl(?:ä|ae)ssigkeit|Leben,\s*(?:den\s*)?K(?:ö|oe)rper|Kardinalpflicht|wesentliche\s+Vertragspflicht/i,
    why: "Die Haftung wird pauschal ausgeschlossen, ohne die zwingenden Carve-outs für Vorsatz, grobe Fahrlässigkeit und Personenschäden zu nennen.",
    suggestion: "Haftung für Vorsatz, grobe Fahrlässigkeit und Personenschäden unbeschränkt lassen; im Übrigen auf den vertragstypischen Schaden begrenzen.",
  },
  {
    type: "excessive_payment_term",
    title: "Überlange Zahlungsfrist",
    citation: "§ 271a BGB",
    severity: "mittel",
    test: /(?:innerhalb\s+von\s+)?(\d{2,3})\s*Tagen?\b[^.]{0,60}\b(?:zahlbar|f(?:ä|ae)llig|Rechnung)/i,
    days: true,
    why: "Die Zahlungsfrist liegt oberhalb von 60 Tagen und belastet die Liquidität des Vertragspartners.",
    suggestion: "Zahlungsfrist auf 30 bis maximal 45 Tage nach Rechnungszugang verkürzen.",
  },
  {
    type: "unilateral_change",
    title: "Einseitiger Änderungsvorbehalt",
    citation: "§ 308 Nr. 4 BGB",
    severity: "mittel",
    test: /(?:jederzeit|nach\s+freiem\s+Ermessen)[^.]{0,80}(?:ändern|anpassen|erh(?:ö|oe)hen)|(?:ändern|anpassen|erh(?:ö|oe)hen)[^.]{0,60}(?:jederzeit|nach\s+freiem\s+Ermessen)/i,
    why: "Der Vertragspartner kann Leistung oder Preis einseitig ändern.",
    suggestion: "Änderungen nur mit Zustimmung oder mit Vorlauf, Begründung und Sonderkündigungsrecht.",
  },
  {
    type: "jurisdiction",
    title: "Einseitiger Gerichtsstand",
    citation: "§ 38 ZPO",
    severity: "mittel",
    test: /ausschlie(?:ß|ss)lich[^.]{0,60}Gerichtsstand|Gerichtsstand[^.]{0,60}Sitz\s+des\s+(?:Anbieters|Auftragnehmers|Verk(?:ä|ae)ufers)/i,
    why: "Der Gerichtsstand wird einseitig an den Sitz einer Partei gelegt.",
    suggestion: "Neutralen Gerichtsstand oder den Sitz des Kunden vereinbaren; bei Verbrauchern die zwingenden Regeln beachten.",
  },
];

const SANDBOX_WEIGHTS = { niedrig: 2, mittel: 7, hoch: 15 };

function sandboxLineOf(text, index) {
  return text.slice(0, Math.max(0, index)).split("\n").length;
}

function sandboxExcerpt(text, index, length) {
  const from = Math.max(0, text.lastIndexOf("\n", index) + 1);
  const to = text.indexOf("\n", index + length);
  const line = text.slice(from, to === -1 ? text.length : to).trim();
  return line.slice(0, 400);
}

function analyzeContract(text, options = {}) {
  if (typeof text !== "string") throw new TypeError("analyzeContract erwartet einen String");
  const source = String(text).replace(/\r\n?/g, "\n");
  const findings = [];
  const seen = new Set();

  for (const rule of PUBLIC_SANDBOX_RULES) {
    const match = source.match(rule.test);
    if (!match) continue;
    if (rule.type === "excessive_payment_term" && Number(match[1]) <= 60) continue;
    if (rule.guard && rule.guard.test(source)) continue;
    if (seen.has(rule.type)) continue;
    seen.add(rule.type);
    const line = sandboxLineOf(source, match.index);
    findings.push({
      id: "sandbox-" + rule.type + "-" + line,
      type: rule.type,
      title: rule.title,
      titlePlainGerman: rule.title,
      severity: rule.severity,
      citation: rule.citation,
      excerpt: sandboxExcerpt(source, match.index, match[0].length),
      lineNumbers: [line, line],
      why: rule.why,
      suggestion: rule.suggestion,
      engine: "public-sandbox",
    });
  }

  findings.sort((a, b) => (SANDBOX_WEIGHTS[b.severity] || 0) - (SANDBOX_WEIGHTS[a.severity] || 0));
  const counts = { hoch: 0, mittel: 0, niedrig: 0 };
  for (const finding of findings) counts[finding.severity] += 1;
  const raw = findings.reduce((sum, f) => sum + (SANDBOX_WEIGHTS[f.severity] || 0), 0);
  const riskScore = raw <= 70 ? raw : Math.round(70 + 30 * (1 - Math.exp(-(raw - 70) / 30)));
  const riskLevel = riskScore >= 70 ? "hoch" : riskScore >= 35 ? "mittel" : "niedrig";

  return {
    schemaVersion: "1.1.0",
    engine: "public-sandbox",
    engineScope: { rules: PUBLIC_SANDBOX_RULES.length, detectors: "5 von 128" },
    riskScore,
    riskLevel,
    counts,
    summary: findings.length
      ? findings.length + " Sandbox-Befunde. Für die vollständige Prüfung den lokalen Server verwenden."
      : "Keine Treffer im Sandbox-Prüfumfang (5 Regeln). Das ist keine Freigabe.",
    disclaimer: "Automatisierte Vorprüfung, keine Rechtsberatung im Sinne des RDG.",
    findings,
  };
}

async function analyzeWithServerOrSandbox(text, options = {}) {
  if (typeof fetch === "function" && typeof location !== "undefined" && /^https?:/.test(location.protocol)) {
    try {
      const response = await fetch("/api/v1/analyze", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text, profile: options.profile, context: options.context }),
      });
      if (response.ok) {
        const data = await response.json();
        if (data && Array.isArray(data.findings)) return Object.assign({}, data, { engine: "server" });
      }
    } catch (error) {
      // Static hosting or offline: the sandbox is the documented fallback.
    }
  }
  return analyzeContract(text, options);
}
