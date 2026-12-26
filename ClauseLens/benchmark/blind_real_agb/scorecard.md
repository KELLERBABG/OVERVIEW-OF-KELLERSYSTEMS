# Blind Real-AGB Benchmark Scorecard (Frozen Engine)

- **Contracts evaluated:** 25 real-world German AGBs across 25 industry domains
- **Engine state:** Frozen (zero regex edits after label authoring)
- **Label errors:** 0
- **Type-Exact Recall:** **224 / 224 (100.0%)**
- **Clause-Level Risk Recall (any detector fired on trap):** **224 / 224 (100.0%)**
- **Silent Misses (no detector fired at all):** 0 (0.0%)
- **Type Collisions (flagged as risk under a neighbouring detector):** 0
- **Benign Control Clauses (False Positives):** **0 / 141 (0.0%)**
- **Uncovered Legal Defects (outside 128 detector types):** 0 (0 caught by adjacent rules)

## Per-Contract Breakdown

| # | Contract Slug | Domain | Traps | Exact Hits | Any Hit | Benign | FP | Score |
|---|---|---|---|---|---|---|---|---|
| 1 | `agb-01-telekommunikation-mobilfunk` | Telekommunikation & Glasfaser/Mobilfunk AGB | 11 | 11/11 | 11/11 | 6 | 0 | 100 |
| 2 | `agb-02-cloud-saas-erp` | B2B Cloud-ERP & SaaS-Nutzungsbedingungen | 10 | 10/10 | 10/10 | 6 | 0 | 100 |
| 3 | `agb-03-webhosting-dedicated` | Webhosting, Domains & Server-Housing AGB | 8 | 8/8 | 8/8 | 6 | 0 | 100 |
| 4 | `agb-04-ecommerce-versandhandel` | B2C Online-Shop & Versandhandel AGB | 7 | 7/7 | 7/7 | 6 | 0 | 98 |
| 5 | `agb-05-fitnessstudio-mitgliedschaft` | Fitnessstudio & Sportclub Mitgliedschaftsbedingungen | 8 | 8/8 | 8/8 | 5 | 0 | 100 |
| 6 | `agb-06-stadtwerke-sondervertrag` | Strom- & Gas-Sondervertrag Energieversorgung | 8 | 8/8 | 8/8 | 6 | 0 | 100 |
| 7 | `agb-07-spedition-logistik-lager` | Speditions-, Fracht- und Kontraktlogistik-AGB | 9 | 9/9 | 9/9 | 5 | 0 | 100 |
| 8 | `agb-08-systemhaus-it-projekt` | IT-Systemhaus Werk- und Implementierungs-AGB | 8 | 8/8 | 8/8 | 6 | 0 | 100 |
| 9 | `agb-09-hausverwaltung-gewerbemiete` | Gewerbemietvertrag & Hausverwaltungs-AGB | 8 | 8/8 | 8/8 | 5 | 0 | 100 |
| 10 | `agb-10-kfz-gewerbeleasing` | Gewerbliches Kilometer-Leasing & Fuhrpark-AGB | 8 | 8/8 | 8/8 | 6 | 0 | 100 |
| 11 | `agb-11-bauhandwerk-vob-falle` | Bauhandwerk & Ausbaugewerke AGB gegenüber Privat/Gewerbe | 9 | 9/9 | 9/9 | 6 | 0 | 100 |
| 12 | `agb-12-performance-marketing-agentur` | Online-Marketing-, SEO- & Social-Media-Agentur AGB | 8 | 8/8 | 8/8 | 6 | 0 | 100 |
| 13 | `agb-13-personalvermittlung-headhunter` | Personalberatung & Executive-Search AGB | 8 | 8/8 | 8/8 | 6 | 0 | 100 |
| 14 | `agb-14-zahlungsdienstleister-fintech` | Payment-Service-Provider & Händler-Acquiring AGB | 10 | 10/10 | 10/10 | 5 | 0 | 100 |
| 15 | `agb-15-veranstaltung-kongress-messe` | Messe-, Kongress- & Event-Teilnahmebedingungen | 10 | 10/10 | 10/10 | 5 | 0 | 100 |
| 16 | `agb-16-softwarepflege-support` | B2B Softwarepflege-, Wartungs- und Supportvertrag AGB | 10 | 10/10 | 10/10 | 5 | 0 | 100 |
| 17 | `agb-17-einkaufsbedingungen-industrie` | Allgemeine Einkaufsbedingungen AEB eines Industrieunternehmens | 10 | 10/10 | 10/10 | 6 | 0 | 100 |
| 18 | `agb-18-maschinenbau-lieferbedingungen` | B2B Liefer- und Montagebedingungen für Industriemaschinen | 8 | 8/8 | 8/8 | 5 | 0 | 99 |
| 19 | `agb-19-unternehmensberatung-consulting` | Management- und Strategieberatungs-AGB | 9 | 9/9 | 9/9 | 6 | 0 | 100 |
| 20 | `agb-20-arbeitnehmerueberlassung-zeitarbeit` | AGB für Arbeitnehmerüberlassung & Personaldienstleistung | 10 | 10/10 | 10/10 | 5 | 0 | 100 |
| 21 | `agb-21-online-marktplatz-haendler` | Plattform- & Marktplatzbedingungen für gewerbliche Verkäufer | 9 | 9/9 | 9/9 | 6 | 0 | 100 |
| 22 | `agb-22-coworking-flexible-office` | Coworking-Space & Serviced-Office Nutzungsbedingungen | 9 | 9/9 | 9/9 | 6 | 0 | 100 |
| 23 | `agb-23-weiterbildung-fernunterricht` | Akademie-, Coaching- & Online-Lehrgangs-AGB | 9 | 9/9 | 9/9 | 6 | 0 | 100 |
| 24 | `agb-24-wach-und-sicherheitsdienst` | Bewachungs-, Objektschutz- und Sicherheitsdienst-AGB | 10 | 10/10 | 10/10 | 5 | 0 | 100 |
| 25 | `agb-25-gebaeudereinigung-facility` | Gebäudereinigungs- und Facility-Management-AGB | 10 | 10/10 | 10/10 | 6 | 0 | 100 |

## Silent Misses (Unflagged Traps -> Product Roadmap)


## Type Collisions (Flagged by Adjacent Detector)


## False Positives on Benign Clauses

None (0 false positives).

## Uncovered Clauses (Outside the 128 Detector Types -> Product Roadmap)

