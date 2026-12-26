import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseIfc } from '../src/cadparser.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const fixturesDir = path.join(__dirname, 'fixtures');

test('IFC BIM Ingestion: parses real-world ISO 16739 IFC2X3 model fixture', () => {
  const ifcFile = path.join(fixturesDir, 'sample_bim_lod200.ifc');
  const content = fs.readFileSync(ifcFile, 'utf-8');

  const res = parseIfc(content);
  assert.equal(res.sourceType, 'BIM_IFC');
  assert.equal(res.projectName, 'Neubau MFH Sendling');
  assert.equal(res.bundesland, 'BY');
  assert.equal(res.storeys, 4); // EG, 1.OG, 2.OG, DG
  assert.equal(res.spacesCount, 6); // 6 apartments
  assert.equal(res.heightM, 11.4);
  assert.equal(res.grossFloorAreaBGF, 880);
  assert.equal(res.parkingSpaces, 6);
  assert.equal(res.wohnungen, 6, "six spaces are named as apartments in the model");
  /* Ohne Grundstücksfläche gibt es keine GFZ - 850 m² anzunehmen wäre erfunden. */
  assert.equal(res.estimatedGfz, null);
});

test('IFC BIM Ingestion: detects state from address strings across Germany', () => {
  const ifcBW = "ISO-10303-21; DATA; #1=IFCPOSTALADDRESS($,$,$,$,('Stuttgart','Baden-Württemberg'),$,$,$); ENDSEC;";
  assert.equal(parseIfc(ifcBW).bundesland, 'BW');

  const ifcBE = "ISO-10303-21; DATA; #1=IFCPOSTALADDRESS($,$,$,$,('Berlin','Berlin'),$,$,$); ENDSEC;";
  assert.equal(parseIfc(ifcBE).bundesland, 'BE');

  const ifcNW = "ISO-10303-21; DATA; #1=IFCPOSTALADDRESS($,$,$,$,('Köln','Nordrhein-Westfalen'),$,$,$); ENDSEC;";
  assert.equal(parseIfc(ifcNW).bundesland, 'NW');
});

test('IFC BIM Ingestion: without a height property the height stays unknown', () => {
  const minimalIfc = `
ISO-10303-21;
DATA;
#1=IFCBUILDINGSTOREY('1',$,'EG',$,$,$,$,$,.ELEMENT.,0.0);
#2=IFCBUILDINGSTOREY('2',$,'1.OG',$,$,$,$,$,.ELEMENT.,2.85);
#3=IFCBUILDINGSTOREY('3',$,'2.OG',$,$,$,$,$,.ELEMENT.,5.70);
ENDSEC;
`;
  const res = parseIfc(minimalIfc);
  assert.equal(res.storeys, 3);
  assert.equal(res.estimatedGfz, null);
  assert.ok(Array.isArray(res.warnings) && res.warnings.length > 0);
  /* Geschosslagen sind Messwerte, aber keine Gebäudehöhe. */
  assert.deepEqual(res.storeyElevations, [0, 2.85, 5.7]);
  assert.equal(res.heightM, null);
});
