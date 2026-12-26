"use strict";

import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, sign as cryptoSign } from "node:crypto";
import { mkdtempSync, readFileSync, writeFileSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

import {
  signLicence,
  verifyLicence,
  parseLicenceFile,
  PRODUCT_ID,
} from "../src/ed25519-licence.js";
import {
  ROLES,
  authorize,
  assertAuthorized,
  verifyOidcToken,
  verifySamlResponse,
  parseJwt,
} from "../src/enterprise-auth.js";
import {
  appendAuditEntry,
  verifyAuditLog,
  toCef,
} from "../src/audit-log.js";
import { validateBranding, renderReport } from "../packages/reports/src/index.js";

test("ed25519 licence: signed offline certificate verifies and is machine-bound", () => {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const payload = {
    licenceId: "ENT-2026-001",
    product: PRODUCT_ID,
    customer: "Kanzlei Muster",
    seats: 25,
    features: ["dora", "ma_spa", "word-addin"],
    notBefore: "2026-01-01T00:00:00Z",
    expiresAt: "2027-01-01T00:00:00Z",
    machineId: "machine-a",
  };
  const licence = signLicence(payload, privateKey.export({ type: "pkcs8", format: "pem" }));
  const publicPem = publicKey.export({ type: "spki", format: "pem" });

  const valid = verifyLicence(licence, publicPem, { now: "2026-06-01T00:00:00Z", machineId: "machine-a" });
  assert.equal(valid.valid, true);
  assert.equal(valid.claims.seats, 25);
  assert.ok(valid.daysRemaining > 0);

  const wrongMachine = verifyLicence(licence, publicPem, { now: "2026-06-01T00:00:00Z", machineId: "machine-b" });
  assert.equal(wrongMachine.valid, false);
  assert.equal(wrongMachine.code, "LICENCE_MACHINE");

  const expired = verifyLicence(licence, publicPem, { now: "2027-06-01T00:00:00Z" });
  assert.equal(expired.valid, false);
  assert.equal(expired.code, "LICENCE_EXPIRED");

  const tampered = { ...licence, payload: { ...payload, seats: 999 } };
  assert.equal(verifyLicence(tampered, publicPem, { now: "2026-06-01T00:00:00Z" }).code, "LICENCE_SIGNATURE");
});

test("ed25519 licence: wrong product and malformed file fail closed", () => {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const publicPem = publicKey.export({ type: "spki", format: "pem" });
  const licence = signLicence(
    { licenceId: "X", product: "other-product", expiresAt: "2030-01-01T00:00:00Z" },
    privateKey.export({ type: "pkcs8", format: "pem" })
  );
  assert.equal(verifyLicence(licence, publicPem).code, "LICENCE_PRODUCT");
  assert.throws(() => parseLicenceFile("{nope"), /kein JSON/);
});

test("RBAC: every role has the expected boundary", () => {
  assert.equal(authorize("admin", "anything:at:all"), true);
  assert.equal(authorize("partner", "playbook:write"), false);
  assert.equal(authorize("knowledge_lawyer", "playbook:write"), true);
  assert.equal(authorize("associate", "export:pdf"), true);
  assert.equal(authorize("auditor", "analysis:run"), false);
  assert.equal(authorize("auditor", "audit:read"), true);
  assert.throws(() => assertAuthorized("auditor", "playbook:write"), /darf/);
  assert.throws(() => authorize("nope", "analysis:read"), /Unbekannte Rolle/);
  assert.ok(Object.keys(ROLES).length === 5);
});

function makeJwt({ payload, privateKey, kid = "k1", alg = "RS256" }) {
  const header = { alg, typ: "JWT", kid };
  const encode = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const input = `${encode(header)}.${encode(payload)}`;
  const signature = cryptoSign("RSA-SHA256", Buffer.from(input), privateKey).toString("base64url");
  return `${input}.${signature}`;
}

test("OIDC: RS256 token is verified against JWKS, iss, aud and exp", () => {
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const jwk = publicKey.export({ format: "jwk" });
  const jwks = { keys: [{ ...jwk, kid: "k1", alg: "RS256", use: "sig" }] };
  const now = Date.now();
  const token = makeJwt({
    privateKey,
    payload: {
      iss: "https://idp.example",
      aud: "clauselens",
      sub: "user-1",
      email: "partner@kanzlei.example",
      role: "partner",
      exp: Math.floor(now / 1000) + 600,
      iat: Math.floor(now / 1000),
    },
  });
  const verified = verifyOidcToken(token, { issuer: "https://idp.example", audience: "clauselens", jwks, now });
  assert.equal(verified.valid, true);
  assert.equal(verified.role, "partner");
  assert.equal(parseJwt(token).header.kid, "k1");

  const wrongAudience = makeJwt({
    privateKey,
    payload: {
      iss: "https://idp.example",
      aud: "someone-else",
      sub: "user-1",
      exp: Math.floor(now / 1000) + 600,
    },
  });
  assert.throws(
    () => verifyOidcToken(wrongAudience, { issuer: "https://idp.example", audience: "clauselens", jwks, now }),
    /Audience/
  );

  const expired = makeJwt({
    privateKey,
    payload: {
      iss: "https://idp.example",
      aud: "clauselens",
      sub: "user-1",
      exp: Math.floor(now / 1000) - 3600,
    },
  });
  assert.throws(
    () => verifyOidcToken(expired, { issuer: "https://idp.example", audience: "clauselens", jwks, now }),
    /abgelaufen/
  );
});

test("SAML: conditions are validated only with a trusted signature result", () => {
  const xml = `
    <saml:Assertion>
      <saml:Subject><saml:NameID>user@kanzlei.example</saml:NameID></saml:Subject>
      <saml:Conditions NotBefore="2026-01-01T00:00:00Z" NotOnOrAfter="2027-01-01T00:00:00Z">
        <saml:AudienceRestriction><saml:Audience>clauselens</saml:Audience></saml:AudienceRestriction>
      </saml:Conditions>
      <saml:AttributeStatement>
        <saml:Attribute Name="role"><saml:AttributeValue>associate</saml:AttributeValue></saml:Attribute>
      </saml:AttributeStatement>
    </saml:Assertion>`;
  const result = verifySamlResponse(xml, {
    audience: "clauselens",
    now: new Date("2026-06-01T00:00:00Z").getTime(),
    signatureVerified: true,
    roleAttribute: "role",
  });
  assert.equal(result.role, "associate");
  assert.throws(
    () => verifySamlResponse(xml, { audience: "clauselens", now: Date.now() }),
    /Signatur nicht durch einen vertrauenswürdigen Verifier/
  );
  assert.throws(
    () => verifySamlResponse(xml, {
      audience: "clauselens",
      now: new Date("2028-01-01T00:00:00Z").getTime(),
      signatureVerified: true,
    }),
    /abgelaufen/
  );
});

test("audit log: hash chain detects tampering and stores metadata only", () => {
  const tmp = mkdtempSync(path.join(tmpdir(), "cl-audit-"));
  try {
    const file = path.join(tmp, "audit.jsonl");
    const first = appendAuditEntry(file, {
      event: "analysis.completed",
      who: "partner@kanzlei.example",
      matterId: "M-2026-42",
      documentHash: "abc123",
      playbookVersion: "1.0.0",
      findingsCount: 7,
      exportedFormat: "pdf",
    }, { now: "2026-06-01T10:00:00Z" });
    appendAuditEntry(file, {
      event: "export.created",
      who: "partner@kanzlei.example",
      documentHash: "abc123",
      exportedFormat: "xlsx",
    }, { now: "2026-06-01T10:01:00Z" });

    const verified = verifyAuditLog(file);
    assert.equal(verified.valid, true);
    assert.equal(verified.entries, 2);
    assert.equal(first.seq, 1);

    assert.throws(
      () => appendAuditEntry(path.join(tmp, "x.jsonl"), { event: "x", text: "confidential clause" }),
      /keine Vertragsinhalte/
    );

    const cef = toCef(first);
    assert.match(cef, /^CEF:0\|ClauseLens\|ClauseLens\|3\.0\|analysis\.completed/);
    assert.match(cef, /cs1=M-2026-42/);
    assert.match(cef, /cs2=abc123/);

    const lines = readFileSync(file, "utf8").trim().split("\n");
    const tampered = { ...JSON.parse(lines[0]), findingsCount: 99 };
    writeFileSync(file, [JSON.stringify(tampered), lines[1]].join("\n") + "\n");
    const broken = verifyAuditLog(file);
    assert.equal(broken.valid, false);
    assert.match(broken.reason, /Hash/);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test("reports: branding is validated before it reaches the PDF generator", () => {
  assert.throws(() => validateBranding({ accentColor: "red" }), /Hex/);
  assert.throws(() => validateBranding({ logoPath: "logo.svg" }), /PNG|JPEG/);
  assert.throws(() => validateBranding({ firmName: "x".repeat(300) }), /überschreitet/);
  const branding = validateBranding({ firmName: "Kanzlei Muster", accentColor: "#1f6feb" });
  assert.equal(branding.accentColor, "#1f6feb");
  const pdf = renderReport({ riskScore: 0, riskLevel: "niedrig", findings: [], counts: { hoch: 0, mittel: 0, niedrig: 0 } }, "pdf", {
    branding,
  });
  assert.equal(pdf.binary, true);
  assert.ok(Buffer.isBuffer(pdf.content));
});

test("helm chart: deployment, licence mount and default-deny network policy exist", () => {
  const root = "deploy/helm/clauselens";
  assert.ok(existsSync(path.join(root, "Chart.yaml")));
  const chart = readFileSync(path.join(root, "Chart.yaml"), "utf8");
  assert.match(chart, /apiVersion: v2/);
  const deployment = readFileSync(path.join(root, "templates/deployment.yaml"), "utf8");
  assert.match(deployment, /secretName: \{\{ \.Values\.licence\.existingSecret \}\}/);
  assert.match(deployment, /securityContext:/);
  const policy = readFileSync(path.join(root, "templates/networkpolicy.yaml"), "utf8");
  assert.match(policy, /kind: NetworkPolicy/);
  assert.match(policy, /Egress/);
  assert.match(policy, /port: 53/);
  const values = readFileSync(path.join(root, "values.yaml"), "utf8");
  assert.match(values, /llmUrl: ""/);
  assert.match(values, /enabled: false/);
  assert.match(values, /runAsNonRoot: true/);
  assert.match(values, /readOnlyRootFilesystem: true/);
});

test("offline Ed25519 enterprise licence unlocks resolveActiveLicense and requireActiveAccount", async () => {
  const { resolveActiveLicense, requireActiveAccount, getMachineFingerprint } = await import("../src/account.js");
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const pubPem = publicKey.export({ type: "spki", format: "pem" });
  const privPem = privateKey.export({ type: "pkcs8", format: "pem" });
  const machineId = getMachineFingerprint();

  const licence = signLicence(
    {
      licenceId: "ENT-LIVE-1",
      product: PRODUCT_ID,
      licensee: "Musterkanzlei PartGmbB",
      machineId,
      expiresAt: "2099-12-31T23:59:59Z",
    },
    privPem
  );

  const prevLic = process.env.CLAUSELENS_ENTERPRISE_LICENCE;
  const prevPub = process.env.CLAUSELENS_ENTERPRISE_PUBLIC_KEY;
  try {
    process.env.CLAUSELENS_ENTERPRISE_LICENCE = JSON.stringify(licence);
    process.env.CLAUSELENS_ENTERPRISE_PUBLIC_KEY = pubPem;

    const resolved = resolveActiveLicense({ machineId });
    assert.equal(resolved.valid, true);
    assert.equal(resolved.tier, "enterprise");
    assert.equal(resolved.offlineEnterprise, true);

    const account = requireActiveAccount();
    assert.equal(account.tier, "enterprise");
    assert.equal(account.offlineEnterprise, true);

    // Tampered signature must fail closed instead of falling back.
    process.env.CLAUSELENS_ENTERPRISE_LICENCE = JSON.stringify({ ...licence, signature: "AAAA" });
    assert.equal(resolveActiveLicense({ machineId }).valid, false);
    assert.throws(() => requireActiveAccount(), /Signatur|ungültig/);
  } finally {
    if (prevLic === undefined) delete process.env.CLAUSELENS_ENTERPRISE_LICENCE;
    else process.env.CLAUSELENS_ENTERPRISE_LICENCE = prevLic;
    if (prevPub === undefined) delete process.env.CLAUSELENS_ENTERPRISE_PUBLIC_KEY;
    else process.env.CLAUSELENS_ENTERPRISE_PUBLIC_KEY = prevPub;
  }
});

test("enterprise server: OIDC + RBAC, playbook and astPack work end-to-end", async () => {
  const { createClauseLensServer } = await import("../src/server.js");
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const jwk = publicKey.export({ format: "jwk" });
  jwk.kid = "ent-k1";
  const now = Math.floor(Date.now() / 1000);

  const partnerToken = makeJwt({
    privateKey,
    kid: "ent-k1",
    payload: { iss: "https://idp.example", aud: "clauselens", sub: "partner-1", role: "partner", exp: now + 600 },
  });
  const auditorToken = makeJwt({
    privateKey,
    kid: "ent-k1",
    payload: { iss: "https://idp.example", aud: "clauselens", sub: "auditor-1", role: "auditor", exp: now + 600 },
  });

  const server = createClauseLensServer({
    oidc: { issuer: "https://idp.example", audience: "clauselens", jwks: { keys: [jwk] } },
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;
  try {
    const health = await fetch(`${base}/api/v1/health`);
    assert.equal(health.status, 200);

    const unauth = await fetch(`${base}/api/v1/analyze`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ text: "Die Haftung ist ausgeschlossen." }),
    });
    assert.equal(unauth.status, 401);

    const forbidden = await fetch(`${base}/api/v1/analyze`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${auditorToken}` },
      body: JSON.stringify({ text: "Die Haftung ist ausgeschlossen." }),
    });
    assert.equal(forbidden.status, 403);

    const ok = await fetch(`${base}/api/v1/analyze`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${partnerToken}` },
      body: JSON.stringify({
        text: "Die Haftung ist ausgeschlossen. Subunternehmer ohne Ausstieg und fehlende Exit-Strategie.",
        playbook: "b2b_saas_buyer",
        astPack: "dora",
      }),
    });
    assert.equal(ok.status, 200);
    const body = await ok.json();
    assert.equal(body.playbook.playbookId, "b2b_saas_buyer");
    assert.equal(body.ast.pack, "dora");
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});
