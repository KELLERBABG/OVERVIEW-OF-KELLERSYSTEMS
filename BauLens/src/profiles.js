export const MBO_SETBACK = { factor: 0.4, minM: 3 };
export const BW_SETBACK = { factor: 0.4, minM: 2.5 };

function mboAehnlich(name, citationBase, notes = []) {
  return {
    name,
    citationBase,
    regimeSummary: "MBO-ähnlich (Default-Parameter)",
    ruleOverrides: {},
    extraRules: [],
    notes: [
      `Keine flächendeckend gesicherten Abweichungen hinterlegt – MBO-Defaultwerte werden verwendet.`,
      ...notes,
    ],
    confidence: "default",
  };
}

export const PROFILES = {
  MBO: {
    name: "Musterbauordnung (Referenz)",
    citationBase: "MBO",
    regimeSummary: "MBO 2002 (Fassung 2016) als Referenz ohne Landesabweichungen",
    ruleOverrides: {},
    extraRules: [],
    notes: [],
    confidence: "reference",
  },
  BW: {
    name: "Baden-Württemberg",
    citationBase: "LBO BW",
    regimeSummary: "Abstandsflächen nach § 5 LBO BW (0,4 H, mind. 2,5 m)",
    ruleOverrides: {
      abstandsflaeche: { params: BW_SETBACK, para: "§ 5 Abs. 7 LBO BW" },
      raumhoehen: { para: "§ 34 Abs. 1 LBO BW", params: { minHoehe: 2.3 } },
      rettungswege: { para: "§ 15 LBO BW" },
      gebaeudeklasse: { para: "§ 2 Abs. 3 LBO BW" },
      tageslicht: { para: "§ 34 Abs. 2 LBO BW" },
      vollgeschosse: { para: "§ 2 Abs. 6 MBO i.V.m. § 20 Abs. 1 BauNVO" },
    },
    extraRules: [],
    notes: [
      "Tiefe der Abstandsfläche 0,4 H, mindestens 2,5 m (bei Wänden bis 5 m Breite 2,0 m) nach § 5 Abs. 7 LBO BW.",
      "Aufenthaltsräume: lichte Höhe mindestens 2,30 m (§ 34 Abs. 1 LBO BW).",
    ],
    confidence: "hoch",
  },
  BY: {
    name: "Bayern",
    citationBase: "BayBO",
    regimeSummary: "Abstandsflächen nach Art. 6 BayBO (0,4 H, mind. 3,0 m); Grenzbebauung nur unter dessen Voraussetzungen",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 3.0 }, para: "Art. 6 Abs. 5 BayBO" },
      gebaeudeklasse: { para: "Art. 2 Abs. 3 BayBO" },
      raumhoehen: { para: "Art. 45 BayBO" },
      rettungswege: { para: "Art. 31 BayBO" },
      tageslicht: { para: "Art. 45 Abs. 2 BayBO" },
      vollgeschosse: { para: "Art. 2 Abs. 6 BayBO i.V.m. § 20 Abs. 1 BauNVO" },
    },
    extraRules: ["grenzbebauung"],
    notes: [
      "Bayern regelt die Abstandsflächen in Art. 6 BayBO (0,4 H, mindestens 3,0 m); 1 H gilt nur, wo eine gemeindliche Satzung dies nach Art. 6 Abs. 5a BayBO aufrechterhält.",
      "Die bayerischen Vorschriften werden mit Art. zitiert, nicht mit §. Grenzbebauung bleibt eine Hinweisprüfung.",
    ],
    confidence: "hoch",
  },
  BE: {
    name: "Berlin",
    citationBase: "BauO Bln",
    regimeSummary: "Abstandsflächen nach § 6 BauO Bln (0,4 H, mind. 3,0 m)",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 3.0 }, para: "§ 6 Abs. 5 BauO Bln" },
      gebaeudeklasse: { para: "§ 2 Abs. 3 BauO Bln" },
      raumhoehen: { para: "§ 47 BauO Bln" },
      rettungswege: { para: "§ 33 BauO Bln" },
      tageslicht: { para: "§ 47 Abs. 2 BauO Bln" },
      vollgeschosse: { para: "§ 2 Abs. 6 MBO i.V.m. § 20 Abs. 1 BauNVO" },
    },
    extraRules: ["grenzbebauung"],
    notes: [
      "Tiefe der Abstandsfläche 0,4 H, mindestens 3,0 m (§ 6 Abs. 5 BauO Bln).",
    ],
    confidence: "hoch",
  },
  NW: {
    name: "Nordrhein-Westfalen",
    citationBase: "BauO NRW",
    regimeSummary: "Abstandsflächen mit 0,4 H (mind. 3 m) nach §6 BauO NRW 2021",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 3 }, para: "§6 Abs. 5 BauO NRW" },
      gebaeudeklasse: { para: "§2 Abs. 3 BauO NRW" },
      raumhoehen: { para: "§46 BauO NRW" },
      rettungswege: { para: "§33 BauO NRW" },
      tageslicht: { para: "§47 BauO NRW" },
      stellplaetze: { para: "§48 BauO NRW" },
      vollgeschosse: { para: "§2 Abs. 6 BauO NRW" },
    },
    extraRules: [],
    notes: [
      "In NRW beträgt die Tiefe der Abstandsfläche 0,4 H, mindestens jedoch 3,00 m (§6 Abs. 5 BauO NRW).",
      "In Gewerbe- und Industriegebieten genügt 0,2 H.",
    ],
    confidence: "hoch",
  },
  HE: {
    name: "Hessen",
    citationBase: "HBO",
    regimeSummary: "Abstandsflächen mit 0,4 H (mind. 2,5 m) nach § 6 Abs. 5 HBO",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 2.5 }, para: "§ 6 Abs. 5 HBO" },
      gebaeudeklasse: { para: "§2 Abs. 3 HBO" },
      raumhoehen: { para: "§46 HBO" },
      rettungswege: { para: "§33 HBO" },
      tageslicht: { para: "§47 HBO" },
      stellplaetze: { para: "§52 HBO" },
      vollgeschosse: { para: "§2 Abs. 4 HBO" },
    },
    extraRules: [],
    notes: [
      "Hessen wendet 0,4 H an, mindestens 2,50 m (§ 6 Abs. 5 HBO).",
    ],
    confidence: "hoch",
  },
  SN: {
    name: "Sachsen",
    citationBase: "SächsBO",
    regimeSummary: "Abstandsflächen mit 0,4 H (mind. 3 m) nach §6 SächsBO",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 3 }, para: "§6 Abs. 5 SächsBO" },
      gebaeudeklasse: { para: "§2 Abs. 3 SächsBO" },
      raumhoehen: { para: "§46 SächsBO" },
      rettungswege: { para: "§33 SächsBO" },
      tageslicht: { para: "§47 SächsBO" },
      stellplaetze: { para: "§49 SächsBO" },
      vollgeschosse: { para: "§2 Abs. 5 SächsBO" },
    },
    extraRules: [],
    notes: [
      "In Sachsen gilt der Abstandsflächenfaktor 0,4 H (mind. 3 m) gem. §6 Abs. 5 SächsBO.",
    ],
    confidence: "hoch",
  },
  TH: {
    name: "Thüringen",
    citationBase: "ThürBO",
    regimeSummary: "Abstandsflächen mit 0,4 H (mind. 3 m) nach §6 ThürBO",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 3 }, para: "§6 Abs. 5 ThürBO" },
      gebaeudeklasse: { para: "§2 Abs. 3 ThürBO" },
      raumhoehen: { para: "§46 ThürBO" },
      rettungswege: { para: "§33 ThürBO" },
      tageslicht: { para: "§47 ThürBO" },
      stellplaetze: { para: "§49 ThürBO" },
      vollgeschosse: { para: "§2 Abs. 5 ThürBO" },
    },
    extraRules: [],
    notes: [
      "Thüringen hat den Faktor auf 0,4 H (mind. 3 m) harmonisiert (§6 Abs. 5 ThürBO).",
    ],
    confidence: "hoch",
  },
  HH: {
    name: "Hamburg",
    citationBase: "HBauO",
    regimeSummary: "Abstandsflächen mit 0,4 H (mind. 2,5 m) nach § 6 Abs. 5 HBauO",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 2.5 }, para: "§ 6 Abs. 5 HBauO" },
      gebaeudeklasse: { para: "§2 Abs. 3 HBauO" },
      raumhoehen: { para: "§46 HBauO" },
      rettungswege: { para: "§33 HBauO" },
      tageslicht: { para: "§47 HBauO" },
      stellplaetze: { para: "§48 HBauO" },
      vollgeschosse: { para: "§2 Abs. 6 HBauO" },
    },
    extraRules: [],
    notes: [
      "Hamburg verwendet den Faktor 0,4 H, mindestens 2,50 m (§ 6 Abs. 5 HBauO).",
    ],
    confidence: "hoch",
  },
  NI: {
    name: "Niedersachsen",
    citationBase: "NBauO",
    regimeSummary: "Abstandsflächen mit 0,4 H (mind. 3 m) nach §5 NBauO, seit 01.07.2024",
    ruleOverrides: {
      abstandsflaeche: { params: { factor: 0.4, minM: 3 }, para: "§5 Abs. 2 NBauO" },
      gebaeudeklasse: { para: "§2 Abs. 3 NBauO" },
      raumhoehen: { para: "§43 NBauO" },
      rettungswege: { para: "§33 NBauO" },
      tageslicht: { para: "§44 NBauO" },
      stellplaetze: { para: "§47 NBauO" },
      vollgeschosse: { para: "§2 Abs. 7 NBauO" },
    },
    extraRules: [],
    notes: [
      "Niedersachsen bemisst Abstandsflächen nach §5 Abs. 2 NBauO mit 0,4 H, mindestens 3 m; der Faktor wurde zum 01.07.2024 von 0,5 H gesenkt.",
    ],
    confidence: "hoch",
  },
  BB: mboAehnlich("Brandenburg", "BbgBauO"),
  HB: mboAehnlich("Bremen", "BremLBO"),
  MV: {
    name: "Mecklenburg-Vorpommern",
    citationBase: "LBauO MV",
    regimeSummary:
      "Abstandsflächen nach § 6 LBauO MV: feste Mindesttiefen nach Gebäudeklasse (3/4/5 m), im Übrigen 0,4 H",
    ruleOverrides: {
      abstandsflaeche: {
        params: { factor: 0.4, minM: 3, minByGk: { 1: 3, 2: 3, 3: 3, 4: 4, 5: 5 } },
        para: "§ 6 Abs. 5 LBauO MV",
      },
    },
    extraRules: [],
    notes: [
      "Seit 12.06.2026 gelten vor Gebäuden der Gebäudeklassen 1 bis 3 mindestens 3 m, der Gebäudeklasse 4 mindestens 4 m und der Gebäudeklasse 5 mindestens 5 m; im Übrigen 0,4 H (§ 6 Abs. 5 LBauO MV).",
      "Die Gebäudeklasse wird hier nach MBO-Kriterien aus Höhe und Nutzungseinheiten bestimmt; die Landesdefinition kann davon abweichen.",
    ],
    confidence: "pruefen",
  },
  RP: mboAehnlich("Rheinland-Pfalz", "LBauO RP"),
  SL: mboAehnlich("Saarland", "LBO-Saar"),
  ST: mboAehnlich("Sachsen-Anhalt", "BauO LSA"),
  SH: mboAehnlich("Schleswig-Holstein", "LBO SH"),
};

// Integrate Austria (AT) and Switzerland (CH) profiles
import { DACH_REGIONS, resolveCountry } from "./dach.js";

for (const [code, reg] of Object.entries(DACH_REGIONS)) {
  const isAT = reg.country === "AT";
  const isCH = reg.country === "CH";

  PROFILES[code] = {
    name: reg.name,
    citationBase: reg.citationBase,
    regimeSummary: reg.regimeSummary,
    authorityTitle: reg.authorityTitle,
    country: reg.country,
    ruleOverrides: {
      abstandsflaeche: {
        params: { factor: reg.setbackFactor, minM: reg.minSetbackM },
        para: isAT ? `${reg.citationBase} (Abstandsflächen)` : `IVHB / ${reg.citationBase}`,
        pruefen: true,
      },
      gebaeudeklasse: {
        para: isAT ? `${reg.citationBase} / OIB-RL 2` : `${reg.citationBase} / IVHB`,
      },
      raumhoehen: {
        para: isAT ? `${reg.citationBase} / OIB-RL 3` : `${reg.citationBase}`,
      },
      rettungswege: {
        para: isAT ? "OIB-Richtlinie 2.2" : "VKF Brandschutznorm (CH)",
      },
      tageslicht: {
        para: isAT ? `${reg.citationBase} / OIB-RL 3` : `${reg.citationBase} / SIA 500`,
      },
      vollgeschosse: {
        para: isAT ? "ROG / Landesbauordnung" : "IVHB Art. 4.1",
      },
    },
    extraRules: [],
    notes: [
      `Geltungsbereich: ${reg.country === "AT" ? "Österreich" : "Schweiz"}.`,
      `Zuständige Behörde: ${reg.authorityTitle}.`,
    ],
    confidence: reg.confidence,
  };
}

export const PROFILE_CODES = Object.keys(PROFILES);

export function getProfile(code) {
  const key = typeof code === "string" ? code.trim().toUpperCase() : "";
  return PROFILES[key] ?? null;
}

export function resolveProfileCode(spec, cliLand) {
  if (cliLand) return cliLand.trim().toUpperCase();

  // Explicit region code (e.g. "AT_W", "CH_ZH", "BY")
  const explicit = spec?.bundesland || spec?.kanton || spec?.region;
  if (typeof explicit === "string" && explicit.trim() !== "") {
    const raw = explicit.trim().toUpperCase();
    if (PROFILES[raw]) return raw;
    if (PROFILES[`AT_${raw}`]) return `AT_${raw}`;
    if (PROFILES[`CH_${raw}`]) return `CH_${raw}`;
  }

  // Country-level fallback
  const country = resolveCountry(spec);
  if (country === "AT") return "AT_OIB";
  if (country === "CH") return "CH_IVHB";
  return "MBO";
}

export function formatLandsTable() {
  const rows = [["Code", "Land", "Regime", "Vertrauensstufe"]];
  for (const code of PROFILE_CODES) {
    const p = PROFILES[code];
    const trust =
      p.confidence === "reference" ? "Referenz"
      : p.confidence === "hoch" ? "hoch"
      : p.confidence === "pruefen" ? "prüfen"
      : "default";
    rows.push([code, p.name, p.regimeSummary, trust]);
  }
  const widths = [0, 1, 2, 3].map((i) => Math.max(...rows.map((r) => r[i].length)));
  const fmt = (r) => r.map((c, i) => c.padEnd(widths[i])).join("  ");
  return rows.map(fmt).join("\n");
}
