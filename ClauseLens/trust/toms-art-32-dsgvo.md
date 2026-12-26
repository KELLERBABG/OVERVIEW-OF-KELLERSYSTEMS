# Technische und organisatorische Maßnahmen (TOMs)
### Dossier nach Art. 32 DSGVO · Stand 2026-11-28 · Version 1.0

**Verantwortlicher/Auftragsverarbeiter:** Keller Systems, ClauseLens
**Geltungsbereich:** ClauseLens v1.0 — CLI, lokaler Webserver, Docker-Image, Lizenzserver
**Zweck:** Nachweis angemessener Maßnahmen nach dem Stand der Technik; zugleich Anlage 2 zu
[`avv-art-28-dsgvo.md`](avv-art-28-dsgvo.md) und Anlage 2 zu
[`vertraulichkeitsvereinbarung-43e-brao-203-stgb.md`](vertraulichkeitsvereinbarung-43e-brao-203-stgb.md).

---

## 1. Grundarchitektur (datenschutzfreundlichste Variante als Standard)

| Nr. | Maßnahme | Umsetzung | Nachweis |
|---|---|---|---|
| T1 | **Datenminimierung durch lokale Verarbeitung** | Vertragstexte werden ausschließlich im Arbeitsspeicher des Kundengeräts verarbeitet. Es gibt keinen Dokumenten-Upload und keinen Cloud-Analysedienst. | `trust/zero-egress-architektur.md`; `bin/clauselens.js`, `src/analyze.js` |
| T2 | **Keine Telemetrie / kein Tracking** | Keine Analytics, keine Crash-Reports, keine externen Schriftarten, keine CDNs. | `test/trust_assets.test.js` |
| T3 | **Keine Persistenz von Vertragsdaten** | Kein Schreibzugriff auf Eingabedateien; Ausgaben nur auf ausdrückliche Anforderung (`--json`, `--report`, `--html`, `--pdf`). | `src/report.js`, `src/htmlreport.js`, `src/pdfreport.js` |
| T4 | **Opt-in für alle Zusatzkomponenten** | OCR-Sidecar nur bei gesetztem `CLAUSELENS_OCR_URL`; Cloud-Persistenz (Archil) nur bei expliziter Konfiguration; im air-gapped Betrieb aus. | `src/ocr.js`, `src/archil.js`, `.env.example` |

## 2. Vertraulichkeit (Art. 32 Abs. 1 lit. b DSGVO)

| Nr. | Maßnahme | Umsetzung |
|---|---|---|
| T5 | **Zugriffsminimierung auf Lizenzdaten** | `/api/v1/account/status` gibt ausschließlich anzeigbare Felder zurück: E-Mail, Tier, Geräte-ID, Seat-ID, Ablaufdatum, **maskierten** Lizenzschlüssel (`CL-XXXXXX…1234`). Das Sitzungstoken wird nie ausgeliefert. |
| T6 | **Zugriffsschutz des lokalen Servers** | Standardbindung **Loopback** (`127.0.0.1`) in `bin/server.js`, `bin/clauselens.js` und `startServer()`. Ein bewusstes Öffnen (`HOST`) bleibt die Entscheidung des Betreibers. |
| T7 | **DNS-Rebinding-Schutz** | Bei Loopback-Bindung werden Requests mit fremdem `Host`-Header abgewiesen (`hostHeaderAllowed()`), damit eine fremde Webseite nicht same-origin auf das lokale API zugreifen kann. |
| T8 | **CORS-Beschränkung** | CORS-Header nur für Same-Host, Loopback und explizit konfigurierte Origins (`CLAUSELENS_ALLOWED_ORIGINS`); kein Wildcard. |
| T9 | **Content Security Policy** | `default-src 'self'`, `object-src 'none'`, `base-uri 'none'`, `frame-ancestors 'self'`; `connect-src` nur eigene Origin + Lizenzserver. |
| T10 | **Statische Auslieferung nur per Allowlist** | Es werden ausschließlich benannte Dateien und extension-beschränkte Verzeichnisse ausgeliefert; `.env`, `.git/`, `src/`, `data/`, `test/` sind nicht erreichbar. |
| T11 | **Kein SSRF über Request-Body** | Der Lizenzserver wird nie aus dem Request-Body übernommen; er stammt aus Konfiguration/Umgebung. |
| T12 | **Maskierung in Logs und UI** | Lizenzschlüssel erscheinen nur maskiert (`maskLicenseKey()`). |
| T13 | **Konstantzeit-Vergleich** | Signaturprüfung von Lizenzschlüsseln nutzt `timingSafeEqual`. |

## 3. Integrität (Art. 32 Abs. 1 lit. b DSGVO)

| Nr. | Maßnahme | Umsetzung |
|---|---|---|
| T14 | **Deterministische Ausgabe** | Gleicher Text + gleiche Konfiguration ⇒ identische Befunde, IDs und Scores. Keine Zufallselemente im Analysepfad. |
| T15 | **Integritätsstempel im PDF-Bericht** | SHA-256-Stempel über Ergebnis-JSON + Quelldateiname. **Grenze:** kein PAdES/X.509-Signaturverfahren und kein Hash über die Eingabedatei-Bytes; für beweisrechtliche Zwecke nicht ausreichend (M3-Vorhaben: Hash über Input-Bytes + optionale Signatur). |
| T16 | **Lesender Zugriff auf Eingaben** | Analyse öffnet Eingabedateien ausschließlich lesend; Schreibziele sind ausschließlich explizit übergebene Ausgabepfade. |
| T17 | **Größenbegrenzungen** | Request-Body maximal 15 MB; Dekompressionsgrenzen in PDF/DOCX-Extraktion (Zip-/Flate-Bomben-Schutz). |
| T18 | **SBOM** | CycloneDX-SBOM wird in CI erzeugt (`.github/workflows/ci.yml`); `npm ci --ignore-scripts` gegen Lockfile-Manipulation. |

## 4. Verfügbarkeit und Belastbarkeit (Art. 32 Abs. 1 lit. b, c DSGVO)

| Nr. | Maßnahme | Umsetzung |
|---|---|---|
| T19 | **Zustandsloser Betrieb** | Keine Datenbank, keine Warteschlange, kein Zustand zwischen Analysen; ein Neustart verliert keine Kundendaten (weil keine gespeichert werden). |
| T20 | **Health-Endpoint / Container-Healthcheck** | `/api/v1/health`; Docker-`HEALTHCHECK` mit nativem `fetch`. |
| T21 | **Worker-Pool mit Abbau** | Analyse läuft in einem begrenzten `worker_threads`-Pool, der beim Herunterfahren geschlossen wird (`src/analysis_pool.js`). |
| T22 | **Ablehnung statt Teilverarbeitung** | Extraktions- und Validierungsfehler führen zu einem Fehler, nicht zu einer stillen Teilanalyse (keine „trial-Verbrennung“ bei Upload-Fehlern). |

## 5. Wiederherstellbarkeit und Testverfahren (Art. 32 Abs. 1 lit. c, d DSGVO)

| Nr. | Maßnahme | Umsetzung |
|---|---|---|
| T23 | **Automatisierte Testsuite** | `node --test` (365+ Tests), Pflicht-Gate in CI bei jedem Push/PR auf `main`. |
| T24 | **Benchmark-Gates** | Synthetischer Korpus, Holdout, Vertrags-, Statut-, Blind- und Frisch-Korpus; `tools/verify_all.mjs` bricht bei Abweichung ab. |
| T25 | **Sicherheits-Gate für ausgelieferte Seiten** | `test/trust_assets.test.js` schlägt fehl, sobald eine ausgelieferte Seite eine Fremdressource lädt. |
| T26 | **Regelmäßige Prüfung** | Jährlicher externer Penetrationstest (beauftragt nach `trust/pentest-scope-owasp-asvs-l2.md`); Re-Test nach Behebung. **Status: noch nicht durchgeführt.** |

## 6. Trennung und Zweckbindung

| Nr. | Maßnahme | Umsetzung |
|---|---|---|
| T27 | **Single-Tenant-Architektur** | Jeder Kunde betreibt seine Instanz selbst; es existiert keine gemeinsame Mandantendatenbank. |
| T28 | **Lizenzdaten pro Schlüssel getrennt** | Der Lizenzserver führt Seats je Lizenzschlüssel in einem KV-Ledger; eine Zuordnung über Kunden hinweg findet nicht statt. |
| T29 | **Zweckbindung** | Lizenzdaten werden ausschließlich für Seat-Prüfung und Abrechnung verwendet; kein Training, kein Marketing, keine Weitergabe. |

## 7. Bewusst offengelegte Lücken (Roadmap)

| ID | Lücke | Risiko | Geplante Maßnahme | Ziel |
|---|---|---|---|---|
| L1 | Lizenzschlüssel-MAC war auf 64 Bit gekürzt (`signPayload().slice(0,16)`) | unterhalb heutiger Empfehlungen (≥ 128 Bit) | **behoben 2026-11-28:** `LICENSE_MAC_HEX = 32` in `src/licensing.js` und `worker/index.js`; kürzere Signaturen werden abgelehnt statt als Altformat akzeptiert. Bestandsschlüssel müssen nach Rotation von `LICENSE_SECRET` neu ausgestellt werden (vor Marktstart, keine Kunden betroffen). Test: `test/licensing.test.js` prüft 32 Hexzeichen | **behoben** |
| L2 | Kein SSO (OIDC/SAML), kein RBAC | Kanzlei-Anforderung bei > 20 Nutzern | M5 | M5 |
| L3 | Kein unveränderliches Audit-Log / SIEM-Export | Nachweispflicht bei Mandatsverarbeitung | M5 (JSON/CEF, nur Hashes/Metadaten) | M5 |
| L4 | Keine Container-/Dependency-Schwachstellenscans im CI (Trivy, `npm audit`) | verzögerte Reaktion auf CVEs | CI-Gate ergänzen | vor Pen-Test |
| L5 | Keine Verschlüsselung ruhender Daten durch das Produkt | lokale Exporte ungeschützt auf Platte | Dokumentation + Empfehlung Festplattenverschlüsselung; optionaler Export-Schutz | M3 |
| L6 | Kein Offline-Lizenzzertifikat | 7-Tage-Online-Frist | Ed25519-Jahreszertifikat | M5 |
| L7 | Kein dokumentiertes Notfall-/Backup-Konzept für den Lizenzserver | Ausfall der Lizenzprüfung blockiert Neuanmeldungen | Cloudflare-Failover dokumentieren; Analyse bleibt durch gültiges Token 7 Tage möglich | sofort |

## 8. Verantwortlichkeiten

| Rolle | Person | Aufgabe |
|---|---|---|
| Geschäftsführung / Sicherheit | Lukas Negenborn | TOMs-Umsetzung, Vorfallmeldung, Freigaben |
| Datenschutz | extern zu benennen (M6) | Prüfung dieses Dossiers, Verzeichnis von Verarbeitungstätigkeiten |
| Juristische Freigabe | Legal Advisory Board (M6) | Freigabe der Vertragsmuster und dieser TOMs |

**Hinweis:** Es existiert derzeit **kein** bestellter Datenschutzbeauftragter und **kein** ISMS.
Dieses Dossier beschreibt technische Maßnahmen, keine Zertifizierung.
