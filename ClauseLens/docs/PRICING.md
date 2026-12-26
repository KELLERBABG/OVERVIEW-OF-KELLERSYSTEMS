# ClauseLens — Pricing & Packaging

**Stand:** 2026-11-28 · **Version:** 2.0 (M6-Paketierung) · **Gültig für:** Verkauf ab M6
**Vorversion:** 1.0 (Starter / Professional €49 / Team €149 / Enterprise auf Anfrage)

> **Verbindlichkeitsregel:** Ein Preis, der in `pricing.html` oder in einem Angebot genannt wird,
> muss im Checkout (Polar-Produkt) identisch hinterlegt sein. Solange ein Produkt nicht umgestellt
> ist, gilt der dort hinterlegte Preis. Diese Datei beschreibt die **M6-Zielstruktur** und markiert
> je Leistung, ob sie heute ausgeliefert ist oder erst mit einem späteren Milestone kommt.
> Es werden **keine** Leistungen verkauft, die im Code nicht existieren (§ 5 UWG).

---

## 1. Die drei M6-Pakete

| | **Solo / KMU** | **Boutique Kanzlei** | **Großkanzlei / Corporate** |
|---|---|---|---|
| **Zielgruppe** | Freelancer, Gründer, KMU-Geschäftsführung, Einzelanwälte | IT-/Wirtschaftsrecht-Boutiquen mit 5–15 Berufsträgern | Top-25-Großkanzleien, DAX/MDAX-Rechtsabteilungen |
| **Preis** | **€79 / Monat** oder **€790 / Jahr** (2 Monate frei) | **€490–€1.490 / Monat**, 5–15 Seats (Jahresvertrag) | **€25.000–€100.000+ / Jahr** (Site-/Flottenlizenz) |
| **Abwicklung** | Polar.sh Self-Service | Angebot + Polar/Rechnung, Onboarding-Call | Individueller Vertrag, Procurement, AVV/§ 43e |
| **Seats** | 1 (hardwaregebunden) | 5–15 | unbegrenzt / Standortlizenz |
| **Auslieferung** | CLI + Studio (lokal), PDF/HTML/JSON/Markdown | zusätzlich Batch, Compare, REST-API, Docker, eigene Regeln | zusätzlich Air-Gap-Betrieb, DMS-Anbindung, SIEM, SLA |

**Preislogik:** Der Sprung von €79 auf €490–€1.490 ist kein Mengenrabatt, sondern der Wechsel des
Kaufarguments (Werkzeug → Kanzlei-Workflow mit Haftungs- und Nachweisfragen). Der Enterprise-Preis
bemisst sich an eingesparten Associate-Stunden und am Risiko, nicht an Seats.

## 2. Leistungsumfang je Paket — mit Auslieferungsstatus

„Verfügbar" heißt: im Repository implementiert und getestet. „Geplant (Mx)" heißt: **nicht**
verkaufen, bis der Milestone erreicht ist.

### 2.1 Solo / KMU (€79/M, €790/J)

| Leistung | Status |
|---|---|
| 128 Klauseldetektoren nach §§ 305–310 BGB, BGH-/EuGH-Bezug je Befund | **verfügbar** (`src/analyze.js`) |
| PDF-, DOCX-, TXT-Ingestion inkl. OCR-Hook (lokaler Sidecar, opt-in) | **verfügbar** |
| Risikoscore + Schweregrade, 5-Achsen-Kontext (`--regime`, `--contract-type`, `--role`, `--agb-status`, `--jurisdiction`) | **verfügbar** |
| Berichte: Markdown, JSON, interaktives HTML, DIN-A4-Vektor-PDF mit SHA-256-Stempel | **verfügbar** |
| SARIF 2.1.0 (CI-Integration) | **verfügbar** |
| Lokaler Webserver/Studio, REST-API (Einzelnutzer) | **verfügbar** |
| 100 % lokale Verarbeitung, keine Telemetrie | **verfügbar** (belegt in `trust/`) |
| E-Mail-Support, 48 h Reaktion | organisatorisch |

### 2.2 Boutique Kanzlei (€490–€1.490/M)

Alles aus Solo, zusätzlich:

| Leistung | Status |
|---|---|
| Batch-/Portfolio-Audit bis 250 Dokumente, Portfolio-Risikoscore | **verfügbar** |
| Versionsvergleich (Diff, Risikodelta, Negotiation-Gate-Verdikt) | **verfügbar** |
| Eigene Regeln/Playbook-Konfiguration (`clauselens.config.json`) | **verfügbar** |
| Prüfprofile `b2b_saas`, `freelance_consulting`, `procurement_strict` mit Per-Detektor-Gewichten | **verfügbar** |
| Headless Docker-Betrieb im Kanzlein­etz | **verfügbar** (`Dockerfile`) |
| Word-Add-in mit 1-Klick-Track-Changes | **geplant (M5)** |
| Natives `.docx`-Redline (Track Changes + Margin Comments) | **geplant (M3)** |
| PDF/A-2b mit Kanzlei-Branding | **geplant (M3)** |
| Excel-DD-Matrix (`.xlsx`) | **geplant (M3)** |
| 5–15 Seats, Onboarding, 24 h Reaktion | organisatorisch |

### 2.3 Großkanzlei / Corporate (€25k–€100k+/J)

Alles aus Boutique, zusätzlich:

| Leistung | Status |
|---|---|
| Air-Gapped-Betrieb (`--network=none` verifizierbar) | **verfügbar**, mit Restriktion: 7-Tage-Lizenzfrist (Offline-Zertifikat **geplant (M5)**) |
| SSO (OIDC/SAML), RBAC, unveränderliches Audit-Log/SIEM | **geplant (M5)** |
| DMS-Konnektoren (iManage, NetDocuments, SharePoint) | **geplant (M5)** |
| Kubernetes/Helm + NetworkPolicy, Trivy-Gate | **geplant (M5)** |
| Optionaler lokaler LLM-Sidecar (vLLM/Ollama) | **geplant (M4)** |
| Trust-Pack (TOMs, Zero-Egress-Attestation, § 43e, AVV, AI-Act-Memo) | **verfügbar** (`trust/`) |
| Pen-Test-Attest, ISO-27001-Nachweis, Vermögensschadenhaftpflicht | **extern offen (M6)** |

## 3. Zusatzleistungen

| Leistung | Preis | Status |
|---|---|---|
| Custom Rule / Policy Pack (Erstaufbau) | €1.450 netto | verfügbar (Konfiguration + Test) |
| Playbook-Onboarding (Kanzlei-Standards → Regelset) | €2.500–€6.000 netto | nach M3 |
| Custom-Report-Branding (Logo/Farben) | im Boutique-Paket | geplant (M3) |
| Schulung (2 h, remote) | €450 netto | verfügbar |

## 4. Was heute im Shop steht (Abweichung zum Zielbild)

`pricing.html` und die Polar-Produkte führen **€49/Monat (Professional)** und
**€149/Monat (Team & Kanzlei)**. Diese Preise sind konsistent zwischen Seite und Checkout und
bleiben bis zur Umstellung gültig. Die Umstellung auf das M6-Raster erfordert **zuerst** neue
Polar-Produkte (Preis, Seat-Zahl, Kündigungsfrist) und danach einen Seiten-Update in einem Zug.
Eine Seite mit €79/€490 bei einem Checkout mit €49/€149 wäre ein Preisverstoß und ist unzulässig.

**Umstellungs-Checkliste (Ops):**

- [ ] Polar: Produkte „Solo/KMU" (€79/M, €790/J) und „Boutique" (€490/M, 5 Seats) anlegen
- [ ] Polar: bestehende Abos auf Grandfathering prüfen (Bestandskunden behalten €49/€149)
- [ ] `pricing.html`: Tier-Namen, Preise, Feature-Listen an dieses Dokument angleichen
- [ ] `terms.html`: Lizenzumfang und Seat-Definition je Tier aktualisieren
- [ ] `docs/PRICING.md`: Status-Spalten nach Umstellung auf „verfügbar" ziehen
- [ ] `src/licensing.js` `TIER_ENTITLEMENTS`: `seats`/`maxBatchDocs` an die neuen Pakete anpassen
      (heute: Pro 1/50, Team 5/250, Enterprise ∞/1000)

## 5. Lizenz- und Seat-Mechanik (unverändert)

Alle Vertragsprüfungen laufen zu 100 % lokal. Für Seats ist ein Lizenzaccount mit
Online-Aktivierung nötig:

```bash
node bin/clauselens.js login --email nutzer@kanzlei.de --key "CL-PRO-..."
node bin/clauselens.js whoami
```

Der Lizenzserver prüft den Schlüssel und stellt ein **7 Tage gültiges, an Schlüssel und Gerät
gebundenes** RS256-Sitzungstoken aus. Lizenzschlüssel werden ausschließlich serverseitig
ausgestellt. Abrechnung und Rechnungsstellung erfolgen über **Polar.sh** als Merchant of Record.

## 6. Wertrechnung

| Position | Wert |
|---|---|
| Stundensatz deutsche Wirtschaftsrechtspraxis | €200–€450 |
| Kosten einer einfachen AGB-Prüfung extern | €150–€350 |
| Schaden einer übersehenen 24-Monats-Verlängerung | €5.000–€25.000 |
| Kosten je ClauseLens-Prüfung (Solo-Paket, 200 Prüfungen/Monat) | < €0,40 |
| Break-even eines Boutique-Pakets (€490/M) | ~2 gesparte Associate-Stunden |

## 7. Regeln für Preiskommunikation

1. Keine Preisangabe ohne deckungsgleichen Checkout.
2. Keine Leistung bewerben, die in § 2 als „geplant" markiert ist.
3. Kein „Enterprise"-Label ohne Trust-Pack, AVV und benannten Ansprechpartner.
4. Jahrespreise stets mit Hinweis auf Laufzeit und Kündigungsfrist nennen.
5. Rabatte nur mit Gegenleistung (Jahresvorauszahlung, Referenz, Case Study).
