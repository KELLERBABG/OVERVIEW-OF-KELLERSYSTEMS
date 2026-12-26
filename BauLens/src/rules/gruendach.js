import { isNum } from "../util.js";

const FALLBACK_SATZUNG = {
  title: "kommunale Gründachpflicht",
  para: "Örtliche Bauvorschrift gem. LBO",
  maxGrad: 15,
  minSubstratStaerkeCm: 10,
};

export default {
  id: "gruendach",
  para: "Örtliche Bauvorschrift (Gründach)",
  title: "Dachbegrünung & Freiflächengestaltung",
  evaluate(spec, ctx = {}) {
    const muni = ctx.municipality;
    const satzung = muni?.satzungen?.gruendach ?? null;
    const pflicht = spec?.einstellungen?.gruendach_pflicht === true;

    /* Ohne kommunale Satzung und ohne ausdrückliche Pflicht gibt es nichts zu
       prüfen. Eine erzwungene Pflicht ohne Satzung darf die Regel nicht mit
       einem TypeError quittieren – sie arbeitet dann mit den Fallbackwerten. */
    if (!satzung && !pflicht) return [];

    const regeln = satzung ?? FALLBACK_SATZUNG;
    const maxGrad = isNum(regeln.maxGrad) ? regeln.maxGrad : FALLBACK_SATZUNG.maxGrad;
    const minSubstrat = isNum(regeln.minSubstratStaerkeCm)
      ? regeln.minSubstratStaerkeCm
      : FALLBACK_SATZUNG.minSubstratStaerkeCm;
    const para = regeln.para ?? FALLBACK_SATZUNG.para;
    const titel = regeln.title ?? FALLBACK_SATZUNG.title;
    const cityName = muni?.name ?? "der Kommune";

    const b = spec?.gebaeude ?? {};
    const dachneigung = b.dachneigung_grad ?? b.dach?.dachneigung_grad;
    const dachform = (b.dachform ?? b.dach?.form ?? "").toLowerCase();
    const gruendachVorhanden = b.gruendach_vorhanden ?? b.dach?.gruendach_vorhanden;
    const substratStaerkeCm = b.gruendach_substrat_cm ?? b.dach?.substrat_cm;

    /* Fehlende Dachangaben sind kein Verstoß. Eine Warnung auf jedem Projekt,
       das die Satzung nicht erwähnt, war der Grund, warum kein Befund mehr
       "bestanden" lauten konnte. */
    if (dachneigung === undefined && !dachform && gruendachVorhanden === undefined) {
      return [];
    }

    const isFlach =
      (isNum(dachneigung) && dachneigung <= maxGrad) ||
      dachform.includes("flach") ||
      dachform.includes("pult");

    if (!isFlach && isNum(dachneigung) && dachneigung > maxGrad) {
      return [{
        status: "ok",
        message: `Befreit von der kommunalen Gründachpflicht: Steildach (${dachneigung}°) fällt nicht unter ${titel} (${para}).`,
      }];
    }

    if (!isFlach) return [];

    if (gruendachVorhanden === false) {
      return [{
        status: "fail",
        message: `Verstoß gegen ${titel} (${para}): Flachdächer bis ${maxGrad}° müssen in ${cityName} begrünt werden. Begrünungsnachweis fehlt.`,
      }];
    }

    if (gruendachVorhanden === true) {
      if (isNum(substratStaerkeCm) && substratStaerkeCm < minSubstrat) {
        return [{
          status: "warn",
          message: `Gründach deklariert, aber Substrataufbau (${substratStaerkeCm} cm) unter dem Mindestmaß von ${minSubstrat} cm (${titel}).`,
        }];
      }
      return [{
        status: "ok",
        message: `Dachbegrünungspflicht erfüllt gem. ${titel} (${para}).`,
      }];
    }

    return [{
      status: "warn",
      message: `Flachdach ohne Begrünungsdeklaration in ${cityName}. Gem. ${titel} (${para}) ist die Dachbegrünung im Bauantrag nachzuweisen.`,
    }];
  },
};
