/**
 * Tarif, Arbeitsplätze und Prüflauf-Grenzen.
 *
 * Die Preisseite verkauft Starter (ein Vorhaben, zehn Prüfläufe), Professional
 * (unbegrenzt) und Team (drei Arbeitsplätze). Diese Tests halten fest, dass die
 * Anwendung dieselben Grenzen durchsetzt und dass ein Schlüssel ohne
 * zugeordneten benefit_id nichts behauptet.
 */
import test from "node:test";
import assert from "node:assert/strict";
import {
  activateLicenseKey,
  emptyState,
  projectQuota,
  recordRun,
  tierForLicense,
  tierLimits,
} from "../src/licensing.js";

const NOW = Date.parse("2026-10-02T10:00:00Z");

const TIERS = [
  { id: "starter", name: "Starter", benefitId: "benefit-starter", limits: { projects: 1, reruns: 10, seats: 1 } },
  { id: "pro", name: "Professional", benefitId: "benefit-pro", limits: { projects: null, reruns: null, seats: 1 } },
  { id: "buero", name: "Team", benefitId: "benefit-buero", limits: { projects: null, reruns: null, seats: 3 } },
];

const response = (body) => async () => ({ ok: true, status: 200, json: async () => body });

test("activateLicenseKey sends the device label and reads benefit and seats", async () => {
  let seen = null;
  const result = await activateLicenseKey(" key ", {
    now: NOW,
    label: "BauVisier-1234abcd",
    fetchImpl: async (url, init) => {
      seen = { url, body: JSON.parse(init.body) };
      return {
        ok: true,
        status: 200,
        json: async () => ({
          id: "activation-1",
          license_key: {
            id: "licence-1",
            benefit_id: "benefit-buero",
            limit_activations: 3,
            status: "granted",
            expires_at: "2027-10-02T00:00:00Z",
          },
        }),
      };
    },
  });

  assert.equal(result.valid, true);
  assert.match(seen.url, /license-keys\/activate$/);
  assert.equal(seen.body.key, "key");
  assert.equal(seen.body.label, "BauVisier-1234abcd");
  assert.equal(result.license.benefitId, "benefit-buero");
  assert.equal(result.license.seatLimit, 3);
  assert.equal(result.license.activationId, "activation-1");
});

test("activateLicenseKey tells a full seat list apart from a bad key", async () => {
  const full = await activateLicenseKey("k", { now: NOW, fetchImpl: async () => ({ ok: false, status: 422 }) });
  assert.equal(full.valid, false);
  assert.equal(full.reason, "seat-limit");

  const unknown = await activateLicenseKey("k", { now: NOW, fetchImpl: async () => ({ ok: false, status: 404 }) });
  assert.equal(unknown.valid, false);
  assert.equal(unknown.reason, "invalid");
});

test("a 403 is resolved against validate instead of reading as 'unreachable'", async () => {
  /* Polar answers 403 both for a used-up activation limit and for a benefit
     that has no activation limit at all. The key itself is valid in either
     case, so the licence must survive the second one. */
  const dispatcher = (activate, validateStatus, validateBody) => async (url) =>
    /license-keys\/activate$/.test(url)
      ? { ok: false, status: activate }
      : { ok: validateStatus === 200, status: validateStatus, json: async () => validateBody };

  const full = await activateLicenseKey("k", {
    now: NOW,
    fetchImpl: dispatcher(403, 200, { benefit_id: "benefit-buero", limit_activations: 3, status: "granted" }),
  });
  assert.equal(full.valid, false);
  assert.equal(full.reason, "seat-limit");

  const withoutActivations = await activateLicenseKey("k", {
    now: NOW,
    fetchImpl: dispatcher(403, 200, { benefit_id: "benefit-pro", limit_activations: null, status: "granted" }),
  });
  assert.equal(withoutActivations.valid, true, "a benefit without activations still yields a licence");
  assert.equal(withoutActivations.license.benefitId, "benefit-pro");
  assert.equal(withoutActivations.license.activationId, null);

  const revoked = await activateLicenseKey("k", { now: NOW, fetchImpl: dispatcher(403, 404, null) });
  assert.equal(revoked.valid, false);
  assert.equal(revoked.reason, "invalid");
});

test("tierForLicense does not guess a tier it cannot map", () => {
  assert.equal(tierForLicense({ benefitId: "benefit-pro" }, TIERS).id, "pro");
  assert.equal(tierForLicense({ benefitId: null }, TIERS), null);
  assert.equal(tierForLicense({ benefitId: "something-else" }, TIERS), null);
  assert.deepEqual(tierLimits(TIERS[0]), { projects: 1, reruns: 10, seats: 1 });
});

test("Starter: one project and ten runs, then the gate closes", () => {
  let state = {
    ...emptyState(NOW),
    license: { key: "k", validatedAt: NOW, expiresAt: null, benefitId: "benefit-starter" },
  };

  for (let run = 0; run < 10; run += 1) {
    const quota = projectQuota(state, { now: NOW, projectId: "a.dxf", tiers: TIERS });
    assert.equal(quota.allowed, true, `run ${run + 1} is within the pass`);
    state = recordRun(state, "a.dxf", NOW);
  }

  assert.equal(projectQuota(state, { now: NOW, projectId: "a.dxf", tiers: TIERS }).reason, "rerun-limit");
  assert.equal(projectQuota(state, { now: NOW, projectId: "b.dxf", tiers: TIERS }).reason, "project-limit");
});

test("Pro: no project or run cap", () => {
  let state = {
    ...emptyState(NOW),
    license: { key: "k", validatedAt: NOW, expiresAt: null, benefitId: "benefit-pro" },
  };
  for (let run = 0; run < 50; run += 1) state = recordRun(state, "a.dxf", NOW);

  assert.equal(projectQuota(state, { now: NOW, projectId: "a.dxf", tiers: TIERS }).allowed, true);
  assert.equal(projectQuota(state, { now: NOW, projectId: "z.dxf", tiers: TIERS }).allowed, true);
});

test("trial and locked states are decided before any tier", () => {
  const fresh = emptyState(NOW);
  assert.equal(projectQuota(fresh, { now: NOW + 1000, projectId: "a.dxf", tiers: TIERS }).reason, "trial");

  const expired = { ...emptyState(NOW - 20 * 86400000), license: null };
  assert.equal(projectQuota(expired, { now: NOW, projectId: "a.dxf", tiers: TIERS }).reason, "locked");
});
