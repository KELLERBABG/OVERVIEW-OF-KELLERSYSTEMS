/**
 * BauVisier - CAD & BIM File Ingestion Engine
 * Parses DXF (AutoCAD/Vectorworks 2D polylines) and IFC (BIM ISO 16739)
 * to extract architectural compliance geometry.
 *
 * Beide Parser geben nur zurück, was in der Datei steht. Fehlt eine Angabe, ist
 * das Feld `null` und `warnings` sagt, was fehlt - ein erfundener Standardwert
 * (850 m² Grundstück, 272 m² Grundfläche, 8,5 m Höhe) wäre in einem Dokument,
 * das später Paragraphen zitiert, schlimmer als eine Lücke: er sieht aus wie
 * eine Messung. Die frühere Fassung tat genau das und verteilte zusätzlich
 * einen einzigen Mindestabstand mit den Faktoren 1,0 / 0,9 / 1,1 auf vier
 * Himmelsrichtungen, die niemand gemessen hatte.
 */

/**
 * Calculates area of a 2D polygon using the Shoelace formula.
 * @param {Array<{x: number, y: number}>} points
 * @returns {number}
 */
export function calculatePolygonArea(points) {
  if (!points || points.length < 3) return 0;
  let area = 0;
  for (let i = 0; i < points.length; i++) {
    const j = (i + 1) % points.length;
    area += points[i].x * points[j].y;
    area -= points[j].x * points[i].y;
  }
  return Math.abs(area) / 2.0;
}

/** Bounding box of a polygon, or null without usable points. */
function bounds(points) {
  if (!Array.isArray(points) || points.length === 0) return null;
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const point of points) {
    if (!Number.isFinite(point?.x) || !Number.isFinite(point?.y)) continue;
    if (point.x < minX) minX = point.x;
    if (point.y < minY) minY = point.y;
    if (point.x > maxX) maxX = point.x;
    if (point.y > maxY) maxY = point.y;
  }
  if (!Number.isFinite(minX) || !Number.isFinite(minY)) return null;
  return { minX, minY, maxX, maxY };
}

/** Rounds a measured distance and keeps a negative value at the boundary (0). */
const metres = (value) => (Number.isFinite(value) ? Math.max(0, Math.round(value * 100) / 100) : null);

/**
 * Parses ASCII DXF content to extract parcel and building boundaries.
 *
 * Recognises plot layers (GRENZE, FLURSTUECK, …) and building layers (GEBAEUDE,
 * HAUSKOERPER, …). Without a named layer the largest closed polyline is the
 * parcel and the largest polygon inside it is the building - a geometric
 * inference, recorded in `detectedEntities` and `warnings`, not a guess about
 * dimensions.
 *
 * @param {string} dxfText
 * @returns {object} Extracted CAD geometry & building spec
 */
export function parseDxf(dxfText) {
  if (typeof dxfText !== "string" || !dxfText.trim()) {
    return { error: "Empty or invalid DXF content" };
  }

  const rawLines = dxfText.split(/\r?\n/).map((l) => l.trim()).filter((l) => l.length > 0);
  const layers = new Set();
  const polylines = [];

  let inEntities = false;
  let currentEntity = null;
  let currentLayer = "0";
  let currentPoints = [];
  let pendingX = null;

  for (let i = 0; i < rawLines.length - 1; i += 2) {
    const code = rawLines[i];
    const val = rawLines[i + 1];

    if (code === "2" && val.toUpperCase() === "ENTITIES") {
      inEntities = true;
      continue;
    }
    if (code === "0" && val.toUpperCase() === "ENDSEC" && inEntities) {
      inEntities = false;
      break;
    }

    if (!inEntities) continue;

    if (code === "0") {
      if ((currentEntity === "LWPOLYLINE" || currentEntity === "POLYLINE") && currentPoints.length >= 3) {
        polylines.push({ layer: currentLayer.toUpperCase(), points: [...currentPoints] });
      }
      currentEntity = val.toUpperCase();
      currentLayer = "0";
      currentPoints = [];
      pendingX = null;
    } else if (code === "8") {
      currentLayer = val;
      layers.add(val);
    } else if (code === "10" && (currentEntity === "LWPOLYLINE" || currentEntity === "POLYLINE")) {
      pendingX = parseFloat(val);
    } else if (code === "20" && pendingX !== null && (currentEntity === "LWPOLYLINE" || currentEntity === "POLYLINE")) {
      const y = parseFloat(val);
      if (Number.isFinite(pendingX) && Number.isFinite(y)) currentPoints.push({ x: pendingX, y });
      pendingX = null;
    }
  }

  if ((currentEntity === "LWPOLYLINE" || currentEntity === "POLYLINE") && currentPoints.length >= 3) {
    polylines.push({ layer: currentLayer.toUpperCase(), points: [...currentPoints] });
  }

  const warnings = [];
  const withArea = polylines
    .map((polyline) => ({ ...polyline, area: calculatePolygonArea(polyline.points), box: bounds(polyline.points) }))
    .filter((polyline) => polyline.area > 0 && polyline.box);

  const PLOT_LAYER = /GRENZ|FLUR|PARCEL|PLOT|BOUNDARY|GRUNDST/i;
  const BUILDING_LAYER = /GEB|BLDG|BUILDING|HAUS|FOOTPRINT|UMRISS|BAUGRENZE/i;

  const largest = (list) => list.reduce((best, entry) => (!best || entry.area > best.area ? entry : best), null);
  const byPlotLayer = withArea.filter((entry) => PLOT_LAYER.test(entry.layer));
  const plot = largest(byPlotLayer) ?? largest(withArea);

  let building = null;
  if (plot) {
    const others = withArea.filter((entry) => entry !== plot);
    const byBuildingLayer = others.filter((entry) => BUILDING_LAYER.test(entry.layer));
    const inside = others.filter(
      (entry) =>
        entry.box.minX >= plot.box.minX - 1e-6 &&
        entry.box.minY >= plot.box.minY - 1e-6 &&
        entry.box.maxX <= plot.box.maxX + 1e-6 &&
        entry.box.maxY <= plot.box.maxY + 1e-6
    );
    building = largest(byBuildingLayer.filter((entry) => inside.includes(entry))) ?? largest(inside);
  }

  if (!plot) warnings.push("Keine geschlossene Polylinie gefunden: Grundstücksfläche nicht bestimmbar.");
  if (plot && !byPlotLayer.length) {
    warnings.push(`Grundstück aus der größten Polylinie abgeleitet (Layer "${plot.layer}"), kein Grenz-Layer benannt.`);
  }
  if (plot && !building) {
    warnings.push("Kein Gebäudeumriss innerhalb der Grundstücksgrenze gefunden: Grundfläche und GRZ nicht bestimmbar.");
  }
  if (plot && building && !BUILDING_LAYER.test(building.layer)) {
    warnings.push(`Gebäude aus der größten innenliegenden Polylinie abgeleitet (Layer "${building.layer}").`);
  }

  const plotArea = plot ? plot.area : null;
  const footprintArea = building ? building.area : null;
  const grz = plotArea > 0 && footprintArea !== null ? Math.round((footprintArea / plotArea) * 100) / 100 : null;

  /* Abstände aus den Achsen-Abständen der beiden Hüllrechtecke. Das ist die
     tatsächliche Geometrie der Datei - keine Verteilung eines Mindestabstands
     auf vier Seiten. Liegt das Gebäude außerhalb, ist der Abstand 0. */
  const setbacks = { norden: null, sueden: null, osten: null, westen: null };
  if (plot && building) {
    setbacks.norden = metres(plot.box.maxY - building.box.maxY);
    setbacks.sueden = metres(building.box.minY - plot.box.minY);
    setbacks.osten = metres(plot.box.maxX - building.box.maxX);
    setbacks.westen = metres(building.box.minX - plot.box.minX);
    if (Object.values(setbacks).some((value) => value === null)) {
      warnings.push("Mindestens eine Himmelsrichtung liegt außerhalb des Grundstücks.");
    }
  }

  return {
    sourceType: "CAD_DXF",
    layers: Array.from(layers),
    polylinesCount: polylines.length,
    plotAreaM2: plotArea === null ? null : Math.round(plotArea),
    footprintAreaM2: footprintArea === null ? null : Math.round(footprintArea),
    calculatedGrz: grz,
    setbacks,
    detectedEntities: { plotFound: Boolean(plot), buildingFound: Boolean(building) },
    warnings,
  };
}

/** Every `#id = IFC…` entity of one type, so a count is a count of instances. */
function ifcEntities(ifcText, type) {
  const pattern = new RegExp(`#(\\d+)\\s*=\\s*${type}\\s*\\(`, "gi");
  return [...ifcText.matchAll(pattern)].map((match) => match[1]);
}

/** First string argument of an entity, used for names and types. */
function ifcStrings(ifcText, type) {
  const pattern = new RegExp(`#\\d+\\s*=\\s*${type}\\s*\\(([^)]*)\\)`, "gi");
  return [...ifcText.matchAll(pattern)].map((match) =>
    [...match[1].matchAll(/'([^']*)'/g)].map((entry) => entry[1])
  );
}

/** Numeric property value by name, or null when the model does not carry it. */
function ifcProperty(ifcText, name) {
  const pattern = new RegExp(`IFC(?:PROPERTYVALUE|QUANTITY)\\s*\\(\\s*'${name}'[^,]*,\\s*([-\\d.]+)`, "i");
  const match = ifcText.match(pattern);
  if (!match) return null;
  const value = Number(match[1]);
  return Number.isFinite(value) ? value : null;
}

/** Bundesland from an address in the model; null when the model names none. */
function bundeslandFrom(ifcText) {
  const lower = ifcText.toLowerCase();
  const table = [
    ["BW", ["baden-württemberg", "baden-wuerttemberg", "stuttgart", "karlsruhe", "freiburg", "mannheim"]],
    ["BY", ["bayern", "münchen", "muenchen", "munich", "nürnberg", "nuernberg", "augsburg"]],
    ["BE", ["berlin"]],
    ["BB", ["brandenburg", "potsdam"]],
    ["HB", ["bremen", "bremerhaven"]],
    ["HH", ["hamburg"]],
    ["HE", ["hessen", "frankfurt", "wiesbaden", "kassel", "darmstadt"]],
    ["MV", ["mecklenburg", "rostock", "schwerin"]],
    ["NI", ["niedersachsen", "hannover", "braunschweig", "osnabrück"]],
    ["NW", ["nordrhein-westfalen", "nordrhein", "köln", "koeln", "düsseldorf", "duesseldorf", "nrw", "dortmund", "essen"]],
    ["RP", ["rheinland-pfalz", "mainz", "ludwigshafen", "koblenz"]],
    ["SL", ["saarland", "saarbrücken"]],
    ["SN", ["sachsen", "dresden", "leipzig", "chemnitz"]],
    ["ST", ["sachsen-anhalt", "magdeburg", "halle"]],
    ["SH", ["schleswig-holstein", "kiel", "lübeck"]],
    ["TH", ["thüringen", "thueringen", "erfurt", "jena"]],
  ];
  for (const [code, needles] of table) {
    if (needles.some((needle) => lower.includes(needle))) return code;
  }
  return null;
}

/**
 * Parses IFC (BIM STEP ISO-10303-21) text to extract architectural metadata.
 *
 * A room (`IFCSPACE`) is not an apartment: the model has to name it as one.
 * Parking, floor area and height are only reported when the model carries the
 * property; storey elevations are returned separately so a caller can see what
 * the model actually says instead of receiving an invented 2,85 m per storey.
 *
 * @param {string} ifcText
 * @returns {object} Extracted BIM spec
 */
export function parseIfc(ifcText) {
  if (typeof ifcText !== "string" || !ifcText.trim()) {
    return { error: "Empty or invalid IFC content" };
  }

  const warnings = [];
  const storeyIds = ifcEntities(ifcText, "IFCBUILDINGSTOREY");
  const storeys = storeyIds.length > 0 ? storeyIds.length : null;
  const spaces = ifcEntities(ifcText, "IFCSPACE").length;

  const projMatch = ifcText.match(/IFCPROJECT\s*\(\s*'[^']*',\s*[^,]*,\s*'([^']*)'/i);
  const projectName = projMatch && projMatch[1].trim() ? projMatch[1] : "BIM-Modell (ohne Projektnamen)";

  /* Höhe: nur die ausdrückliche Gesamthöhe. Geschosshöhen sind keine
     Gebäudehöhe - aus ihnen eine zu schätzen wäre eine Annahme über die
     Dachform, die im Modell nicht steht. */
  const height = ifcProperty(ifcText, "OverallHeight");
  if (height === null) warnings.push("Keine Gesamthöhe (OverallHeight) im Modell: Gebäudehöhe nicht bestimmt.");

  /* Geschosslagen bleiben als Messwerte erhalten; sie sind die Grundlage für
     eine Höhenprüfung, aber ersetzen die Gebäudehöhe nicht. */
  const storeyElevations = [
    ...ifcText.matchAll(/IFCBUILDINGSTOREY\s*\(([^;]*)\)/gi),
  ]
    .map((match) => {
      const numbers = match[1].split(",");
      const last = Number(numbers[numbers.length - 1]);
      return Number.isFinite(last) ? last : null;
    })
    .filter((value) => value !== null);

  const bgf = ifcProperty(ifcText, "GrossFloorArea") ?? ifcProperty(ifcText, "BGF");
  if (bgf === null) warnings.push("Keine Bruttogrundfläche im Modell: BGF nicht bestimmt.");

  const bundesland = bundeslandFrom(ifcText);
  if (bundesland === null) {
    warnings.push("Kein Bundesland in der Modelladresse erkannt: Profil muss gewählt werden.");
  }

  const parking = ifcProperty(ifcText, "ParkingSpaces") ?? ifcProperty(ifcText, "Stellplaetze");
  if (parking === null) warnings.push("Keine Stellplatzangabe im Modell.");

  /* Wohnungen: nur Räume, die als Wohnung benannt sind. Jeder IFCSPACE als
     Wohnung zu zählen machte aus einem Bürogebäude ein Wohnhaus. */
  const named = ifcStrings(ifcText, "IFCSPACE")
    .map((strings) => strings.find((value) => /wohnung|apartment|wohneinheit/i.test(value)))
    .filter(Boolean);
  const wohnungen = named.length > 0 ? named.length : null;
  if (wohnungen === null && spaces > 0) {
    warnings.push(`${spaces} IFCSPACE ohne Wohnungsbezeichnung: Wohneinheiten nicht bestimmt.`);
  }

  return {
    sourceType: "BIM_IFC",
    projectName,
    bundesland,
    storeys,
    heightM: height === null ? null : Math.round(height * 10) / 10,
    storeyElevations,
    spacesCount: spaces,
    wohnungen,
    grossFloorAreaBGF: bgf === null ? null : Math.round(bgf),
    /* Ohne Grundstücksfläche gibt es keine GFZ. 850 m² anzunehmen war eine
       erfundene Bezugsgröße. */
    estimatedGfz: null,
    parkingSpaces: parking,
    warnings,
  };
}
