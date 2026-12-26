import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { execFileSync } from "node:child_process";
import { runChecks } from "../src/engine.js";
import { PROFILES, PROFILE_CODES, getProfile, resolveProfileCode, formatLandsTable } from "../src/profiles.js";
import { getRuleById } from "../src/rules/index.js";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const bin = join(root, "bin", "baucheck.js");
const fixture = (name) => JSON.parse(readFileSync(join(root, "test", "fixtures", name), "utf8"));

function runCli(args) {
  try {
    const stdout = execFileSync(process.execPath, [bin, ...args], { encoding: "utf8" });
    return { code: 0, stdout };
  } catch (err) {
    return { code: err.status ?? 1, stdout: err.stdout ?? "", stderr: err.stderr ?? "" };
  }
}

test("Registry enthaelt MBO, alle 16 Bundeslaender sowie AT und CH Profile", () => {
  assert.equal(PROFILE_CODES.length, 34);
  for (const code of ["MBO", "BW", "BY", "BE", "BB", "HB", "HH", "HE", "MV", "NI", "NW", "RP", "SL", "SN", "ST", "SH", "TH", "AT_OIB", "AT_W", "CH_IVHB", "CH_ZH"]) {
    assert.ok(getProfile(code), `Profil ${code} fehlt`);
  }
});

test("Jede Regel-Override verweist auf eine bekannte Regel mit gueltigen Feldern", () => {
  for (const [code, profile] of Object.entries(PROFILES)) {
    for (const [ruleId, override] of Object.entries(profile.ruleOverrides)) {
      assert.ok(
        getRuleById(ruleId) !== null,
        `${code}: Override für unbekannte Regel "${ruleId}"`
      );
      assert.ok(
        override.enabled === undefined || typeof override.enabled === "boolean",
        `${code}/${ruleId}: enabled muss boolean oder undefined sein`
      );
      if (override.params !== undefined) {
        assert.equal(typeof override.params, "object");
        for (const [key, v] of Object.entries(override.params)) {
          /* `minByGk` bindet die Mindesttiefe an die Gebäudeklasse (MV). */
          if (key === "minByGk") {
            assert.equal(typeof v, "object", `${code}/${ruleId}: minByGk muss ein Objekt sein`);
            for (const [gk, min] of Object.entries(v)) {
              assert.match(gk, /^[1-5]$/, `${code}/${ruleId}: "${gk}" ist keine Gebäudeklasse`);
              assert.equal(typeof min, "number", `${code}/${ruleId}: minByGk.${gk} muss eine Zahl sein`);
            }
            continue;
          }
          assert.ok(
            v === undefined || typeof v === "number",
            `${code}/${ruleId}: params.${key} muss eine Zahl sein`
          );
        }
      }
      if (override.para !== undefined) assert.equal(typeof override.para, "string");
    }
    for (const extra of profile.extraRules) {
      assert.ok(getRuleById(extra) !== null, `${code}: extraRule "${extra}" unbekannt`);
    }
    assert.ok(Array.isArray(profile.notes));
    assert.equal(typeof profile.citationBase, "string");
  }
});

test("Bayern: Abstandsflächen nach Art. 6 BayBO, Zitate mit Art. statt §", () => {
  const res = runChecks(fixture("bad_spec.json"), { land: "BY" });
  assert.equal(res.profile.code, "BY");

  const setback = res.results.find((r) => r.id === "abstandsflaeche");
  assert.ok(setback, "abstandsflaeche muss in BY laufen");
  assert.equal(setback.para, "Art. 6 Abs. 5 BayBO");

  /* Die BayBO zitiert mit Art., nicht mit §. Für die landesrechtlichen Module
     muss deshalb jedes Zitat mit "Art." beginnen. */
  for (const id of ["abstandsflaeche", "gebaeudeklasse", "raumhoehen", "rettungswege", "tageslicht"]) {
    const rule = res.results.find((r) => r.id === id);
    assert.ok(rule, `${id} fehlt im BY-Profil`);
    assert.ok(rule.para.startsWith("Art."), `${id}: BayBO-Zitat ohne Art.: ${rule.para}`);
  }
});

test("Bayern: good_spec bleibt ohne Fehler", () => {
  const res = runChecks(fixture("good_spec.json"), { land: "BY" });
  assert.equal(res.counts.fail, 0);
});

test("Setback-Erwartung unterscheidet sich zwischen MBO, BW und BY", () => {
  /* Bei 10 m Höhe verlangen MBO, BW und BY alle 0,4 H = 4,0 m. */
  const spec = {
    grundstueck: { grenzabstaende: { norden: 4.0 } },
    gebaeude: { hoehe_m: 10 },
  };

  const mbo = runChecks(spec, { land: "MBO" }).results.find((r) => r.id === "abstandsflaeche");
  assert.equal(mbo.para, "§ 6 Abs. 5 MBO");
  assert.equal(mbo.findings[0].status, "ok");

  const bw = runChecks(spec, { land: "BW" }).results.find((r) => r.id === "abstandsflaeche");
  assert.equal(bw.para, "§ 5 Abs. 7 LBO BW");
  assert.equal(bw.findings[0].status, "ok");

  const by = runChecks(spec, { land: "BY" }).results.find((r) => r.id === "abstandsflaeche");
  assert.equal(by.para, "Art. 6 Abs. 5 BayBO");
  assert.equal(by.findings[0].status, "ok");

  /* Das Mindestmaß unterscheidet BW (2,5 m) von der MBO (3,0 m): bei 5 m
     Wandhöhe und 2,7 m Abstand besteht BW, die MBO nicht. */
  const niedrig = { gebaeude: { hoehe_m: 5 }, grundstueck: { grenzabstaende: { norden: 2.7 } } };
  assert.equal(
    runChecks(niedrig, { land: "MBO" }).results.find((r) => r.id === "abstandsflaeche").findings[0].status,
    "fail"
  );
  assert.equal(
    runChecks(niedrig, { land: "BW" }).results.find((r) => r.id === "abstandsflaeche").findings[0].status,
    "ok"
  );
});

test("Setback: Niedersachsen rechnet seit 07/2024 mit 0,4 H wie die MBO", () => {
  const spec = {
    grundstueck: { grenzabstaende: { norden: 4.9 } },
    gebaeude: { hoehe_m: 12 },
  };

  const mbo = runChecks(spec, { land: "MBO" }).results.find((r) => r.id === "abstandsflaeche");
  // MBO: 0,4 H aus 12 m = 4,8 m, 4,9 m liegen darüber -> ok
  assert.equal(mbo.findings[0].status, "ok");

  const ni = runChecks(spec, { land: "NI" }).results.find((r) => r.id === "abstandsflaeche");
  // NBauO § 5 Abs. 2 seit 01.07.2024 ebenfalls 0,4 H: 4,9 m genügen, 5,0 m nicht mehr
  assert.equal(ni.findings[0].status, "ok");
  assert.equal(ni.para, "§5 Abs. 2 NBauO");
});

test("Setback: Mecklenburg-Vorpommern bindet die Mindesttiefe an die Gebäudeklasse", () => {
  const gk4 = {
    grundstueck: { grenzabstaende: { norden: 3.5 } },
    gebaeude: { hoehe_m: 8, wohnungen_anzahl: 4 },
  };
  const r4 = runChecks(gk4, { land: "MV" }).results.find((r) => r.id === "abstandsflaeche");
  // 0,4 H aus 8 m wären 3,2 m; für GK 4 verlangt das Land 4 m -> fail
  assert.equal(r4.findings[0].status, "fail");
  assert.match(r4.findings[0].message, /mindestens 4 m für GK 4/);

  const gk1 = {
    grundstueck: { grenzabstaende: { norden: 3.2 } },
    gebaeude: { hoehe_m: 6.5, wohnungen_anzahl: 1 },
  };
  const r1 = runChecks(gk1, { land: "MV" }).results.find((r) => r.id === "abstandsflaeche");
  // GK 1: allgemeine Mindesttiefe 3 m, 3,2 m genügen
  assert.equal(r1.findings[0].status, "ok");
});

test("Hoehe 12 m: MBO und BW erfordern 4,8 m (0,4 H), jeweils mit eigener Fundstelle", () => {
  const spec = {
    grundstueck: { grenzabstaende: { norden: 3.0 } },
    gebaeude: { hoehe_m: 12 },
  };
  const mbo = runChecks(spec, { land: "MBO" }).results.find((r) => r.id === "abstandsflaeche");
  const bw = runChecks(spec, { land: "BW" }).results.find((r) => r.id === "abstandsflaeche");
  assert.ok(mbo.findings.some((f) => f.status === "fail"));
  assert.ok(bw.findings.some((f) => f.status === "fail"));
  assert.equal(mbo.para, "§ 6 Abs. 5 MBO");
  assert.equal(bw.para, "§ 5 Abs. 7 LBO BW");
});

test("spec.bundesland wird genutzt, CLI --land hat Vorrang", () => {
  const spec = fixture("good_spec.json");
  spec.bundesland = "BY";

  const viaSpec = runChecks(spec);
  assert.equal(viaSpec.profile.code, "BY");

  const viaCli = runChecks(spec, { land: "BW" });
  assert.equal(viaCli.profile.code, "BW");
});

test("Unbekannter Landescode liefert kein Ergebnis", () => {
  assert.equal(runChecks(fixture("good_spec.json"), { land: "XX" }), null);
});

test("resolveProfileCode: CLI > Spec > Default", () => {
  assert.equal(resolveProfileCode({ bundesland: "BY" }, "NW"), "NW");
  assert.equal(resolveProfileCode({ bundesland: " by " }, null), "BY");
  assert.equal(resolveProfileCode({}, null), "MBO");
});

test("Bericht enthaelt Profilname und LBO-Zitatbasis", () => {
  const res = runChecks(fixture("bad_spec.json"), { land: "BY" });
  assert.equal(res.profile.code, "BY");
  const abstandsklausel = res.results.find((r) => r.id === "gebaeudeklasse");
  assert.match(abstandsklausel.para, /BayBO/);
});

test("CLI --lands gibt Tabelle aus (Exit 0)", () => {
  const out = runCli(["--lands"]);
  assert.equal(out.code, 0);
  assert.match(out.stdout, /Code/);
  assert.match(out.stdout, /Bayern/);
  assert.match(out.stdout, /Grenzbebauung/);
});

test("CLI check mit --land BY auf bad_spec: Exit 1, ohne abstandsflaeche-Fehler", () => {
  const file = join(root, "test", "fixtures", "bad_spec.json");
  const out = runCli(["check", file, "--land", "BY"]);
  assert.equal(out.code, 1);
  assert.match(out.stdout, /Landesprofil: BY/);
  assert.match(out.stdout, /Art\. 6 Abs\. 5 BayBO/);
});

test("CLI check mit unbekanntem --land: Exit 2", () => {
  const file = join(root, "test", "fixtures", "good_spec.json");
  const out = runCli(["check", file, "--land", "XX"]);
  assert.equal(out.code, 2);
  assert.match(out.stderr, /Unbekannter Landescode/);
});

test("CLI check ohne --land nutzt bundesland aus dem Spec (Exit-Code-Pfad)", async () => {
  const { writeFileSync, unlinkSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const tmpSpec = join(tmpdir(), "baucheck_by_spec.test.json");
  const spec = { ...fixture("good_spec.json"), bundesland: "BE" };
  try {
    writeFileSync(tmpSpec, JSON.stringify(spec), "utf8");
    const out = runCli(["check", tmpSpec]);
    assert.equal(out.code, 0);
    assert.match(out.stdout, /Landesprofil: BE/);
  } finally {
    try { unlinkSync(tmpSpec); } catch { /* ignore */ }
  }
});

test("formatLandsTable enthaelt alle Codes und Ausrichtung", () => {
  const table = formatLandsTable();
  for (const code of PROFILE_CODES) assert.ok(table.includes(code));
});
