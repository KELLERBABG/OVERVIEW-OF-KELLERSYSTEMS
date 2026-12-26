# ClauseLens

![ClauseLens Banner](assets/banner.svg)

> **Autonome Vertragsanalyse & AGB-Auditierung für KMU und B2B.**  
> Findet versteckte Verlängerungsfallen, einseitige Haftungsausschlüsse und unzulässige Klauseln nach BGB §§ 305–310 — mit klartextlichen Gegenvorschlägen für die Nachverhandlung.  
> **100% Offline & DSGVO-konform · Lokale Regelengine (pdfjs-dist für PDF-Parsing) · Node.js ≥ 18.**

---

## Highlights

- **Schlanke Laufzeit & 100% Lokal:** Die Regelengine selbst läuft ohne externe APIs oder Cloud-LLMs direkt unter Node.js ≥ 18 (`pdfjs-dist` wird lokal für komplexe PDF-Dokumente genutzt).
- **100% Air-Gapped & DSGVO-konform:** Verarbeitet Verträge lokal im Arbeitsspeicher; keine Datenübertragung an Cloud-LLMs oder externe Server. Schriften (`Inter`, `Source Serif 4`, `IBM Plex Mono`) werden self-hosted aus `assets/fonts/` geladen — kein Google-Fonts-Abruf, kein Dritt-Tracker (LG München I 3 O 17493/20).
- **Multiformat-Ingestion:** Eigene Pure-Node Parser für **PDF** (FlateDecode, WinAnsi/UTF-16BE, TJ-Kerning, Scan-Diagnose), **DOCX** (ZIP Central Directory + XML Entity Decoding) und **TXT**.
- **Präzise BGB-Regelmaschine:** 128 spezialisierte Klauseldetektoren (u.a. `auto_renewal`, `notice_period`, `liability`, `penalty`, `jurisdiction`, `non_compete`, `data_grant`, `default_interest`, `excessive_payment_term`, `unilateral_change`, `unilateral_instruction`, `warranty_exclusion`, `data_processing_deficit`, `deemed_acceptance`, `fictitious_receipt`, `service_suspension`, `asymmetric_termination`, `written_form_trap`, `unreasonable_audit`, `lock_in_data_export`, etc.). `excessive_payment_term` prüft überlange Zahlungs- und Prüfungsfristen nach § 308 Nr. 1 lit. a BGB und § 271a BGB (30-Tage-Richtwert, 60-Tage-Grenze, 30 Tage bei öffentlichen Auftraggebern; § 271a Abs. 5 Nr. 2 BGB nimmt Verbraucher als Schuldner aus). `unilateral_instruction` erfasst Weisungs- und Konkretisierungsrechte (§ 315, § 307 BGB), `warranty_exclusion` den Gewährleistungsausschluss (§ 309 Nr. 8 lit. b BGB), `data_processing_deficit` Defekte der Auftragsverarbeitung (Art. 28, 44 ff. DSGVO).
- **Interaktiver HTML-Risikobericht:** Erzeugt selbstständige HTML-Audits mit SVG-Gauges, Filter-Pills, Sofort-Kopierfunktion für Redlines und Print-Stylesheet für PDF-Druck.
- **PDF/A-2b-White-Label-Dossier (`--pdf`):** Mehrseitiges DIN-A4-Dossier mit eingebetteten Unicode-Schriften (`FontFile2`, Type0/Identity-H, ToUnicode), XMP-Metadaten (`pdfaid:part=2`, `conformance=B`), sRGB-OutputIntent und SHA-256-Siegel über die **Eingabedokument-Bytes**. Firmenname, Letterhead, Footer und Akzentfarbe sind konfigurierbar. Ohne Browser, ohne Headless Chrome. Die externe veraPDF-Validierung ist noch nicht gelaufen (siehe `DEV/M6_STATUS.md` 3.4b).
- **3-Tier-Playbooks & Missing-Clause-Checklisten:** Deterministischer Playbook-Evaluator (`preferred`/`fallback`/`walkAway`, `escalateIf`, akzeptierte Carve-outs) mit fünf Flagship-Playbooks (SaaS Buyer/Vendor, IT-Werkvertrag, AVV, Procurement) und Checklisten für Art. 28 DSGVO, DORA Art. 30 und EU Data Act Art. 23–31. Die Formulierungen sind strukturell gültige Entwürfe (`reviewStatus: draft_pending_volljurist`) bis zur Volljuristen-Freigabe.
- **4-Pillar-Deal-Risk-Profil (ADR-04):** Der saturierende `min(100, sum)`-Score ist ersetzt: Unwirksamkeitsrisiko, wirtschaftliches Risiko, Regulatorik/Missing Clauses und Playbook-Abweichungen werden getrennt ausgewiesen; der 0–100-Triage-Index steigt monoton und erreicht 100 erst bei katastrophalen Verträgen.
- **Modularer Legal-AST-Workspace (`packages/`):** `legal-ast` (Document → Section → Paragraph → Chapeau+List → Sentence, Definitionsmap, Cross-Ref-Resolver für § 4 Abs. 2 / Anlage 2), `knowledge-base`, `rules` (AST-Regeln je Rechtsgebiet), `ingest` (Deal-Bundles) und `reports`. Die AST-Regeln sehen den ganzen Absatz und vermeiden dadurch Carve-out-False-Positives.
- **Öffentliche Demo ohne Closed-Source-Engine:** `index.html` und `studio.html` rufen zuerst `POST /api/v1/analyze` auf; statisches Hosting fällt auf eine bewusst auf **5 Regeln** begrenzte Sandbox zurück und weist im UI darauf hin.
- **Word-Redline mit echten Track Changes (`--docx-redline`):** Übernimmt die Original-`.docx`, markiert jede beanstandete Klausel als Löschung (`w:del`), setzt den Gegenentwurf als Einfügung (`w:ins`) und hängt je Befund einen Randkommentar mit Normzitat, Begründung und Gegenentwurf an. Das restliche Paket bleibt unverändert (Formatvorlagen, Kopfzeilen, Bilder).
- **Excel-M&A-DD-Matrix (`--xlsx`):** Schreibt die Due-Diligence-Matrix als echte `.xlsx`-Arbeitsmappe mit zwei Tabellenblättern: `Deal-Heatmap` (ein Vertrag pro Zeile, Klauselkategorien als Spalten, Risikoscore als Zahl) und `Red-Flag-Register` (ein Befund pro Zeile mit Abschnitt, Schwere, Normzitat, Zitat, Begründung und Empfehlung). Funktioniert für einen Einzelvertrag (`analyze`) und für das ganze Portfolio (`batch`).
- **Optionales lokales/EU-LLM (M4):** OpenAI-kompatibler Client für vLLM/Ollama oder einen freigegebenen EU-Endpunkt, standardmäßig **aus**. Jeder Befund wird programmatisch geerdet: wörtliches Zitat muss im Dokument stehen, `knowledgeBaseId`/Norm muss in der KB existieren, Redline muss die definierten Parteibegriffe verwenden — sonst wird der Befund mit Begründung verworfen. Dazu fünf Practice Packs (M&A SPA, DORA, EU AI Act, Arbeitsrecht, EN-law MSA/SOW/DPA).
- **Enterprise (M5):** Office.js-Word-Add-in (`packages/word-addin/`), Ed25519-offline-Jahreslizenz, OIDC-/SAML-Anbindung mit fünf RBAC-Rollen, hash-verkettetes JSONL/CEF-SIEM-Auditlog (nur Hashes/Metadaten) und Helm-Chart mit Default-Deny-NetworkPolicy (`deploy/helm/clauselens`).
- **OASIS SARIF 2.1.0 Export (`--sarif`):** Standardisiertes Format für GitHub Code Scanning, GitLab Security, VS Code SARIF Viewer und CI/CD Security-Pipelines.
- **OpenAPI 3.0.3 & Developer Hub:** Vollständige API-Spezifikation unter `/api/v1/openapi.json` und interaktive Dokumentation unter `/docs`.
- **Branchenspezifische Prüfprofile:** Vorkonfigurierte Richtlinien für SaaS (`b2b_saas`), Freelancer (`freelance_consulting`) und Einkauf (`procurement_strict`), anpassbar über `clauselens.config.json`.
- **Portfolio- & Sammelaudit (`batch`):** Durchsucht ganze Vertragsbestände und ermittelt Portfolio-Risikoscores sowie Risiko-Hotspots.
- **Versionsvergleich (`compare`):** Vergleicht Erstfassung und Gegenentwurf nach Nachverhandlungen und berechnet das genaue Risikodelta.
- **Lokaler Server & REST-API (`serve`):** Integrierter HTTP-Server mit ClauseLens Studio Web-UI (Drag & Drop Datei-Upload, interaktive Redlines) und Programmierschnittstelle.
- **RDG-konforme Ausgabe:** Jedes Analyseergebnis (JSON ab `schemaVersion 1.1.0`, Markdown, HTML, PDF, DOCX-Redline, SARIF) trägt den Disclaimer, dass die automatisierte Erstprüfung keine Rechtsberatung ersetzt.
- **CI-Gate mit Schweregrad:** `analyze`/`batch` unterstützen `--fail-on hoch|mittel` und liefern dann Exit-Code 1 — für Pull-Request-Gates ohne eigenes Parsing.
- **Erzwungene Account- & Seat-Lizenzierung:** Hardware-gebundene Seats mit 32-Zeichen Hardware-Fingerprint, online geprüft über Polar oder die Lizenz-API `https://license.kellersystems.dev` — dem einzigen Lizenz-Origin (kein Ersatz-Hostname; blockiert die Zone den Aufruf, meldet die CLI den HTTP-403 mit dem Hinweis auf die nötige WAF-Ausnahme). Verträge bleiben 100% lokal im Speicher (kein Cloud-Transfer von Vertragsdaten).
- **Kommerzielles Lizenzmodell:** Polar bestellt, der Lizenzserver stellt einen `CL-` Schlüssel aus und mailt ihn; die CLI prüft den Schlüssel online und erhält ein 7 Tage gültiges, gerätegebundenes RS256-Sitzungstoken. Abgelaufene Sitzungen erneuern sich per `login`. Browser und GitHub Action nutzen denselben Lizenzserver; `index.html` und `studio.html` prüfen die Signatur des Sitzungstokens lokal per WebCrypto und vertrauen keinem `localStorage`-Eintrag allein.

---

> [!IMPORTANT]
> **Rechtlicher Hinweis / Disclaimer (§§ 1, 2 Rechtsdienstleistungsgesetz - RDG):**  
> ClauseLens ist ein automatisiertes, softwaregestütztes Prüf- und Audit-Werkzeug für die kaufmännische Vorprüfung und Risikoeinschätzung von Vertragstexten. Die generierten Analysen, Risikobewertungen und Formulierungsvorschläge stellen **keine Rechtsberatung** im Sinne des Rechtsdienstleistungsgesetzes (RDG) dar und ersetzen keinesfalls eine individuelle juristische Prüfung durch einen zugelassenen Rechtsanwalt oder Notar.

---

## Schnellstart

```bash
# 0. Einmalig: mit Lizenzschlüssel anmelden, Seat für diesen Rechner aktivieren
node bin/clauselens.js login --email kanzlei@recht.de --key CLA-PRO-...

# Testsuite ausführen (439 Tests, alle grün)
node --test

# Gehaltene Prüfverträge messen (Trefferquote, Fehlalarme, ungedeckte Fälle)
node test/holdout/runner.mjs

# Einzelvertrag analysieren und mehrseitigen PDF-Auditbericht sowie SARIF erzeugen
node bin/clauselens.js analyze vertrag.pdf --pdf audit.pdf --sarif results.sarif --html bericht.html

# Strukturierte JSON- und Markdown-Exporte
node bin/clauselens.js analyze vertrag.docx --json out.json --report report.md

# Ganzes Vertragsverzeichnis im Batch prüfen
node bin/clauselens.js batch ./vertraege --html portfolio.html

# Zwei Versionen vergleichen (Risikodelta nach Nachverhandlung)
node bin/clauselens.js compare v1.docx v2.docx --report delta.md

# Lokalen Webserver & ClauseLens Studio starten
node bin/clauselens.js serve --port 3000
```

---

## Benchmark & Ehrliche Leistungsbilanz (Corpus vs. Blind Real-AGB)

Jeder Befund (`finding`) enthält ein strukturiertes Normzitat (`citation`, z. B. `§ 309 Nr. 9 lit. b BGB, § 307 Abs. 1 BGB`). Wir weisen die Erkennungsleistung transparent getrennt nach Trainings-/Holdout-Korpus und **ungesehenen Praxis-AGB** aus. Die Zahlen unten sind die Ausgabe der genannten Befehle, nicht ältere Stände:

| Benchmark-Suite | Umfang | Fallen (Recall) | Kontrollklauseln (FP) | Befehl |
|---|---|---|---|---|
| **Red-Team-Korpus** (`benchmark/corpus` + `public`) | 410 Verträge | **3.041 / 3.058 (99,4 %)** *(17 offene Labelkonflikte, s. u.)* | **0 / 2.811 (0,0 %)** | `node "benchmark/tools/score.mjs"` |
| **Out-of-Sample Holdout** (`test/holdout`) | 10 Verträge | **109 / 109 (100,0 %)** | **0 / 63 (0,0 %)** | `node test/holdout/runner.mjs` |
| **Adversarielles Vertragskorpus** (`benchmark/contract_corpus`) | 8 vollständige AGB-Dokumente, 139 Klauseln | **80 / 80 (100,0 %)** *(eingefrorene Baseline: 49/81 exact, 10/58 FP)* | **0 / 59 (0,0 %)** | `node "benchmark/contract_corpus/runner.mjs"` |
| **Statutverankertes Korpus** (`benchmark/statute_corpus`) | 8 vollständige AGB-Dokumente, 160 Klauseln | **80 / 80 (100,0 %)** *(eingefrorene Baseline: 48/80 exact, 12/80 FP; Protokoll `bea410fb2c64`; Erratum `acf5e01d68ad`)* | **0 / 80 (0,0 %)** | `node "benchmark/statute_corpus/runner.mjs"` |
| **Blind Real-AGB Benchmark** (`benchmark/blind_real_agb`) | 25 deutsche Branchen-AGB | **224 / 224 (100,0 %)** *(224 / 224 Typ-exakt, 0 Klauseln ohne Detektor)* | **0 / 141 (0,0 %)** | `node "benchmark/blind_real_agb/runner.mjs"` |

**Katalog-Scope (gemessen, `node tools/clause_scope.mjs`):** 1.365 Datensätze · **1332 abgedeckt** · **0 detector-blind** · **7 offene Lücken** · **26 außerhalb des Geltungsbereichs** (neutral oder DACH/spezifisch). Jeder offene Datensatz trägt eine explizite Kategorie und Begründung in `data/export/scope.json`; die Cluster-Tabelle steht in `docs/CLAUSE_SCOPE.md`.
| **Fresh-AGB-Generalization** (`benchmark/fresh_agb`) | 100 neue Marktklauseln + 53 Kontrollen | **100 / 100 (100,0 %)** *(Baseline vor der Kampagne: 63/100 exact, 72/100 any)* | **0 / 53 (0,0 %)** *(Baseline: 8/53)* | `node "benchmark/fresh_agb/runner.mjs"` |

- **Statutverankertes Korpus im Detail (Normquelle, Baseline → Endstand je Dokument und Familie, verworfene Erweiterung, bewusste Nicht-Fixes):** [`docs/STATUTE_CORPUS.md`](docs/STATUTE_CORPUS.md)
- **Delivery-Audit (60-Klausel-Stichprobe, Erratum, Baseline je Dokument/Familie, Fault-Injection inkl. SIGKILL-Recovery):** [`docs/DELIVERY_AUDIT.md`](docs/DELIVERY_AUDIT.md)
- **Norm-Abgleich (Label-Norm vs. Befund-Zitat, 80/80):** [`docs/NORM_AGREEMENT.md`](docs/NORM_AGREEMENT.md)
- **Juristischer Stichproben-Audit (60 Klauseln aus 7 unveränderten Familien, inkl. Erratum):** [`docs/LEGAL_SAMPLE_AUDIT.md`](docs/LEGAL_SAMPLE_AUDIT.md)
- **Vertragskorpus im Detail (Baseline → Endstand je Dokument und Familie):** [`docs/CONTRACT_CORPUS.md`](docs/CONTRACT_CORPUS.md)
- **Herkunfts-Audit der Detektoren:** [`docs/AUDIT_PROVENANCE.md`](docs/AUDIT_PROVENANCE.md) — keine Regex auf Korpuswortlaut, IDs, Dateinamen oder Firmennamen
- **Begründete Mehrfachbefunde:** [`docs/DOUBLE_FINDINGS.md`](docs/DOUBLE_FINDINGS.md)
- **Anwaltlicher Spot-Check (30 Befunde):** [`benchmark/reports/LAWYER_SPOT_CHECK_30.md`](benchmark/reports/LAWYER_SPOT_CHECK_30.md)
- **Blindtest-Analyse & Misses-Roadmap:** [`benchmark/reports/BLIND_REAL_AGB_ROADMAP.md`](benchmark/reports/BLIND_REAL_AGB_ROADMAP.md)
- **Frisches Generalisierungskorpus (eingefrorene Baseline):** [`benchmark/fresh_agb/README.md`](benchmark/fresh_agb/README.md) — 100 marktübliche, nie abgestimmte Klauseln, vor jeder Musteränderung mit 63/100 exact und 8 Fehlalarmen gemessen.
- **Einordnung (Public Beta / Audit Aid):** ClauseLens ist ein deterministischer Vorprüfungs-Assistent nach §§ 1, 2 RDG, **keine rechtliche Vollständigkeitsgarantie**. Die im Blindtest dokumentierten Misses und mehrsätzigen Haftungs-Carve-outs bilden die offene Engineering-Roadmap für v1.1.
- **Alle Zahlen mit einem Befehl reproduzierbar:** `node tools/verify_all.mjs` führt Audit, Norm-Abgleich, alle fünf Korpora plus den synthetischen Red-Team-Korpus, beide Korpus-Berichte, den Klausel-Export und die vollständige Testsuite inkl. Stress aus und bricht bei jeder Abweichung ab.
- **Die 17 offenen Red-Team-Labels sind bewusst:** 9 davon sind schlichte „Änderungen bedürfen der Schriftform“-Klauseln, die nach § 305b BGB **rechtmäßig** sind und im Vertragskorpus als Kontrollzwilling geführt werden; sie werden nicht wieder als Falle markiert, nur um eine Zahl zu heben. Die übrigen 8 sind 2 Wettbewerbsverbote, 2 Drittlandfälle und 4 Extraktions-/Inhaltsverzeichnis-Artefakte aus PDF-Text (keine echten Klauseln). Sie stehen in `DEV/TURN7_STATUTE_CORPUS.md`.

---

## CLI-Befehle

| Befehl | Beschreibung |
|---|---|
| `login --email <m> --key <k>` | Prüft den Lizenzschlüssel beim Lizenzserver und speichert eine 7 Tage gültige Sitzung |
| `whoami` | Zeigt aktiven Account, Seat-ID und Hardware-Fingerprint |
| `logout` | Gibt den lokalen Geräte-Seat frei |
| `analyze <vertrag>` | Analysiert Einzelvertrag (`.pdf`, `.docx`, `.txt`) |
| `batch <ordner>` | Prüft Vertragsportfolio und aggregiert Risiken |
| `compare <v1> <v2>` | Vergleicht zwei Vertragsfassungen und berechnet Risikodelta (`--config` wird unterstützt) |
| `serve [--port 3000]` | Startet lokalen Webserver (Landingpage, Studio, REST-API) |

Detaillierte Optionen und API-Dokumentation finden Sie in [`docs/USAGE.md`](docs/USAGE.md).

---

## Dokumentation

- [Whitepaper](docs/WHITEPAPER.md) — Regulatorischer Hintergrund (BGB §§ 305–310), deterministische Architektur und Benchmarks
- [Preismodell & Lizenzierung](docs/PRICING.md) — Commercial Tiers (Community, Pro, Enterprise), Unit Economics
- [Trust & Procurement Pack](trust/README.md) — § 43e BRAO/§ 203 StGB-Vertraulichkeitsvereinbarung, AVV, TOMs, Zero-Egress-Attestation, Pen-Test-Scope, ISO-27001-Readiness (M6)
- [Compliance & Datenschutz](docs/COMPLIANCE.md) — DSGVO Art. 28, RDG-Rechtsrahmen, Air-Gapped Garantie
- [Kommerzielle Strategie](docs/COMMERCIAL.md) — Go-to-Market, Zielgruppen und Positionierung
- [Architektur](docs/ARCHITECTURE.md) — Modulkarte, Datenfluss und Datenverträge
- [Klauseldetektoren](docs/DETECTORS.md) — Juristische Begründungen aller 48 Spezialdetektoren
- [Mitwirken](docs/CONTRIBUTING.md) — Richtlinien für Entwickler und neue Regelerweiterungen
- [Akquise-Mails](docs/OUTREACH.md) — Warum der Mailer ohne Rechtsgrundlage nicht sendet und wie Resend oder SMTP eingerichtet werden

---

## Lizenz

**Proprietary & Confidential (Closed Source)**  
Copyright © 2026 Keller Systems / ClauseLens. Alle Rechte vorbehalten.  
Nutzung ausschließlich im Rahmen einer gültigen kommerziellen Lizenzvereinbarung.
