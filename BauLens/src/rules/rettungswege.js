import { berechneGebaeudeklasse } from "./gebaeudeklasse.js";

export default {
  id: "rettungswege",
  para: "§ 33 MBO",
  title: "Rettungswege: zweiter Rettungsweg / Treppenraum ab Gebäudeklasse 4 (vereinfacht)",
  evaluate(spec) {
    const klasse = berechneGebaeudeklasse(spec);
    const gug = spec?.gebaeude?.geschosse_ueber_grund;
    const kritisch = (klasse !== null && klasse >= 4) || (Number.isFinite(gug) && gug >= 5);

    if (!kritisch) {
      return [{
        status: "ok",
        message: `Gebäudeklasse ${klasse ?? "?"} mit höchstens drei Vollgeschossen – Rettung über die notwendige Treppe bzw. vereinfachter Nachweis ausreichend (vereinfachte Prüfung).`,
      }];
    }

    const treppenraum = spec?.gebaeude?.treppenraum_vorhanden;
    const zweiterRettungsweg = spec?.gebaeude?.zweiter_rettungsweg_vorhanden;

    if (treppenraum === true && zweiterRettungsweg === true) {
      return [{
        status: "ok",
        message: "Treppenraum als notwendige Treppe und baulicher zweiter Rettungsweg angegeben.",
      }];
    }

    /* Eine fehlende Angabe ist kein Mangel, sondern eine offene Frage. Nur ein
       ausdrücklich verneinter Treppenraum bzw. zweiter Rettungsweg ist ein
       Verstoß; sonst hätte jedes nicht deklarierte Projekt einen Fehler. */
    if (treppenraum === false || zweiterRettungsweg === false) {
      const fehlt = [
        treppenraum === false ? "Treppenraum" : null,
        zweiterRettungsweg === false ? "baulicher zweiter Rettungsweg" : null,
      ].filter(Boolean).join(" und ");
      return [{
        status: "fail",
        message: `Ab Gebäudeklasse 4 muss die notwendige Treppe ein Treppenraum sein und ein baulicher zweiter Rettungsweg vorgehalten werden (§ 33 MBO) – ${fehlt} ist im Nachweis verneint.`,
      }];
    }

    return [{
      status: "warn",
      message: "Gebäudeklasse 4 oder höher: Treppenraum und baulicher zweiter Rettungsweg sind im Nachweis nicht deklariert – vor Antrag ergänzen (§ 33 MBO).",
    }];
    return [{
      status: "warn",
      message: "Treppenraum vorhanden, aber kein baulicher zweiter Rettungsweg angegeben – Nachweis vor Antrag führen.",
    }];
  },
};
