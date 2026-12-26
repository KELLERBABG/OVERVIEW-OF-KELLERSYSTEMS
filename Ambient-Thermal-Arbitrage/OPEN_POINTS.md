# Offene Punkte — Ambient Thermal Arbitrage (Konsolidiert)

Dieses Dokument bündelt alle offenen technischen, architektonischen und pilot-relevanten Punkte aus:
`DEV/ROADMAP.md`, `DEV/TASKS.json`, `DEV/PLANNING.md`, `independent Audit.txt`, `docs/audit/SANITY_CHECK.md`, `docs/audit/audit.txt`, `docs/hardening-plan.md` sowie der aktuellen Code-Prüfung.

> **Teststand (Workspace):** `cargo test --workspace` → Gateway (`thermal_arbitrage_mvp`): 99/99 OK, Fleet (`thermal_fleet`): 32/32 OK.  
> **Bereits erledigt (Auszug):** Hardening-Plan (`docs/hardening-plan.md` — Overflow-Checks, Bounds-Guards), Audit-Korrekturen an Baseline-Floor & FCR-Doppelzählung, 16 Bundesländer/VNB-Profile, Fail-Closed-API-Auth.

---

## 1. Offene Code- & Architektur-Punkte (Priorisiert)

### P0 — Blocker für einen realen Feld-Piloten (`crates/gateway`)
- **Modbus RTU (RS-485) nicht im Live-Loop verdrahtet:** `ModbusRtuCodec` in `crates/gateway/src/modbus_client.rs` ist nur unit-getestet; der Live-Loop verbindet auch bei `protocol = "rtu"` ausschließlich über `ModbusTcpClient::connect`. Ein Pilot erfordert aktuell **Modbus TCP** oder eine ergänzte serielle Transport-Schicht.
- **Keine herstellerspezifischen PLC-Adapter:** Es fehlen produktive Register-Profile/Adapter für gängige Kälteregler (Carel, Danfoss, Wurm, Eckelmann).
- **TASK-01 — Harte HACCP- & Kurzzyklus-Interlocks (`control/mod.rs`, `watchdog.rs`):** Unumgehbarer Hardware-Envelope-Check vor jedem Modbus-Coil-Write (`product_core_temp_c >= max_safe_temp_c - 0.5` → Cooling ON erzwingen) + Mindestlauf-/Pausenzeiten (`>= 180 s`) + Extrempreis-Unit-Tests (z. B. 5.000 €/MWh).
- **TASK-02 — Online-Kapazitäts-Fingerprinting & Tür-offen-Erkennung (`thermal/mod.rs`, `sensor/mod.rs`):** `ThermalFingerprint::update_from_coast` implementieren und `DoorOpenOrInsulationBreach`-Alert auslösen (inkl. sofortigem Shedding-Abbruch), wenn $dT/dt > 2.5\times$ Baseline-Erwärmungsrate.
- **TASK-03 — Counterfactual-Baseline & Abrechnungsnachweis (`financial/mod.rs`):** Paralleler Shadow-Thermostat (konventioneller Bang-Bang-Vergleich auf identischer Physik/Umgebung) + SHA-256-verkettetes `DailySettlementReceipt` für revisionssichere Ersparnisbelege.
- **TASK-05 — Anti-Synchronisations-Staffelung (`control/mod.rs`):** Deterministischer Stagger-Koordinator für Verdichter-Wiederanlauf (gegen Einschaltstromspitzen) und Sperre elektrischer Abtauheizungen in Hochtarif-Quartilen.

### P1 — Flotten-Simulator & Modell-Genauigkeit (`crates/fleet` / MPC)
- **TASK-04 — Prioritäts-gestaffelter VPP-Dispatch (`crates/fleet/src/control.rs`):** Multi-Site-Lastabwurf nach verbleibender sicherer Coasting-Zeit $t_{\text{slack}, i}$ (2,5-MW-FCR-Sprungantwort ohne Einzelstandort-Verletzung).
- **Entkopplung Fleet-Physik vs. Gateway:** `crates/fleet` ist ein vereinfachtes Einzonen-RC-Modell (u. a. Temperatur-`clamp`, der Überlastungen verdecken kann, ohne vollständige EEV-/Überhitzungs-/Vereisungsdynamik). Fleet-Zahlen sind kein Nachweis für reale Gateway-Einsparungen.
- **Erweiterte MPC-Zielfunktion (`DEV/PLANNING.md`):** Stückweise COP-Linearisierung (bzw. MINLP) sowie expliziter Verschleiß-Strafterm $\Lambda \cdot |du/dt|$ sind konzeptionell spezifiziert, aber nicht im Gateway-MPC implementiert.

### P2 — Tooling, CI & Tests
- **Windows-E2E-Cleanup:** `scripts/e2e/e2e-test.sh` bricht unter Windows beim Temp-Dir-Cleanup mit `Device or resource busy` ab (CI auf `ubuntu-latest` ist davon nicht betroffen).
- **CI-Gates (`.github/workflows/ci.yml`):** `cargo fmt --check` ist deaktiviert; `clippy` für `thermal-fleet` läuft nur beratend (offene `dead_code` / `too_many_arguments`-Warnungen).

---

## 2. Offene operative, physikalische & regulatorische Punkte (vor Kunden-Aufschaltung)

1. **PLC-EEPROM-Schutz:** Vor dem ersten Schreibzugriff vom Hersteller bestätigen lassen, dass das Ziel-Sollwertregister im **flüchtigen RAM** liegt (kein EEPROM/Flash-Wear durch häufige Schreibzyklen).
2. **Kälteanlagenbauer & Wartungs-SLA:** Schriftliche Freigabe des Kältefachbetriebs und physischer **Bypass-Schalter** im Schaltschrank, um das Gateway im Servicefall sofort zu isolieren.
3. **Kältekreis- & Abtau-Risiken:** Bei R744 (CO₂) transkritische Hochdruck-Grenzen, Flüssigkeitsschlag bei schnellen Rampen (EEV-Nachführung) und beschleunigte Verdampfer-Vereisung im Feld überwachen.
4. **HACCP & Versicherung:** Kerntemperatur-Modellierung/-Bezug nach DIN EN 12830 (statt reinem Luftfühler am Verdampferaustritt) sowie Freigabe durch die Warenverderb-Versicherung.
5. **Energierecht (§ 19 Abs. 2 StromNEV & § 14a EnWG):** Standortspezifische VNB-Hochlastzeitfenster exakt parametrieren (Verlust der Netzentgelt-Reduktion übersteigt sonst den Arbitrage-Gewinn) und Vorrang für §-14a-Steuerbox-Dimming sicherstellen.

---

## 3. Empfohlene Pilot-Reihenfolge
1. **Zielanlage wählen:** Große thermische Masse (Tiefkühllogistik, Brauerei, Prozesskühlung) mit **Modbus TCP** und dokumentierter Registerliste (kein kleiner LEH).
2. **Phase 1 (Shadow / Read-Only):** Gateway auf Linux/RPi nur lesend betreiben; Sensoren, Live-Preise, VNB-Sperrfenster und Counterfactual-Baseline (`TASK-03`) gegen reale Zählerdaten validieren.
3. **Phase 2 (Closed-Loop-Pilot):** Erst nach Umsetzung von `TASK-01`–`TASK-03` & `TASK-05`, RAM-Register-Nachweis und eingebautem Hardware-Bypass schreibend aktivieren.
