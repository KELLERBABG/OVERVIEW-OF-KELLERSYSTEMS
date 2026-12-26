import { fmtNum } from "../util.js";

/**
 * Gebäudeklassen nach § 2 Abs. 3 MBO.
 *
 * Maßgeblich ist die Höhe der Oberkante des Fußbodens (OKFF) des obersten
 * Geschosses mit Aufenthaltsräumen – nicht die Gebäude- oder Firsthöhe. Der
 * Aufrufer übergibt `hoehe_m`; enthält dieser Wert die Gebäudehöhe, weist der
 * Befund darauf hin, dass die Einstufung dadurch nur eine Obergrenze ist.
 *
 *   GK 1  freistehend, Höhe <= 7 m, <= 2 Nutzungseinheiten, zusammen <= 400 m²
 *   GK 2  nicht freistehend, Höhe <= 7 m, <= 2 Nutzungseinheiten, zusammen <= 400 m²
 *   GK 3  sonstige Gebäude mit Höhe <= 7 m
 *   GK 4  Höhe <= 13 m und jede Nutzungseinheit <= 400 m²
 *   GK 5  sonstige Gebäude
 *
 * Gebäude über 22 m sind zusätzlich Hochhaus und damit Sonderbau
 * (§ 2 Abs. 4 Nr. 1 MBO). Das ist keine eigene Gebäudeklasse.
 */
export function berechneGebaeudeklasse(spec) {
  const b = spec?.gebaeude ?? {};
  const h = b.hoehe_m;
  if (!Number.isFinite(h) || h <= 0) return null;

  const units = b.wohnungen_anzahl ?? b.nutzungseinheiten_anzahl;
  const unitArea =
    b.nutzungseinheit_flaeche_m2 ?? b.wohnung_flaeche_m2 ?? b.wohnflaeche_m2;

  const zweiEinheiten = !Number.isFinite(units) || units <= 2;
  const flaecheOk = !Number.isFinite(unitArea) || unitArea <= 400;

  /* Freistehend ist eine Tatsache des Entwurfs. Fehlt die Angabe, wird nur ein
     Ein-Nutzungseinheit-Gebäude als freistehend behandelt; alles andere landet
     in GK 2, weil GK 1 den Nachweis der freien Stellung voraussetzt. */
  const freistehend =
    b.freistehend === true ||
    (b.freistehend === undefined && (!Number.isFinite(units) || units <= 1));

  if (h <= 7) {
    if (zweiEinheiten && flaecheOk) return freistehend ? 1 : 2;
    return 3;
  }
  if (h <= 13) return flaecheOk ? 4 : 5;
  return 5;
}

export function istHochhaus(spec) {
  const h = spec?.gebaeude?.hoehe_m;
  return Number.isFinite(h) && h > 22;
}

const BESCHREIBUNG = {
  1: "freistehend, Höhe bis 7 m, höchstens zwei Nutzungseinheiten mit zusammen höchstens 400 m²",
  2: "nicht freistehend, Höhe bis 7 m, höchstens zwei Nutzungseinheiten mit zusammen höchstens 400 m²",
  3: "sonstiges Gebäude mit Höhe bis 7 m",
  4: "Höhe bis 13 m, jede Nutzungseinheit höchstens 400 m²",
  5: "sonstiges Gebäude (z. B. Höhe über 13 m oder Nutzungseinheit über 400 m²)",
};

export default {
  id: "gebaeudeklasse",
  para: "§ 2 Abs. 3 MBO",
  title: "Einstufung in eine Gebäudeklasse (1–5)",
  evaluate(spec) {
    const klasse = berechneGebaeudeklasse(spec);
    if (klasse === null) {
      return [{
        status: "warn",
        message: "Keine Gebäudehöhe angegeben – Gebäudeklasse kann nicht bestimmt werden. Folgeregeln arbeiten eingeschränkt.",
      }];
    }
    const b = spec?.gebaeude ?? {};
    const teile = [
      `Höhe ${fmtNum(b.hoehe_m)} m`,
      `${b.wohnungen_anzahl ?? "?"} Wohnung(en)`,
      `${b.geschosse_ueber_grund ?? "?"} Vollgeschosse`,
    ];
    const findings = [{
      status: "ok",
      message: `Einstufung: Gebäudeklasse ${klasse} (${BESCHREIBUNG[klasse]}) – ${teile.join(", ")}.`,
    }];

    if (istHochhaus(spec)) {
      findings.push({
        status: "warn",
        message: `Höhe über 22 m: Das Gebäude ist zusätzlich Hochhaus und damit Sonderbau (§ 2 Abs. 4 Nr. 1 MBO). Die Gebäudeklasse bleibt ${klasse}; es gelten die Sonderbauvorschriften.`,
      });
    }

    if (Number.isFinite(b.hoehe_m) && b.dachneigung_grad > 0) {
      findings.push({
        status: "ok",
        message: "Bezugshöhe ist die angegebene Gebäudehöhe. Für die Gebäudeklasse zählt nach § 2 Abs. 3 MBO die OKFF des obersten Aufenthaltsgeschosses; liegt diese niedriger, ist die Einstufung eine Obergrenze.",
      });
    }

    return findings;
  },
};
