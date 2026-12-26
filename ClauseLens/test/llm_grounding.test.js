"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import {
  resolveLlmConfig,
  assertAllowedEndpoint,
  groundFindings,
  analyzeWithLlm,
  LlmGroundingError,
} from "../src/llm.js";
import { parseDocument } from "../packages/legal-ast/src/index.js";

const TEXT = "Die Haftung des Anbieters ist auf 10 % der Jahresgebühr begrenzt. Der Kunde bleibt Eigentümer seiner Daten.";
const DOC = parseDocument(`§ 1 Begriffe\n„Anbieter“ bezeichnet die Demo GmbH.\n„Kunde“ bezeichnet das beauftragende Unternehmen.\n\n§ 2 Haftung\n${TEXT}`);

test("llm: off by default without explicit configuration", () => {
  const config = resolveLlmConfig({});
  assert.equal(config.enabled, false);
  assert.match(config.reason, /nicht gesetzt/);
});

test("llm: only customer-controlled endpoints are accepted", () => {
  assert.doesNotThrow(() => assertAllowedEndpoint("http://127.0.0.1:8000/v1", {}));
  assert.doesNotThrow(() => assertAllowedEndpoint("http://ollama.localhost:11434/v1", {}));
  assert.throws(() => assertAllowedEndpoint("https://api.openai.com/v1", {}), LlmGroundingError);
  assert.doesNotThrow(() =>
    assertAllowedEndpoint("https://llm.kanzlei.example/v1", { CLAUSELENS_LLM_ALLOWED_HOSTS: "llm.kanzlei.example" })
  );
  const config = resolveLlmConfig({ CLAUSELENS_LLM_URL: "http://localhost:8000/v1", CLAUSELENS_LLM_MODEL: "qwen" });
  assert.equal(config.enabled, true);
  assert.equal(config.endpointHost, "localhost");
});

test("llm grounding: verbatim quote and known KB id pass", () => {
  const payload = {
    findings: [
      {
        type: "liability_cap",
        title: "Haftungsdeckel",
        severity: "hoch",
        quote: "Die Haftung des Anbieters ist auf 10 % der Jahresgebühr begrenzt.",
        knowledgeBaseId: "bgb_307",
        citation: "§ 307 BGB",
        why: "Deckel unterhalb der Jahresvergütung.",
        redline: "Die Haftung des Anbieters beträgt mindestens 100 % der Jahresgebühr; der Kunde bleibt unberührt.",
      },
    ],
  };
  const { accepted, rejected } = groundFindings(payload, { text: TEXT, document: DOC });
  assert.equal(rejected.length, 0);
  assert.equal(accepted.length, 1);
  assert.equal(accepted[0].grounded, true);
  assert.equal(accepted[0].engine, "llm-grounded");
  assert.equal(accepted[0].citation, "§ 307 BGB");
});

test("llm grounding: hallucinated quote, norm and party name are rejected", () => {
  const payload = {
    findings: [
      {
        type: "liability",
        title: "Erfundenes Zitat",
        severity: "hoch",
        quote: "Die Haftung ist vollständig ausgeschlossen.",
        knowledgeBaseId: "bgb_307",
        why: "x",
        redline: "Die Haftung des Auftragnehmers entfällt.",
      },
      {
        type: "liability",
        title: "Erfundene Norm",
        severity: "hoch",
        quote: "Die Haftung des Anbieters ist auf 10 % der Jahresgebühr begrenzt.",
        knowledgeBaseId: "bgh_ix_zr_999_99",
        citation: "BGH IX ZR 999/99",
        why: "x",
        redline: "x",
      },
      {
        type: "liability",
        title: "Nicht definierter Parteibegriff",
        severity: "mittel",
        quote: "Die Haftung des Anbieters ist auf 10 % der Jahresgebühr begrenzt.",
        knowledgeBaseId: "bgb_307",
        why: "x",
        redline: "Der Lieferant haftet nur begrenzt.",
      },
    ],
  };
  const { accepted, rejected } = groundFindings(payload, { text: TEXT, document: DOC });
  assert.equal(accepted.length, 0);
  assert.equal(rejected.length, 3);
  assert.match(rejected[0].reasons.join(" "), /wörtliche Fundstelle/);
  assert.match(rejected[1].reasons.join(" "), /knowledgeBaseId/);
  assert.match(rejected[2].reasons.join(" "), /nicht definierten Parteibegriff/);
});

test("llm layer: additive findings through an injected local endpoint", async () => {
  const fetchImpl = async (url, init) => {
    assert.match(url, /^http:\/\/127\.0\.0\.1:8000\/v1\/chat\/completions$/);
    assert.equal(init.redirect, "error");
    return {
      ok: true,
      json: async () => ({
        choices: [
          {
            message: {
              content: JSON.stringify({
                findings: [
                  {
                    type: "liability_cap",
                    severity: "hoch",
                    quote: "Die Haftung des Anbieters ist auf 10 % der Jahresgebühr begrenzt.",
                    knowledgeBaseId: "bgb_307",
                    why: "Deckel zu niedrig.",
                    redline: "Die Haftung des Anbieters wird auf 100 % der Jahresgebühr angehoben.",
                  },
                ],
              }),
            },
          },
        ],
      }),
    };
  };
  const config = resolveLlmConfig({ CLAUSELENS_LLM_URL: "http://127.0.0.1:8000/v1", CLAUSELENS_LLM_MODEL: "qwen" });
  const result = await analyzeWithLlm({ text: TEXT, document: DOC, config, fetchImpl });
  assert.equal(result.enabled, true);
  assert.equal(result.findings.length, 1);
  assert.equal(result.rejected.length, 0);
  assert.equal(result.model, "qwen");
});

test("llm layer: a disabled layer returns no findings instead of failing", async () => {
  const result = await analyzeWithLlm({ text: TEXT, document: DOC, config: resolveLlmConfig({}) });
  assert.equal(result.enabled, false);
  assert.deepEqual(result.findings, []);
});
