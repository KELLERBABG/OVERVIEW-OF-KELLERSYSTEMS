# IHK-Abschlussprojekt (FISI) — Ambient Thermal Arbitrage (ATA) Edge-Gateway

> **Berufsbild:** Fachinformatiker für Systemintegration (FISI, AO 2020)  
> **Projektumfang:** 40 Stunden (betriebliche Projektarbeit)  
> **Systembasis:** `[COMM] Ambient-Thermal-Arbitrage` (`crates/gateway`, `v0.2.0`)

---

## 1. Projekttitel (Vorschlag für den IHK-Projektantrag)

> **„Planung, Aufbau und sicherheitstechnische Härtung eines industriellen Edge-Gateways zur Modbus-TCP-Anbindung, Telemetrie-Überwachung und ausfallsicheren Steuerung einer Kälteanlage“**

---

## 2. Ausgangssituation & Problemstellung

### Ist-Zustand
Industrielle Großkälteanlagen (z. B. Tiefkühllager, Brauereien, Rechenzentren) werden klassischerweise über lokale speicherprogrammierbare Steuerungen (SPS/PLC) mit statischen Temperatursollwerten gefahren. Es existieren weder eine automatisierte Anbindung an Echtzeit-Strommärkte noch ein zentrales Monitoring der Anlagentelemetrie oder ein gehärtetes, fernwartbares Edge-Gateway mit definiertem Ausfallverhalten.

### Soll-Zustand
Aufbau eines 24/7-betriebsfähigen Linux-Edge-Gateways (Raspberry Pi / Industrie-PC), das:
1. Über **Modbus TCP (Port 502)** bzw. **Modbus RTU** sicher mit der bestehenden SPS kommuniziert.
2. Über ausgehendes **HTTPS** (EPEX SPOT / ENTSO-E & Wetter-APIs) Preis- und Umgebungsdaten abruft.
3. Durch **systemd-Sandboxing**, **Rustls-TLS**, **HMAC-SHA256-Authentifizierung** und **signierte OTA-Updates** gegen unbefugten Zugriff abgesichert ist.
4. Über **Prometheus (`/metrics`) & Grafana** lückenlos überwacht wird.
5. Bei Kommunikationsverlust oder Prozesshängern über einen **Watchdog (>15 s systemd / >60 s PLC-Heartbeat)** deterministisch auf den lokalen SPS-Sollwert zurückfällt.

---

## 3. Abgrenzung (FISI-Fokus: Systemintegration statt Softwareentwicklung)

Die zugrunde liegende Rust-Gateway-Applikation (`thermal-arbitrage-mvp`) sowie der Flotten-Simulator (`thermal-fleet`) liegen als bestehende Softwarekomponenten vor. **Gegenstand dieser FISI-Projektarbeit ist ausdrücklich nicht die Neuentwicklung der Anwendungslogik**, sondern:
* **Hardware- & OS-Bereitstellung:** Auswahl, Cross-Compile/Deployment (`aarch64-unknown-linux-gnu`) und Basiskonfiguration des Edge-Hosts.
* **Netzwerk- & Feldbusintegration:** Anbindung an das Produktions-LAN und den Modbus-TCP-Server der SPS (Port 502) inkl. Netzsegmentierung und Firewalling.
* **Systemhärtung (Hardening):** Umsetzung von Least-Privilege-Rechten, `systemd`-Sandboxing, Secret-Management über Environment-Files (`/etc/default/ata-gateway`) und TLS-Absicherung.
* **Monitoring & Betriebssicherheit:** Einrichtung von Prometheus-Metriken, Grafana-Dashboards, Log-Rotation und Watchdog-gestütztem Fail-Safe-Verhalten.
* **Test, Abnahme & Dokumentation:** End-to-End-Verifikation gegen eine simulierte SPS (`fake-plc.js`), Ausfalltests und Erstellung einer Betreiber-/Übergabedokumentation.

---

## 4. Relevante Komponenten im Repository

| Bereich | Datei / Pfad im Repository | Bedeutung für die IHK-Dokumentation |
|---|---|---|
| **Deployment-Leitfaden** | `crates/gateway/DEPLOYMENT.md` | Voraussetzungen, Cross-Compilation, Produktionskonfiguration |
| **Systemd-Service & Hardening** | `scripts/systemd/ata-gateway.service` | `WatchdogSec=15s`, `ProtectSystem=strict`, `ProtectHome=read-only`, `PrivateTmp=true`, `NoNewPrivileges=true`, `CapabilityBoundingSet` |
| **Systemd-Environment** | `scripts/systemd/ata-gateway.default` | Trennung von Secrets (`ATA_SECRET`, API-Keys) und Konfiguration |
| **Gateway-Konfiguration** | `crates/gateway/config.toml` / `thermal-arbitrage-mvp/config.toml` | Anlagenparameter, Modbus-Endpunkte, Sicherheitsgrenzen |
| **Monitoring / Dashboards** | `crates/gateway/grafana/` | Visualisierung von Temperatur, Strompreis, Schaltzuständen & Metriken |
| **E2E-Testumgebung (Mock-SPS)** | `scripts/e2e/e2e-test.sh`, `scripts/e2e/fake-plc.js`, `scripts/e2e/plc-config.toml` | Reproduzierbare Teststrecke ohne Produktivanlage |
| **Betreiber-Handbuch** | `docs/audit/OPERATOR_FIELD_GUIDE_DE.txt` | Deutschsprachige Betriebsanweisung & Sicherheitsgrenzen |

---

## 5. Zeitplanung (40 Stunden — IHK-Musterstruktur)

| Phase | Inhalt | Stunden |
|---|---|---:|
| **1. Analyse & Planung** | Ist-/Soll-Analyse, Anforderungsdefinition, Sicherheits- & Netzkonzept, Make-or-Buy-/Wirtschaftlichkeitsbetrachtung | 6 Std. |
| **2. Beschaffung & Aufbau** | Edge-Host aufsetzen (Linux/ARM64 oder x86_64), Netzwerkanbindung, Cross-Compile/Binary-Bereitstellung | 6 Std. |
| **3. Integration & Härtung** | Modbus-TCP-Anbindung, `config.toml`, `systemd`-Unit mit Sandboxing & Watchdog, TLS/HMAC-Secret-Setup | 12 Std. |
| **4. Monitoring & Tests** | Prometheus/Grafana-Anbindung, E2E-Test gegen `fake-plc.js`, Ausfall- & Fallback-Tests (Netzabbruch, Prozess-Hang) | 8 Std. |
| **5. Dokumentation & Übergabe** | Projektdokumentation (inkl. Soll/Ist-Abgleich & Wirtschaftlichkeit), Betreiber-Checkliste, Übergabe | 8 Std. |
| **Gesamt** | | **40 Std.** |

---

## 6. Sicherheits-, Ausfall- & Testkonzept (Prüfungsschwerpunkte)

* **Fail-Safe-Priorisierung:** `Emergency` → `ThermalGuard` → `GridBalancing` → `MpcPreCool` → `Arbitrage` → `Idle` (Sicherheit überschreibt immer die wirtschaftliche Optimierung).
* **Hardware-/Prozess-Watchdog:** `systemd` überwacht den Gateway-Prozess alle 5 s (`WatchdogSec=15s`); bei Kommunikationsverlust zur SPS (>60 s) greift der lokale SPS-Fallback.
* **Verschleiß- & Grenzschutz:** Change-of-Value-Filterung (COV) schont das SPS-EEPROM; Slew-Rate-Begrenzung ($\le 6{,}0\,^\circ\text{C/h}$) und High-Ambient-Derating ($\ge 28\,^\circ\text{C}$) schützen die Kälteanlage.
* **Nachweisbare Tests:** Automatisierter End-to-End-Lauf über `scripts/e2e/e2e-test.sh` gegen `scripts/e2e/fake-plc.js` sowie dokumentierte Fehlerinjektion (SPS nicht erreichbar, Watchdog-Timeout, ungültiges HMAC-Token).

---

## 7. Wirtschaftlichkeitsbetrachtung (Checkliste für den Projektbericht)

Für den IHK-Bericht müssen im betrieblichen Kontext folgende reale Zahlen gegenübergestellt werden:
* **Projektkosten:** Eigenleistung (40 Std. × betrieblicher Stundensatz) + Hardware (Edge-Host / Industrie-PC, Netzteil, Hutschienenmontage) + ggf. Switch/Firewall-Port.
* **Nutzen / Amortisation:** Jährliche Energiekostenersparnis durch Spotmarkt-Arbitrage / Spitzenlastkappung (vgl. `benchmarks/` bzw. `thermal-fleet` 8.760-h-Simulation) vs. laufende Betriebskosten (Stromverbrauch Edge-Host, Wartung) → **Amortisationsdauer (ROI)**.
