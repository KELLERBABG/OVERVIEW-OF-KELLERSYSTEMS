# ClauseLens — Commercial Strategy & Go-To-Market

**Stand:** 2026-11-28 · **Version:** 2.0 (M6: Boutique → Großkanzlei) · **Markt:** DACH, B2B Legal-Tech

---

## 1. Positionierung

ClauseLens ist **der lokale, deterministische Risiko-Prüfer für deutsche Verträge und AGB** —
kein Cloud-LLM, keine Dokumentenübertragung, nachvollziehbare Befunde mit Normzitat.

Gegenüber Enterprise-CLM (Ironclad, Agiloft: €30k+/Jahr, 6-Monats-Rollout) liefert ClauseLens
sofort nutzbare Ergebnisse. Gegenüber LLM-Chat-Wrappern liefert es Reproduzierbarkeit: gleicher
Text, gleiche Konfiguration, gleicher Befund — und keinen Datenabfluss.

**Der Verkaufskeks ist nicht „AI", sondern Haftung und Nachweis:** § 203 StGB / § 43e BRAO
verbieten den Umgang mit Mandatsdaten in nicht verpflichteten Cloud-Diensten. Wer lokal prüft,
muss keine Drittlandübermittlung rechtfertigen.

## 2. Käuferpersonas und Kaufauslöser

| Persona | Kaufauslöser | Entscheider | Zyklus |
|---|---|---|---|
| **Geschäftsführung KMU** (10–50 Verträge/Jahr) | „Wir haben eine Verlängerung verpasst" | GF | Tage |
| **Freelancer / Agentur** | aggressives Kunden-MSA im Postfach | Inhaber | Stunden |
| **Einkauf / Procurement** | 200 Lieferanten-AGB vor dem Rollout | Einkaufsleitung | Wochen |
| **Boutique-Kanzlei IT-/Wirtschaftsrecht** (5–15 Berufsträger) | Margendruck bei Standardprüfungen; Haftungsrisiko bei Massen-AGB | Partner | Wochen–Monate |
| **Großkanzlei Legal Innovation / Knowledge Management** | Effizienzprogramm, „Legal Tech"-Mandat des Vorstands | Head of Legal Tech / KM | 6–12 Monate |
| **DAX-Rechtsabteilung** | Lieferantenvertrags-Volumen, DORA/NIS2-Nachweispflichten | General Counsel / Legal Ops | 6–12 Monate |

**Nicht-Zielgruppen:** Verbraucher, Kanzleien ohne IT-/Vertragsrechtsbezug, Märkte außerhalb
DACH/EU-Rechtsrahmens (AT/CH nur mit Anpassung der Normbasis), Kunden, die eine Rechtsberatung
suchen (RDG-Grenze).

## 3. Erlösmodell (M6)

Die verbindliche Paketierung steht in [`PRICING.md`](PRICING.md). Kurzfassung:

| Paket | Preis | Kernversprechen |
|---|---|---|
| Solo / KMU | €79/M oder €790/J | Prüfen statt hoffen, ohne Cloud |
| Boutique Kanzlei | €490–€1.490/M | Kanzlei-Workflow mit Batch, Playbooks, Docker |
| Großkanzlei / Corporate | €25k–€100k+/J | Air-Gap, Nachweise, DMS, SLA |
| Zusatz | Custom Playbook €1.450–€6.000, Schulung €450 | Einstieg in Enterprise |

## 4. GTM-Sequenz (M6, zweistufig)

### Stage 1 — Boutique-Piloten (ab M3, Wochen 10–14)

**Ziel:** 3–5 deutsche Boutiquen (10–40 Berufsträger, IT-/Vertragsrecht) als Design Partner;
2 namentliche Case Studies mit Zeitersparnis und Trefferquote.

**Vorgehen:**
1. **Warm Intros zuerst.** Über bestehende Kontakte, Berufsverbände, Alumni-Netzwerke, DAJV/DSRI.
2. **Veranstaltungen:** Legal Revolution, Beck Legal Tech, Liquid Legal Institute — Teilnahme und
   Gespräche statt Kaltakquise.
3. **Pilotangebot:** 30 Tage, echtes (anonymisiertes) Vertragspaket der Kanzlei, begleitet.
   Gegenleistung: strukturiertes Feedback + Referenzfreigabe bei Erfolg.
4. **Erfolgsmessung je Pilot:** geprüfte Dokumente, gefundene Klauseln, Zeit pro Prüfung,
   Anteil bestätigter Befunde (False-Positive-Rate im Praxiseinsatz).

**Abbruchkriterien:** Kanzlei verlangt Cloud/DMS-Anbindung vor Vertragsabschluss (→ M5),
Kanzlei erwartet Rechtsberatung (RDG), Kanzlei arbeitet überwiegend englischsprachig
(→ EN-Parität erforderlich, M4).

### Stage 2 — Großkanzlei & Corporate (ab M5/M6, Monate 5–6)

**Ziel:** Einstieg in 2–3 Top-25-Großkanzleien / DAX-Rechtsabteilungen, ACV €25k+.

**Adressat:** **Head of Legal Tech / Legal Innovation / Knowledge Management** — nicht der
Managing Partner, nicht der CISO als Erstkontakt. Der CISO kommt nach der Fachdemo.

**Demo-Assets in dieser Reihenfolge:**
1. Live-Demo in Microsoft Word (Add-in) am eigenen MSA der Kanzlei — nur ab M5 verfügbar.
2. Verifizierter Blind-Benchmark (100 Verträge, DE+EN) mit offengelegter Methodik.
3. Trust-Pack aus [`../trust/README.md`](../trust/README.md): § 43e-Vereinbarung, TOMs,
   Zero-Egress-Attestation, AI-Act-Memo.
4. Pen-Test-Attest + ISO-27001-Nachweis (M6-Gate; ohne diese kein Procurement-Termin).
5. References aus Stage 1 (Boutique-Kanzleien sind für Großkanzleien glaubwürdiger als KMU).

**Kommerzielles Modell:** Jahresvertrag mit Onboarding-Gebühr, Staffelung nach Standorten;
Pilot 90 Tage gegen Gebühr (kein Gratis-Pilot bei dieser Größe).

## 5. Disziplinregeln der Ansprache (nach dem Outreach-Vorfall)

1. **Jede Adresse wird vor dem Versand manuell geprüft** — Rolle, Kanzlei, Rechtsgebiet.
   Keine Rollenverwechslung (Kanzlei ≠ Systemhaus), keine Platzhalter, keine Doppelungen.
2. **Ein Ansprechpartner, ein Argument, ein Satz zur Rechtsgrundlage.** Keine Massenmail mit
   personalisiertem Vornamen.
3. **Absenderidentität konsistent** mit Impressum (Name, Anschrift, Rechtsform).
4. **Keine personenbezogenen Daten** von Ansprechpartnern in Repositories oder Tracking-URLs.
5. **Kein Follow-up ohne Reaktion** nach zwei Versuchen.
6. Vor jedem Versand: Abgleich gegen die interne Sperrliste und die DSGVO-Grundlage
   (Art. 6 Abs. 1 lit. f, § 7 UWG bei B2B-E-Mail).

## 6. Kanäle

1. **Produktgeführt (Solo):** CLI/Studio, organische Suche auf Klausel-/BGB-Fragen, Rechner-Seiten
   (`tools/*.html`), Klausel-Lexikon (`klauseln/`).
2. **Fachöffentlichkeit:** Beiträge zu BGH-Entscheidungen (III ZR 59/24 dynamische Verweise,
   III ZR 8/25 Laufzeitbeginn), Data-Act-/DORA-Praxis.
3. **Partner:** Legal-Tech-Beratungen, Freelancer-Plattformen (Bundling Solo-Paket),
   Steuerberater-/WP-Netzwerke als Zulieferer von Vertragsprüfungen.
4. **Direkt (Boutique/Großkanzlei):** Warm Intros, Veranstaltungen, Referenzkette — siehe § 4.

## 7. Kennzahlen

| Kennzahl | Ziel M6 |
|---|---|
| Pilotkanzleien (Stage 1) | 3–5 abgeschlossen, 2 Case Studies |
| Aktivierte Lizenzen | 40 zahlende Solo/KMU |
| Boutique-Verträge | 4–6 |
| Enterprise-Pipeline | 3 qualifizierte Gespräche, 1 LOI |
| Zeit bis erste Prüfung (neuer Nutzer) | < 10 Minuten |
| Bestätigte Befundquote im Praxisbetrieb | ≥ 90 % (Rückmeldung der Piloten) |

## 8. Risiken

| Risiko | Wirkung | Gegenmaßnahme |
|---|---|---|
| Recall-Lücke im Blindtest wird vom Kunden entdeckt | Vertrauensverlust | offene Kommunikation der Benchmark-Zahlen, keine „freigegeben"-Sprache |
| Feature-Versprechen ohne Code (Word-Add-in, Offline-Lizenz) | UWG/§ 5, Kündigung | Statusspalten in `PRICING.md`, Verkauf erst nach M3/M5 |
| Pen-Test/ISO fehlen beim Procurement-Termin | Deal platzt spät | M6-Gates vor Stage 2, nicht während |
| Ein-Personen-Anbieter ohne GmbH | Procurement-Ablehnung | M6-Gründung vor Enterprise-Pitch |
| Supportlast durch Solo-Kunden | Fokusverlust | Self-Service-Doku, Support nur per E-Mail |
