/* global Office, Word */
"use strict";

import {
  groupFindings,
  PILLAR_LABELS,
  PILLAR_ORDER,
  buildRedline,
  buildAnalyzeRequest,
  nextTriage,
  validateMatterId,
} from "./logic.js";

const state = {
  server: localStorage.getItem("clauselens.server") || "http://127.0.0.1:8787",
  findings: [],
  triage: new Map(),
  matterId: localStorage.getItem("clauselens.matterId") || "",
  playbook: localStorage.getItem("clauselens.playbook") || "",
};

function $(id) {
  return document.getElementById(id);
}

function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch]));
}

function renderStatus(message, kind = "info") {
  const el = $("status");
  el.textContent = message;
  el.dataset.kind = kind;
}

function renderFindings() {
  const groups = groupFindings(state.findings);
  const container = $("findings");
  container.innerHTML = "";
  for (const pillar of PILLAR_ORDER) {
    const list = groups[pillar];
    if (!list.length) continue;
    const section = document.createElement("section");
    section.className = "pillar";
    section.innerHTML = `<h2>${escapeHtml(PILLAR_LABELS[pillar])} <span>${list.length}</span></h2>`;
    for (const finding of list) {
      const triage = state.triage.get(finding.id) || finding.triage || "open";
      const card = document.createElement("article");
      card.className = `card severity-${escapeHtml(finding.severity)}`;
      card.innerHTML = `
        <header>
          <strong>${escapeHtml(finding.titlePlainGerman || finding.title || finding.type)}</strong>
          <span class="badge">${escapeHtml((finding.severity || "").toUpperCase())}</span>
        </header>
        <p class="citation">${escapeHtml(finding.citation || finding.knowledgeBaseId || "")}</p>
        <blockquote>${escapeHtml((finding.excerpt || "").slice(0, 320))}</blockquote>
        <p>${escapeHtml(finding.why || "")}</p>
        <div class="actions">
          <button data-action="select" data-id="${escapeHtml(finding.id)}">Im Dokument zeigen</button>
          <button data-action="preferred" data-id="${escapeHtml(finding.id)}">Preferred</button>
          <button data-action="fallback" data-id="${escapeHtml(finding.id)}">Fallback</button>
          <button data-action="triage" data-id="${escapeHtml(finding.id)}">${escapeHtml(triage)}</button>
        </div>`;
      section.appendChild(card);
    }
    container.appendChild(section);
  }
  $("summary").textContent = state.findings.length
    ? `${state.findings.length} Befunde in ${PILLAR_ORDER.filter((p) => groups[p].length).length} Pillars.`
    : "Keine Befunde im geprüften Umfang.";
}

async function readDocumentText() {
  return Word.run(async (context) => {
    const body = context.document.body;
    body.load("text");
    await context.sync();
    return body.text;
  });
}

async function analyze() {
  try {
    renderStatus("Lese Dokument …");
    const text = await readDocumentText();
    if (!text || !text.trim()) {
      renderStatus("Das Dokument enthält keinen Text.", "warn");
      return;
    }
    if (state.matterId) validateMatterId(state.matterId);
    renderStatus("Analysiere …");
    const response = await fetch(`${state.server}/api/v1/analyze`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(buildAnalyzeRequest({
        text,
        profile: $("profile").value || "default",
        context: {},
        matterId: state.matterId,
        playbook: state.playbook || undefined,
      })),
    });
    if (!response.ok) throw new Error(`Server antwortet mit HTTP ${response.status}.`);
    const result = await response.json();
    state.findings = result.findings || [];
    state.triage.clear();
    renderFindings();
    renderStatus(`${state.findings.length} Befunde · Score ${result.riskScore}/100 · ${result.engine || "server"}.`);
  } catch (error) {
    renderStatus(`Fehler: ${error.message}`, "error");
  }
}

async function selectFinding(id) {
  const finding = state.findings.find((f) => f.id === id);
  if (!finding) return;
  const needle = (finding.excerpt || "").slice(0, 120);
  if (!needle) return;
  await Word.run(async (context) => {
    const results = context.document.body.search(needle, { matchCase: false, matchWholeWord: false });
    results.load("items");
    await context.sync();
    if (!results.items.length) {
      renderStatus("Fundstelle im Dokument nicht gefunden (Formatierung geändert?).", "warn");
      return;
    }
    const range = results.items[0];
    range.select();
    range.font.highlightColor = "yellow";
    await context.sync();
  });
}

async function applyRedline(id, tier) {
  const finding = state.findings.find((f) => f.id === id);
  if (!finding) return;
  let payload;
  try {
    payload = buildRedline(finding, tier);
  } catch (error) {
    renderStatus(error.message, "error");
    return;
  }
  await Word.run(async (context) => {
    const previousMode = context.document.changeTrackingMode;
    context.document.changeTrackingMode = "trackAll";
    const results = context.document.body.search((finding.excerpt || "").slice(0, 120), { matchCase: false });
    results.load("items");
    await context.sync();
    if (!results.items.length) {
      context.document.changeTrackingMode = previousMode;
      renderStatus("Fundstelle nicht gefunden; kein Redline eingefügt.", "warn");
      return;
    }
    const range = results.items[0];
    range.insertText(payload.text, "Replace");
    range.insertComment(payload.comment);
    context.document.changeTrackingMode = previousMode;
    await context.sync();
  });
  renderStatus(`${tier}-Redline als Track Change mit Randkommentar eingefügt.`);
}

function bindEvents() {
  $("analyze").addEventListener("click", analyze);
  $("server").value = state.server;
  $("matterId").value = state.matterId;
  $("server").addEventListener("change", (event) => {
    state.server = event.target.value.replace(/\/$/, "");
    localStorage.setItem("clauselens.server", state.server);
  });
  $("matterId").addEventListener("change", (event) => {
    try {
      state.matterId = validateMatterId(event.target.value);
      localStorage.setItem("clauselens.matterId", state.matterId);
      renderStatus("Mandat-ID gespeichert.");
    } catch (error) {
      renderStatus(error.message, "error");
    }
  });
  $("findings").addEventListener("click", (event) => {
    const button = event.target.closest("button[data-action]");
    if (!button) return;
    const id = button.dataset.id;
    if (button.dataset.action === "select") selectFinding(id);
    else if (button.dataset.action === "triage") {
      const current = state.triage.get(id) || "open";
      state.triage.set(id, nextTriage(current));
      renderFindings();
    } else applyRedline(id, button.dataset.action);
  });
}

Office.onReady(() => {
  bindEvents();
  renderStatus("Bereit. Server: " + state.server);
});
