import { isNum } from "../util.js";

/**
 * Grenzbebauung (Bauen an der Grundstücksgrenze).
 *
 * Die frühere Fassung erzeugte auf jedem Projekt zwei dauerhafte Warnungen und
 * machte damit in Bayern und Berlin den Befund "bestanden" unmöglich. Diese
 * Fassung prüft nur, was sie tatsächlich aus den Eingaben ableiten kann: ob eine
 * Außenwand auf der Grenze steht (Abstand 0) und ob eine privilegierte
 * Grenzgarage vorliegt. Ohne Grenzangaben äußert sie sich nicht.
 */
const GRENZE_TOLERANZ_M = 0.05;

export default {
  id: "grenzbebauung",
  para: "Art. 6 Abs. 7 BayBO / § 6 ff. BauO Bln",
  title: "Grenzbebauung (Bauen an der Grundstücksgrenze)",
  evaluate(spec) {
    const grenz = spec?.grundstueck?.grenzabstaende;
    if (typeof grenz !== "object" || grenz === null || Array.isArray(grenz)) return [];

    const aufDerGrenze = Object.entries(grenz).filter(
      ([, dist]) => isNum(dist) && Math.abs(dist) <= GRENZE_TOLERANZ_M
    );
    if (aufDerGrenze.length === 0) return [];

    const garage = spec?.gebaeude?.grenzgarage;
    const seiten = aufDerGrenze.map(([seite]) => seite).join(", ");

    if (garage?.vorhanden === true) {
      return [{
        status: "warn",
        message: `Bebauung auf der Grundstücksgrenze (${seiten}) mit deklarierter Grenzgarage. Die Privilegierung nach § 6 Abs. 8 MBO / Art. 6 Abs. 7 BayBO / § 6 Abs. 8 BauO NRW ist an Wandhöhe (max. 3 m), Grenzlänge (max. 9 m) und Gesamtlänge (max. 15 m) gebunden – im Planrecht bestätigen lassen.`,
      }];
    }

    return [{
      status: "warn",
      message: `Außenwand auf der Grundstücksgrenze (${seiten}) ohne deklarierte Grenzgarage. Ob an die Grenze gebaut werden darf, ergibt sich aus Bebauungsplan, Innenbereichslage und Grenzwand-Anforderungen; das ist hier nur ein Hinweis, keine Prüfung.`,
    }];
  },
};
