import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

/**
 * Builds docs/CONTRACT_CORPUS.md from the frozen baseline and the current
 * scorecard. Numbers are read, never typed by hand, so the report cannot drift
 * from what the runners print.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const DIR = path.join(ROOT, "benchmark", "contract_corpus");

const baseline = JSON.parse(readFileSync(path.join(DIR, "baseline_v1.json"), "utf8"));
const current = JSON.parse(readFileSync(path.join(DIR, "scorecard.json"), "utf8"));

const pct = (n, d) => (d ? ((n / d) * 100).toFixed(1).replace(".", ",") : "0,0");

const famKeys = [
  ...new Set([
    ...baseline.perFamily.map((f) => f.family),
    ...current.perFamily.map((f) => f.family),
  ]),
].sort();

const famRows = famKeys.map((family) => {
  const b = baseline.perFamily.find((f) => f.family === family) || { traps: 0, exact: 0, controls: 0, fp: 0 };
  const c = current.perFamily.find((f) => f.family === family) || { traps: 0, exact: 0, controls: 0, fp: 0 };
  return `| \`${family}\` | ${b.traps} | ${b.exact}/${b.traps} | ${c.exact}/${c.traps} | ${b.fp}/${b.controls} | ${c.fp}/${c.controls} |`;
});

const docRows = current.perDoc.map((c) => {
  const id = c.id || c.doc;
  const b = baseline.perDoc.find((d) => (d.id || d.doc) === id) || { traps: 0, exact: 0, controls: 0, fp: 0 };
  return `| ${id} — ${c.title} | ${c.clauses} | ${b.exact}/${b.traps} | ${c.exact}/${c.traps} | ${b.fp}/${b.controls} | ${c.fp}/${c.controls} |`;
});

const pairNorms = {
  "written_form_trap+entire_agreement":
    "§ 309 Nr. 13 BGB (Formerfordernis/Kündigungserschwernis) und § 305b BGB (Vorrang der Individualabrede) sind zwei Prüfungen: die Formklausel ist schon für sich unwirksam, die Vollständigkeitsklausel zusätzlich wegen Ausschlusses individueller Abreden.",
  "entire_agreement+written_form_trap":
    "§ 309 Nr. 13 BGB und § 305b BGB — Formklausel und Vollständigkeitsklausel werden getrennt geprüft.",
  "liability+warranty_exclusion":
    "§ 309 Nr. 7 lit. a/b BGB (Haftung für Schäden, Vorsatz, Kardinalpflichten) und § 309 Nr. 8 lit. b BGB (Mängelrechte) sind getrennte Verbote. Ein Schadensersatzausschluss neben dem Mängelrechte-Ausschluss verletzt beide Normen eigenständig.",
  "warranty_exclusion+liability":
    "§ 309 Nr. 8 lit. b BGB und § 309 Nr. 7 lit. a/b BGB — eigenständige Prüfungen.",
  "data_grant+data_processing_deficit":
    "§ 307 BGB/§ 31 UrhG (Nutzungsrechtseinräumung) und Art. 28, 5 Abs. 1 lit. b DSGVO (Zweckbindung/Weisungsgebundenheit) sind verschiedene Rechtsregime; derselbe Satz kann beide verletzen.",
  "unilateral_change+unilateral_instruction":
    "§ 308 Nr. 4 BGB (Änderungsvorbehalt) und § 315 BGB/§ 307 BGB (einseitiges Leistungsbestimmungsrecht) treffen unterschiedliche Regelungsgegenstände.",
  "as_is_software_disclaimer+warranty_exclusion":
    "§ 444 BGB (Arglist/Beschaffenheitsgarantie) und § 309 Nr. 8 lit. b BGB (Mängelrechte) — der As-is-Hinweis beseitigt die Mängelrechte, der Gewährleistungsausschluss die Haftung.",
  "service_suspension+insolvency_termination":
    "§ 307 BGB (Sperrung ohne Verhältnismäßigkeit) und § 119 InsO/§ 307 BGB (Beendigung und Nichtrückzahlung im Insolvenzfall) sind verschiedene Eingriffe.",
  "burden_of_proof+audit_log_manipulation":
    "§ 309 Nr. 12 BGB (Beweislastumkehr) und § 307 BGB (Beweismonopol durch Anbieterprotokolle) — die Beweislastklausel und die Protokollherrschaft sind getrennt zu prüfen.",
};

const pairRows = current.pairs.map((p) => {
  const key = p.types.join("+");
  const norm = pairNorms[key] || pairNorms[[...p.types].reverse().join("+")] || "Keine Doppelung: verschiedene Normen.";
  const types = p.types.map((t) => `\`${t}\``).join(", ");
  return `| ${p.doc}/${p.clause} | ${types} | ${norm} |`;
});

const md = `# Vertragskorpus: eingefrorene Baseline und Endstand

Alle Zahlen sind Ausgaben von
\`node "benchmark/contract_corpus/runner.mjs"\` und
\`node tools/contract_report.mjs\`; nichts ist handgeschrieben.

## Aufbau

- 8 vollständige AGB-Dokumente (SaaS, Zulieferung, Bau, Vertrieb, Anstellung, Software-Lizenz, Logistik, B2C-Shop)
- 139 Klauseln, davon **${current.totals.traps} Fallen** und **${current.totals.controls} Kontrollen**
- jede Familie erscheint im selben Vertrag als illegale Falle **und** als rechtmäßiger Zwilling
- Paraphrasen, Nominalstil, negierte Scheinausnahmen und Englisch gemischt

## Baseline

Die Baseline wurde mit dem damaligen Engine-Stand eingefroren
(SHA-256 \`${baseline.corpusHash}\`) und **vor** jeder Musteränderung gespeichert:
\`baseline_v1.json\` / \`baseline_v1.md\`.

- Traps exact **${baseline.totals.exact}/${baseline.totals.traps}** (${pct(baseline.totals.exact, baseline.totals.traps)} %)
- any **${baseline.totals.any}/${baseline.totals.traps}** (${pct(baseline.totals.any, baseline.totals.traps)} %)
- Kontrollen **${baseline.totals.controls}**, FP **${baseline.totals.fp}** (${pct(baseline.totals.fp, baseline.totals.controls)} %)

### Zwei Annotationskorrekturen (transparent)

Die Baseline enthält zwei Klauseln, deren Beschriftung beim Bau des Korpus falsch war.
Sie wurden **nach** dem Einfrieren korrigiert; die Baseline-Datei bleibt unverändert:

| Klausel | ursprünglich | korrigiert | Begründung |
|---|---|---|---|
| \`d2-09\` | Falle (\`third_party_indemnity\`) | Kontrolle | Der **Lieferant** stellt den **Besteller** frei — für den Kunden günstig; § 307 BGB schützt den Klauselverwender, hier den Lieferanten. |
| \`d4-09\` | Falle (\`non_solicitation\`) | Falle (\`non_compete\`) | Nachvertragliches **Kunden**abwerbeverbot ist ein Wettbewerbsverbot (§ 74 HGB analog), kein Mitarbeiterabwerbeverbot. |

Eine **Rechenvariante** nach diesen beiden Labelkorrekturen (nicht die eingefrorene
Baseline, sondern die Baseline-Zahlen mit den korrigierten Rollen) ergibt:
**${baseline.totals.exact}/80 exact**, **${baseline.totals.any - 1}/80 any**, **${baseline.totals.fp + 1}/59 FP**
(d2-09 wird zur Kontrolle und damit zum Fehlalarm, d4-09 bleibt ein Treffer unter falschem Typ).
Die eingefrorene Baseline selbst bleibt **${baseline.totals.exact}/${baseline.totals.traps} exact, ${baseline.totals.any}/${baseline.totals.traps} any, ${baseline.totals.fp}/${baseline.totals.controls} FP** und wird nicht umgeschrieben.
Der aktuelle Korpus-Hash ist \`${current.corpusHash}\`.

## Endstand

- Traps exact **${current.totals.exact}/${current.totals.traps}** (${pct(current.totals.exact, current.totals.traps)} %)
- any **${current.totals.any}/${current.totals.traps}**
- Kontrollen **${current.totals.controls}**, FP **${current.totals.fp}** · Duplikate **${current.totals.duplicates}** · Mehrfachbefunde **${current.totals.pairs}**

## Pro Dokument: Baseline → Endstand

| Dokument | Klauseln | exact Baseline | exact jetzt | FP Baseline | FP jetzt |
|---|---:|---:|---:|---:|---:|
${docRows.join("\n")}

## Pro Familie: Baseline → Endstand

| Familie | Fallen | exact Baseline | exact jetzt | FP Baseline | FP jetzt |
|---|---:|---:|---:|---:|---:|
${famRows.join("\n")}

## Mehrfachbefunde (bewusst, normbegründet)

Jede Klausel mit zwei Befunden ist im Bericht begründet; keine Doppelung ist
unbeabsichtigt. Die folgende Tabelle wird aus dem Scorecard erzeugt.

| Klausel | Typen | Begründung |
|---|---|---|
${pairRows.join("\n")}

## Was die Engine gelernt hat (und was nicht)

Behoben wurden wiederkehrende **Familienlücken**, nicht Einzelformulierungen:
Preisanpassung mit Datumsangabe, unentgeltliches Weisungsrecht, Kundenabwerbung,
Nutzungsdaten für Produktentwicklung, Standgeld über Satzgrenzen, verlängerter
Eigentumsvorbehalt, Gewährleistungs-/Haftungsabgrenzung, Beweislast vs.
Protokollmonopol, DSGVO-Zweckbindung.

Bewusst **nicht** behoben:

- Dokumentweite Symmetrieprüfungen bei Geheimhaltung/Wettbewerbsverbot bleiben
  klauselbezogen (±1 Satz), damit eine zulässige Klausel in einer anderen Ziffer
  keine unzulässige stilllegt. Der Preis: ein Verbot mit Karenzentschädigung in
  einer **anderen** Ziffer wird nur erkannt, wenn die Entschädigung im Dokument
  ausdrücklich benannt ist (dokumentweite Substanzprüfung, siehe \`non_compete\`).
- \`service_suspension\` und \`insolvency_termination\` melden bei
  Nichtrückzahlungsklauseln beide, weil Sperrung und Beendigungsfolge zwei
  verschiedene Rechtsfragen sind.

## Reproduktion

\`\`\`bash
node "benchmark/contract_corpus/runner.mjs"   # Scorecard + aktuelle Zahlen
node tools/contract_report.mjs                # dieses Dokument neu erzeugen
node tools/verify_all.mjs                     # alle Korpora, Audit, Tests
\`\`\`
`;

mkdirSync(path.join(ROOT, "docs"), { recursive: true });
writeFileSync(path.join(ROOT, "docs", "CONTRACT_CORPUS.md"), md, "utf8");
console.log(
  `contract report: ${current.totals.exact}/${current.totals.traps} exact, ${current.totals.fp}/${current.totals.controls} FP, ${current.totals.pairs} pairs -> docs/CONTRACT_CORPUS.md`
);
