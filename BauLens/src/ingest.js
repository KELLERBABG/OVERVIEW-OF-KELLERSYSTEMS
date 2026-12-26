/**
 * BauVisier - plan-file ingestion for the engine.
 *
 * studio.html maps an uploaded drawing onto form fields inside the browser. The
 * desktop workhorse instead checks whole folders, so that mapping has to live in
 * the engine: one file shape is recognised once, tested once, and the CLI, the
 * RPC path and the UI all get the same answer for the same file.
 *
 * The mapping is deliberately conservative. Every value that a parser guessed
 * rather than measured is reported in `notes`, so a result built from a plot
 * boundary is never mistaken for one built from real room data.
 */
import { basename, extname } from "node:path";
import { parseDxf, parseIfc } from "./cadparser.js";
import { parseXPlanGml, parseBPlanGeoJson, parseBPlanText } from "./bplanparser.js";
import { parseBaubeschreibung } from "./textparser.js";

/** Kinds this module can turn into a spec. */
export const KINDS = [
  "spec",
  "ifc",
  "dxf",
  "xplan",
  "bplan_geojson",
  "bplan_text",
  "text",
  "unsupported",
];

const SPEC_MARKERS = ["grundstueck", "gebaeude", "bundesland", "einstellungen", "projekt", "aufenthaltsraeume"];
const BPLAN_MARKERS = /bebauungsplan|festsetzung|baugrenze|textteil|bauleitplan|b-plan/i;

export function ingestError(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}

/**
 * Classifies a file by name and, where the extension is ambiguous, by content:
 * a `.json` is a spec when it carries spec keys and a B-Plan when it does not, a
 * `.txt` is a Textteil when it says so and a Baubeschreibung otherwise.
 */
export function detectKind(fileName, text = "") {
  const ext = extname(String(fileName ?? "")).toLowerCase();

  if (ext === ".ifc") return "ifc";
  if (ext === ".dxf") return "dxf";
  if (ext === ".gml" || ext === ".xml") return "xplan";
  if (ext === ".geojson") return "bplan_geojson";

  if (ext === ".json") {
    try {
      const parsed = JSON.parse(text);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        if (SPEC_MARKERS.some((key) => key in parsed)) return "spec";
      }
    } catch {
      /* Unreadable JSON is reported by the parser below, not here. */
    }
    return "bplan_geojson";
  }

  if (ext === ".txt" || ext === ".md") {
    return BPLAN_MARKERS.test(text) ? "bplan_text" : "text";
  }

  return "unsupported";
}

function mergeBPlan(parsed, kind) {
  if (!parsed || typeof parsed !== "object") {
    throw ingestError("bplan_parse", "Der Bebauungsplan ließ sich nicht auswerten.");
  }
  if (parsed.error) {
    throw ingestError("bplan_parse", `${kind}: ${parsed.error}`);
  }
  /* bplanparser output is written to be merged into spec.bplan - the CLI does
     the same in bin/baucheck.js. */
  return { bplan: { ...parsed } };
}

/**
 * Turns a plan file into a spec plus a human-readable trace.
 *
 * @param {string} filePath path as the user sees it (used for the project name and kind)
 * @param {string} text     file contents
 * @returns {{kind: string, spec: object, source: string, project: string, notes: string[]}}
 */
export function ingestFile(filePath, text) {
  const name = basename(String(filePath ?? ""));
  const kind = detectKind(filePath, text);
  const notes = [];
  let spec;
  let source;

  switch (kind) {
    case "spec": {
      let parsed;
      try {
        parsed = JSON.parse(text);
      } catch (error) {
        throw ingestError("invalid_spec", `${name} ist kein gültiges JSON: ${error.message}`);
      }
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        throw ingestError("invalid_spec", `${name} enthält kein JSON-Objekt als Spezifikation.`);
      }
      spec = parsed;
      source = "JSON-Spezifikation";
      break;
    }

    case "dxf": {
      const parsed = parseDxf(text);
      if (parsed.error) throw ingestError("dxf_parse", `${name}: ${parsed.error}`);

      /* Nur eintragen, was gemessen wurde. Ein `null` im Spec verletzt das
         Schema, und ein Ersatzwert wäre eine erfundene Messung. */
      const grundstueck = {};
      if (parsed.plotAreaM2 !== null) grundstueck.flaeche_m2 = parsed.plotAreaM2;
      const grenzabstaende = Object.fromEntries(
        Object.entries(parsed.setbacks || {}).filter(([, value]) => value !== null)
      );
      if (Object.keys(grenzabstaende).length > 0) grundstueck.grenzabstaende = grenzabstaende;

      const gebaeude = {};
      if (parsed.calculatedGrz !== null) gebaeude.grz_ist = parsed.calculatedGrz;
      if (parsed.footprintAreaM2 !== null) gebaeude.nutzflaeche_m2 = parsed.footprintAreaM2;

      spec = {};
      if (Object.keys(grundstueck).length > 0) spec.grundstueck = grundstueck;
      if (Object.keys(gebaeude).length > 0) spec.gebaeude = gebaeude;

      source = "DXF-Lageplan";
      const measured = [
        `${parsed.polylinesCount} Polylinie(n) aus ${parsed.layers.length} Layer(n)`,
        parsed.plotAreaM2 !== null ? `Flurstücksfläche ${parsed.plotAreaM2} m²` : "Flurstücksfläche nicht bestimmbar",
        parsed.footprintAreaM2 !== null ? `überbaute Fläche ${parsed.footprintAreaM2} m²` : "überbaute Fläche nicht bestimmbar",
      ];
      notes.push(`${measured.join(", ")}.`);
      for (const warning of parsed.warnings || []) notes.push(warning);
      notes.push("Gebäudehöhe und Geschossigkeit stehen nicht im Lageplan und müssen ergänzt werden.");
      break;
    }

    case "ifc": {
      const parsed = parseIfc(text);
      if (parsed.error) throw ingestError("ifc_parse", `${name}: ${parsed.error}`);

      /* Was das Modell nicht hergibt, bleibt draußen - und wird benannt. */
      const gebaeude = {};
      if (parsed.heightM !== null) gebaeude.hoehe_m = parsed.heightM;
      if (parsed.storeys !== null) gebaeude.geschosse_ueber_grund = parsed.storeys;
      if (parsed.wohnungen !== null) gebaeude.wohnungen_anzahl = parsed.wohnungen;
      if (parsed.grossFloorAreaBGF !== null) gebaeude.nutzflaeche_m2 = parsed.grossFloorAreaBGF;
      if (parsed.parkingSpaces !== null) gebaeude.stellplaetze_ist = parsed.parkingSpaces;

      spec = { projekt: parsed.projectName };
      if (parsed.bundesland !== null) spec.bundesland = parsed.bundesland;
      if (Object.keys(gebaeude).length > 0) spec.gebaeude = gebaeude;

      source = "IFC-BIM-Modell";
      notes.push(
        [
          parsed.storeys !== null ? `${parsed.storeys} Geschoss(e)` : "Geschosszahl nicht angegeben",
          `${parsed.spacesCount} IFCSPACE`,
          parsed.heightM !== null ? `Höhe ${parsed.heightM} m` : "Höhe nicht angegeben",
          parsed.grossFloorAreaBGF !== null ? `BGF ${parsed.grossFloorAreaBGF} m²` : "BGF nicht angegeben",
        ].join(", ") + "."
      );
      for (const warning of parsed.warnings || []) notes.push(warning);
      if (parsed.bundesland !== null) {
        notes.push(
          `Bundesland aus der Modelladresse abgeleitet: ${parsed.bundesland}. Mit --land beziehungsweise laut Profilauswahl überschreibbar.`
        );
      }
      break;
    }

    case "xplan":
    case "bplan_geojson":
    case "bplan_text": {
      /* A .json that does not even parse is neither a spec nor a B-Plan. Say
         that plainly instead of blaming the B-Plan parser for a broken file. */
      if (kind === "bplan_geojson" && extname(filePath).toLowerCase() === ".json") {
        try {
          JSON.parse(text);
        } catch (error) {
          throw ingestError("invalid_spec", `${name} ist kein gültiges JSON: ${error.message}`);
        }
      }

      const parsed =
        kind === "xplan"
          ? parseXPlanGml(text)
          : kind === "bplan_geojson"
            ? parseBPlanGeoJson(text)
            : parseBPlanText(text);
      spec = mergeBPlan(parsed, name);
      source =
        kind === "xplan" ? "XPlanung-GML" : kind === "bplan_geojson" ? "B-Plan GeoJSON" : "B-Plan Textteil";
      notes.push(
        "Aus einem Bebauungsplan stammen nur die Festsetzungen. Gebäude- und Grundstücksdaten kommen aus der Spezifikation oder einer zweiten Datei."
      );
      break;
    }

    case "text": {
      const parsed = parseBaubeschreibung(text);
      spec = parsed.spec ?? {};
      source = `Baubeschreibung (${parsed.confidence}% erkannt)`;
      notes.push(
        parsed.extractedKeys.length
          ? `Aus dem Text gelesen: ${parsed.extractedKeys.join(", ")}.`
          : "Im Text wurden keine Prüfparameter erkannt."
      );
      if (parsed.confidence < 50) {
        notes.push("Wenige verwertbare Angaben: der Befund beruht überwiegend auf Warnungen zu fehlenden Daten.");
      }
      break;
    }

    default:
      throw ingestError(
        "unsupported_file",
        `${name}: dieses Format wird nicht gelesen (unterstützt: .json, .ifc, .dxf, .gml, .geojson, .txt).`
      );
  }

  return { kind, spec, source, project: name, notes };
}
