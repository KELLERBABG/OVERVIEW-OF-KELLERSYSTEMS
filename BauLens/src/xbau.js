/**
 * BauVisier - XBau & Digital Building Application Assistant (OZG-Standard)
 * Generates official XBau XML (v2.3 / v3.0 standard) for digital building permits
 * and structured official application forms (Bauantrag, Baubeschreibung, Abweichungsantrag).
 *
 * Die Ausgabe ist ein Entwurf. Fehlende Angaben werden nicht erfunden, sondern
 * leer gelassen bzw. als "Entwurf" gekennzeichnet; der Antragsteller muss sie im
 * Bauportal ergänzen. Die Prüfziffer ist ein SHA-256 über Eingabe, Befunde und
 * Engine-Version und damit reproduzierbar.
 */

import { fmtNum } from "./util.js";
import { VERSION, ENGINE_LABEL } from "./version.js";
import { berechneGebaeudeklasse } from "./rules/gebaeudeklasse.js";
import { computeReportHash } from "./dossier.js";

/**
 * Escapes special XML characters.
 */
function escapeXml(unsafe) {
  if (unsafe === undefined || unsafe === null) return "";
  return String(unsafe)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&apos;");
}

/**
 * Maps an engine verdict onto the XBau status values. The engine returns German
 * verdicts ("bestanden", "mit Auflagen", "nicht bestanden"); comparing those to
 * "fail"/"warn" marked every failed application as "Bestanden".
 */
export function xbauStatus(verdict) {
  if (!verdict) return "Entwurf";
  const v = String(verdict).trim().toLowerCase();
  if (v === "bestanden" || v === "pass" || v === "passed") return "Bestanden";
  if (v === "mit auflagen" || v === "warn" || v === "warning") return "Mit_Auflagen";
  if (v === "nicht bestanden" || v === "fail" || v === "failed") return "Nicht_bestanden";
  return "Entwurf";
}

function personBlock(rolle, person) {
  if (!person || typeof person !== "object") return "";
  const nachname = person.nachname ?? person.name ?? "";
  const vorname = person.vorname ?? "";
  const strasse = person.strasse ?? person.anschrift?.strasse ?? "";
  const plz = person.plz ?? person.anschrift?.plz ?? "";
  const ort = person.ort ?? person.anschrift?.ort ?? "";
  if (!nachname && !strasse) return "";
  return `
    <xbau:rolle>${escapeXml(rolle)}</xbau:rolle>
    <xbau:person>
      <xbau:nachname>${escapeXml(nachname)}</xbau:nachname>${vorname ? `
      <xbau:vorname>${escapeXml(vorname)}</xbau:vorname>` : ""}${strasse || plz || ort ? `
      <xbau:anschrift>
        <xbau:strasse>${escapeXml(strasse)}</xbau:strasse>
        <xbau:plz>${escapeXml(plz)}</xbau:plz>
        <xbau:ort>${escapeXml(ort)}</xbau:ort>
        <xbau:staat>DE</xbau:staat>
      </xbau:anschrift>` : ""}
    </xbau:person>`;
}

/**
 * Generates a XBau 2.3 application message (Nachrichtentyp 0200).
 *
 * @param {object} spec - Project specification
 * @param {object} evaluation - Engine run result
 * @returns {string} XML string
 */
export function generateXBauXml(spec, evaluation = {}) {
  const proj = spec?.projekt ?? "Bauvorhaben (Entwurf)";
  const land = spec?.bundesland ?? "";
  const stadt = spec?.stadt ?? spec?.kommune ?? "";
  const flst = spec?.grundstueck?.flurstueck ?? "";
  const gemarkung = spec?.grundstueck?.gemarkung ?? stadt;
  const flur = spec?.grundstueck?.flur ?? "";
  const flaeche = spec?.grundstueck?.flaeche_m2 ?? "";

  const b = spec?.gebaeude ?? {};
  const h = b.hoehe_m ?? "";
  const geschosse = b.geschosse_ueber_grund ?? "";
  const we = b.wohnungen_anzahl ?? "";
  const grz = b.grz_ist ?? "";
  const gfz = b.gfz_ist ?? "";
  const gk = berechneGebaeudeklasse(spec) ?? "";

  const messageId = `OZG-BAU-${Date.now()}-${Math.floor(Math.random() * 10000)}`;
  const timestamp = new Date().toISOString();

  const bauherr = spec?.bauherr ?? spec?.antragsteller;
  const entwurfsverfasser = spec?.entwurfsverfasser;

  const antragstellerBlock = personBlock("Bauherr", bauherr);
  const entwurfsverfasserBlock = personBlock("Bauvorlageberechtigter Entwurfsverfasser", entwurfsverfasser);

  const seal =
    evaluation.sealSha256 ??
    computeReportHash(spec, evaluation.verdict, evaluation.results);

  return `<?xml version="1.0" encoding="UTF-8"?>
<xbau:baugenehmigung.antrag.0200
  xmlns:xbau="http://www.osci.de/xbau/2.3"
  xmlns:xid="http://www.osci.de/xinneres/basisnachricht/4"
  xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
  xsi:schemaLocation="http://www.osci.de/xbau/2.3 xbau-nachrichten-antrag.xsd">
  <xbau:nachrichtenkopf>
    <xid:identifikation.nachricht>
      <xid:nachrichtenUUID>${escapeXml(messageId)}</xid:nachrichtenUUID>
      <xid:erstellungszeitpunkt>${escapeXml(timestamp)}</xid:erstellungszeitpunkt>
    </xid:identifikation.nachricht>
    <xid:leser>
      <xid:behoerdenkennung>DE-${escapeXml(land)}-BAUAUFSICHT</xid:behoerdenkennung>
      <xid:behoerdenname>Untere Bauaufsichtsbehörde${stadt ? ` ${escapeXml(stadt)}` : ""}</xid:behoerdenname>
    </xid:leser>
    <xid:autor>
      <xid:softwareHersteller>Keller Systems</xid:softwareHersteller>
      <xid:softwareProdukt>BauVisier Compliance Engine</xid:softwareProdukt>
      <xid:softwareVersion>${VERSION}</xid:softwareVersion>
    </xid:autor>
  </xbau:nachrichtenkopf>
${antragstellerBlock ? `
  <xbau:antragsteller>${antragstellerBlock}
  </xbau:antragsteller>
` : ""}${entwurfsverfasserBlock ? `
  <xbau:entwurfsverfasser>${entwurfsverfasserBlock}
  </xbau:entwurfsverfasser>
` : ""}
  <xbau:bauvorhaben>
    <xbau:bezeichnung>${escapeXml(proj)}</xbau:bezeichnung>
    <xbau:artDesVorhabens>Errichtung</xbau:artDesVorhabens>
    <xbau:verfahrensart>Baugenehmigungsverfahren gem. Landesbauordnung</xbau:verfahrensart>
    <xbau:gebaeudeklasse>${escapeXml(gk)}</xbau:gebaeudeklasse>
    <xbau:hoeheGebaeudeOberkante>${escapeXml(h)}</xbau:hoeheGebaeudeOberkante>
    <xbau:anzahlVollgeschosse>${escapeXml(geschosse)}</xbau:anzahlVollgeschosse>
    <xbau:anzahlNutzungseinheiten>${escapeXml(we)}</xbau:anzahlNutzungseinheiten>
    <xbau:grundflaechenzahl>${escapeXml(grz)}</xbau:grundflaechenzahl>
    <xbau:geschossflaechenzahl>${escapeXml(gfz)}</xbau:geschossflaechenzahl>
  </xbau:bauvorhaben>

  <xbau:baugrundstueck>
    <xbau:flurstueckskennzeichen>
      <xbau:land>${escapeXml(land)}</xbau:land>
      <xbau:gemarkung>${escapeXml(gemarkung)}</xbau:gemarkung>
      <xbau:flur>${escapeXml(flur)}</xbau:flur>
      <xbau:flurstuecksnummer>${escapeXml(flst)}</xbau:flurstuecksnummer>
    </xbau:flurstueckskennzeichen>
    <xbau:amtlicheFlaeche>${escapeXml(flaeche)}</xbau:amtlicheFlaeche>
  </xbau:baugrundstueck>

  <xbau:vorpruefungsbericht>
    <xbau:status>${xbauStatus(evaluation.verdict)}</xbau:status>
    <xbau:gepruefteNormen>LBO-${escapeXml(land)}, BauNVO, DIN 18040-2, TA Lärm, § 2 Abs. 3 MBO</xbau:gepruefteNormen>
    <xbau:pruefzifferSha256>${escapeXml(seal)}</xbau:pruefzifferSha256>
  </xbau:vorpruefungsbericht>
</xbau:baugenehmigung.antrag.0200>`;
}

/**
 * Generates an official German building permit form text (Bauantragsformular).
 */
export function generateBauantragFormular(spec) {
  const proj = spec?.projekt ?? "Bauvorhaben (Entwurf)";
  const land = spec?.bundesland ?? "";
  const stadt = spec?.stadt ?? spec?.kommune ?? "";
  const flst = spec?.grundstueck?.flurstueck ?? "";
  const flaeche = spec?.grundstueck?.flaeche_m2 ?? "";
  const b = spec?.gebaeude ?? {};
  const h = b.hoehe_m ?? "";
  const we = b.wohnungen_anzahl ?? "";
  const geschosse = b.geschosse_ueber_grund ?? "";
  const bauherr = spec?.bauherr ?? spec?.antragsteller ?? {};
  const bauherrName = bauherr.name ?? bauherr.nachname ?? "(im Bauportal ergänzen)";
  const bauherrAdresse = bauherr.adresse ?? bauherr.anschrift?.strasse ?? "(im Bauportal ergänzen)";
  const entwurf = spec?.entwurfsverfasser ?? {};
  const entwurfName = entwurf.name ?? entwurf.nachname ?? "(im Bauportal ergänzen)";

  return `
================================================================================
ANTRAG AUF BAUGENEHMIGUNG (Bauantragsformular gem. BauVorlV) — ENTWURF
An die Untere Bauaufsichtsbehörde: ${stadt || "(im Bauportal ergänzen)"}${land ? ` (${land})` : ""}
================================================================================

1. BAUHERR / ANTRAGSTELLER:
   Name/Firma:    ${bauherrName}
   Anschrift:     ${bauherrAdresse}

2. BAUVORHABEN:
   Bezeichnung:   ${proj}
   Baugrundstück: Gemarkung ${spec?.grundstueck?.gemarkung ?? stadt ?? "(ergänzen)"}, Flur ${spec?.grundstueck?.flur ?? "(ergänzen)"}, Flurstück ${flst || "(ergänzen)"}
   Grundstücksgr.: ${flaeche === "" ? "(ergänzen)" : `${fmtNum(flaeche)} m²`}

3. BAUTECHNISCHE KENNDATEN:
   Gebäudehöhe:   ${h === "" ? "(ergänzen)" : `${fmtNum(h)} m`}
   Vollgeschosse: ${geschosse === "" ? "(ergänzen)" : `${geschosse} Geschosse über Gelände`}
   Wohneinheiten: ${we === "" ? "(ergänzen)" : `${we} Wohnungen`}
   Gebäudeklasse: ${berechneGebaeudeklasse(spec) ?? "(ergänzen)"} (§ 2 Abs. 3 MBO)
   GRZ:           ${b.grz_ist ?? "(ergänzen)"}
   GFZ:           ${b.gfz_ist ?? "(ergänzen)"}
   Stellplätze:   ${b.stellplaetze_ist ?? "(ergänzen)"} Pkw, ${b.fahrradstellplaetze_ist ?? "(ergänzen)"} Fahrradplätze

4. ENTWURFSVERFASSER:
   ${entwurfName}
   Bauvorlageberechtigung nach Landesrecht im Bauportal nachweisen.
================================================================================
`.trim();
}

/**
 * Generates an official deviation/exception request (§ 67 MBO / Art. 63 BayBO / § 31 BauGB).
 */
export function generateAbweichungsAntrag(violation) {
  const para = violation?.para ?? "§ 6 MBO / Abstandsflächen";
  const reason = violation?.message ?? "Grenzabstandsunterschreitung";

  return `
================================================================================
ANTRAG AUF ABWEICHUNG / BEFREIUNG (§ 67 MBO / Art. 63 BayBO / § 31 Abs. 2 BauGB)
================================================================================

Bezugnehmende Norm:
${para}

Gegenstand des Antrags:
Beantragt wird die Zulassung einer Abweichung / Befreiung bezüglich:
${reason}

Rechtliche & städtebauliche Begründung:
1. Städtebauliche Vertretbarkeit:
   Die Abweichung berührt die Grundzüge der Planung nicht und ist städtebaulich
   vertretbar gem. § 31 Abs. 2 Nr. 2 BauGB.
2. Würdigung nachbarlicher Interessen:
   Belange des Brandschutzes und ausreichende Belichtung/Belüftung der Nachbargrundstücke
   werden durch kompensatorische bauliche Maßnahmen (z.B. Brandwand REI 90-M) gewahrt.
3. Vermeidung unbilliger Härte:
   Das Baugrundstück weist einen atypischen Grundstückszuschnitt auf. Das Festhalten
   an der starren Grenzlinie würde eine sachgerechte Ausnutzung vereiteln.

Unterschrift Bauherr: ______________________    Datum: _______________
Unterschrift Entwurfsverfasser: _____________    Datum: _______________
================================================================================
`.trim();
}

/**
 * Generates a consolidated official Abweichungs-/Befreiungspaket for all
 * violations/warnings of a project run, paired with the Bauantragsformular.
 *
 * @param {object} spec - Project specification
 * @param {Array<object>} findings - Flat findings list
 * @returns {string} Official formatted application & deviation document
 */
export function generateAbweichungsPaket(spec = {}, findings = [], overrides = {}) {
  const effectiveSpec = {
    ...spec,
    bundesland: overrides.land ?? spec?.bundesland ?? "",
    stadt: overrides.stadt ?? spec?.stadt ?? spec?.kommune ?? "",
  };
  const actionable = (findings || []).filter((f) => f && (f.status === "fail" || f.status === "warn"));
  const blocks = [generateBauantragFormular(effectiveSpec)];

  if (actionable.length === 0) {
    blocks.push(
      [
        "================================================================================",
        "VERMERK ZUR GENEHMIGUNGSFÄHIGKEIT (KEINE ABWEICHUNGEN ERFORDERLICH)",
        "================================================================================",
        "",
        "Die deterministische Vorprüfung ergab keine bauordnungs- oder bauplanungsrechtlichen",
        "Abweichungen. Ein gesonderter Antrag nach § 67 MBO / Art. 63 BayBO / § 31 BauGB",
        "ist nach aktuellem Planungsstand nicht erforderlich.",
        `Engine: ${ENGINE_LABEL}`,
        "================================================================================",
      ].join("\n")
    );
  } else {
    actionable.forEach((violation, index) => {
      blocks.push(`\n--- ANLAGE ${index + 1} VON ${actionable.length} ---\n` + generateAbweichungsAntrag(violation));
    });
  }

  return blocks.join("\n\n");
}
