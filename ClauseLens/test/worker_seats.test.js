"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { createHmac, generateKeyPairSync } from "node:crypto";
import worker, { generateLicense, keyIdOf, seatLimitForTier } from "../worker/index.js";

const BASE = "https://license.test";
const LICENSE_SECRET = "seat-ledger-secret";
const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const SIGNING_KEY = privateKey.export({ type: "pkcs8", format: "der" }).toString("base64");

/** Minimal in-memory stand-in for a Cloudflare KV namespace. */
class FakeKV {
  constructor() {
    this.store = new Map();
  }

  async get(name, type) {
    if (!this.store.has(name)) return null;
    const value = this.store.get(name);
    return type === "json" ? JSON.parse(value) : value;
  }

  async put(name, value) {
    this.store.set(name, String(value));
  }

  async delete(name) {
    this.store.delete(name);
  }

  async list({ prefix = "" } = {}) {
    const names = [...this.store.keys()].filter((name) => name.startsWith(prefix)).sort();
    return { keys: names.map((name) => ({ name })), list_complete: true, cursor: undefined };
  }

  size() {
    return this.store.size;
  }
}

function envWith(kv = new FakeKV(), extra = {}) {
  const env = { LICENSE_SECRET, LICENSE_SIGNING_KEY: SIGNING_KEY, ...extra };
  if (kv) env.SEATS = kv;
  return env;
}

function verify(body, env) {
  return worker.fetch(
    new Request(BASE + "/api/v1/seats/verify", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    }),
    env,
  );
}

function deactivate(body, env) {
  return worker.fetch(
    new Request(BASE + "/api/v1/seats/deactivate", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    }),
    env,
  );
}

function newKey(tier = "pro") {
  return generateLicense({ tier, licensee: "Kanzlei Test", expiresAt: "2099-12-31", secret: LICENSE_SECRET });
}

test("seat ledger: tier limits match the licence tiers", () => {
  assert.equal(seatLimitForTier("community"), 1);
  assert.equal(seatLimitForTier("pro"), 1);
  assert.equal(seatLimitForTier("team"), 5);
  assert.equal(seatLimitForTier("enterprise"), null);
  assert.equal(seatLimitForTier("unbekannt"), 1);
});

test("seat ledger: keyId is stable and does not contain the key", async () => {
  const key = await newKey();
  const id = await keyIdOf(key);
  assert.match(id, /^[0-9a-f]{32}$/);
  assert.equal(id, await keyIdOf(key));
  assert.ok(!id.includes(key));
  assert.notEqual(id, await keyIdOf(key + "x"));
});

test("seat ledger: a Pro key seats exactly one machine", async () => {
  const key = await newKey("pro");
  const env = envWith();

  const first = await verify({ email: "a@example.com", licenseKey: key, machineId: "machine-a" }, env);
  assert.equal(first.status, 200);
  const firstBody = await first.json();
  assert.equal(firstBody.valid, true);
  assert.equal(firstBody.seatLedger, "kv");
  assert.equal(firstBody.seatsUsed, 1);
  assert.equal(firstBody.seatLimit, 1);
  assert.match(firstBody.seatId, /^seat_[0-9a-f]{8}$/);

  const second = await verify({ licenseKey: key, machineId: "machine-b" }, env);
  assert.equal(second.status, 409);
  const secondBody = await second.json();
  assert.match(secondBody.error, /Seats/);
  assert.equal(secondBody.seatsUsed, 1);
  assert.equal(secondBody.seatLimit, 1);

  // Re-activation on the same machine is idempotent and must not consume a seat.
  const again = await verify({ licenseKey: key, machineId: "machine-a" }, env);
  assert.equal(again.status, 200);
  const againBody = await again.json();
  assert.equal(againBody.seatsUsed, 1);
  assert.equal(againBody.seatId, firstBody.seatId);
});

test("seat ledger: a Team key seats five machines and rejects the sixth", async () => {
  const key = await newKey("team");
  const env = envWith();

  for (let i = 1; i <= 5; i += 1) {
    const res = await verify({ licenseKey: key, machineId: `machine-${i}` }, env);
    assert.equal(res.status, 200, `machine ${i} should get a seat`);
    assert.equal((await res.json()).seatsUsed, i);
  }

  const sixth = await verify({ licenseKey: key, machineId: "machine-6" }, env);
  assert.equal(sixth.status, 409);
});

test("seat ledger: an Enterprise key has no seat limit", async () => {
  const key = await newKey("enterprise");
  const env = envWith();

  for (let i = 1; i <= 8; i += 1) {
    const res = await verify({ licenseKey: key, machineId: `ent-${i}` }, env);
    assert.equal(res.status, 200);
  }
  const body = await (await verify({ licenseKey: key, machineId: "ent-9" }, env)).json();
  assert.equal(body.seatLimit, null);
  assert.equal(body.seatsUsed, 9);
});

test("seat ledger: logout releases the seat for another machine", async () => {
  const key = await newKey("pro");
  const env = envWith();

  assert.equal((await verify({ licenseKey: key, machineId: "machine-a" }, env)).status, 200);
  assert.equal((await verify({ licenseKey: key, machineId: "machine-b" }, env)).status, 409);

  const released = await deactivate({ licenseKey: key, machineId: "machine-a" }, env);
  assert.equal(released.status, 200);
  const releasedBody = await released.json();
  assert.equal(releasedBody.released, true);
  assert.equal(releasedBody.seatsUsed, 0);

  const moved = await verify({ licenseKey: key, machineId: "machine-b" }, env);
  assert.equal(moved.status, 200, "the freed seat must be usable by another machine");
});

test("seat ledger: releasing an unknown machine is not an error", async () => {
  const key = await newKey("pro");
  const env = envWith();

  const res = await deactivate({ licenseKey: key, machineId: "never-activated" }, env);
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.released, false);
  assert.match(body.message, /kein Seat/);
});

test("seat ledger: deactivate rejects bad signatures and forwards Polar seats", async () => {
  const key = await newKey("pro");
  const env = envWith();
  const tampered = key.slice(0, -1) + (key.endsWith("a") ? "b" : "a");

  const res = await deactivate({ licenseKey: tampered, machineId: "machine-a" }, env);
  assert.equal(res.status, 401);

  const missing = await deactivate({ licenseKey: key }, env);
  assert.equal(missing.status, 400);

  // Polar keys keep their activation in Polar; logout must release it there.
  const calls = [];
  let nextStatus = 200;
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    calls.push({ url: String(url), body: JSON.parse(init.body) });
    return new Response(JSON.stringify(nextStatus === 200 ? { id: "act_1" } : { detail: "not found" }), {
      status: nextStatus,
      headers: { "Content-Type": "application/json" },
    });
  };
  try {
    const polarEnv = envWith();
    const forwarded = await deactivate(
      { licenseKey: "POLAR-KEY-123", machineId: "machine-a", seatId: "act_1" },
      polarEnv
    );
    assert.equal(forwarded.status, 200);
    assert.deepEqual(await forwarded.json(), { released: true, seatLedger: "polar" });
    assert.equal(calls.length, 1);
    assert.match(calls[0].url, /\/license-keys\/deactivate$/);
    assert.equal(calls[0].body.key, "POLAR-KEY-123");
    assert.ok(calls[0].body.organization_id, "Polar verlangt organization_id");
    // Polar's /deactivate identifies the activation, not the label.
    assert.equal(calls[0].body.activation_id, "act_1");
    assert.equal("label" in calls[0].body, false, "label is an /activate field and must not be sent");

    // Without the activation id the worker must refuse loudly: Polar would
    // answer 422 and the seat would silently stay booked.
    calls.length = 0;
    const noId = await deactivate({ licenseKey: "POLAR-KEY-123", machineId: "machine-a" }, polarEnv);
    assert.equal(noId.status, 400);
    assert.equal(calls.length, 0, "no Polar call without an activation id");
    assert.match((await noId.json()).error, /Aktivierungs-ID/);

    // Nothing to release is not an error for the customer.
    nextStatus = 404;
    const alreadyFree = await deactivate(
      { licenseKey: "POLAR-KEY-456", machineId: "machine-b", seatId: "act_2" },
      polarEnv
    );
    assert.equal(alreadyFree.status, 200);
    assert.deepEqual(await alreadyFree.json(), {
      released: false,
      seatLedger: "polar",
      message: "Polar meldet keine offene Aktivierung für diesen Schlüssel; der Seat ist bereits frei.",
    });
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("seat ledger: without a SEATS binding verification fails closed", async () => {
  const key = await newKey("pro");

  // Production: an unbound ledger must not hand out unlimited seats.
  const closed = await verify({ licenseKey: key, machineId: "machine-a" }, envWith(null));
  assert.equal(closed.status, 503);
  assert.match((await closed.json()).error, /SEATS-Binding fehlt/);

  // Unit tests opt in explicitly; even then the response says seats are untracked.
  const env = envWith(null, { ALLOW_STATELESS_TEST: "1" });
  assert.equal((await verify({ licenseKey: key, machineId: "machine-a" }, env)).status, 200);
  const second = await verify({ licenseKey: key, machineId: "machine-b" }, env);
  assert.equal(second.status, 200);
  const body = await second.json();
  assert.equal(body.seatLedger, "not-configured");
  assert.equal(body.seatsUsed, undefined);

  const deact = await deactivate({ licenseKey: key, machineId: "machine-a" }, env);
  assert.equal(deact.status, 503);
});

const WEBHOOK_SECRET = "whsec_" + Buffer.from("seat-ledger-webhook-secret").toString("base64");

function webhookHeaders(raw, id) {
  const timestamp = Math.floor(Date.now() / 1000);
  const signature = createHmac("sha256", Buffer.from(WEBHOOK_SECRET.slice(6), "base64"))
    .update(`${id}.${timestamp}.${raw}`)
    .digest("base64");
  return {
    "Content-Type": "application/json",
    "webhook-id": id,
    "webhook-timestamp": String(timestamp),
    "webhook-signature": "v1," + signature,
  };
}

function webhook(raw, env, id = "msg_1") {
  return worker.fetch(
    new Request(BASE + "/api/v1/webhook/polar", {
      method: "POST",
      headers: webhookHeaders(raw, id),
      body: raw,
    }),
    env,
  );
}

function orderEvent(orderId) {
  return JSON.stringify({
    type: "order.created",
    data: {
      id: orderId,
      customer: { email: "kunde@example.com", name: "Kunde GmbH" },
      product: { name: "ClauseLens Pro" },
    },
  });
}

test("seat ledger: a refund revokes the key and frees its seats", async () => {
  const kv = new FakeKV();
  const env = envWith(kv, { POLAR_WEBHOOK_SECRET: WEBHOOK_SECRET });

  const created = await webhook(orderEvent("ord_refund_1"), env, "msg_order");
  assert.equal(created.status, 200);
  const { licenseKey } = await created.json();
  assert.match(licenseKey, /^CL-PRO-/);

  // The key is registered and seated.
  assert.equal((await verify({ licenseKey, machineId: "machine-a" }, env)).status, 200);

  const refunded = await webhook(
    JSON.stringify({ type: "order.refunded", data: { id: "ord_refund_1" } }),
    env,
    "msg_refund",
  );
  assert.equal(refunded.status, 200);
  const refundBody = await refunded.json();
  assert.equal(refundBody.revoked, true);
  assert.equal(refundBody.releasedSeats, 1);

  // The same machine is now refused, and so is a new one.
  const afterSame = await verify({ licenseKey, machineId: "machine-a" }, env);
  assert.equal(afterSame.status, 403);
  assert.match((await afterSame.json()).error, /widerrufen/);
  assert.equal((await verify({ licenseKey, machineId: "machine-b" }, env)).status, 403);
});

test("seat ledger: a cancellation revokes through an explicit key in metadata", async () => {
  const kv = new FakeKV();
  const env = envWith(kv, { POLAR_WEBHOOK_SECRET: WEBHOOK_SECRET });
  const licenseKey = await newKey("team");

  assert.equal((await verify({ licenseKey, machineId: "machine-a" }, env)).status, 200);

  const cancelled = await webhook(
    JSON.stringify({
      type: "subscription.canceled",
      data: { id: "sub_1", metadata: { license_key: licenseKey } },
    }),
    env,
    "msg_cancel",
  );
  assert.equal(cancelled.status, 200);
  const body = await cancelled.json();
  assert.equal(body.revoked, true);
  assert.equal(body.releasedSeats, 1);

  assert.equal((await verify({ licenseKey, machineId: "machine-a" }, env)).status, 403);
});

test("seat ledger: a refund for an unknown order is acknowledged but changes nothing", async () => {
  const env = envWith(new FakeKV(), { POLAR_WEBHOOK_SECRET: WEBHOOK_SECRET });
  const res = await webhook(
    JSON.stringify({ type: "order.refunded", data: { id: "ord_unknown" } }),
    env,
    "msg_unknown",
  );
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.revoked, false);
  assert.match(body.reason, /kein Lizenzschlüssel/);
});

test("seat ledger: revocation needs the SEATS binding instead of failing silently", async () => {
  const env = envWith(null, { POLAR_WEBHOOK_SECRET: WEBHOOK_SECRET });
  const res = await webhook(
    JSON.stringify({ type: "order.refunded", data: { id: "ord_x" } }),
    env,
    "msg_no_kv",
  );
  assert.equal(res.status, 503);
});
