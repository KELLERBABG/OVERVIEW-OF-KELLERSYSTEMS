# Risikoklassifizierung nach der KI-Verordnung (VO (EU) 2024/1689)
### Memo für Kanzlei- und Unternehmensjuristen · Entwurf zur juristischen Freigabe

**Stand:** 2026-11-28 · **Produkt:** ClauseLens v1.0 · **Erstellt von:** Keller Systems
**Zur Zeichnung durch:** zugelassenen Rechtsanwalt (Legal Advisory Board)

> **Status:** Dieses Memo ist ein Entwurf und keine Rechtsberatung. Es muss vor Verwendung
> gegenüber einer Kanzlei oder einem Kunden von einem Volljuristen geprüft und gezeichnet werden.

---

## 1. Fragestellung

Fällt ClauseLens in den Anwendungsbereich der KI-Verordnung, und wenn ja, in welche
Risikokategorie? Welche Pflichten treffen den Anbieter, und welche Zusicherungen kann er einem
Kanzleikunden geben?

## 2. Ergebnis in einem Satz

**Die ausgelieferte Standardversion (v1.0) ist kein KI-System im Sinne von Art. 3 Nr. 1 der
VO (EU) 2024/1689**, weil sie keine Inferenz aus gelernten Parametern vornimmt, sondern
deterministische Mustererkennung auf Basis fest kodierter Regeln. **Wird die optionale
LLM-Komponente (M4) aktiviert, ist das Gesamtsystem als KI-System einzustufen; es bleibt dann
voraussichtlich ein System mit *begrenztem* Risiko (Transparenzpflichten nach Art. 50), nicht
hochrisiko, sofern die menschliche Letztentscheidung gesichert bleibt.**

## 3. Begründung

### 3.1 Standardversion: keine KI im Rechtssinne

Der Wortlaut des Art. 3 Nr. 1 VO (EU) 2024/1689 setzt ein System voraus, das „aus Eingaben
ableitet, wie Ausgaben erzeugt werden (…), insbesondere Modelle für maschinelles Lernen“, und das
mit unterschiedlichem Autonomiegrad operiert. ClauseLens v1.0 arbeitet demgegenüber mit:

- **128 fest kodierten Klauseldetektoren** (reguläre Ausdrücke mit juristisch begründetem
  Tatbestand und Rechtsfolge), erweiterbar um kundeneigene Regeln;
- **keiner** gelernten Parametrisierung, keinem Trainingsdatensatz, keiner statistischen
  Klassifikation;
- **deterministischem** Verhalten: gleicher Text + gleiche Konfiguration ⇒ identische Befunde.

Das ist klassische Regel-basierte Software (vergleichbar einer Steuerberechnung oder einer
formalen Prüfregel), nicht „KI“. Ein Modell wird weder trainiert noch inferiert.

### 3.2 Optionale LLM-Komponente (M4, heute nicht ausgeliefert)

Falls ein Kunde die geplante Local-LLM-Schicht (vLLM/Ollama, ausschließlich kundeneigene
Endpunkte) aktiviert, entsteht ein KI-System. Bewertung:

| Prüfpunkt | Bewertung |
|---|---|
| **Verbotene Praktiken (Art. 5)** | nicht einschlägig — keine Manipulation, kein Social Scoring, keine biometrische Kategorisierung |
| **Hochrisiko (Art. 6 i. V. m. Anhang III)** | **nicht** einschlägig. Anhang III Nr. 8 erfasst die *Rechtspflege und demokratische Prozesse*, insbesondere Systeme zur Unterstützung von Gerichten bei der Rechtsanwendung. ClauseLens unterstützt die kautelarjuristische Vorprüfung durch Anwälte und trifft keine Entscheidung in einem gerichtlichen Verfahren. Es ist kein Sicherheitsbauteil eines Produkts nach Anhang I. |
| **Begrenztes Risiko (Art. 50)** | **einschlägig**: Der Nutzer muss erkennen können, dass er mit einem KI-System interagiert; maschinell erzeugte Ausgaben sind als solche kenntlich zu machen. |
| **Transparenz / AI Literacy (Art. 4)** | Anwender sind über Funktionsweise und Grenzen zu informieren; Schulungsmaterial ist bereitzustellen. |

### 3.3 Warum die Hochrisiko-Einstufung auch bei LLM-Nutzung nicht greift

1. **Menschliche Letztentscheidung ist architektonisch erzwungen.** Jede Ausgabe ist ein
   Prüfhinweis mit Zitat und Gegenvorschlag; die RDG-konforme Kennzeichnung („keine
   Rechtsberatung, ersetzt keine anwaltliche Prüfung“) steht in jedem Bericht.
2. **Kein autonomer Entscheidungsvollzug.** Die Software unterschreibt nicht, reicht nicht ein,
   entscheidet nicht über Rechte. Sie schlägt vor; der Anwalt entscheidet.
3. **Grounding-Zwang (geplant, M4):** LLM-Befunde müssen als wörtliches Zitat im Dokument
   nachweisbar sein und eine verifizierte Wissensbasis-ID tragen; erfundene Aktenzeichen werden
   verworfen. Das reduziert das Halluzinationsrisiko, das den Hochrisiko-Tatbestand typischerweise
   begründet.
4. **Keine Profilbildung über Personen**, keine biometrischen Daten, keine Emotionserkennung.

## 4. Pflichten des Anbieters (ab LLM-Aktivierung)

| Pflicht | Umsetzung | Status |
|---|---|---|
| Transparenzhinweis gegenüber Nutzern (Art. 50) | Hinweis „KI-gestützt“ im Studio und in Berichten, sobald die Schicht aktiv ist | offen (M4) |
| AI-Literacy-Information (Art. 4) | Abschnitt in `docs/USAGE.md` + Schulungsfolie für Kunden | offen |
| Technische Dokumentation, Risikomanagement, Daten-Governance | nur bei Hochrisiko erforderlich — nach hiesiger Bewertung nicht einschlägig | nicht erforderlich |
| Registrierung in der EU-Datenbank | nur bei Hochrisiko/Anhang III | nicht erforderlich |
| Kennzeichnung maschinell erzeugter Inhalte | Berichtsfußzeile mit Erzeugungsweg („deterministisch“ vs. „KI-unterstützt“) | teilweise (RDG-Disclaimer vorhanden) |

## 5. Zusicherungen, die der Anbieter Kanzleien geben kann

1. Die **heute ausgelieferte** Version enthält **kein** KI-Modell, **kein** Training auf
   Kundendaten und **keine** externe Inferenz.
2. Es findet **kein** Modelltraining mit Mandatsdaten statt — weder heute noch in der geplanten
   LLM-Schicht (rein lokale Inferenz, keine Rückflüsse).
3. Sollte künftig eine KI-Komponente ausgeliefert werden, wird sie **standardmäßig deaktiviert**
   sein, nur gegen kundeneigene Endpunkte arbeiten und die Transparenzpflichten nach Art. 50
   erfüllen. Der Kunde wird vorab informiert.
4. Eine Höherstufung als Hochrisiko-System ist nach derzeitigem Stand nicht zu erwarten; sollte
   sich die Rechtslage oder der Produktumfang ändern, wird die Klassifizierung neu bewertet und
   dem Kunden mitgeteilt.

## 6. Offene Punkte für die juristische Freigabe

1. Bestätigung der Einordnung „kein KI-System“ für die Regelengine (Art. 3 Nr. 1) — insbesondere
   die Abgrenzung zu „inferenzbasierten“ Expertensystemen.
2. Bestätigung, dass die Anhang-III-Nr.-8-Ausnahme (Rechtspflege) bei einer reinen
   Anwaltsunterstützung nicht greift.
3. Prüfung, ob die Einstufung als „begrenztes Risiko“ bei aktivierter LLM-Schicht ausreicht oder
   eine Konformitätsbewertung freiwillig vorgenommen werden sollte (Wettbewerbsargument).
4. Abstimmung mit der RDG-Positionierung (`docs/COMPLIANCE.md`), damit beide Papiere dieselbe
   Aussage treffen.

---

**Zeichnung nach Prüfung:**

Name, Funktion: ................................................

Ort, Datum: ................................................ Unterschrift: ................................................
