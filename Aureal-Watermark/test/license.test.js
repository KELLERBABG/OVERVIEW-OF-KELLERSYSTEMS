import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import {
  maskKey,
  getLicenseStoragePath,
  saveLocalLicense,
  loadLocalLicense,
  clearLocalLicense,
  getLicenseStatus,
  validatePolarKey,
  activatePolarKey,
  refreshLocalLicense,
  LICENSE_CHECK_TTL_MS,
  POLAR_ORGANIZATION_ID
} from "../src/license.js";

// Every storage test runs against a temp file: the real ~/.aureal/license.json is
// never read, overwritten or cleared by the suite.
async function withTempLicense(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aureal-license-"));
  const file = path.join(dir, "license.json");
  const previous = process.env.AUREAL_LICENSE_PATH;
  process.env.AUREAL_LICENSE_PATH = file;
  try {
    await fn({ dir, file });
  } finally {
    if (previous === undefined) delete process.env.AUREAL_LICENSE_PATH;
    else process.env.AUREAL_LICENSE_PATH = previous;
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

async function withFetch(impl, fn) {
  const original = globalThis.fetch;
  globalThis.fetch = impl;
  try {
    return await fn();
  } finally {
    globalThis.fetch = original;
  }
}

const jsonResponse = (status, body) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

const cachedRecord = (overrides = {}) => ({
  key: "TEST-KEY-XYZ-12345678",
  displayKey: "****-12345678",
  status: "granted",
  customerEmail: "producer@studio.test",
  activatedAt: "2020-01-01T00:00:00.000Z",
  lastCheckedAt: "2020-01-01T00:00:00.000Z",
  expiresAt: null,
  organizationId: POLAR_ORGANIZATION_ID,
  ...overrides
});

test("license: maskKey properly obfuscates sensitive parts", () => {
  assert.equal(maskKey("44BC1AAD-F724-47CD-AAB7-D7CDF7E976D5"), "****-F7E976D5");
  assert.equal(maskKey("SHORT"), "****");
  assert.equal(maskKey(""), "****");
});

test("license: offline cache round-trip keeps the key needed for revalidation", async () => {
  await withTempLicense(async ({ file }) => {
    saveLocalLicense(cachedRecord());
    const loaded = loadLocalLicense();
    assert.ok(loaded);
    assert.equal(loaded.key, "TEST-KEY-XYZ-12345678");
    assert.equal(loaded.status, "granted");
    assert.equal(loaded.customerEmail, "producer@studio.test");

    if (process.platform !== "win32") {
      assert.equal(fs.statSync(file).mode & 0o777, 0o600, "cache is owner-only");
    }

    const st = getLicenseStatus();
    assert.equal(st.isLicensed, true);
    assert.equal(st.customer, "producer@studio.test");
    assert.equal(st.displayKey, "****-12345678");
    assert.equal(Object.prototype.hasOwnProperty.call(st, "key"), false, "status never exposes the raw key");

    clearLocalLicense();
    assert.equal(loadLocalLicense(), null);
    assert.equal(getLicenseStatus().isLicensed, false);
  });
});

test("license: status falls back to community for an expired record", async () => {
  await withTempLicense(async () => {
    saveLocalLicense(cachedRecord({ expiresAt: "2020-01-02T00:00:00.000Z" }));
    assert.equal(loadLocalLicense(), null);
    assert.equal(getLicenseStatus().isLicensed, false);
  });
});

test("license: validatePolarKey rejects blank key without a request", async () => {
  let calls = 0;
  await withFetch(async () => {
    calls += 1;
    throw new Error("must not be called");
  }, async () => {
    const res = await validatePolarKey("");
    assert.equal(res.valid, false);
    assert.match(res.error, /empty/i);
    assert.equal(calls, 0);
  });
});

test("license: a revoked key is a definitive refusal (404), a network error is not", async () => {
  await withFetch(
    async () => jsonResponse(404, { detail: "License key is no longer active." }),
    async () => {
      const res = await validatePolarKey("KEY-XYZ");
      assert.equal(res.valid, false);
      assert.equal(res.definitive, true);
      assert.equal(res.httpStatus, 404);
      assert.match(res.error, /no longer active/i);
    }
  );

  await withFetch(async () => {
    throw new TypeError("fetch failed");
  }, async () => {
    const res = await validatePolarKey("KEY-XYZ");
    assert.equal(res.valid, false);
    assert.equal(res.definitive, false);
    assert.equal(res.httpStatus, 0);
  });
});

test("license: 400/403/422 are not definitive refusals", async () => {
  for (const status of [400, 403, 422]) {
    await withFetch(async () => jsonResponse(status, { detail: "request rejected" }), async () => {
      const res = await validatePolarKey("KEY-XYZ");
      assert.equal(res.valid, false);
      assert.equal(res.httpStatus, status);
      assert.equal(res.definitive, false, `HTTP ${status} must not clear the cache`);
    });
  }
});

test("license: 400/403/422 keep a working cached licence", async () => {
  for (const status of [400, 403, 422]) {
    await withTempLicense(async ({ file }) => {
      saveLocalLicense(cachedRecord());
      await withFetch(async () => jsonResponse(status, { detail: "usage limit exceeded" }), async () => {
        const res = await refreshLocalLicense();
        assert.equal(res.status, "unavailable", `HTTP ${status} keeps the record`);
      });
      assert.equal(fs.existsSync(file), true, `cache kept after HTTP ${status}`);
      assert.equal(loadLocalLicense().lastCheckedAt, "2020-01-01T00:00:00.000Z");
      assert.equal(getLicenseStatus().isLicensed, true);
    });
  }
});

test("license: an explicit revoked/disabled status clears the cache", async () => {
  for (const status of ["revoked", "disabled"]) {
    await withTempLicense(async ({ file }) => {
      saveLocalLicense(cachedRecord());
      await withFetch(
        async () => jsonResponse(200, { status, detail: `license key is ${status}` }),
        async () => {
          const res = await refreshLocalLicense();
          assert.equal(res.status, "revoked", `explicit ${status} is definitive`);
        }
      );
      assert.equal(fs.existsSync(file), false);
      assert.equal(getLicenseStatus().isLicensed, false);
    });
  }
});

test("license: refresh clears a revoked cached licence back to community", async () => {
  await withTempLicense(async ({ file }) => {
    saveLocalLicense(cachedRecord());
    await withFetch(
      async () => jsonResponse(404, { detail: "License key is no longer active." }),
      async () => {
        const res = await refreshLocalLicense();
        assert.equal(res.status, "revoked");
        assert.equal(res.record, null);
      }
    );
    assert.equal(fs.existsSync(file), false, "revoked cache file is removed");
    assert.equal(loadLocalLicense(), null);
    assert.equal(getLicenseStatus().isLicensed, false);
  });
});

test("license: refresh keeps the cached licence when Polar is unreachable", async () => {
  await withTempLicense(async () => {
    saveLocalLicense(cachedRecord());
    await withFetch(async () => {
      throw new TypeError("fetch failed");
    }, async () => {
      const res = await refreshLocalLicense();
      assert.equal(res.status, "unavailable");
      assert.ok(res.error);
    });

    const loaded = loadLocalLicense();
    assert.equal(loaded.lastCheckedAt, "2020-01-01T00:00:00.000Z", "timestamp not advanced on failure");
    assert.equal(getLicenseStatus().isLicensed, true);
  });
});

test("license: a fresh record is not re-checked", async () => {
  await withTempLicense(async () => {
    saveLocalLicense(cachedRecord({ lastCheckedAt: new Date().toISOString() }));
    let calls = 0;
    await withFetch(async () => {
      calls += 1;
      throw new Error("must not be called");
    }, async () => {
      const res = await refreshLocalLicense();
      assert.equal(res.status, "fresh");
    });
    assert.equal(calls, 0);
    assert.equal(getLicenseStatus().isLicensed, true);
  });
});

test("license: a record predating key retention cannot be revalidated online", async () => {
  await withTempLicense(async () => {
    saveLocalLicense(cachedRecord({ key: undefined, displayKey: "****-LEGACY00" }));
    let calls = 0;
    await withFetch(async () => {
      calls += 1;
      throw new Error("must not be called");
    }, async () => {
      const res = await refreshLocalLicense();
      assert.equal(res.status, "unverifiable");
    });
    assert.equal(calls, 0);
    assert.equal(getLicenseStatus().isLicensed, true, "legacy licences are not punished");
  });
});

test("license: refresh sends the activation id and stores the fresh status", async () => {
  await withTempLicense(async () => {
    saveLocalLicense(cachedRecord({ activationId: "act-123" }));
    let sent = null;
    await withFetch(async (url, init) => {
      sent = JSON.parse(init.body);
      return jsonResponse(200, {
        status: "granted",
        display_key: "****-ABCDEFGH",
        customer: { email: "new@studio.test" },
        expires_at: null
      });
    }, async () => {
      const res = await refreshLocalLicense();
      assert.equal(res.status, "valid");
    });

    assert.equal(sent.key, "TEST-KEY-XYZ-12345678");
    assert.equal(sent.activation_id, "act-123");

    const loaded = loadLocalLicense();
    assert.equal(loaded.customerEmail, "new@studio.test");
    assert.equal(loaded.displayKey, "****-ABCDEFGH");
    assert.ok(Date.parse(loaded.lastCheckedAt) > Date.parse("2020-01-01T00:00:00.000Z"));
    assert.ok(Date.now() - Date.parse(loaded.lastCheckedAt) < LICENSE_CHECK_TTL_MS);
  });
});

test("license: a refused activation does not fall back to validation", async () => {
  await withTempLicense(async () => {
    const calls = [];
    await withFetch(async (url) => {
      calls.push(url);
      return jsonResponse(403, { detail: "License key is revoked" });
    }, async () => {
      const res = await activatePolarKey("REVOKED-KEY-0001");
      assert.equal(res.success, false);
      assert.match(res.error, /revoked/i);
      assert.equal(res.httpStatus, 403);
    });

    assert.equal(calls.length, 1, "activation only; validation is not a substitute");
    assert.match(calls[0], /license-keys\/activate$/);
    assert.equal(loadLocalLicense(), null, "nothing cached for a refused key");
  });
});

test("license: activation caches the activation id from the nested response", async () => {
  await withTempLicense(async () => {
    await withFetch(
      async () =>
        jsonResponse(200, {
          id: "act-999",
          license_key_id: "lk-999",
          label: "test-machine",
          license_key: {
            id: "lk-999",
            status: "granted",
            display_key: "****-ZZZZZZZZ",
            customer: { email: "buyer@studio.test" },
            benefit_id: "benefit-1",
            expires_at: null
          }
        }),
      async () => {
        const res = await activatePolarKey("KEY-ZZZZ", "test-machine");
        assert.equal(res.success, true);
        assert.equal(res.license.activationId, "act-999");
        assert.equal(res.license.status, "granted");
      }
    );

    const loaded = loadLocalLicense();
    assert.equal(loaded.key, "KEY-ZZZZ");
    assert.equal(loaded.activationId, "act-999");
    assert.equal(loaded.customerEmail, "buyer@studio.test");
    assert.ok(loaded.lastCheckedAt, "activation immediately counts as checked");
    assert.equal(getLicenseStoragePath(), process.env.AUREAL_LICENSE_PATH);
  });
});
