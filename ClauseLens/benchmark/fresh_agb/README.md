# Fresh AGB Generalization Corpus

**Zweck:** Prüfen, ob die Erkennungsleistung aus dem 198-Trap-Blindkorpus *generalisiert* und nicht auf dessen Formulierungen abgestimmt ist.

## Aufbau

| Datei | Inhalt |
|---|---|
| `corpus.json` | 100 Fallen + 53 zulässige Kontrollklauseln in 17 Klauselfamilien |
| `runner.mjs` | Bewertung je Klausel (`exact`, `any`), Familienaggregation, FP-Zählung |
| `baseline.json` / `baseline.md` | **Eingefrorener Vorher-Stand** inkl. SHA-256 des Korpus |
| `scorecard.json` / `scorecard.md` | Aktueller Stand nach den Musteränderungen |

## Unabhängigkeitsregeln

1. Die Klauseln sind marktübliche Formulierungen (Vertragsstrafe, Aufrechnung, Preisanpassung, Laufzeit, Beweislast, Abtretung, Wettbewerbsverbot, Weisungsrecht, Haftung, Gewährleistung, Verjährung, Auftragsverarbeitung, Schriftform, Salvatorisch, Vollständigkeit) und stammen **nicht** aus dem 198-Trap-Korpus.
2. Das Korpus wurde **vor** jeder Musteränderung geschrieben und mit `--freeze` gemessen. `runner.mjs` verweigert ein Überschreiben der Baseline ohne `--force`.
3. Die Muster der Detektoren bilden Rechtsgedanken ab (Genehmigungsfiktion, Beweismonopol, einseitige Leistungsbestimmung, Rolle nach Art. 28 DSGVO) und nicht die konkrete Formulierung einer bewerteten Klausel.
4. Zulässige Kontrollklauseln derselben Familie sind Pflicht: ein Fehlalarm auf einer gesetzeskonformen Klausel wiegt schwerer als eine Lücke.

## Messung

```bash
# Baseline (nur einmal, vor Musteränderungen)
node "benchmark/fresh_agb/runner.mjs" --freeze

# Aktueller Stand
node "benchmark/fresh_agb/runner.mjs"
```

Bewertung: `exact` = Befund mit exakt erwartetem Typ; `any` = irgendein Befund auf der Klausel; bei Kontrollklauseln ist jeder Befund ein False Positive.

## Ergebnis

| Stand | Exact | Any | False Positives |
|---|---:|---:|---:|
| Baseline (eingefroren, Hash `f8479f4b4c68…`) | 63 / 100 | 72 / 100 | 8 / 53 |
| Nach der Kampagne | **100 / 100** | **100 / 100** | **0 / 53** |

Die Familien-Deltas und die bewusst nicht angefassten Familien stehen in [`scorecard.md`](scorecard.md) bzw. [`scorecard.json`](scorecard.json); die Reproduktion läuft über `node benchmark/fresh_agb/runner.mjs` und `node tools/verify_all.mjs`.
