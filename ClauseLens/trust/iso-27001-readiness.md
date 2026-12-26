# ISO/IEC 27001:2022 — Readiness-Audit (Gap-Analyse)

**Stand:** 2026-11-28 · **Version:** 1.0 · **Ergebnis:** **kein zertifiziertes ISMS**
**Zweck:** Ehrliche Bestandsaufnahme gegenüber Kanzlei-Procurement und Grundlage für die
Zertifizierungs-Roadmap. Dieses Dokument ist **keine** Konformitätserklärung.

---

## 1. Zusammenfassung

| Kennzahl | Wert |
|---|---|
| Zertifizierungsstatus | **nicht zertifiziert**, kein ISMS nach ISO/IEC 27001:2022 eingerichtet |
| Anwendbare Anhang-A-Kontrollen | 93 (A.5–A.8) |
| Einzeln bewertete Zeilen | 86 (A.7 fasst je zwei Kontrollen in einer Zeile zusammen) |
| Vollständig umgesetzt (mit Nachweis) | **8** |
| Teilweise umgesetzt | **30** |
| Nicht umgesetzt | **48** |
| Realistischer Zertifizierungszeitraum | **9–12 Monate** ab Entscheidung (bei interner Umsetzung) |

Die technische Sicherheitslage ist für ein Ein-Personen-Softwareprodukt überdurchschnittlich
(dokumentierte Architektur, Testsuite, Allowlist-Server, keine Telemetrie, SBOM). Was fehlt, ist
das **Managementsystem**: Risikoregister, Richtlinien, Rollen, interne Audits, Management-Review,
Lieferantenmanagement, Notfallübungen.

## 2. Gap-Analyse nach Kontrollbereichen

Legende: ✅ umgesetzt · 🟡 teilweise · ❌ nicht umgesetzt

### A.5 Organisatorische Maßnahmen (37 Kontrollen)

| Kontrolle | Status | Befund / erforderliche Maßnahme |
|---|---|---|
| A.5.1 Informationssicherheitsrichtlinien | ❌ | keine dokumentierte Richtlinie; dieses Dossier ist kein Ersatz |
| A.5.2 Rollen und Verantwortlichkeiten | 🟡 | technische Verantwortung faktisch beim Inhaber, nicht formalisiert |
| A.5.3 Funktionstrennung | ❌ | Ein-Personen-Struktur; Kompensation durch externe Prüfung nötig |
| A.5.4 Managementverpflichtung | 🟡 | vorhanden, aber nicht dokumentiert |
| A.5.5 Behördenkontakte | ❌ | keine Kontaktliste (BSI, Aufsichtsbehörde, Strafverfolgung) |
| A.5.6 Fachliche Zusammenarbeit | 🟡 | Legal Advisory Board geplant (M6) |
| A.5.7 Bedrohungsinformationen | ❌ | kein Prozess zur Auswertung von CVEs/Advisories |
| A.5.8 Sicherheit in Projektmanagement | 🟡 | Security-Checks in CI (Tests, SBOM), kein formales Gate |
| A.5.9 Inventar von Assets | ❌ | kein Asset-Register (Repos, Domains, Konten, Schlüssel) |
| A.5.10 Nutzungsrichtlinien für Assets | ❌ | nicht vorhanden |
| A.5.11 Rückgabe von Assets | ❌ | nicht relevant für On-Prem-Kunden, für Mitarbeiter fehlend |
| A.5.12 Klassifizierung von Informationen | ❌ | keine Klassifizierungsmatrix |
| A.5.13 Kennzeichnung von Informationen | ❌ | nicht vorhanden |
| A.5.14 Informationsübertragung | 🟡 | TLS überall, keine Richtlinie für Datenaustausch |
| A.5.15 Zugriffskontrolle | 🟡 | Lizenz-/Seat-Konzept umgesetzt; keine formale Policy |
| A.5.16 Identitätsmanagement | 🟡 | keine zentrale Identität (SSO fehlt, M5) |
| A.5.17 Authentisierungsinformationen | 🟡 | Secrets nur in Cloudflare-Secrets; keine Rotationsrichtlinie |
| A.5.18 Zugriffsrechte | ❌ | kein Berechtigungsprozess/Review |
| A.5.19 Sicherheit in Lieferantenbeziehungen | ❌ | keine Lieferantenrichtlinie (Polar, Cloudflare, Resend ungeprüft dokumentiert) |
| A.5.20 Sicherheitsanforderungen in Lieferantenvereinbarungen | ❌ | keine AVV-/SCC-Übersicht als Vertragsdokument (Anlage 3 im AVV vorhanden) |
| A.5.21 Steuerung der IKT-Lieferkette | ❌ | SBOM vorhanden, kein Lieferkettenprozess |
| A.5.22 Überwachung von Dienstleistern | ❌ | kein Review-Zyklus |
| A.5.23 Sicherheit bei Cloud-Diensten | 🟡 | Cloudflare/Polar/Resend benannt, nicht bewertet |
| A.5.24 Vorfallmanagement-Prozess | 🟡 | 24-h-Meldepflicht im Vertragsmuster; kein interner Prozess |
| A.5.25 Bewertung von Sicherheitsereignissen | ❌ | nicht vorhanden |
| A.5.26 Reaktion auf Vorfälle | ❌ | kein Playbook, keine Übung |
| A.5.27 Lernen aus Vorfällen | ❌ | nicht vorhanden |
| A.5.28 Beweisverwertung | ❌ | keine Vorgaben zur Beweissicherung |
| A.5.29 Informationssicherheit bei Störungen | 🟡 | zustandslose Architektur hilft; kein BC-Plan |
| A.5.30 IKT-Bereitschaft für Geschäftskontinuität | ❌ | kein Plan, keine RTO/RPO |
| A.5.31 Rechtliche Anforderungen | 🟡 | DSGVO/RDG dokumentiert (`docs/COMPLIANCE.md`), kein Rechtsregister |
| A.5.32 Geistiges Eigentum | 🟡 | Lizenzmodell dokumentiert, keine IP-Richtlinie |
| A.5.33 Schutz von Aufzeichnungen | ❌ | keine Aufbewahrungsmatrix |
| A.5.34 Datenschutz und PII | 🟡 | TOMs + AVV-Entwurf; Verzeichnis von Verarbeitungstätigkeiten fehlt |
| A.5.35 Unabhängige Überprüfung | ❌ | kein internes Audit; externer Pen-Test geplant |
| A.5.36 Einhaltung von Richtlinien | ❌ | keine Compliance-Prüfung |
| A.5.37 Dokumentierte Arbeitsabläufe | 🟡 | Betriebsanleitungen (`docs/USAGE.md`) vorhanden, keine Arbeitsanweisungen |

### A.6 Personenbezogene Maßnahmen (8 Kontrollen)

| Kontrolle | Status | Befund |
|---|---|---|
| A.6.1 Auswahl | ❌ | kein Auswahlprozess (Einzelunternehmen) |
| A.6.2 Beschäftigungsbedingungen | 🟡 | Vertraulichkeitsmuster vorhanden (Trust-Pack), nicht für Mitarbeiter |
| A.6.3 Schulung und Sensibilisierung | ❌ | keine Schulungsnachweise |
| A.6.4 Disziplinarverfahren | ❌ | nicht vorhanden |
| A.6.5 Verantwortlichkeiten bei Beendigung | ❌ | nicht vorhanden |
| A.6.6 Vertraulichkeitsvereinbarungen | ✅ | [`vertraulichkeitsvereinbarung-43e-brao-203-stgb.md`](vertraulichkeitsvereinbarung-43e-brao-203-stgb.md) |
| A.6.7 Remote-Arbeit | ❌ | keine Richtlinie |
| A.6.8 Meldung von Sicherheitsereignissen | ❌ | kein Meldeweg für Mitarbeiter |

### A.7 Physische Maßnahmen (14 Kontrollen)

| Kontrolle | Status | Befund |
|---|---|---|
| A.7.1–A.7.6 Perimeterschutz, Zutritt, Büro, Überwachung | ❌ | keine dokumentierten Maßnahmen für die Geschäftsräume; Cloudflare betreibt die Server |
| A.7.7 Aufgeräumter Arbeitsplatz / Bildschirmsperre | ❌ | nicht dokumentiert |
| A.7.8 Standort- und Geräteschutz | ❌ | keine Vorgaben für Endgeräte (Festplattenverschlüsselung!) |
| A.7.9 Assets außerhalb der Räume | ❌ | keine Richtlinie |
| A.7.10 Speichermedien | ❌ | keine Vernichtungs-/Wiederverwendungsvorgaben |
| A.7.11–A.7.13 Versorgungsmedien, Instandhaltung, Kabel | 🟡 | vollständig cloudbasiert; beim Kunden zu regeln |
| A.7.14 Sichere Entsorgung | ❌ | nicht dokumentiert |

### A.8 Technische Maßnahmen (34 Kontrollen)

| Kontrolle | Status | Befund |
|---|---|---|
| A.8.1 Endgeräte des Nutzers | ❌ | keine Vorgaben; Empfehlung an Kunden dokumentiert |
| A.8.2 Privilegierte Zugriffsrechte | 🟡 | faktisch nur Inhaber, nicht formalisiert |
| A.8.3 Informationszugriffsbeschränkung | ✅ | Allowlist-Auslieferung, Maskierung, Need-to-know im Code umgesetzt |
| A.8.4 Zugriff auf Quellcode | ❌ | kein Zugriffsprozess (keine Rollen, kein Branch-Schutz dokumentiert) |
| A.8.5 Sichere Authentisierung | ✅ | RS256-Token, gerätegebunden, 7 Tage; Lizenz-MAC seit 2026-11-28 **128 Bit** (`LICENSE_MAC_HEX = 32`), kürzere Signaturen werden verworfen, Test: `test/licensing.test.js` (L1 geschlossen) |
| A.8.6 Kapazitätsmanagement | 🟡 | Body-Limits, Worker-Pool; kein Monitoring |
| A.8.7 Schutz vor Malware | ❌ | kein Virenscan-Upload-Filter (bei lokaler Verarbeitung Kundenaufgabe) |
| A.8.8 Verwaltung technischer Schwachstellen | ✅ | CI-Gate `npm audit --omit=dev --audit-level=high` (Exit 0, 0 Advisories high/critical) + CycloneDX-SBOM; Lockfile auf `disk@1.15.1` / `undici@8.14.0` gehoben. Offen bleibt Feinschliff: Dependabot und Container-Scan |
| A.8.9 Konfigurationsmanagement | 🟡 | Konfiguration dokumentiert (`.env.example`), keine Baseline |
| A.8.10 Informationslöschung | 🟡 | zustandslos; kein Löschkonzept für Supportdaten |
| A.8.11 Datenmaskierung | ✅ | `maskLicenseKey()`, keine Token-Ausgabe |
| A.8.12 Verhinderung von Datenabfluss | ✅ | Loopback-Default, Host-Guard, CORS-Scope, CSP, keine Telemetrie |
| A.8.13 Datensicherung | ❌ | kein Backup-Konzept für Lizenzserver-Daten |
| A.8.14 Redundanz | ❌ | Single-Region; keine Redundanzplanung |
| A.8.15 Protokollierung | ❌ | kein Audit-Log (M5) |
| A.8.16 Überwachung | ❌ | kein Monitoring/Alerting |
| A.8.17 Clock-Synchronisation | 🟡 | Token-Expiry setzt korrekte Systemzeit voraus; nicht dokumentiert |
| A.8.18 Verwendung privilegierter Hilfsprogramme | ❌ | nicht geregelt |
| A.8.19 Softwareinstallation auf Betriebssystemen | ❌ | nicht geregelt |
| A.8.20 Netzwerksicherheit | ❌ | keine Netzwerkrichtlinie |
| A.8.21 Sicherheit von Netzwerkdiensten | 🟡 | nur Loopback/Lizenzserver; nicht als Policy dokumentiert |
| A.8.22 Trennung von Netzwerken | 🟡 | `docker --network=none` dokumentiert, keine Standardvorgabe |
| A.8.23 Webfilter | ❌ | nicht relevant/implementiert |
| A.8.24 Kryptografie | 🟡 | TLS, RS256, HMAC, SHA-256; keine Kryptorichtlinie, MAC zu kurz |
| A.8.25 Entwicklungslebenszyklus | 🟡 | Tests + CI; kein formales SDLC |
| A.8.26 Anwendungssicherheitsanforderungen | 🟡 | Anforderungen implizit (Tests); kein Requirement-Dokument |
| A.8.27 Sichere Systemarchitektur | ✅ | dokumentiert (`docs/ARCHITECTURE.md`, Trust-Pack) |
| A.8.28 Sichere Programmierung | 🟡 | Reviews durch Agenten, keine Leitlinie |
| A.8.29 Sicherheitstests in Entwicklung | 🟡 | Testsuite + Korpora; keine SAST/DAST |
| A.8.30 Ausgelagerte Entwicklung | ❌ | nicht geregelt (KI-Agenten als Entwickler!) |
| A.8.31 Trennung von Entwicklungs-/Test-/Produktionsumgebungen | ❌ | keine getrennten Umgebungen dokumentiert |
| A.8.32 Änderungsmanagement | ❌ | kein Change-Prozess (Git-Historie ist kein Prozess) |
| A.8.33 Testinformationen | ✅ | synthetische Korpora, keine echten Mandatsdaten |
| A.8.34 Schutz von Informationssystemen während Audits | 🟡 | Audits auf Staging geplant |

## 3. Roadmap (3 Phasen, 9–12 Monate)

**Phase 1 — Fundament (Monat 1–3), Voraussetzung für den Pen-Test**
1. ISMS-Scope und Sicherheitsrichtlinie (A.5.1), Rollen (A.5.2), Asset-Register (A.5.9).
2. Risikoregister + Risikobehandlungsplan (Clause 6), Statement of Applicability (SoA).
3. Schwachstellenmanagement: ~~`npm audit` in CI (A.8.8), MAC auf 128 Bit (L1)~~ — **erledigt 2026-11-28**; offen bleiben Dependabot und Container-Scan (Trivy) als Ergänzung.
4. Lieferantenregister mit AVV/SCC (A.5.19–A.5.22) — Anlage 3 des AVV ist der Startpunkt.
5. Backup-/Wiederherstellungskonzept für den Lizenzserver (A.8.13) und Notfallkontakte (A.5.5).

**Phase 2 — Betrieb (Monat 4–6)**
6. Vorfallprozess + Meldepfade + Übung (A.5.24–A.5.28).
7. Change- und Release-Prozess (A.8.32), getrennte Umgebungen (A.8.31), Branch-Schutz (A.8.4).
8. Audit-Log/SIEM-Export (A.8.15) — fällt mit M5 zusammen.
9. Schulungsnachweise und Vertraulichkeitsverpflichtungen für alle Mitwirkenden (A.6.3, A.6.6).
10. Externer Pen-Test + Re-Test (A.5.35, A.8.29).

**Phase 3 — Zertifizierung (Monat 7–12)**
11. Internes Audit und Management-Review (Clause 9).
12. Zertifizierungs-Audit Stage 1/Stage 2 durch akkreditierte Stelle.
13. Überwachungsaudits jährlich.

## 4. Was gegenüber Kanzleien heute gesagt werden darf

**Zulässig:** „Technische Maßnahmen sind dokumentiert (TOMs-Dossier), es gibt eine
CycloneDX-SBOM, eine automatisierte Testsuite und eine Zero-Egress-Architektur-Attestation.
Eine ISO-27001-Zertifizierung ist **nicht** vorhanden; die Roadmap liegt vor."

**Nicht zulässig:** „ISO 27001 zertifiziert", „auditiert", „SOC 2 konform", „enterprise-grade
security zertifiziert" oder jede Formulierung, die eine Zertifizierung impliziert.

## 5. Aufwandsschätzung

| Variante | Aufwand | Kostenrahmen |
|---|---|---|
| ISO 27001 Readiness-Audit durch Berater | 5–10 Beratertage | 8.000–20.000 EUR |
| Zertifizierung (Stage 1+2, kleine Organisation) | 10–20 Audittage + Vorbereitung | 15.000–35.000 EUR |
| Vanta/Drata-unterstützt (Automatisierung) | 12 Monate Plattform | 8.000–15.000 EUR/Jahr + Auditkosten |
