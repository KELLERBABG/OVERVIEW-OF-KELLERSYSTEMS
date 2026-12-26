import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { runChecks, VERDICT } from '../src/engine.js';
import { validateBuildingSpec } from '../src/schema.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const fixturesDir = path.join(__dirname, 'fixtures');

function loadJsonFixture(name) {
  const file = path.join(fixturesDir, name);
  return JSON.parse(fs.readFileSync(file, 'utf-8'));
}

test('Real-World Project: Munich Residential MFH (BayBO 2026)', () => {
  const spec = loadJsonFixture('real_mfh_muenchen_baybo.json');
  
  // 1. Schema check
  const schemaRes = validateBuildingSpec(spec);
  assert.equal(schemaRes.valid, true);

  // 2. Engine evaluation under Bavaria (BayBO 2026)
  const evalRes = runChecks(spec, { land: 'BY' });
  assert.equal(evalRes.counts.fail, 0);
  assert.equal(evalRes.verdict, VERDICT.BESTANDEN);

  // GK 4: Höhe 8,4 m liegt über 7 m und bis 13 m (§ 2 Abs. 3 MBO)
  const gkResult = evalRes.results.find(r => r.id === 'gebaeudeklasse');
  assert.ok(gkResult);
  assert.equal(gkResult.findings[0].status, 'ok');
  assert.ok(gkResult.findings[0].message.includes('Gebäudeklasse 4'));
  assert.ok(gkResult.para.includes('BayBO'));

  // Check GRZ (0.31 <= 0.35)
  const grzResult = evalRes.results.find(r => r.id === 'grz');
  assert.ok(grzResult);
  assert.equal(grzResult.findings[0].status, 'ok');

  // Check GFZ (0.88 <= 1.00)
  const gfzResult = evalRes.results.find(r => r.id === 'gfz');
  assert.ok(gfzResult);
  assert.equal(gfzResult.findings[0].status, 'ok');

  // Check Parking (6 WE with 6 PKW spaces)
  const stellplatzResult = evalRes.results.find(r => r.id === 'stellplaetze');
  assert.ok(stellplatzResult);
  assert.equal(stellplatzResult.findings[0].status, 'ok');
});

test('Real-World Project: Stuttgart Hillside EFH (LBO BW) Setback Challenge', () => {
  const spec = loadJsonFixture('real_efh_stuttgart_lbo.json');

  const schemaRes = validateBuildingSpec(spec);
  assert.equal(schemaRes.valid, true);

  // LBO BW: 0,4 H = 2,88 m, mindestens 2,5 m -> 3,8 m an der Nordseite besteht.
  const evalRes = runChecks(spec, { land: 'BW' });
  const setbackResult = evalRes.results.find(r => r.id === 'abstandsflaeche');
  assert.ok(setbackResult);
  assert.equal(setbackResult.para, '§ 5 Abs. 7 LBO BW');
  assert.ok(setbackResult.findings.every(f => f.status === 'ok'));

  /* Das Haus ist 7,2 m hoch und damit GK 4; der fehlende Treppenraum ist der
     Grund für das negative Urteil, nicht der Grenzabstand. */
  assert.equal(evalRes.verdict, VERDICT.NICHT_BESTANDEN);
  const rettung = evalRes.results.find(r => r.id === 'rettungswege');
  assert.ok(rettung.findings.some(f => f.status === 'fail'));

  const mboEval = runChecks(spec, { land: 'MBO' });
  const mboSetback = mboEval.results.find(r => r.id === 'abstandsflaeche');
  assert.ok(mboSetback.findings.every(f => f.status === 'ok'));
});

test('Real-World Project: Berlin High-Rise GK 5 (BauO Bln)', () => {
  const spec = loadJsonFixture('real_hochhaus_berlin_bauobln.json');

  const schemaRes = validateBuildingSpec(spec);
  assert.equal(schemaRes.valid, true);

  const evalRes = runChecks(spec, { land: 'BE' });
  
  // Height 26.5m > 22m -> Gebäudeklasse 5
  const gkResult = evalRes.results.find(r => r.id === 'gebaeudeklasse');
  assert.ok(gkResult);
  assert.ok(gkResult.findings[0].message.includes('Gebäudeklasse 5'));

  // Escape routes & treppenraum must pass in GK 5
  const rettungResult = evalRes.results.find(r => r.id === 'rettungswege');
  assert.ok(rettungResult);
  assert.ok(rettungResult.findings.every(f => f.status === 'ok'));

  assert.ok(evalRes.results.length > 0);
});

test('Real-World Project: Cologne Commercial Logistics Hall (BauO NRW)', () => {
  const spec = loadJsonFixture('real_gewerbe_koeln_bauonrw.json');

  const schemaRes = validateBuildingSpec(spec);
  assert.equal(schemaRes.valid, true);

  const evalRes = runChecks(spec, { land: 'NW' });
  
  // GRZ 0.62 is within configured GE limit of 0.80
  const grzResult = evalRes.results.find(r => r.id === 'grz');
  assert.equal(grzResult.findings[0].status, 'ok');

  // GFZ 1.10 is within limit 1.60
  const gfzResult = evalRes.results.find(r => r.id === 'gfz');
  assert.equal(gfzResult.findings[0].status, 'ok');

  // 16 parking spaces for 1 WE (office + warehouse)
  const stellplatzResult = evalRes.results.find(r => r.id === 'stellplaetze');
  assert.equal(stellplatzResult.findings[0].status, 'ok');
  assert.equal(evalRes.counts.fail, 0);
});
