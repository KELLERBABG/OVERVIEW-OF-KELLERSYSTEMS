# Klauseldatenbank — Abdeckungsmatrix

Quelle: data/clauses/*.jsonl (Manifest data/manifest.json) · 1365 Datensaetze · 1347 Klauseltypen · verifiziert zugeordnet 1314 · zugeteilt aber blind 0 · ohne Regel 33

Drei Zuordnungszustaende, weil zwei die Wirklichkeit nicht abbilden: **verifiziert** (eine Regel deckt den Klauseltyp und feuert auf die Formulierung), **blind** (eine Regel deckt den Klauseltyp, reagiert aber nicht auf die Formulierung) und **ohne Regel** (fuer den Klauseltyp existiert keine Regel). Der blinde Zustand ist eine benannte Schwaeche des Regelwerks, keine Abdeckung.

## Klauseltypen ohne Detektor

| Dokumentfamilie | Klauseltyp | Datensaetze |
|---|---|---|
| `arbeitsvertrag` | Jederzeitige Entbindung von der Arbeitspflicht | arb2-044 |
| `aufhebungs_abfindung` | Fortgeltung betrieblicher Anweisungen | aufh-024 |
| `aufhebungs_abfindung` | Zahlungspflicht für Offenlegung | nodet-062 |
| `b2b_agb` | Reexportverbot für Technologieunterlagen | agbb2b-073 |
| `b2c_agb` | Ausnutzung einer Zwangslage (§ 138 Abs. 2 BGB) | sweep-138-abs2-zwangslage-01 |
| `b2c_agb` | Maklerprovision zulasten des Käufers | sweep309-068 |
| `b2c_agb` | Sprachklausel mit Vorrang der englischen Fassung | nodet-014 |
| `bautraegervertrag` | Baubeschreibung ohne Vertragsbindung | isb-035 |
| `dach_varianten` | Ausschluss der Rückforderung einer Anzahlung | dach-056 |
| `dach_varianten` | Ausschluss des Retentionsrechts nach OR | sweep308-050 |
| `dach_varianten` | Betriebskostenpauschale ohne Abrechnung | dach-038 |
| `dach_varianten` | Einseitige Mindestdauer im Mietverhältnis (AT) | nodet-063 |
| `dach_varianten` | Erhaltungs- und Verbesserungspflichten des Mieters | dach-011 |
| `dach_varianten` | Kaution ohne Separierungspflicht | dach-032 |
| `dach_varianten` | Konkurrenzverbot mit Schweizer Terminologie (Art. 340 OR) | sweep-340-or-konkurrenzverbot-01 |
| `dach_varianten` | Koppelung der Werbeeinwilligung an den Vertragsabschluss | dach-054 |
| `dach_varianten` | Leistungsverweigerung bei geringfügigen Nebenforderungen | sweep308-037 |
| `dach_varianten` | Mietzinsvorauszahlung und Kaution | dach-013 |
| `dach_varianten` | Rückzahlung von Ausbildungskosten | dach-045 |
| `dach_varianten` | Schiedsklausel mit Sitz beim Auftragnehmer | dach-012 |
| `dach_varianten` | Schiedsklausel mit Sitz in Genf | dach-023 |
| `dach_varianten` | Verweigerung der Untermiete | dach-025 |
| `dach_varianten` | Verzicht auf Ansprüche aus missbräuchlicher Auflösung | dach-027 |
| `dach_varianten` | Verzicht auf Vorkaufsrecht bei Veräußerung | dach-019 |
| `dach_varianten` | Wegbedingung der Haftung nach OR (CH) | nodet-064 |
| `dach_varianten` | Weitergabe- und Untermietverbot | dach-016 |
| `en_law_msa_sow_dpa` | Jury-Trial Waiver | nodet-065 |
| `en_law_msa_sow_dpa` | Sprachklausel: englische Fassung allein maßgeblich | enlaw-050 |
| `en_law_msa_sow_dpa` | Third-Party Beneficiary Exclusion | nodet-066 |
| `en_law_msa_sow_dpa` | Unilateral amendment by posting (englischsprachig) | sweep308-020 |
| `en_law_msa_sow_dpa` | Verzicht auf Gewinn- und Betriebsunterbrechungsschäden | enlaw-020 |
| `lizenz_saas_nda` | Vorrang der englischen Vertragsfassung | nodet-059 |
| `telekommunikationsvertrag` | Datenrate bis zu ohne Mindestbandbreite | spt-026 |

## Zuordnung Klauseltyp zu Detektor

| Detektor | Dokumentfamilie | Klauseltyp | Datensaetze |
|---|---|---|---|
| `agb_control_evasion` | `b2b_agb` | Abbedingung der Klauselverbote (§ 310 Abs. 1 BGB) | 1 |
| `agency_goodwill_waiver` | `franchisevertrag` | Kein Ausgleich für den aufgebauten Kundenstamm | 1 |
| `agency_goodwill_waiver` | `handelsvertretervertrag` | Ausgleichsanspruch ausgeschlossen | 1 |
| `arbitration_access_barrier` | `anteilskauf_spa` | Schiedsklausel mit vollem Kostenvorschuss des Klägers | 1 |
| `arbitration_access_barrier` | `b2b_agb` | Schiedsklausel mit Kostenvorschuss | 1 |
| `arbitration_access_barrier` | `b2c_agb` | Schiedsklausel gegen Verbraucher | 1 |
| `arbitration_access_barrier` | `en_law_msa_sow_dpa` | Kostenvorschuss im Auslandsschiedsverfahren | 1 |
| `as_is_software_disclaimer` | `b2b_agb` | Bereitstellung wie gesehen ohne Gewährleistung | 1 |
| `as_is_software_disclaimer` | `b2c_agb` | Gewährleistungsausschluss | 1 |
| `as_is_software_disclaimer` | `b2c_agb` | Gewährleistungsausschluss ohne Mängelrechte | 1 |
| `as_is_software_disclaimer` | `en_law_msa_sow_dpa` | As-Is-Gewährleistungsausschluss (englischsprachig) | 1 |
| `as_is_software_disclaimer` | `lizenz_saas_nda` | As-Is Disclaimer nach US-Vorbild | 1 |
| `as_is_software_disclaimer` | `lizenz_saas_nda` | Mängelgewähr für Testversionen ausgeschlossen | 1 |
| `as_is_software_disclaimer` | `lizenz_saas_nda` | Software im Zustand wie gesehen | 1 |
| `as_is_software_disclaimer` | `lizenz_saas_nda` | Vollstaendiger Sachmaengelausschluss | 1 |
| `as_is_software_disclaimer` | `werkvertrag_kaufvertrag` | Gewährleistungsausschluss im Kaufvertrag (§ 309 Nr. 8 lit. a BGB) | 1 |
| `as_is_software_disclaimer` | `werkvertrag_kaufvertrag` | Gewährleistungsausschluss wie gesehen | 1 |
| `as_is_software_disclaimer` | `werkvertrag_kaufvertrag` | Vollständiger Ausschluss der Sachmängelhaftung | 1 |
| `assignment_restriction` | `arbeitsvertrag` | Abtretung von Entgeltansprüchen nur mit Zustimmung | 1 |
| `assignment_restriction` | `arbeitsvertrag` | Abtretungsverbot für Entgeltansprüche | 1 |
| `assignment_restriction` | `aufhebungs_abfindung` | Abtretungsverbot für Abfindungsansprüche | 1 |
| `assignment_restriction` | `b2b_agb` | Abtretung nur mit Zustimmung des Anbieters | 1 |
| `assignment_restriction` | `b2b_agb` | Abtretungsverbot für Geldforderungen | 1 |
| `assignment_restriction` | `en_law_msa_sow_dpa` | Formularmäßiges Abtretungsverbot | 1 |
| `assignment_restriction` | `franchisevertrag` | Verbot der Unterlizenzierung und Betriebsfortführung durch Dritte | 1 |
| `assignment_restriction` | `gesellschaftsvertrag` | Übertragung von Rechten und Pflichten nur mit Zustimmung | 1 |
| `assignment_restriction` | `gesellschaftsvertrag` | Zustimmungsvorbehalt ohne Begründung (§ 15 GmbHG) | 1 |
| `assignment_restriction` | `lizenz_saas_nda` | Abtretungsverbot für Ansprüche aus dem Lizenzvertrag | 1 |
| `assignment_restriction` | `mietvertrag` | Abtretungsverbot der Mieteransprüche | 1 |
| `assignment_restriction` | `werkvertrag_kaufvertrag` | Abtretung erst nach vollständiger Abwicklung | 1 |
| `assignment_restriction` | `werkvertrag_kaufvertrag` | Abtretungsverbot für Geldforderungen | 1 |
| `asymmetric_confidentiality` | `arbeitsvertrag` | Einseitige Vertraulichkeitspflicht des Auftraggebers | 1 |
| `asymmetric_confidentiality` | `aufhebungs_abfindung` | Einseitige Verschwiegenheitspflicht | 1 |
| `asymmetric_confidentiality` | `b2b_agb` | Einseitige Geheimhaltungspflicht | 1 |
| `asymmetric_confidentiality` | `dach_varianten` | Einseitige Geheimhaltungspflicht | 1 |
| `asymmetric_confidentiality` | `gesellschaftsvertrag` | Einseitige Verschwiegenheitspflicht der Gesellschafter | 1 |
| `asymmetric_confidentiality` | `lizenz_saas_nda` | Einseitige Geheimhaltungspflicht | 1 |
| `asymmetric_termination` | `arbeitsvertrag` | Ausschluss der ordentlichen Kündigung | 1 |
| `asymmetric_termination` | `aufhebungs_abfindung` | Ausschluss der außerordentlichen Kündigung | 1 |
| `asymmetric_termination` | `b2b_agb` | § 309 Nr. 8 lit. a BGB — Lösungsrecht bei Pflichtverletzung ausgeschlossen | 1 |
| `asymmetric_termination` | `b2b_agb` | Ausschluss der außerordentlichen Kündigung | 1 |
| `asymmetric_termination` | `b2b_agb` | Ausschluss der ordentlichen Kündigung des Kunden | 1 |
| `asymmetric_termination` | `b2b_agb` | Vertragspartnerwechsel ohne Zustimmung (§ 309 Nr. 10 BGB) | 1 |
| `asymmetric_termination` | `b2c_agb` | Außerordentliche Kündigung | 1 |
| `asymmetric_termination` | `dach_varianten` | Beendigungsrecht nur für den Anbieter | 1 |
| `asymmetric_termination` | `dach_varianten` | Wegbedingung des jederzeitigen Auftragswiderrufs | 1 |
| `asymmetric_termination` | `en_law_msa_sow_dpa` | Ordentliches Kündigungsrecht nur für den Anbieter | 1 |
| `asymmetric_termination` | `franchisevertrag` | Sofortige Beendigung bei Tod ohne Eintrittsrecht | 1 |
| `asymmetric_termination` | `gesellschaftsvertrag` | Ausschluss der außerordentlichen Kündigung | 1 |
| `asymmetric_termination` | `gesellschaftsvertrag` | Kündigungsrecht bei Kontrollwechsel | 1 |
| `asymmetric_termination` | `leasingvertrag` | Beendigung bei Insolvenzantrag des Leasingnehmers | 1 |
| `asymmetric_termination` | `lizenz_saas_nda` | Ausschluss der außerordentlichen Kündigung | 1 |
| `asymmetric_termination` | `mietvertrag` | Ausschluss der außerordentlichen Kündigung | 1 |
| `asymmetric_termination` | `mietvertrag` | Ausschluss der Kündigung aus wichtigem Grund | 1 |
| `asymmetric_termination` | `reisevertrag` | Rücktrittsrecht einseitig beim Veranstalter | 1 |
| `audit_log_manipulation` | `arbeitsvertrag` | Beweismonopol durch Systemprotokolle | 1 |
| `audit_log_manipulation` | `b2b_agb` | Logdaten als unwiderlegbarer Vollbeweis | 1 |
| `audit_log_manipulation` | `dach_varianten` | Beweismonopol der Systemprotokolle | 1 |
| `audit_log_manipulation` | `lizenz_saas_nda` | Beweismonopol durch Serverlogs | 1 |
| `audit_log_manipulation` | `werkvertrag_kaufvertrag` | Beweismonopol durch Systemprotokolle | 1 |
| `auto_renewal` | `aufhebungs_abfindung` | Verlängerung des anschließenden Beratervertrags | 1 |
| `auto_renewal` | `b2b_agb` | Automatische Vertragsverlängerung um 24 Monate | 1 |
| `auto_renewal` | `b2b_agb` | Stillschweigende Verlängerung eines Lizenzvertrags | 1 |
| `auto_renewal` | `b2c_agb` | Abo-Verlängerung | 1 |
| `auto_renewal` | `b2c_agb` | Abo-Verlängerung mit Zahlungspflicht | 1 |
| `auto_renewal` | `b2c_agb` | Getrennte Verlängerung im Kombipaket | 1 |
| `auto_renewal` | `b2c_agb` | Preiserhöhung mit automatischer Verlängerung | 1 |
| `auto_renewal` | `b2c_agb` | Stillschweigende Verlängerung (§ 309 Nr. 9 lit. b BGB) | 1 |
| `auto_renewal` | `b2c_agb` | Verlängerung bei Nichtnutzung | 1 |
| `auto_renewal` | `dach_varianten` | Automatische Verlängerung ohne Erinnerung | 1 |
| `auto_renewal` | `dach_varianten` | Verlängerung mit automatischer Entgelterhöhung | 1 |
| `auto_renewal` | `dach_varianten` | Verlängerung um ein weiteres Jahr | 1 |
| `auto_renewal` | `en_law_msa_sow_dpa` | Automatische Verlängerung ohne Kündigungserinnerung (englischsprachig) | 1 |
| `auto_renewal` | `en_law_msa_sow_dpa` | Automatische Verlängerung um zwölf Monate (englischsprachig) | 1 |
| `auto_renewal` | `energieliefervertrag` | Laufzeitbindung mit Verlängerungsautomatik | 1 |
| `auto_renewal` | `franchisevertrag` | Zehnjährige Laufzeit mit automatischer Verlängerung | 1 |
| `auto_renewal` | `gesellschaftsvertrag` | Stillschweigende Verlängerung des Anstellungsvertrags | 1 |
| `auto_renewal` | `lizenz_saas_nda` | Stillschweigende Lizenzverlängerung | 1 |
| `auto_renewal` | `lizenz_saas_nda` | Stillschweigende Verlängerung mit kurzer Widerspruchsfrist | 1 |
| `auto_renewal` | `mietvertrag` | Verlängerungsfiktion des Mietverhältnisses | 1 |
| `auto_renewal` | `telekommunikationsvertrag` | Automatische Verlängerung um zwölf Monate | 1 |
| `auto_renewal` | `telekommunikationsvertrag` | Stillschweigende Verlängerung von Zusatzpaketen | 1 |
| `auto_renewal` | `telekommunikationsvertrag` | Verlängerung der Mindestlaufzeit durch Zusatzoption | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Kontoführungsentgelt ohne Geschäftsvorfall | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Kündigung durch die Bausparkasse bei Sparrückstand | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Kündigung mit hinausgezögerter Abschlagszahlung | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Rückforderung gewährter Prämien | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Sondertilgung ausgeschlossen | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Sparzins ohne Anpassung und ohne Lösungsrecht | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Tarifwechsel mit pauschalem Abschlag | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Treuebonus erst bei Darlehensabnahme | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Übersparbetrag auf unverzinstem Nebenkonto | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Übertragung nur mit Zustimmung der Bausparkasse | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Zuteilung nach Ermessen der Bausparkasse | 1 |
| `bauspar_terms_deficit` | `bausparvertrag` | Zweckbindung mit kurzer Nachweisfrist | 1 |
| `burden_of_proof` | `arbeitsvertrag` | Bestätigung vollständiger Abrechnung | 1 |
| `burden_of_proof` | `arbeitsvertrag` | Beweislast für Schadensursachen | 1 |
| `burden_of_proof` | `aufhebungs_abfindung` | Beweislastumkehr bei der Übergabe | 1 |
| `burden_of_proof` | `b2b_agb` | Beweislast für Mängel beim Kunden | 2 |
| `burden_of_proof` | `b2b_agb` | Beweislastumkehr bei Systemstörungen | 1 |
| `burden_of_proof` | `b2b_agb` | Negativbeweis bei Störungen (§ 309 Nr. 12 BGB) | 1 |
| `burden_of_proof` | `b2b_agb` | Negativbeweis für Störungsursachen | 1 |
| `burden_of_proof` | `b2b_agb` | Vorab-Bestätigung der Mangelfreiheit (§ 309 Nr. 12 BGB) | 1 |
| `burden_of_proof` | `b2c_agb` | Beweislast bei Freischaltung | 1 |
| `burden_of_proof` | `b2c_agb` | Beweislast bei Garantieansprüchen | 1 |
| `burden_of_proof` | `bautraegervertrag` | Beweislast des Erwerbers für Mängel bei Abnahme | 1 |
| `burden_of_proof` | `en_law_msa_sow_dpa` | Auslagenpauschale ohne Nachweis | 1 |
| `burden_of_proof` | `gesellschaftsvertrag` | Beweislast des Gesellschafters für Abrechnungsfehler | 1 |
| `burden_of_proof` | `lizenz_saas_nda` | Bestätigung der Fehlerfreiheit bei Freischaltung | 1 |
| `burden_of_proof` | `lizenz_saas_nda` | Negativbeweis bei Störungen | 1 |
| `burden_of_proof` | `mietvertrag` | Bestätigung der mangelfreien Übergabe mit Beweislast | 1 |
| `burden_of_proof` | `versicherungsvertrag` | Umfassende Nachweispflichten bei Prämienrückerstattung | 1 |
| `burden_of_proof` | `werkvertrag_kaufvertrag` | Beweislast für rechtzeitige Mängelanzeige | 1 |
| `burden_of_proof` | `werkvertrag_kaufvertrag` | Gewährleistung an die Entdeckbarkeit geknüpft | 1 |
| `burden_of_proof` | `werkvertrag_kaufvertrag` | Lückenloser Negativbeweis des Bestellers | 1 |
| `burden_of_proof` | `werkvertrag_kaufvertrag` | Mängelfreiheitsbestätigung mit Beweislast beim Besteller | 1 |
| `cancellation_channel_restriction` | `b2c_agb` | Kündigungskanal | 1 |
| `commercial_agent_commission_territory_deficit` | `handelsvertretervertrag` | Bezirksvertretung auf einen Produktbereich verengt | 1 |
| `commercial_agent_commission_territory_deficit` | `handelsvertretervertrag` | Einseitige Änderung des Provisionssatzes | 1 |
| `commercial_agent_commission_territory_deficit` | `handelsvertretervertrag` | Pauschale Erledigung aller Beendigungsansprüche | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Ausgleich auf ein Viertel der Jahresvergütung begrenzt | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Buchauszug nur einmal jährlich | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Datenherausgabe ohne Vergütung bei Vertragsende | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Delkredere ohne Inkassoprovision | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Einsichtsrecht nur vor Ort ohne Abschriften | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Halbierte Provision bei Direktabschluss des Unternehmers | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Keine Bezirksprovision für Lagerverkäufe | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Provision erst nach Zahlungseingang mit Verfallklausel | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Provisionsentfall bei Aufhebung nach Ermessen des Unternehmers | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Stornoreserve und Rückbelastung ohne Ausgleich | 1 |
| `commercial_agent_settlement_deficit` | `handelsvertretervertrag` | Überbürdung der Vertriebskosten auf den Handelsvertreter | 1 |
| `commercial_agent_settlement_deficit` | `kommission` | Aufwendungsersatz mit der Provision abgegolten | 1 |
| `commercial_agent_settlement_deficit` | `kommission` | Delkredere ohne besondere Vergütung | 1 |
| `commercial_agent_settlement_deficit` | `kommission` | Jährliche Sammelabrechnung statt Einzelabrechnung | 1 |
| `commercial_agent_settlement_deficit` | `kommission` | Provision erst nach vollständigem Zahlungseingang | 1 |
| `commercial_agent_settlement_deficit` | `kommission` | Zurückbehaltung auch für streitige und künftige Ansprüche | 1 |
| `commercial_commission_and_agency_deficit` | `b2b_agb` | Nicht offengelegte Innenprovision des Vermittlers | 1 |
| `commercial_commission_and_agency_deficit` | `handelsvertretervertrag` | Ausgleich entfällt auch bei vertragswidriger Kündigungsveranlassung | 1 |
| `commercial_commission_and_agency_deficit` | `handelsvertretervertrag` | Wettbewerbsverbot für die Vertragslaufzeit ohne Interessenkollision | 1 |
| `commercial_commission_and_agency_deficit` | `kommission` | Ausfallrisiko trotz positiver Bonitätsprüfung | 1 |
| `commercial_commission_and_agency_deficit` | `kommission` | Ausführung nur auf schriftliche Weisung | 1 |
| `commercial_commission_and_agency_deficit` | `kommission` | Selbsteintritt mit Preisbestimmung nach Ermessen | 1 |
| `commercial_commission_and_agency_deficit` | `kommission` | Verzinsung der Auslagen ab Verauslagung | 1 |
| `commercial_unilateral_privilege_deficit` | `b2b_agb` | § 308 Nr. 1 BGB — Unbestimmte Annahme- und Leistungsfrist | 1 |
| `commercial_unilateral_privilege_deficit` | `b2b_agb` | § 308 Nr. 3 BGB — Rücktrittsvorbehalt ohne sachlichen Grund | 1 |
| `commercial_unilateral_privilege_deficit` | `b2b_agb` | § 308 Nr. 4 BGB — Leistungsbestimmung nach Ermessen | 1 |
| `commercial_unilateral_privilege_deficit` | `b2b_agb` | § 309 Nr. 4 BGB — Befreiung von Mahnung und Fristsetzung | 1 |
| `commercial_unilateral_privilege_deficit` | `b2b_agb` | Freigabefiktion für Bestellungen | 1 |
| `commercial_unilateral_privilege_deficit` | `b2b_agb` | Rücktrittsvorbehalt ohne Grund (§ 308 Nr. 3 BGB) | 1 |
| `commercial_unilateral_privilege_deficit` | `b2b_agb` | Zwölfmonatige Bindung an das Angebot (§ 308 Nr. 1 BGB) | 1 |
| `construction_acceptance_defect_deficit` | `bautraegervertrag` | Abnahme unter Vorbehalt mit Zahlungspflicht | 1 |
| `construction_acceptance_defect_deficit` | `bautraegervertrag` | Bagatellmängel ohne Zurückbehaltungsrecht | 1 |
| `construction_acceptance_defect_deficit` | `bautraegervertrag` | Verbindliche Feststellung des Fertigstellungsgrades | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Ausschluss der Ersatzvornahme | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Ausschluss der Verjährungshemmung | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Ausschluss des Abnahmevorbehalts | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Ausschluss des Kostenvorschusses | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Erschwerte Abnahmeverweigerung | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Nacherfüllung erst nach vollständiger Zahlung | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Nacherfüllung nur gegen Kostenvorschuss | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Nur eine Nachbesserung mit Dreitagefrist | 1 |
| `construction_acceptance_defect_deficit` | `werkvertrag_kaufvertrag` | Verweigerter Kostenvorschuss | 1 |
| `construction_payment_security_deficit` | `bautraegervertrag` | Ausschluss der Sicherheit für Vorleistungen | 1 |
| `construction_payment_security_deficit` | `bautraegervertrag` | Grundschuld ohne Freigabeverpflichtung | 1 |
| `construction_payment_security_deficit` | `bautraegervertrag` | Ratenzahlung abweichend vom MaBV-Ratenplan | 1 |
| `construction_payment_security_deficit` | `bautraegervertrag` | Schlussrate ohne Nachweis der Lastenfreistellung | 1 |
| `construction_payment_security_deficit` | `bautraegervertrag` | Widerrufliche Auflassungsvormerkung | 1 |
| `construction_payment_security_deficit` | `werkvertrag_kaufvertrag` | Abschlagszahlung ohne Nachweis des Leistungsstands | 1 |
| `construction_payment_security_deficit` | `werkvertrag_kaufvertrag` | Vorauskasse ohne Sicherung | 1 |
| `construction_terms_deficit` | `bautraegervertrag` | Erschließungskosten zulasten des Erwerbers | 1 |
| `construction_terms_deficit` | `bautraegervertrag` | Haftungsfreistellung für ausführende Gewerke | 1 |
| `construction_terms_deficit` | `bautraegervertrag` | Pauschale Verzugsentschädigung als Obergrenze | 1 |
| `construction_terms_deficit` | `bautraegervertrag` | Rücktritt mit verzögerter Rückzahlung ohne Zinsen | 1 |
| `construction_terms_deficit` | `bautraegervertrag` | Verpflichtender Instandhaltungsvertrag | 1 |
| `construction_terms_deficit` | `bautraegervertrag` | Verweisung auf Ersatzwohnraum ohne Wahlrecht | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Aufrechnung nur bei titulierter Gegenforderung | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Ausschluss des Rückgriffs in der Lieferkette | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Eigentumsübergang an beigestellten Werkzeugen | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Einseitig verlängertes Zahlungsziel | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Rückwirkender Skontoverlust | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Rügefrist in ausgeschriebenen Tagen | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Verzicht auf die Kündigung nach § 648 BGB | 1 |
| `construction_terms_deficit` | `werkvertrag_kaufvertrag` | Vorauskasse ohne Sicherheitsleistung | 1 |
| `construction_variation_authority_deficit` | `bautraegervertrag` | Austauschvorbehalt für Bauteile | 1 |
| `construction_variation_authority_deficit` | `bautraegervertrag` | Bemusterung nach Wahl des Bauträgers | 1 |
| `construction_variation_authority_deficit` | `bautraegervertrag` | Sonderwünsche mit Aufwandspauschale | 1 |
| `consumer_ancillary_fee_deficit` | `b2c_agb` | Bearbeitungsgebühr für die Geltendmachung von Ansprüchen | 1 |
| `consumer_ancillary_fee_deficit` | `b2c_agb` | Inkassokosten | 1 |
| `consumer_ancillary_fee_deficit` | `b2c_agb` | Kostenpflichtige Auskunft | 1 |
| `consumer_ancillary_fee_deficit` | `b2c_agb` | Kostenpflichtige SMS-Nachrichten | 1 |
| `consumer_ancillary_fee_deficit` | `b2c_agb` | Mahnkosten | 1 |
| `consumer_ancillary_fee_deficit` | `b2c_agb` | Reaktivierungsgebühr | 1 |
| `consumer_ancillary_fee_deficit` | `b2c_agb` | Verbraucherschlichtung | 1 |
| `consumer_ancillary_fee_deficit` | `energieliefervertrag` | Entgelte für Sondervertriebsleistungen | 1 |
| `consumer_ancillary_fee_deficit` | `reisevertrag` | Bearbeitungsgebühr für jede Vertragsänderung | 1 |
| `consumer_ancillary_fee_deficit` | `reisevertrag` | Einbehalt von Kartenentgelten bei Erstattung | 1 |
| `consumer_ancillary_fee_deficit` | `telekommunikationsvertrag` | Entgeltpflichtige Störungshotline | 1 |
| `consumer_credit_cost_transparency` | `b2c_agb` | Monatliche Finanzierungsgebühr | 1 |
| `consumer_credit_cost_transparency` | `b2c_agb` | Vorfälligkeitsentschädigung | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Bearbeitungsentgelt wird bei der Auszahlung einbehalten | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Effektiver Jahreszins zu niedrig ausgewiesen | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Einwendungsdurchgriff aus dem verbundenen Geschäft ausgeschlossen | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Entgelt für Auskünfte und Saldenmitteilungen | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Fremdwährungsdarlehen ohne Aufklärung über das Kursrisiko | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Nachbesicherungspflicht ohne konkreten Anlass | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Restschuldversicherung als Auszahlungsvoraussetzung | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Sofortige Fälligkeit bei Wertverfall der Sicherheit | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Sofortige Fälligkeit des Restbetrages wegen einer Rate | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Sollzinsanpassung wird nicht mitgeteilt | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Sondertilgung ausgeschlossen | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Umschuldung mit neuen Kosten und Tilgungspause | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Unvollständige Pflichtangaben im Darlehensvertrag | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Vermittlungsprovision wird der Kreditsumme zugeschlagen | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Verzugsgebühr neben dem gesetzlichen Verzugszins | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Widerrufsbelehrung ohne Hinweis auf die Rechtsfolgen | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Widerrufsfrist nicht in Gang gesetzt | 1 |
| `consumer_credit_cost_transparency` | `darlehen_verbraucherkredit` | Widerrufsverzicht gegen Auszahlungsrabatt | 1 |
| `consumer_marketing_consent_deficit` | `b2c_agb` | Datenschutz-Einwilligung | 1 |
| `consumer_marketing_consent_deficit` | `b2c_agb` | Datenweitergabe mit Widerspruchsfrist | 1 |
| `consumer_marketing_consent_deficit` | `b2c_agb` | Einwilligungsfiktion für Werbedaten | 1 |
| `consumer_marketing_consent_deficit` | `b2c_agb` | Telefonwerbung durch Partnerunternehmen | 1 |
| `consumer_marketing_consent_deficit` | `b2c_agb` | Werbeeinwilligung im Vertrag | 1 |
| `consumer_marketing_consent_deficit` | `darlehen_verbraucherkredit` | Weitergabe von Bonitätsdaten an Auskunfteien | 1 |
| `consumer_marketing_consent_deficit` | `telekommunikationsvertrag` | An den Vertragsschluss gekoppelte Werbeeinwilligung | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Bearbeitungsgebühr bei Vertragsänderung | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Button-Lösung | 2 |
| `consumer_ordering_deficit` | `b2c_agb` | Dark Pattern im Bestellprozess | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Grundpreisangabe | 2 |
| `consumer_ordering_deficit` | `b2c_agb` | Inkassokostenabwälzung | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Intransparenter Berechnungsschlüssel (§ 307 Abs. 1 S. 2 BGB) | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Kündigungsbutton und Laufzeitbindung | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Lockvogelangebot | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Mahn- und Bearbeitungspauschale | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Neuberechnung der Jahresgebühr | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Neutrale Bestellschaltfläche | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Preisangaben im Bestellprozess | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Überraschende Zusatzgebühr (§ 305c BGB) | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Verstoß gegen die Button-Lösung (§ 312j BGB) | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Verwertung von Nutzerinhalten | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Werbeeinwilligung durch Bestellung | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Wiedereinstiegsgebühr | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Zahlentgelt für Kreditkarte | 1 |
| `consumer_ordering_deficit` | `b2c_agb` | Zuschlag für Kartenzahlung | 1 |
| `consumer_ordering_deficit` | `energieliefervertrag` | Grundpreis auch bei Leerstand | 1 |
| `consumer_post_term_lock_in_deficit` | `b2c_agb` | Gerätebindung nach Vertragsende | 1 |
| `consumer_post_term_lock_in_deficit` | `b2c_agb` | Kontolöschung bei Inaktivität | 1 |
| `consumer_post_term_lock_in_deficit` | `b2c_agb` | Sperrung bei Mehrfachnutzung | 1 |
| `consumer_post_term_lock_in_deficit` | `telekommunikationsvertrag` | Grundgebühr bei Nichtnutzung des Anschlusses | 1 |
| `consumer_post_term_lock_in_deficit` | `telekommunikationsvertrag` | Routerpflicht mit Entstörungsfolge | 1 |
| `consumer_price_renewal_asymmetry` | `b2c_agb` | Kopplung an Print-Abonnement | 1 |
| `consumer_price_renewal_asymmetry` | `b2c_agb` | Tarifwechsel nur zum Jahresende | 1 |
| `consumer_price_renewal_asymmetry` | `energieliefervertrag` | Abschlagsanpassung ohne Verbrauchsprognose | 1 |
| `consumer_price_renewal_asymmetry` | `energieliefervertrag` | Gaspreisanpassung ohne Sonderkündigungsrecht | 1 |
| `consumer_price_renewal_asymmetry` | `energieliefervertrag` | Preisgarantie nur für die Erstlaufzeit | 1 |
| `consumer_price_renewal_asymmetry` | `energieliefervertrag` | Wechselbindung über die gesetzliche Frist hinaus | 1 |
| `consumer_price_renewal_asymmetry` | `telekommunikationsvertrag` | Drosselung nach Verbrauch des Datenvolumens | 1 |
| `consumer_price_renewal_asymmetry` | `telekommunikationsvertrag` | Monatlicher Mindestumsatz ohne Anpassungsrecht | 1 |
| `consumer_stored_value_forfeiture_deficit` | `b2c_agb` | Gutscheinverfall | 2 |
| `consumer_stored_value_forfeiture_deficit` | `b2c_agb` | Punkteverfall ohne Hinweis | 1 |
| `consumer_stored_value_forfeiture_deficit` | `b2c_agb` | Verfall von Restguthaben | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Auslegung nach Verwenderverständnis (§ 310 Abs. 3 BGB) | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Garantieausschluss bei Fremdteilen | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Haftung des Abschlussvertreters auf Vorsatz beschränkt | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Kopplung von Beratung und Zusatzabnahme | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Kostenüberwälzung auf den Abschlussvertreter (§ 309 Nr. 11 BGB) | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Kritikverbot | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | SEPA-Vorabbuchung | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Versand erst nach vollständiger Zahlung | 1 |
| `consumer_terms_transparency_deficit` | `b2c_agb` | Vertragsschluss erst bei Auslieferung | 1 |
| `consumer_terms_transparency_deficit` | `energieliefervertrag` | Abrechnungsfrist mit Nachforderungsvorbehalt | 1 |
| `consumer_terms_transparency_deficit` | `telekommunikationsvertrag` | Entgelt für die Rufnummernmitnahme | 1 |
| `consumer_withdrawal_scope_deficit` | `b2c_agb` | Ausschluss bei Standardanfertigung | 1 |
| `consumer_withdrawal_scope_deficit` | `b2c_agb` | Kopplung von Kredit und Versicherung | 1 |
| `consumer_withdrawal_scope_deficit` | `b2c_agb` | Rücksendekosten bei Sperrgut | 1 |
| `consumer_withdrawal_scope_deficit` | `leasingvertrag` | Verbraucherleasing ohne Widerrufsrecht | 1 |
| `contract_transfer_without_consent` | `darlehen_verbraucherkredit` | Übertragung des Darlehens auf ein anderes Kreditinstitut | 1 |
| `contract_transfer_without_consent` | `lizenz_saas_nda` | Vorabzustimmung zur Auswechslung des Vertragspartners | 1 |
| `corporate_governance_deficit` | `gesellschaftsvertrag` | Ausgleichsquittung und Abgeltung aller Ansprüche | 1 |
| `corporate_governance_deficit` | `gesellschaftsvertrag` | Portalform für Gesellschaftererklärungen | 1 |
| `corporate_governance_deficit` | `gesellschaftsvertrag` | Rückwirkender Vertragsbeginn und Kostentragung | 1 |
| `corporate_governance_deficit` | `gesellschaftsvertrag` | Vorabvergütung des geschäftsführenden Gesellschafters | 1 |
| `corporate_governance_deficit` | `gesellschaftsvertrag` | Widerruf der Bestellung und automatisches Vertragsende | 1 |
| `corporate_shareholder_burden_deficit` | `gesellschaftsvertrag` | Abwälzung von Steuernachforderungen auf die Gesellschafter | 1 |
| `corporate_shareholder_burden_deficit` | `gesellschaftsvertrag` | Rückforderung bereits ausgezahlter Tantiemen | 1 |
| `corporate_shareholder_burden_deficit` | `gesellschaftsvertrag` | Unbegrenzte Nachschusspflicht | 1 |
| `corporate_shareholder_burden_deficit` | `gesellschaftsvertrag` | Unterwerfung unter künftige Satzungsänderungen | 1 |
| `corporate_shareholder_exit_deficit` | `gesellschaftsvertrag` | Abfindung zum hälftigen Buchwert | 1 |
| `corporate_shareholder_exit_deficit` | `gesellschaftsvertrag` | Auszahlung nur gegen Verzichtserklärung | 1 |
| `corporate_shareholder_exit_deficit` | `gesellschaftsvertrag` | Buchwertabfindung | 1 |
| `corporate_shareholder_exit_deficit` | `gesellschaftsvertrag` | Einseitige Call-Option der Gesellschaft | 1 |
| `corporate_shareholder_exit_deficit` | `gesellschaftsvertrag` | Ordentliches Kündigungsrecht nur für die Gesellschaft | 1 |
| `corporate_shareholder_exit_deficit` | `gesellschaftsvertrag` | Zwangseinziehung ohne Zustimmung des Betroffenen | 1 |
| `corporate_shareholder_governance_deficit` | `gesellschaftsvertrag` | Alleinentscheidung und Nachschusspflicht | 1 |
| `corporate_shareholder_governance_deficit` | `gesellschaftsvertrag` | Änderung von Gesellschafterrechten durch Mehrheitsbeschluss | 1 |
| `corporate_shareholder_governance_deficit` | `gesellschaftsvertrag` | Beiratsbenennung und bindende Beiratsbeschlüsse | 1 |
| `corporate_shareholder_governance_deficit` | `gesellschaftsvertrag` | Beschränkte Informations- und Einsichtsrechte | 1 |
| `corporate_shareholder_governance_deficit` | `gesellschaftsvertrag` | Deadlock-Auflösung durch den Beirat | 1 |
| `corporate_shareholder_governance_deficit` | `gesellschaftsvertrag` | Stimmbindung durch Weisung des Geschäftsführers | 1 |
| `corporate_shareholder_governance_deficit` | `gesellschaftsvertrag` | Unbedingte Stimmrechtsbindung | 1 |
| `corporate_shareholder_governance_deficit` | `insolvenzplan_starug` | Planabstimmung ohne Gruppenbildung | 1 |
| `corporate_shareholder_governance_deficit` | `insolvenzplan_starug` | Vertragsanpassung durch Mehrheitsentscheidung | 1 |
| `credit_deterioration_short_notice` | `darlehen_verbraucherkredit` | Kündigung wegen ungünstiger Vermögensverhältnisse | 1 |
| `data_grant` | `arbeitsvertrag` | Übertragung aller urheberrechtlichen Rechte | 1 |
| `data_grant` | `arbeitsvertrag` | Uneingeschränkte Nutzungsrechte an Arbeitsergebnissen | 1 |
| `data_grant` | `b2b_agb` | Kommerzielle Verwertung von Telemetriedaten | 1 |
| `data_grant` | `b2b_agb` | Modelltraining mit Kundendaten | 1 |
| `data_grant` | `b2b_agb` | Unbeschränkte Nutzungsrechtseinräumung | 1 |
| `data_grant` | `b2c_agb` | Bildrechte an Aktionsteilnahmen | 1 |
| `data_grant` | `b2c_agb` | Nutzungsrechte an Uploads | 2 |
| `data_grant` | `b2c_agb` | Vermarktung von Profildaten | 1 |
| `data_grant` | `dach_varianten` | Einwilligungsfiktion und Datenabschöpfung | 1 |
| `data_grant` | `dach_varianten` | Unbeschränkte Nutzungsrechte an Arbeitsergebnissen | 1 |
| `data_grant` | `en_law_msa_sow_dpa` | Abtretung von Feedback und Verbesserungsvorschlägen | 1 |
| `data_grant` | `en_law_msa_sow_dpa` | Auswertung von Nutzungs- und Telemetriedaten | 1 |
| `data_grant` | `en_law_msa_sow_dpa` | KI-Training auf Kundendaten und abgeleiteten Merkmalen | 1 |
| `data_grant` | `franchisevertrag` | Umfassende Nutzung der Betriebsdaten des Franchisenehmers | 1 |
| `data_grant` | `gesellschaftsvertrag` | Uneingeschränktes Nutzungsrecht an eingebrachten Unterlagen | 1 |
| `data_grant` | `lizenz_saas_nda` | Enteignung von Arbeitsergebnissen | 1 |
| `data_grant` | `lizenz_saas_nda` | KI-Training auf Kundendaten und Modellgewichten | 1 |
| `data_grant` | `lizenz_saas_nda` | Kommerzielle Verwertung von Telemetriedaten | 1 |
| `data_grant` | `lizenz_saas_nda` | Nutzungsrechtsvorbehalt über die Geschäftsbeziehung | 1 |
| `data_grant` | `lizenz_saas_nda` | Unbeschraenktes Nutzungsrecht an Kundendaten | 1 |
| `data_grant` | `werkvertrag_kaufvertrag` | Umfassende Rechteeinräumung an Fertigungsunterlagen | 1 |
| `data_lockin` | `b2b_agb` | Kein Anspruch auf Standardformat | 1 |
| `data_lockin` | `b2b_agb` | Kostenpflichtige Datenherausgabe | 1 |
| `data_lockin` | `b2c_agb` | Datenexport | 1 |
| `data_lockin` | `b2c_agb` | Datenexport nur gegen Gebühr | 1 |
| `data_lockin` | `b2c_agb` | Datenlöschung ohne Exportfenster | 1 |
| `data_lockin` | `dach_varianten` | Kostenpflichtige Datenherausgabe im Altformat | 1 |
| `data_lockin` | `en_law_msa_sow_dpa` | Kostenpflichtige Löschung aus Sicherungskopien | 1 |
| `data_lockin` | `en_law_msa_sow_dpa` | Kostenpflichtiger Datenexport bei Vertragsende | 1 |
| `data_lockin` | `en_law_msa_sow_dpa` | Löschung erst nach Rechnungsausgleich | 1 |
| `data_lockin` | `lizenz_saas_nda` | Kostenpflichtige Datenherausgabe | 1 |
| `data_lockin` | `lizenz_saas_nda` | Proprietäres Exportformat gegen Entgelt | 1 |
| `data_lockin` | `werkvertrag_kaufvertrag` | Kostenpflichtige Datenherausgabe | 1 |
| `data_processing_deficit` | `b2c_agb` | Automatisierte Bonitätsentscheidung | 1 |
| `data_processing_deficit` | `b2c_agb` | Automatisierte Entscheidung | 1 |
| `data_processing_deficit` | `b2c_agb` | Drittlandübermittlung ohne Garantien | 1 |
| `data_processing_deficit` | `b2c_agb` | Kontolöschung | 1 |
| `data_processing_deficit` | `b2c_agb` | Newsletter nur mit Gesamtbeendigung | 1 |
| `data_processing_deficit` | `b2c_agb` | Werbenachrichten | 1 |
| `data_processing_deficit` | `en_law_msa_sow_dpa` | Audit des Auftragsverarbeiters auf Kundenkosten | 1 |
| `data_processing_deficit` | `en_law_msa_sow_dpa` | Drittlandtransfer ohne Schutzgarantien | 1 |
| `data_processing_deficit` | `en_law_msa_sow_dpa` | Eigennutzung personenbezogener Daten durch den Service Provider | 1 |
| `data_processing_deficit` | `en_law_msa_sow_dpa` | Meldung von Datenschutzverstößen ohne Betroffenenangaben | 1 |
| `data_processing_deficit` | `en_law_msa_sow_dpa` | Subunternehmer ohne Widerspruchsrecht | 1 |
| `data_processing_deficit` | `lizenz_saas_nda` | Weltweite Verarbeitung ohne Transfergarantien | 1 |
| `deemed_acceptance` | `arbeitsvertrag` | Abnahmefiktion für Zielvereinbarungen | 1 |
| `deemed_acceptance` | `arbeitsvertrag` | Genehmigungsfiktion für Überstundenabrechnung | 1 |
| `deemed_acceptance` | `aufhebungs_abfindung` | Genehmigungsfiktion für die Abrechnung | 2 |
| `deemed_acceptance` | `b2b_agb` | Abnahmefiktion durch Fristablauf | 1 |
| `deemed_acceptance` | `b2b_agb` | Kurze Anzeigefrist mit Ausschluss | 1 |
| `deemed_acceptance` | `b2b_agb` | Rügefrist von 48 Stunden | 1 |
| `deemed_acceptance` | `b2c_agb` | Abnahmefiktion | 1 |
| `deemed_acceptance` | `b2c_agb` | Verfall von Ansprüchen bei verspäteter Anzeige | 1 |
| `deemed_acceptance` | `dach_varianten` | Reklamationsfrist mit Genehmigungsfiktion | 1 |
| `deemed_acceptance` | `en_law_msa_sow_dpa` | Change-Order-Fiktion durch Schweigen | 1 |
| `deemed_acceptance` | `en_law_msa_sow_dpa` | Fiktion der Abnahme von Leistungen | 1 |
| `deemed_acceptance` | `lizenz_saas_nda` | Abnahmefiktion durch Produktiveinsatz | 1 |
| `deemed_acceptance` | `lizenz_saas_nda` | Abnahmefiktion nach zehn Tagen | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | § 308 Nr. 8 BGB — Rügefrist mit Genehmigungsfiktion | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Abnahmefiktion durch Fristablauf | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Abnahmefiktion durch Fristablauf ohne Belehrung | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Abnahmefiktion ohne Belehrung (§ 640 Abs. 2 S. 2 BGB) | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Genehmigungsfiktion für das Abnahmeprotokoll | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Genehmigungsfiktion für Folgemängel (§ 308 Nr. 8 BGB) | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Kurzrügefrist mit Genehmigungsfiktion | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Rügefrist mit Genehmigungsfiktion (§ 308 Nr. 8 BGB) | 1 |
| `deemed_acceptance` | `werkvertrag_kaufvertrag` | Zeichnungsfreigabe als Abnahme | 1 |
| `default_interest` | `arbeitsvertrag` | Ausschluss von Verzugszinsen | 1 |
| `default_interest` | `aufhebungs_abfindung` | Überhöhte Verzugszinsen auf die Abfindung | 1 |
| `default_interest` | `b2b_agb` | Monatliche Verzugszinsen | 1 |
| `default_interest` | `b2b_agb` | Überhöhte Verzugszinsen (§ 288 BGB) | 1 |
| `default_interest` | `b2b_agb` | Verzugszinsen plus monatliche Bearbeitungspauschale | 1 |
| `default_interest` | `b2b_agb` | Verzugszinsen von zwölf Prozentpunkten | 1 |
| `default_interest` | `b2c_agb` | Monatliche Verzugszinsen (§ 288 BGB) | 1 |
| `default_interest` | `b2c_agb` | Verzugszinsen | 1 |
| `default_interest` | `b2c_agb` | Verzugszinsen gegen Verbraucher | 1 |
| `default_interest` | `dach_varianten` | Überhöhte Verzugszinsen nach ABGB (§ 1333 ABGB) | 1 |
| `default_interest` | `darlehen_verbraucherkredit` | Sittenwidrig überhöhte Kreditkosten | 1 |
| `default_interest` | `en_law_msa_sow_dpa` | Monatliche Verzugszinsen und Mahnpauschale | 1 |
| `default_interest` | `energieliefervertrag` | Verzugszinsen und Mahnpauschale bei Abschlägen | 1 |
| `default_interest` | `mietvertrag` | Überhöhte Verzugszinsen auf Mietrückstände | 1 |
| `default_interest` | `werkvertrag_kaufvertrag` | Überhöhte Verzugszinsen mit Mahnpauschale | 1 |
| `delivery_risk_allocation_deficit` | `werkvertrag_kaufvertrag` | Eingestellte Ersatzteilversorgung | 1 |
| `delivery_risk_allocation_deficit` | `werkvertrag_kaufvertrag` | Mengenvorbehalt zugunsten des Lieferanten | 1 |
| `delivery_risk_allocation_deficit` | `werkvertrag_kaufvertrag` | Produktabkündigung ohne Ankündigung | 1 |
| `delivery_risk_allocation_deficit` | `werkvertrag_kaufvertrag` | Teillieferungsvorbehalt mit Teilfälligkeit | 1 |
| `delivery_risk_allocation_deficit` | `werkvertrag_kaufvertrag` | Unverbindliche Liefertermine | 1 |
| `delivery_risk_allocation_deficit` | `werkvertrag_kaufvertrag` | Vorverlegter Gefahrübergang | 2 |
| `distribution_restriction_deficit` | `b2b_agb` | Gebietsschutz und Ausschließlichkeitsbindung | 1 |
| `distribution_restriction_deficit` | `b2b_agb` | Gebietsschutz und Vertriebsverbot | 1 |
| `distribution_restriction_deficit` | `franchisevertrag` | Festsetzung der Verkaufspreise durch die Franchisegeberin | 1 |
| `distribution_restriction_deficit` | `franchisevertrag` | Warenbezugsbindung ohne Marktvorbehalt | 1 |
| `distribution_restriction_deficit` | `kommission` | Konkurrenzgeschäfte ohne Offenlegung | 1 |
| `dynamic_url_referral` | `arbeitsvertrag` | Dynamischer Verweis auf Online-Richtlinien | 1 |
| `dynamic_url_referral` | `aufhebungs_abfindung` | Dynamischer Verweis auf Richtlinien | 1 |
| `dynamic_url_referral` | `b2b_agb` | Verweis auf dynamische Online-Bedingungen | 1 |
| `dynamic_url_referral` | `b2c_agb` | Dynamischer AGB-Verweis | 1 |
| `dynamic_url_referral` | `b2c_agb` | Einbeziehung der Bedingungen nur ueber Rahmenvereinbarung | 1 |
| `dynamic_url_referral` | `en_law_msa_sow_dpa` | Verweis auf online abrufbare Zusatzbedingungen | 1 |
| `dynamic_url_referral` | `energieliefervertrag` | Grundversorgungspreise ohne Auspreisung | 1 |
| `dynamic_url_referral` | `mietvertrag` | Dynamischer Verweis auf die aktuellen AGB des Vermieters | 1 |
| `dynamic_url_referral` | `versicherungsvertrag` | Verweis auf nicht ausgehändigte Bedingungen | 1 |
| `dynamic_url_referral` | `werkvertrag_kaufvertrag` | Dynamischer Verweis auf Online-Einkaufsbedingungen | 1 |
| `early_termination_charge` | `en_law_msa_sow_dpa` | Change-of-Control-Kündigungsrecht mit Ausstiegsgebühr | 1 |
| `employment_fixed_term_deficit` | `arbeitsvertrag` | Auflösende Bedingung durch Drittgeschäft | 1 |
| `employment_fixed_term_deficit` | `arbeitsvertrag` | Ausschluss von Entfristungsansprüchen | 1 |
| `employment_fixed_term_deficit` | `arbeitsvertrag` | Befristungskette ohne Sachgrund | 1 |
| `employment_fixed_term_deficit` | `arbeitsvertrag` | Einseitige Verschiebung des Befristungsendes | 1 |
| `employment_fixed_term_deficit` | `arbeitsvertrag` | Kettenbefristung ohne Sachgrund | 2 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Abfindung in Raten ohne Verzinsung | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Abfindung nur gegen Ausgleichsquittung | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Abfindungsverfall bei öffentlicher Äußerung | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Anrechnung anderweitigen Verdienstes | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Anrechnung von Sozialleistungen | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Ausgleichsquittung als Auszahlungsbedingung | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Klageverzichts-Kopplung | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Meldepflicht mit Abfindungskürzung | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Rückzahlung der Abfindung bei Klageerhebung | 1 |
| `employment_severance_settlement_deficit` | `aufhebungs_abfindung` | Unbeschränktes Aufrechnungsrecht des Arbeitgebers | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Abfindung statt betrieblicher Altersversorgung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Abgeltung aller Mehrstunden mit dem Grundgehalt | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Anrechnung der Zulage auf Tariferhöhungen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Anrechnung von Sachleistungen auf den Mindestlohn | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Anteilige Weiterbildungskosten ohne Obergrenze | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Arbeit auf Abruf ohne Mindestzeit | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Ausschluss außertariflicher Angestellter von Tarifsteigerungen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Ausschluss der Betriebsratsbeteiligung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Ausschluss der Nachwirkung von Betriebsvereinbarungen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Ausschluss künftiger Sonderzahlungen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Beschränkte Einsicht in die Personalakte | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Betriebsübergang ohne Widerspruchsrecht | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Einseitig bestimmte Tarifbindung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Einseitiger Aufhebungsvorbehalt | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Elternzeit nur mit Zustimmung des Arbeitgebers | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Entgeltfortzahlung erst ab dem vierten Krankheitstag | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Entgeltumwandlung ohne Zustimmung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Freiwilligkeitsvorbehalt für Sonderzahlungen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Jederzeit widerrufliche Leistungszulage | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Keine Entgeltfortzahlung in den ersten vier Tagen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Keine Urlaubsabgeltung beim Ausscheiden | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Nebentätigkeitsvorbehalt ohne Begründung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Nichtanrechnung von Ausbildungszeiten | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Nur einfaches Zeugnis mit Ermessensinhalt | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Pauschale Abgeltung aller Überstunden | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Pauschale Abgeltung von Rufbereitschaft | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Pauschale Überstundenabgeltung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Probezeit mit einseitiger Beendigungsmacht | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Rahmenarbeitszeit von 35 bis 48 Stunden | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Rückforderung der Gratifikation | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Rückforderung gewährter Gratifikationen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Rückzahlung von Aufstockungsbeträgen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Rückzahlung von Fortbildungskosten | 2 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Sachgrundlose Befristung von 36 Monaten | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Schweigen als Annahme geänderter Bedingungen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Uneingeschränkter Widerrufsvorbehalt für Zulagen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Urlaubsverfall ohne Hinweis des Arbeitgebers | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Urlaubsverfall ohne Mitwirkung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Urlaubsverfall ohne Mitwirkung des Arbeitgebers | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Verfall des Arbeitszeitkontos zum Jahresende | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Verrechnung von Karenztagen mit Urlaub | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Verrechnung von Vorschüssen ohne Vereinbarung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Verschobener Beginn der Entgeltfortzahlung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Versetzung auf geringerwertige Tätigkeit | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Verzicht auf den Nachweis der Vertragsbedingungen | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Verzicht auf qualifiziertes Zeugnis | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Verzicht auf Zeugnis und Berichtigung | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Videoüberwachung zur Leistungskontrolle | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Volle Arbeitnehmerhaftung bei leichter Fahrlässigkeit (§ 619a BGB) | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Vollständige Rückzahlung von Weiterbildungskosten | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Wiederholte Verlängerung ohne Sachgrund | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Zeitlich unbegrenzte Nutzung von Name und Lichtbild | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Zustimmungsvorbehalt für Nebentätigkeiten | 1 |
| `employment_unwaivable_right` | `arbeitsvertrag` | Zweckbefristung ohne Belehrung | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Ausschluss der Anzeige nach § 17 KSchG | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Ausschluss der Betriebsratsbeteiligung | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Pauschale Abgeltung der Beiratsvergütung | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Rückforderung von Gratifikationen | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Rückzahlung von Fortbildungskosten | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Übertragung des Aufhebungsvertrags auf den Betriebserwerber | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Verkürzte Klagefrist mit Verzichtsfiktion | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Vorgegebene Zeugnisformulierung | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Weite Erledigungsklausel | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Widerspruchsverzicht beim Betriebsübergang | 1 |
| `employment_unwaivable_right` | `aufhebungs_abfindung` | Zeugnisverzicht | 1 |
| `employment_variable_pay_clawback_deficit` | `arbeitsvertrag` | Freiwilligkeitsvorbehalt bei Sonderzahlungen | 1 |
| `employment_variable_pay_clawback_deficit` | `arbeitsvertrag` | Rückforderung des Weihnachtsgeldes | 1 |
| `employment_variable_pay_clawback_deficit` | `arbeitsvertrag` | Rückwirkender Wegfall der Provision bei Storno | 1 |
| `employment_variable_pay_clawback_deficit` | `arbeitsvertrag` | Weihnachtsgeld unter Rückzahlungsvorbehalt | 1 |
| `employment_variable_pay_clawback_deficit` | `arbeitsvertrag` | Zielbonus mit einseitig festgesetzten Zielen | 1 |
| `employment_variable_pay_clawback_deficit` | `aufhebungs_abfindung` | Rückforderung bereits ausgezahlter Boni | 1 |
| `employment_working_time_flexibility_deficit` | `arbeitsvertrag` | Abruf am Vorabend ohne Ankündigungsfrist | 1 |
| `employment_working_time_flexibility_deficit` | `arbeitsvertrag` | Arbeit auf Abruf mit fünf Wochenstunden | 1 |
| `employment_working_time_flexibility_deficit` | `arbeitsvertrag` | Einseitige Verkürzung der Wochenarbeitszeit | 1 |
| `employment_working_time_flexibility_deficit` | `arbeitsvertrag` | Rückkehr in Vollzeit nur mit Zustimmung | 1 |
| `employment_working_time_flexibility_deficit` | `arbeitsvertrag` | Überstundenpauschale bis 25 Stunden | 1 |
| `employment_working_time_flexibility_deficit` | `arbeitsvertrag` | Vertrauensarbeitszeit ohne Zeiterfassung | 1 |
| `energy_supply_terms_deficit` | `energieliefervertrag` | Automatische Tarifumschlüsselung in die Grundversorgung | 1 |
| `energy_supply_terms_deficit` | `energieliefervertrag` | Bonus unter Verzicht auf Sonderkündigung | 1 |
| `energy_supply_terms_deficit` | `energieliefervertrag` | Messstellenbetrieb als frei kalkulierte Fremdleistung | 1 |
| `energy_supply_terms_deficit` | `energieliefervertrag` | Versorgungsunterbrechung ohne Nachholrecht | 1 |
| `energy_supply_terms_deficit` | `energieliefervertrag` | Wirksamkeit erst mit Netzanmeldung | 1 |
| `entire_agreement` | `arbeitsvertrag` | Vollständigkeitsklausel mit Zusagenverlust | 1 |
| `entire_agreement` | `aufhebungs_abfindung` | Vollständigkeitsklausel | 1 |
| `entire_agreement` | `b2b_agb` | Ausschluss mündlicher Nebenabreden | 1 |
| `entire_agreement` | `b2b_agb` | Ausschluss mündlicher Nebenabreden (§ 305b BGB) | 1 |
| `entire_agreement` | `b2b_agb` | Vollständigkeitsklausel mit Ausschluss mündlicher Zusagen | 1 |
| `entire_agreement` | `b2c_agb` | Vollständigkeitsklausel | 1 |
| `entire_agreement` | `en_law_msa_sow_dpa` | Entire-Agreement-Klausel (englischsprachig) | 1 |
| `entire_agreement` | `en_law_msa_sow_dpa` | Vollständigkeitsklausel (zweisprachig) | 1 |
| `entire_agreement` | `gesellschaftsvertrag` | Vollständigkeitsklausel mit Aufhebung früherer Absprachen | 1 |
| `entire_agreement` | `lizenz_saas_nda` | Vernichtung vorvertraglicher Zusagen (§ 305b BGB) | 1 |
| `entire_agreement` | `mietvertrag` | Vollständigkeitsklausel | 1 |
| `entire_agreement` | `werkvertrag_kaufvertrag` | Technische Angaben bleiben unverbindlich | 1 |
| `excessive_payment_term` | `mietvertrag` | Verzögerte Auszahlung von Betriebskostenguthaben | 1 |
| `excessive_payment_term` | `werkvertrag_kaufvertrag` | Einseitig verlängerter Zahlungsaufschub | 1 |
| `excessive_survival` | `arbeitsvertrag` | Zeitlich unbegrenzte Stillschweigepflicht des Arbeitnehmers | 1 |
| `excessive_survival` | `arbeitsvertrag` | Zeitlich unbeschränkte Verschwiegenheitspflicht | 1 |
| `excessive_survival` | `aufhebungs_abfindung` | Unbefristete nachvertragliche Verschwiegenheitspflicht | 1 |
| `excessive_survival` | `b2b_agb` | Unbefristete Nachwirkung von Pflichten | 1 |
| `excessive_survival` | `b2c_agb` | Nachwirkende Pflichten | 1 |
| `excessive_survival` | `en_law_msa_sow_dpa` | Unbefristete nachvertragliche Vertraulichkeit | 1 |
| `excessive_survival` | `en_law_msa_sow_dpa` | Unbefristete Nachwirkung im englischen Vertrag | 1 |
| `excessive_survival` | `gesellschaftsvertrag` | Zeitlich unbeschränkte nachvertragliche Pflichten | 1 |
| `excessive_survival` | `handelsvertretervertrag` | Nachvertragliche Pflichten ohne zeitliche Begrenzung | 1 |
| `excessive_survival` | `lizenz_saas_nda` | Unbefristete nachvertragliche Pflichten | 1 |
| `excessive_survival` | `lizenz_saas_nda` | Unbefristete Nachwirkung von Vertragspflichten | 1 |
| `excessive_survival` | `mietvertrag` | Zeitlich unbegrenzte Nachwirkung von Pflichten | 1 |
| `excessive_survival` | `werkvertrag_kaufvertrag` | Unbefristete Nachwirkung von Pflichten | 1 |
| `extended_retention_of_title` | `b2b_agb` | Kontokorrent-Eigentumsvorbehalt | 1 |
| `extended_retention_of_title` | `dach_varianten` | Kontokorrent-Eigentumsvorbehalt | 1 |
| `extended_retention_of_title` | `werkvertrag_kaufvertrag` | Erweiterter Vorbehalt und Vorausabtretung | 1 |
| `extended_retention_of_title` | `werkvertrag_kaufvertrag` | Kontokorrent-Eigentumsvorbehalt | 1 |
| `feedback_ip_grab` | `arbeitsvertrag` | Unentgeltliche Aneignung von Verbesserungsvorschlägen | 1 |
| `feedback_ip_grab` | `b2b_agb` | Unentgeltliche Abtretung von Kundenideen | 1 |
| `feedback_ip_grab` | `b2c_agb` | Verwertung von Kundenideen | 1 |
| `feedback_ip_grab` | `gesellschaftsvertrag` | Übertragung von Ideen und Verbesserungsvorschlägen | 1 |
| `feedback_ip_grab` | `lizenz_saas_nda` | Enteignung von Kundenfeedback | 1 |
| `feedback_ip_grab` | `werkvertrag_kaufvertrag` | Unentgeltliche Übernahme von Kundenideen | 1 |
| `fictitious_receipt` | `arbeitsvertrag` | Zugangsfiktion für Arbeitgebererklärungen | 1 |
| `fictitious_receipt` | `aufhebungs_abfindung` | Zugangsfiktion für Mitteilungen | 1 |
| `fictitious_receipt` | `b2b_agb` | Genehmigungsfiktion für Leistungsnachweise | 1 |
| `fictitious_receipt` | `b2b_agb` | Zugangsfiktion durch Speicherung im Kundenportal (§ 308 Nr. 6 BGB) | 1 |
| `fictitious_receipt` | `b2b_agb` | Zugangsfiktion für Rechnungen | 1 |
| `fictitious_receipt` | `b2b_agb` | Zugangsfiktion für Rechnungen und Erklärungen | 1 |
| `fictitious_receipt` | `b2c_agb` | Zugangsfiktion | 1 |
| `fictitious_receipt` | `b2c_agb` | Zugangsfiktion für Mitteilungen des Anbieters | 1 |
| `fictitious_receipt` | `dach_varianten` | Zugangsfiktion über das Kundenportal | 1 |
| `fictitious_receipt` | `lizenz_saas_nda` | Genehmigungsfiktion für Leistungsnachweise | 1 |
| `fictitious_receipt` | `lizenz_saas_nda` | Zugangsfiktion für Rechnungen | 1 |
| `fictitious_receipt` | `mietvertrag` | Zugangsfiktion drei Tage nach Absendung | 1 |
| `fictitious_receipt` | `mietvertrag` | Zugangsfiktion für Erklärungen | 1 |
| `fictitious_receipt` | `werkvertrag_kaufvertrag` | Zugangsfiktion für Erklärungen des Lieferanten | 1 |
| `force_majeure_asymmetry` | `b2b_agb` | Einseitige Force-Majeure-Klausel | 1 |
| `force_majeure_asymmetry` | `lizenz_saas_nda` | Einseitige Force-Majeure-Klausel | 1 |
| `force_majeure_asymmetry` | `mietvertrag` | Einseitige Klausel über höhere Gewalt | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Einseitige Bestimmung des Nutzungsumfangs am System | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Fristlose Beendigung bei einmaliger Beanstandung | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Kein Gebietsschutz trotz Aufbauleistung | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Pflicht zur Erneuerung der Ladeneinrichtung | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Rückgabe aller Systemunterlagen auf Kosten des Franchisenehmers | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Sortimentsbindung ohne Nachfragevorbehalt | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Umfassendes Kontroll- und Auskunftsrecht | 1 |
| `franchise_system_dependency` | `franchisevertrag` | Werbekostenzuschuss ohne Rechenschaft | 1 |
| `green_claim_substantiation_deficit` | `b2b_agb` | Nachhaltigkeitszusage ohne Nachweis | 1 |
| `green_claim_substantiation_deficit` | `b2b_agb` | Umweltbezogene Angaben ohne Nachweis | 1 |
| `holdover_compensation` | `bautraegervertrag` | Nutzungsentschädigung ohne Minderung | 1 |
| `holdover_compensation` | `mietvertrag` | Nutzungsentschädigung mit Vorbehalt höheren Schadens | 1 |
| `holdover_compensation` | `mietvertrag` | Voller Mietzins bis zur Schlüsselrückgabe | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Abtretung von Anfechtungsansprüchen an einen Dritten | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Besserungsschein ohne Nachweis | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Forderungsverzicht mit Steuerklausel | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Fristlose Kreditkündigung ohne Heilungsfrist | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Globalzession künftiger Forderungen | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Nachzahlungspflicht bei Planbestätigung | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Rangrücktritt ohne Besserungsschein | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Schiedsklausel für Streitigkeiten über den Restrukturierungsplan | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Sicherheitenfreigabe nach Ermessen des Schuldners | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Verwertung der Sicherheit nach Wahl des Gläubigers | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Verzicht auf Anfechtung wegen Vorsatzanfechtung | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Verzicht auf Aussonderung und Absonderung | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Verzicht auf Planunterlagen und Einsicht | 1 |
| `insolvency_plan_deficit` | `insolvenzplan_starug` | Zahlungsverbot ohne Gutachtenmaßstab | 1 |
| `insolvency_termination` | `arbeitsvertrag` | Insolvenzabhängige Lösungsklausel | 1 |
| `insolvency_termination` | `b2b_agb` | Insolvenzabhängige Lösungsklausel | 1 |
| `insolvency_termination` | `dach_varianten` | Auflösung bei Konkurseröffnung | 1 |
| `insolvency_termination` | `gesellschaftsvertrag` | Automatisches Ende bei Insolvenzantrag eines Gesellschafters | 1 |
| `insolvency_termination` | `insolvenzplan_starug` | Automatisches Vertragsende bei Insolvenzantrag | 1 |
| `insolvency_termination` | `lizenz_saas_nda` | Insolvenzabhängige Lösungsklausel | 1 |
| `insolvency_termination` | `mietvertrag` | Lösungsrecht bei Insolvenzantrag des Mieters | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Anspruchsverlust bei verspäteter Schadenmeldung | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Ausschluss der Vertragsübertragung | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Einseitige Regelung zur Doppelversicherung | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Kostenfolge der Schadenminderung beim Versicherungsnehmer | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Leistungsfreiheit bei jeder Obliegenheitsverletzung | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Restschuldversicherung mit Verweis auf andere Sicherheiten | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Rückkaufswert mit pauschalem Stornoabzug | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Rücktritt wegen unrichtiger vorvertraglicher Anzeige | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Rückwirkender Schutzverlust bei Gefahrerhöhung | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Verbindliches Gutachterverfahren auf Kosten des Versicherungsnehmers | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Versicherungsschutz erst nach Beitragszahlung | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Vertrauen auf Auskünfte des Versicherers ausgeschlossen | 1 |
| `insurance_coverage_forfeiture` | `versicherungsvertrag` | Wartezeit und Rückwirkungsausschluss | 1 |
| `international_data_processing` | `pflege_behandlungsvertrag` | Übermittlung von Behandlungsdaten in Drittländer | 1 |
| `jurisdiction` | `anteilskauf_spa` | Rechtswahl Delaware mit Verzicht auf Sitzstatutsschutz | 1 |
| `jurisdiction` | `arbeitsvertrag` | Ausschließlicher Gerichtsstand am Arbeitgebersitz | 1 |
| `jurisdiction` | `arbeitsvertrag` | Flucht in Schweizer Recht und Gerichtsstand | 1 |
| `jurisdiction` | `aufhebungs_abfindung` | Ausschließlicher Gerichtsstand am Arbeitgebersitz | 1 |
| `jurisdiction` | `b2b_agb` | Ausländischer Gerichtsstand mit Wahlrecht des Anbieters | 1 |
| `jurisdiction` | `b2b_agb` | Ausschließlicher Gerichtsstand am Anbietersitz | 1 |
| `jurisdiction` | `b2b_agb` | Rechtswahl eines ausländischen Rechts | 1 |
| `jurisdiction` | `b2c_agb` | Gerichtsstand | 1 |
| `jurisdiction` | `b2c_agb` | Gerichtsstand am Anbietersitz | 1 |
| `jurisdiction` | `b2c_agb` | Rechtswahl | 1 |
| `jurisdiction` | `dach_varianten` | Ausschließlicher Gerichtsstand am Sitz des Auftragnehmers | 1 |
| `jurisdiction` | `dach_varianten` | Ausschließlicher Gerichtsstand Zürich | 1 |
| `jurisdiction` | `dach_varianten` | Erfüllungsort und Ausschluss des UN-Kaufrechts | 1 |
| `jurisdiction` | `en_law_msa_sow_dpa` | Ausschließlicher Gerichtsstand England (englischsprachig) | 1 |
| `jurisdiction` | `en_law_msa_sow_dpa` | Rechtswahl Delaware (englischsprachig) | 1 |
| `jurisdiction` | `en_law_msa_sow_dpa` | Rechtswahl und Gerichtsstand New York (englischsprachig) | 1 |
| `jurisdiction` | `gesellschaftsvertrag` | Ausschließlicher Gerichtsstand am Sitz der Gesellschaft | 1 |
| `jurisdiction` | `gesellschaftsvertrag` | Ausschließlicher Gerichtsstand in der Schweiz | 1 |
| `jurisdiction` | `lizenz_saas_nda` | Ausländische Rechtswahl und Gerichtsstand | 1 |
| `jurisdiction` | `lizenz_saas_nda` | Gerichtsstand am Anbietersitz | 1 |
| `jurisdiction` | `lizenz_saas_nda` | Jury-Waiver und Schiedsklausel | 1 |
| `jurisdiction` | `mietvertrag` | Ausschließlicher Gerichtsstand am Sitz des Vermieters | 1 |
| `jurisdiction` | `reisevertrag` | Schiedsklausel mit Sitz beim Veranstalter | 1 |
| `jurisdiction` | `werkvertrag_kaufvertrag` | Ausschließlicher Gerichtsstand am Lieferantensitz | 1 |
| `landlord_lien` | `mietvertrag` | Vermieterpfandrecht an allen eingebrachten Sachen mit Selbstdurchsetzung | 1 |
| `language_control_deficit` | `en_law_msa_sow_dpa` | Controlling-language clause (bilingual contract) | 1 |
| `language_control_deficit` | `en_law_msa_sow_dpa` | Sprachklausel: deutsche Fassung unverbindlich | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Instandhaltung ohne Rücksicht auf den Verursacher | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Lieferverzögerung trifft den Leasingnehmer | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Mehrerlös aus der Verwertung verbleibt dem Leasinggeber | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Nacherfüllungsanspruch nur nach Abtretung | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Restwertgarantie des Leasingnehmers | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Rückgabezustand und Rückgabeort | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Sicherungsübereignung und Abtretung der Lieferantenrechte | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Steueränderungen trägt der Leasingnehmer | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Überhöhter Kilometersatz bei Mehrfahrleistung | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Verpflichtendes Servicepaket des Leasinggebers | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Verwertung nach Ermessen des Leasinggebers | 1 |
| `leasing_risk_allocation_deficit` | `leasingvertrag` | Vorzeitige Beendigung nur gegen Abstandszahlung | 1 |
| `leasing_risk_deficit` | `leasingvertrag` | Zufälliger Untergang trifft den Leasingnehmer | 1 |
| `liability` | `anteilskauf_spa` | Freizeichnung von der Arglisthaftung | 1 |
| `liability` | `arbeitsvertrag` | Haftungsbegrenzung auf ein Monatsentgelt | 1 |
| `liability` | `arbeitsvertrag` | Vollständiger Haftungsausschluss des Arbeitgebers | 1 |
| `liability` | `aufhebungs_abfindung` | Abgeltung weitergehender Ansprüche | 1 |
| `liability` | `aufhebungs_abfindung` | Abgeltungsklausel mit Haftungsausschluss | 1 |
| `liability` | `aufhebungs_abfindung` | Ausgleichsklausel mit Schadensersatzausschluss | 1 |
| `liability` | `aufhebungs_abfindung` | Freihaltung bei Sperrzeit | 1 |
| `liability` | `aufhebungs_abfindung` | Freistellung mit Anrechnung und Urlaubsverzicht | 1 |
| `liability` | `aufhebungs_abfindung` | Haftungsausschluss der Transfermaßnahme | 1 |
| `liability` | `aufhebungs_abfindung` | Widerrufs- und Anfechtungsverzicht | 1 |
| `liability` | `b2b_agb` | Ausschluss der Haftung für einfache Fahrlässigkeit (§ 310 Abs. 1 BGB) | 1 |
| `liability` | `b2b_agb` | Ausschluss der Haftung für grobe Fahrlässigkeit | 1 |
| `liability` | `b2b_agb` | Ausschluss von Folge- und Vermögensschäden | 1 |
| `liability` | `b2b_agb` | Ausschluss von Folgeschäden | 1 |
| `liability` | `b2b_agb` | Haftung für Datenverlust an Vollsicherung gekoppelt (§ 307 BGB) | 1 |
| `liability` | `b2b_agb` | Haftung für Datenverlust nur bei Vollsicherung | 1 |
| `liability` | `b2b_agb` | Haftung nur bei Vorsatz | 2 |
| `liability` | `b2b_agb` | Haftungsausschluss für Vorsatz und Körperschäden (§ 309 Nr. 7 lit. a BGB) | 1 |
| `liability` | `b2b_agb` | Haftungsbegrenzung auf Auftragswert | 1 |
| `liability` | `b2b_agb` | Haftungsbegrenzung bei Körperschäden | 1 |
| `liability` | `b2b_agb` | Haftungsbegrenzung ohne Pflichtbezug (§ 307 Abs. 2 Nr. 1 BGB) | 1 |
| `liability` | `b2b_agb` | Haftungsdeckel auf Monatsentgelte | 1 |
| `liability` | `b2b_agb` | Service Credit als abschließende Kompensation | 1 |
| `liability` | `b2b_agb` | Vollständiger Haftungsausschluss | 2 |
| `liability` | `b2c_agb` | Ausschluss von Folgeschäden | 1 |
| `liability` | `b2c_agb` | Bewertungs- und Kritikklausel | 1 |
| `liability` | `b2c_agb` | Bewertungsklausel | 1 |
| `liability` | `b2c_agb` | Haftung nur bei Vorsatz | 1 |
| `liability` | `b2c_agb` | Haftungsausschluss | 1 |
| `liability` | `b2c_agb` | Haftungsausschluss Personenschäden | 1 |
| `liability` | `bautraegervertrag` | Fertigstellungstermin ohne Ersatzanspruch bei Verzug | 1 |
| `liability` | `dach_varianten` | Haftungsausschluss für leichte Fahrlässigkeit | 1 |
| `liability` | `dach_varianten` | Wegbedingung der Haftung auch für Absicht (Art. 100 OR) | 1 |
| `liability` | `dach_varianten` | Wegbedingung der Haftung für leichte und mittlere Fahrlässigkeit | 1 |
| `liability` | `en_law_msa_sow_dpa` | Consequential damages waiver (English-law MSA) | 1 |
| `liability` | `en_law_msa_sow_dpa` | Freizeichnung für Gewinn- und Goodwill-Verluste (englischsprachig) | 1 |
| `liability` | `en_law_msa_sow_dpa` | Freizeichnung für grobe Fahrlässigkeit und Vorsatz | 1 |
| `liability` | `en_law_msa_sow_dpa` | Haftungsausschluss für mittelbare Schäden (englischsprachig) | 1 |
| `liability` | `en_law_msa_sow_dpa` | Haftungsausschluss für mittelbare Schäden (zweisprachig) | 1 |
| `liability` | `en_law_msa_sow_dpa` | Haftungsobergrenze auf drei Monatsgebühren | 1 |
| `liability` | `en_law_msa_sow_dpa` | Haftungsobergrenze auf Jahresgebühren (englischsprachig) | 1 |
| `liability` | `en_law_msa_sow_dpa` | Haftungsobergrenze im Auftragsverarbeitungsvertrag | 1 |
| `liability` | `en_law_msa_sow_dpa` | Service-Gutschrift als alleinige Abhilfe (englischsprachig) | 1 |
| `liability` | `energieliefervertrag` | Haftungsausschluss für Versorgungsstörungen | 1 |
| `liability` | `gesellschaftsvertrag` | Haftung des Geschäftsführers nur bei Vorsatz | 1 |
| `liability` | `gesellschaftsvertrag` | Haftungsbeschränkung und Freistellung des Geschäftsführers | 1 |
| `liability` | `insolvenzplan_starug` | Umfassende Weisungsbefugnis des Sachwalters | 1 |
| `liability` | `kommission` | Haftungsausschluss für das in Obhut befindliche Kommissionsgut | 1 |
| `liability` | `kommission` | Unterschreitung der Preisgrenze ohne Rückfrage | 1 |
| `liability` | `lizenz_saas_nda` | Gesamthaftung auf die letzten sechs Monatsentgelte begrenzt | 1 |
| `liability` | `lizenz_saas_nda` | Haftungsbegrenzung bei Datenverlust | 1 |
| `liability` | `lizenz_saas_nda` | Haftungsbegrenzung trotz grober Fahrlässigkeit | 1 |
| `liability` | `lizenz_saas_nda` | Haftungsdeckel auf zwei Monatsentgelte | 1 |
| `liability` | `lizenz_saas_nda` | Pauschaler Schadensersatzausschluss | 1 |
| `liability` | `lizenz_saas_nda` | Service Credit als alleinige Kompensation | 1 |
| `liability` | `mietvertrag` | Haftungsausschluss des Vermieters | 1 |
| `liability` | `mietvertrag` | Wohnflächenangabe ohne Haftung bei Abweichung | 1 |
| `liability` | `pflege_behandlungsvertrag` | Haftungsausschluss für einfache Fahrlässigkeit | 1 |
| `liability` | `reisevertrag` | Haftungsobergrenze auf den dreifachen Reisepreis | 1 |
| `liability` | `spedition_lager` | ADSp-Haftung ohne Nachweis eines höheren Schadens | 1 |
| `liability` | `spedition_lager` | Haftung auf 8,33 SZR begrenzt und grobe Fahrlässigkeit ausgeschlossen | 1 |
| `liability` | `spedition_lager` | Jahreshaftungssumme über alle Transporte hinweg | 1 |
| `liability` | `spedition_lager` | Lagerhalterhaftung auf die doppelte Lagervergütung begrenzt | 1 |
| `liability` | `spedition_lager` | Nachnahmeeinziehung ohne Einstandspflicht | 1 |
| `liability` | `spedition_lager` | Verpackung nach Vorgabe des Spediteurs auf Risiko des Absenders | 1 |
| `liability` | `telekommunikationsvertrag` | Ausfallgutschrift als einziger Rechtsbehelf | 1 |
| `liability` | `versicherungsvertrag` | Haftung für Beratungsfehler auf Vorsatz beschränkt | 1 |
| `liability` | `werkvertrag_kaufvertrag` | Ausschluss der Haftung für Auskünfte | 1 |
| `liability` | `werkvertrag_kaufvertrag` | Gewährleistung für unrichtige Angaben ausgeschlossen | 1 |
| `liability` | `werkvertrag_kaufvertrag` | Haftungsausschluss für Beistellungsmaterial | 1 |
| `liability` | `werkvertrag_kaufvertrag` | Nachbesserung als ausschließliche Abhilfe | 1 |
| `logistics_custody_deficit` | `kommission` | Rückgabe nur am Sitz des Kommissionärs | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Auslieferung nur gegen Freigabeschein der Zentrale | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Bestandsführung allein nach dem Inventar des Lagerhalters | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Frachtvorlage mit pauschalem Aufschlag | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Lagerpfandrecht auf die gesamte Geschäftsverbindung erstreckt | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Standgeld ohne Nachweis und ohne Obergrenze | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Umlagerung nach Wahl des Lagerhalters | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Versicherung des Lagerguts allein auf Kosten des Einlagerers | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Verweisung auf den Vorunternehmer im Kettenauftrag | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Wertdeklaration nur vorab und gegen bestätigten Zuschlag | 1 |
| `logistics_custody_deficit` | `spedition_lager` | Zugriff nur mit dreitägiger Anmeldung | 1 |
| `mandatory_expert_determination` | `aufhebungs_abfindung` | Schiedsklausel unter Ausschluss des Rechtswegs | 1 |
| `mandatory_expert_determination` | `gesellschaftsvertrag` | Schiedsklausel mit Sitz im Ausland | 1 |
| `mandatory_expert_determination` | `werkvertrag_kaufvertrag` | Schiedsklausel mit einseitiger Kostentragung | 1 |
| `marketing_reference` | `b2b_agb` | Referenz- und Logonutzung ohne Freigabe | 1 |
| `marketing_reference` | `b2c_agb` | Referenznennung des Kunden | 1 |
| `marketing_reference` | `b2c_agb` | Referenzwerbung | 1 |
| `marketing_reference` | `en_law_msa_sow_dpa` | Referenznennung und Logonutzung ohne Zustimmung | 1 |
| `marketing_reference` | `gesellschaftsvertrag` | Referenznutzung von Namen und Marke der Gesellschafter | 1 |
| `marketing_reference` | `lizenz_saas_nda` | Marken- und Namensnutzung ohne Freigabe | 1 |
| `marketing_reference` | `lizenz_saas_nda` | Referenz- und Logonutzung | 1 |
| `marketing_reference` | `mietvertrag` | Referenznutzung des gewerblichen Mieters | 1 |
| `marketing_reference` | `werkvertrag_kaufvertrag` | Ungefragte Referenz- und Logonutzung | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Aufklärung nur durch Informationsbroschüre | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Ausfallhonorar ohne Schadensnachweis | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Ausschluss von Vertrauenspersonen bei der Aufklärung | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Dokumentation auf abgerechnete Maßnahmen beschränkt | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Einseitig änderbarer Leistungskatalog der Pflege | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Einwilligung nur per Formular | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Honorarvorauszahlung vor Behandlungsbeginn | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Kaution in Höhe von drei Monatsentgelten ohne Verzinsung | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Kostenpflichtige Akteneinsicht | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Kündigung des Heimvertrags mit zwei Wochen Frist | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Pauschale Schweigepflichtentbindung | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Schiedsgutachten mit Bindung der Gerichte | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Teilnahmepflicht an Betreuungsangeboten | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Verweisung auf hinzugezogene Ärzte | 1 |
| `medical_care_terms_deficit` | `pflege_behandlungsvertrag` | Wahlleistungspauschale ohne Einzelleistung | 1 |
| `minimum_volume_commitment` | `b2b_agb` | Mindestabnahmeverpflichtung ohne Anpassungsrecht | 1 |
| `minimum_volume_commitment` | `b2b_agb` | Starre Mindestabnahmeverpflichtung | 1 |
| `minimum_volume_commitment` | `bausparvertrag` | Nichtabnahmeentschädigung ohne Schadensnachweis | 1 |
| `minimum_volume_commitment` | `en_law_msa_sow_dpa` | Mindestabnahmeverpflichtung mit Ausgleichszahlung | 1 |
| `minimum_volume_commitment` | `en_law_msa_sow_dpa` | Vergütung reservierter Entwicklungskapazität | 1 |
| `minimum_volume_commitment` | `franchisevertrag` | Mindestabnahme mit Differenzzahlung | 1 |
| `modernization_consent_deficit` | `mietvertrag` | Duldung von Modernisierungsmaßnahmen ohne Ausgleich | 1 |
| `modernization_consent_deficit` | `mietvertrag` | Modernisierungsankündigung ohne Frist und ohne Angaben | 1 |
| `modernization_consent_deficit` | `mietvertrag` | Zustimmungsfiktion zu Modernisierungsmaßnahmen | 1 |
| `non_compete` | `anteilskauf_spa` | Fünfjähriges Wettbewerbsverbot ohne Karenz | 1 |
| `non_compete` | `arbeitnehmerueberlassung` | Nachvertragliches Tätigkeitsverbot ohne Karenz | 1 |
| `non_compete` | `arbeitsvertrag` | Nachvertragliches Wettbewerbsverbot ohne Karenz | 1 |
| `non_compete` | `arbeitsvertrag` | Wettbewerbsverbot mit abbedungenem Ausgleich | 1 |
| `non_compete` | `arbeitsvertrag` | Wettbewerbsverbot während des Arbeitsverhältnisses | 1 |
| `non_compete` | `aufhebungs_abfindung` | Wettbewerbsverbot mit entfallender Ausgleichszahlung | 1 |
| `non_compete` | `aufhebungs_abfindung` | Wettbewerbsverbot mit unterdeckter Karenz | 1 |
| `non_compete` | `b2b_agb` | Nachvertragliches Wettbewerbsverbot ohne Karenz | 1 |
| `non_compete` | `dach_varianten` | Konkurrenzklausel ohne Karenzentschädigung | 1 |
| `non_compete` | `dach_varianten` | Konkurrenzverbot mit einseitig bestimmter Karenz | 1 |
| `non_compete` | `en_law_msa_sow_dpa` | Exklusivitätsbindung und Wettbewerbsverbot | 1 |
| `non_compete` | `franchisevertrag` | Nachvertragliches Wettbewerbsverbot ohne Ausgleich | 1 |
| `non_compete` | `gesellschaftsvertrag` | Nachvertragliches Wettbewerbsverbot ohne Karenzentschädigung | 1 |
| `non_compete` | `handelsvertretervertrag` | Nachvertragliches Wettbewerbsverbot ohne Karenzentschädigung | 1 |
| `non_solicitation` | `anteilskauf_spa` | Abwerbeverbot mit Pauschalzahlung | 1 |
| `non_solicitation` | `arbeitnehmerueberlassung` | Abwerbeverbot mit Vertragsstrafe | 1 |
| `non_solicitation` | `arbeitsvertrag` | Abwerbeverbot für alle Beschäftigten | 1 |
| `non_solicitation` | `aufhebungs_abfindung` | Abwerbeverbot mit Vertragsstrafe | 1 |
| `non_solicitation` | `b2b_agb` | Abwerbeverbot mit Vertragsstrafe | 1 |
| `non_solicitation` | `dach_varianten` | Abwerbeverbot mit Pönale | 1 |
| `non_solicitation` | `gesellschaftsvertrag` | Abwerbeverbot mit Vertragsstrafe | 1 |
| `non_solicitation` | `handelsvertretervertrag` | Abwerbeverbot mit Vertragsstrafe | 1 |
| `non_solicitation` | `werkvertrag_kaufvertrag` | Abwerbeverbot mit Vertragsstrafe | 1 |
| `notice_period` | `arbeitsvertrag` | Einseitig verlängerte Kündigungsfrist des Arbeitnehmers | 1 |
| `notice_period` | `arbeitsvertrag` | Kündigung ausschließlich zum Kalenderquartal | 1 |
| `notice_period` | `arbeitsvertrag` | Kündigungsfrist von zwölf Monaten zum Quartalsende | 1 |
| `notice_period` | `arbeitsvertrag` | Überlange Kündigungsfrist | 1 |
| `notice_period` | `arbeitsvertrag` | Ungleiche Kündigungsfristen | 1 |
| `notice_period` | `aufhebungs_abfindung` | Lange Kündigungsfrist im Beratervertrag | 1 |
| `notice_period` | `b2b_agb` | Asymmetrische Kündigungsfristen | 1 |
| `notice_period` | `b2b_agb` | Kündigungsfrist von 36 Monaten | 1 |
| `notice_period` | `b2b_agb` | Kündigungsfrist von achtzehn Monaten | 1 |
| `notice_period` | `b2b_agb` | Ungleiche Kündigungsfristen (§ 307 Abs. 1 S. 1 BGB) | 1 |
| `notice_period` | `b2c_agb` | Kündigungsfrist für Verbraucher | 1 |
| `notice_period` | `b2c_agb` | Kündigungsverzicht | 1 |
| `notice_period` | `b2c_agb` | Neue Mindestlaufzeit bei Upgrade | 1 |
| `notice_period` | `b2c_agb` | Verlängerung mit langer Kündigungsfrist (§ 310 Abs. 3 BGB) | 1 |
| `notice_period` | `b2c_agb` | Zweijährige Bindungsdauer (§ 309 Nr. 9 lit. a BGB) | 1 |
| `notice_period` | `bausparvertrag` | Kündigungsfrist nach Verzicht auf die Zuteilung | 1 |
| `notice_period` | `franchisevertrag` | Ordentliche Kündigung nur für die Franchisegeberin | 1 |
| `notice_period` | `gesellschaftsvertrag` | Kündigungsfrist von 36 Monaten | 1 |
| `notice_period` | `gesellschaftsvertrag` | Kündigungsverzicht über 25 Jahre | 1 |
| `notice_period` | `handelsvertretervertrag` | Ungleiche Kündigungsfristen zu Lasten des Handelsvertreters | 1 |
| `notice_period` | `lizenz_saas_nda` | Zu lange Erstbindung mit Ausschluss der vorzeitigen Kündigung | 1 |
| `notice_period` | `lizenz_saas_nda` | Zwölfmonatige Kündigungsfrist | 1 |
| `notice_period` | `mietvertrag` | Einseitiges Kündigungsrecht des Vermieters | 1 |
| `notice_period` | `mietvertrag` | Fünfjähriger Kündigungsverzicht des Mieters | 2 |
| `notice_period` | `mietvertrag` | Kündigungsfrist von 36 Monaten für den Mieter | 1 |
| `notice_period` | `mietvertrag` | Kündigungsfrist von vier Jahren | 1 |
| `notice_period` | `telekommunikationsvertrag` | Ungleiche Kündigungsfristen im Mobilfunkvertrag | 1 |
| `notice_period` | `versicherungsvertrag` | Fünfjährige Bindung ohne Kündigungsrecht | 1 |
| `notice_period` | `werkvertrag_kaufvertrag` | Sehr lange beidseitige Kündigungsfrist | 1 |
| `penalty` | `arbeitsvertrag` | Konventionalstrafe nach billigem Ermessen | 1 |
| `penalty` | `arbeitsvertrag` | Schadenspauschale bei Nichtantritt der Stelle | 1 |
| `penalty` | `arbeitsvertrag` | Vertragsstrafe bei Nichtantritt der Stelle | 2 |
| `penalty` | `arbeitsvertrag` | Vertragsstrafe bei Weitergabe von Geschäftsgeheimnissen | 1 |
| `penalty` | `arbeitsvertrag` | Vertragsstrafe für Verschwiegenheitsverstoß (§ 307 BGB) | 1 |
| `penalty` | `arbeitsvertrag` | Vertragsstrafe für Verschwiegenheitsverstöße | 1 |
| `penalty` | `arbeitsvertrag` | Vertragsstrafe für Wettbewerbsverstöße | 1 |
| `penalty` | `aufhebungs_abfindung` | Konventionalstrafe bei Wettbewerbsverstößen | 1 |
| `penalty` | `aufhebungs_abfindung` | Vertragsstrafe mit einseitigem Festsetzungsrecht | 1 |
| `penalty` | `aufhebungs_abfindung` | Vertragsstrafe mit Nachweisausschluss | 1 |
| `penalty` | `b2b_agb` | § 309 Nr. 6 BGB — Vertragsstrafe wegen Nichtabnahme | 1 |
| `penalty` | `b2b_agb` | Konventionalstrafe bei Exklusivitätsverstoß | 1 |
| `penalty` | `b2b_agb` | Kumulation von Vertragsstrafe und Schadensersatz | 1 |
| `penalty` | `b2b_agb` | Mahn- und Inkassopauschale | 1 |
| `penalty` | `b2b_agb` | Mahnpauschale im Geschäftsverkehr | 1 |
| `penalty` | `b2b_agb` | Pauschaler Aufwandsersatz mit Nachweis-Knebel (§ 309 Nr. 5 lit. b BGB) | 1 |
| `penalty` | `b2b_agb` | Pauschalierte Bereitstellungsvergütung | 1 |
| `penalty` | `b2b_agb` | Pauschalierter Schadensersatz mit Beweislast beim Kunden | 1 |
| `penalty` | `b2b_agb` | Pauschaliertes Schadensersatz ohne Gegenbeweis (§ 309 Nr. 5 lit. b BGB) | 1 |
| `penalty` | `b2b_agb` | Vertragsstrafe (§ 307 Abs. 1 S. 1 BGB, § 339 BGB) | 1 |
| `penalty` | `b2b_agb` | Vertragsstrafe mit Beweislastnachtteil (§ 309 Nr. 5 lit. b BGB) | 1 |
| `penalty` | `b2b_agb` | Vertragsstrafe mit einseitiger Ermessensfestsetzung | 1 |
| `penalty` | `b2b_agb` | Vertragsstrafe ohne Gegenbeweis | 1 |
| `penalty` | `b2b_agb` | Vertragsstrafe wegen verspäteter Abnahme (§ 309 Nr. 6 BGB) | 1 |
| `penalty` | `b2c_agb` | Rücklastschriftkosten | 1 |
| `penalty` | `b2c_agb` | Schadenspauschale | 1 |
| `penalty` | `b2c_agb` | Vertragsstrafe bei Weitergabe | 1 |
| `penalty` | `b2c_agb` | Vertragsstrafe für negative Bewertungen | 1 |
| `penalty` | `b2c_agb` | Vertragsstrafe gegenüber Verbrauchern | 1 |
| `penalty` | `dach_varianten` | Konventionalstrafe mit einseitig bestimmter Höhe | 1 |
| `penalty` | `dach_varianten` | Pauschalierte Bereitstellungsvergütung | 1 |
| `penalty` | `dach_varianten` | Pönale bei Terminverzug | 1 |
| `penalty` | `dach_varianten` | Pönale für Betriebspflichtverstöße (§ 1336 ABGB) | 1 |
| `penalty` | `dach_varianten` | Pönale und Mahnkosten im Konsumentenvertrag | 1 |
| `penalty` | `dach_varianten` | Reugeld und Rücktrittsvorbehalt | 1 |
| `penalty` | `darlehen_verbraucherkredit` | Vorfälligkeitsentschädigung ohne Schadensnachweis | 1 |
| `penalty` | `en_law_msa_sow_dpa` | Nichtabwerbung mit Pauschalschaden | 1 |
| `penalty` | `franchisevertrag` | Vertragsstrafe für Systemverstöße | 1 |
| `penalty` | `gesellschaftsvertrag` | Konkurrenzverbot mit einseitig bemessener Vertragsstrafe | 1 |
| `penalty` | `gesellschaftsvertrag` | Vertragsstrafe bei verspäteter Einzahlung der Stammeinlage | 1 |
| `penalty` | `gesellschaftsvertrag` | Vertragsstrafe bei Wettbewerbsverstoß | 1 |
| `penalty` | `leasingvertrag` | Minderwertpauschale ohne Gegenbeweis | 1 |
| `penalty` | `leasingvertrag` | Nutzungsentschädigung je Tag der verspäteten Rückgabe | 1 |
| `penalty` | `leasingvertrag` | Vertragsstrafe für Nutzungsverstöße | 1 |
| `penalty` | `lizenz_saas_nda` | Vertragsstrafe bei jedem Verstoß | 1 |
| `penalty` | `lizenz_saas_nda` | Vertragsstrafe für eigenes Modelltraining | 1 |
| `penalty` | `lizenz_saas_nda` | Vertragsstrafe nach Ermessen des Anbieters | 1 |
| `penalty` | `mietvertrag` | Nutzungsverbot mit Konventionalstrafe | 1 |
| `penalty` | `mietvertrag` | Pauschalierter Mietausfallschaden für die Restlaufzeit | 1 |
| `penalty` | `mietvertrag` | Rückbaupauschale ohne Gegenbeweis | 1 |
| `penalty` | `mietvertrag` | Tierhaltungsverbot mit Vertragsstrafe | 1 |
| `penalty` | `mietvertrag` | Vertragsstrafe für Rauchverstöße mit Ermessenshöhe | 1 |
| `penalty` | `mietvertrag` | Vertragsstrafe für Tierhaltung ohne Zustimmung | 1 |
| `penalty` | `reisevertrag` | Ausgleich bei Rücktritt wegen höherer Gewalt | 1 |
| `penalty` | `reisevertrag` | Stornopauschale ohne Aufwendungsnachweis | 1 |
| `penalty` | `spedition_lager` | Vertragsstrafe neben vollem Schadensersatz | 1 |
| `penalty` | `telekommunikationsvertrag` | Pauschale Vergütung der Restlaufzeit | 1 |
| `penalty` | `werkvertrag_kaufvertrag` | Vertragsstrafe bei Terminüberschreitung | 1 |
| `penalty` | `werkvertrag_kaufvertrag` | Vertragsstrafe bei Terminverzug | 1 |
| `performance_withholding_deficit` | `b2b_agb` | Leistung nur gegen Vorkasse | 1 |
| `performance_withholding_deficit` | `b2b_agb` | Leistungsverweigerung ohne sachlichen Grund | 1 |
| `performance_withholding_deficit` | `b2b_agb` | Nachrangige Leistungserbringung (§ 307 Abs. 1 S. 1 BGB) | 1 |
| `performance_withholding_deficit` | `b2b_agb` | Zurückhaltung der Leistung bis zur Klärung offener Nebenpunkte | 1 |
| `performance_withholding_deficit` | `werkvertrag_kaufvertrag` | Lieferung nur gegen Vorkasse ohne Verzugsfolgen | 1 |
| `post_termination_customer_restriction_deficit` | `arbeitsvertrag` | Kundenschutzklausel ohne Ausgleich | 1 |
| `post_termination_customer_restriction_deficit` | `arbeitsvertrag` | Kundenschutzklausel ohne Entschädigung | 2 |
| `post_termination_data_return_deficit` | `lizenz_saas_nda` | Löschung ohne Nachweis | 1 |
| `post_termination_data_return_deficit` | `lizenz_saas_nda` | Löschungspflicht kollidiert mit Aufbewahrungspflichten | 1 |
| `post_termination_data_return_deficit` | `lizenz_saas_nda` | Umfang des Datenexports bei Vertragsende | 1 |
| `price_escalation` | `arbeitsvertrag` | Einseitige Gehaltsanpassung nach billigem Ermessen | 1 |
| `price_escalation` | `b2b_agb` | Energiepreisgleitklausel nur nach oben | 1 |
| `price_escalation` | `b2b_agb` | Preisanpassung nach billigem Ermessen | 1 |
| `price_escalation` | `b2b_agb` | Preisanpassung ohne Sonderkündigungsrecht (§ 309 Nr. 1 BGB) | 1 |
| `price_escalation` | `b2b_agb` | Vollständige Weitergabe von Kostensteigerungen | 1 |
| `price_escalation` | `b2c_agb` | § 309 Nr. 1 BGB — Preiserhöhung für Leistungen der ersten vier Monate | 1 |
| `price_escalation` | `b2c_agb` | Einseitige Preisanpassung | 1 |
| `price_escalation` | `b2c_agb` | Gebührenerhöhung ohne Sonderkündigungsrecht | 1 |
| `price_escalation` | `b2c_agb` | Preisanpassung ohne Sonderkündigungsrecht | 1 |
| `price_escalation` | `b2c_agb` | Preiserhöhungsvorbehalt (§ 309 Nr. 1 BGB) | 1 |
| `price_escalation` | `b2c_agb` | Preiserhöhungsvorbehalt nach billigem Ermessen | 1 |
| `price_escalation` | `dach_varianten` | Einseitige Mietzinserhöhung ohne Referenzzinssatz | 1 |
| `price_escalation` | `dach_varianten` | Wertsicherungsklausel ohne Senkungspflicht | 1 |
| `price_escalation` | `en_law_msa_sow_dpa` | Einseitige Vergütungsanpassung ohne Kündigungsrecht | 1 |
| `price_escalation` | `energieliefervertrag` | Preisanpassung mit garantierter Mindesterhöhung | 1 |
| `price_escalation` | `gesellschaftsvertrag` | Vergütungsanpassung nach billigem Ermessen | 1 |
| `price_escalation` | `lizenz_saas_nda` | Einseitige Weitergabe von Kostensteigerungen | 1 |
| `price_escalation` | `mietvertrag` | Entgeltanpassung nach billigem Ermessen des Vermieters | 1 |
| `price_escalation` | `mietvertrag` | Staffelmiete ohne Kündigungsrecht | 1 |
| `price_escalation` | `mietvertrag` | Staffelmiete ohne Sonderkündigungsrecht | 1 |
| `price_escalation` | `mietvertrag` | Wertsicherungsklausel mit Einseitigkeit | 1 |
| `price_escalation` | `mietvertrag` | Wertsicherungsklausel ohne Anpassung nach unten | 1 |
| `price_escalation` | `reisevertrag` | Preisanpassung wegen Treibstoff und Wechselkurs | 1 |
| `price_escalation` | `telekommunikationsvertrag` | Jährliche Entgeltanpassung ohne Lösungsrecht | 1 |
| `price_escalation` | `versicherungsvertrag` | Prämienerhöhung ohne Sonderkündigungsrecht | 1 |
| `price_escalation` | `werkvertrag_kaufvertrag` | Einseitiger Rohstoffpreisvorbehalt | 1 |
| `price_escalation` | `werkvertrag_kaufvertrag` | Materialkostenvorbehalt | 1 |
| `price_parity` | `b2b_agb` | Preisbindung der zweiten Hand | 1 |
| `renovation_obligation` | `mietvertrag` | Endrenovierung bei Auszug | 1 |
| `rent_control_waiver` | `mietvertrag` | Verzicht auf Einwände gegen die Miete (§ 556d BGB) | 1 |
| `rent_control_waiver` | `mietvertrag` | Verzicht auf Einwendungen gegen die Anfangsmiete | 1 |
| `rent_control_waiver` | `mietvertrag` | Verzicht auf Rechte aus der Mietpreisbremse | 1 |
| `rent_escalation_asymmetry` | `mietvertrag` | Indexmiete ohne Kostensenkung | 1 |
| `rent_escalation_asymmetry` | `mietvertrag` | Indexmiete ohne Weitergabe von Kostensenkungen | 1 |
| `rent_escalation_asymmetry` | `mietvertrag` | Mieterhöhung ohne Begründung mit Zustimmungsfiktion | 1 |
| `rent_escalation_asymmetry` | `mietvertrag` | Staffelmiete mit einseitiger Erhöhungsbefugnis | 1 |
| `rent_escalation_asymmetry` | `mietvertrag` | Umsatzmiete mit einseitiger Ermittlung und kurzer Einwendungsfrist | 1 |
| `salvatorische_klausel_falle` | `arbeitsvertrag` | Salvatorische Klausel mit geltungserhaltender Reduktion | 1 |
| `salvatorische_klausel_falle` | `aufhebungs_abfindung` | Salvatorische Klausel mit Ermessen | 1 |
| `salvatorische_klausel_falle` | `b2b_agb` | Ersetzung durch Ermessen des Verwenders (§ 306 Abs. 2 BGB) | 1 |
| `salvatorische_klausel_falle` | `b2b_agb` | Geltungserhaltende salvatorische Klausel | 1 |
| `salvatorische_klausel_falle` | `b2b_agb` | Gesamtnichtigkeit bei Unwirksamkeit einer Bestimmung (§ 306 Abs. 1 BGB) | 1 |
| `salvatorische_klausel_falle` | `dach_varianten` | Geltungserhaltende salvatorische Klausel | 1 |
| `salvatorische_klausel_falle` | `gesellschaftsvertrag` | Salvatorische Klausel mit Ersatzregelung | 1 |
| `salvatorische_klausel_falle` | `mietvertrag` | Ersetzung unwirksamer Klauseln nach wirtschaftlichem Zweck | 1 |
| `service_credit_forfeiture` | `b2c_agb` | Verfall der Anzahlung | 1 |
| `service_credit_forfeiture` | `en_law_msa_sow_dpa` | Verzugsgutschrift als einzige Kompensation | 1 |
| `service_suspension` | `arbeitsvertrag` | Sperrung des Systemzugangs ohne Abmahnung | 1 |
| `service_suspension` | `b2b_agb` | Sperrung des Zugangs ohne Mahnung | 1 |
| `service_suspension` | `b2c_agb` | Ausweiskopie zur Altersprüfung | 1 |
| `service_suspension` | `b2c_agb` | Beendigung ohne Grund durch den Anbieter | 1 |
| `service_suspension` | `b2c_agb` | Kontosperrung | 1 |
| `service_suspension` | `b2c_agb` | Sofortsperrung des Zugangs | 1 |
| `service_suspension` | `dach_varianten` | Sperre des Zugangs ohne Mahnung | 1 |
| `service_suspension` | `en_law_msa_sow_dpa` | Leistungssperre bei streitiger Rechnung | 1 |
| `service_suspension` | `gesellschaftsvertrag` | Sofortige Sperrung des Zugangs bei Beitragsrückstand | 1 |
| `service_suspension` | `lizenz_saas_nda` | Aussetzung bei unerheblicher Restforderung | 1 |
| `service_suspension` | `lizenz_saas_nda` | Sperre ohne Mahnung bei offener Rechnung | 1 |
| `service_suspension` | `lizenz_saas_nda` | Sperrrecht ohne Mahnung bei fortlaufender Verguetung | 1 |
| `service_suspension` | `lizenz_saas_nda` | Sperrung ohne Vorankündigung mit Vergütungspflicht | 1 |
| `service_suspension` | `lizenz_saas_nda` | Vergütung ohne Nutzbarkeit (§ 307 Abs. 2 Nr. 2 BGB) | 1 |
| `service_suspension` | `mietvertrag` | Sofortige Leistungseinstellung ohne Mahnung | 1 |
| `service_suspension` | `mietvertrag` | Sperrung des Zugangs ohne Mahnung | 1 |
| `service_suspension` | `pflege_behandlungsvertrag` | Behandlungseinstellung bei Zahlungsverzug | 1 |
| `service_suspension` | `telekommunikationsvertrag` | Abschaltung mit Weiterberechnung der Grundgebühr | 1 |
| `service_suspension` | `versicherungsvertrag` | Leistungseinstellung bei Beitragsverzug | 1 |
| `service_suspension` | `werkvertrag_kaufvertrag` | Sofortige Leistungseinstellung ohne Mahnung | 1 |
| `setoff_restriction` | `arbeitsvertrag` | Aufrechnungsverbot für den Arbeitnehmer | 1 |
| `setoff_restriction` | `arbeitsvertrag` | Einbehalt von Entgeltansprüchen während der Klärung | 1 |
| `setoff_restriction` | `arbeitsvertrag` | Einseitiges Aufrechnungsrecht des Arbeitgebers | 2 |
| `setoff_restriction` | `arbeitsvertrag` | Rückgabe von Unterlagen und Löschung von Kopien | 1 |
| `setoff_restriction` | `aufhebungs_abfindung` | Aufrechnungs- und Zurückbehaltungsverbot | 1 |
| `setoff_restriction` | `aufhebungs_abfindung` | Aufrechnungsausschluss trotz titulierter Forderung | 1 |
| `setoff_restriction` | `b2b_agb` | § 308 Abs. 1 BGB — Aufrechnung mit Altforderungen | 1 |
| `setoff_restriction` | `b2b_agb` | § 309 Nr. 2 BGB — Einbehalt nur mit Freigabe des Anbieters | 1 |
| `setoff_restriction` | `b2b_agb` | Aufrechnung nur bei rechtskräftiger Feststellung | 1 |
| `setoff_restriction` | `b2b_agb` | Aufrechnungsverbot auch für unbestrittene Forderungen (§ 309 Nr. 3 BGB) | 1 |
| `setoff_restriction` | `b2b_agb` | Aufrechnungsverbot bei Ratenzahlungen | 1 |
| `setoff_restriction` | `b2b_agb` | Ausschluss des Leistungsverweigerungsrechts (§ 309 Nr. 2 lit. a BGB) | 1 |
| `setoff_restriction` | `b2b_agb` | Ausschluss des Zurückbehaltungsrechts (§ 309 Nr. 2 lit. b BGB) | 1 |
| `setoff_restriction` | `b2b_agb` | Pauschales Aufrechnungsverbot | 1 |
| `setoff_restriction` | `b2b_agb` | Pauschales Aufrechnungsverbot (§ 309 Nr. 3 BGB) | 1 |
| `setoff_restriction` | `b2b_agb` | Ruhen der Nutzungsrechte bei Zahlungsverzug | 1 |
| `setoff_restriction` | `b2b_agb` | Zurückbehaltung nur aus demselben Monatsabschnitt | 1 |
| `setoff_restriction` | `b2b_agb` | Zurückbehaltung nur bei anerkanntem Gegenanspruch | 1 |
| `setoff_restriction` | `b2b_agb` | Zurückbehaltung nur bei rechtskräftiger Feststellung | 1 |
| `setoff_restriction` | `b2c_agb` | Aufrechnungsverbot | 1 |
| `setoff_restriction` | `b2c_agb` | Guthaben nur verrechnet | 1 |
| `setoff_restriction` | `b2c_agb` | Zurückbehaltung nur mit Zustimmung des Anbieters | 1 |
| `setoff_restriction` | `b2c_agb` | Zurückbehaltungsrecht | 1 |
| `setoff_restriction` | `b2c_agb` | Zustimmungsvorbehalt für Aufrechnungen | 1 |
| `setoff_restriction` | `dach_varianten` | Aufrechnungs- und Zurückbehaltungsverbot | 1 |
| `setoff_restriction` | `dach_varianten` | Aufrechnungsverbot gegenüber unbestrittenen Forderungen | 1 |
| `setoff_restriction` | `darlehen_verbraucherkredit` | Aufrechnung nur mit anerkannten Gegenforderungen | 1 |
| `setoff_restriction` | `en_law_msa_sow_dpa` | Aufrechnungs- und Zurückbehaltungsverbot (englischsprachig) | 1 |
| `setoff_restriction` | `en_law_msa_sow_dpa` | Ausschluss gesetzlicher Rechte und Ausschluss der Drittwirkung | 1 |
| `setoff_restriction` | `en_law_msa_sow_dpa` | Kein Aufrechnungsrecht (englischsprachig) | 1 |
| `setoff_restriction` | `energieliefervertrag` | Aufrechnung mit Guthaben ausgeschlossen | 1 |
| `setoff_restriction` | `gesellschaftsvertrag` | Aufrechnungs- und Einredenverzicht der Gesellschafter | 1 |
| `setoff_restriction` | `handelsvertretervertrag` | Pauschales Aufrechnungs- und Zurückbehaltungsverbot | 1 |
| `setoff_restriction` | `insolvenzplan_starug` | Gesellschafterdarlehen im Nachrang | 1 |
| `setoff_restriction` | `lizenz_saas_nda` | Aufrechnung nur mit Zustimmung des Anbieters | 1 |
| `setoff_restriction` | `lizenz_saas_nda` | Aufrechnungsverbot ohne Ausnahme | 1 |
| `setoff_restriction` | `lizenz_saas_nda` | Ruhen der Nutzungsrechte und Ausschluss der Zurückbehaltung | 1 |
| `setoff_restriction` | `lizenz_saas_nda` | Verrechnungsverbot bei Lizenzgebühren | 1 |
| `setoff_restriction` | `lizenz_saas_nda` | Zurückbehaltung hinsichtlich der Zugangsdaten ausgeschlossen | 1 |
| `setoff_restriction` | `mietvertrag` | Aufrechnung gegen Betriebskostennachforderung | 1 |
| `setoff_restriction` | `mietvertrag` | Aufrechnungsverbot auch bei Mängeln der Mietsache | 1 |
| `setoff_restriction` | `mietvertrag` | Aufrechnungsverbot gegen Mietforderungen | 1 |
| `setoff_restriction` | `mietvertrag` | Ausschluss des Zurückbehaltungsrechts | 1 |
| `setoff_restriction` | `mietvertrag` | Guthaben nur mit künftigen Forderungen verrechnet | 1 |
| `setoff_restriction` | `mietvertrag` | Verrechnungsverbot gegen die Betriebskostenabrechnung | 1 |
| `setoff_restriction` | `mietvertrag` | Zurückbehaltung auf die halbe Miete begrenzt | 1 |
| `setoff_restriction` | `mietvertrag` | Zurückbehaltung nur mit Zustimmung des Vermieters | 1 |
| `setoff_restriction` | `versicherungsvertrag` | Aufrechnung mit Prämienforderungen ausgeschlossen | 1 |
| `setoff_restriction` | `werkvertrag_kaufvertrag` | Abnahme nur gegen Zahlung, Einbehalt ausgeschlossen | 1 |
| `setoff_restriction` | `werkvertrag_kaufvertrag` | Aufrechnung nur innerhalb des Abrechnungsabschnitts | 1 |
| `setoff_restriction` | `werkvertrag_kaufvertrag` | Leistungsverweigerungsrecht besteht nicht | 1 |
| `setoff_restriction` | `werkvertrag_kaufvertrag` | Umfassendes Aufrechnungsverbot | 1 |
| `setoff_restriction` | `werkvertrag_kaufvertrag` | Zurückbehaltung bei unerheblichen Mängeln ausgeschlossen | 1 |
| `setoff_restriction` | `werkvertrag_kaufvertrag` | Zurückbehaltungsrecht im Werkvertrag ausgeschlossen (§ 320 BGB) | 1 |
| `share_transfer_control_deficit` | `gesellschaftsvertrag` | Drag-along-Verpflichtung der Minderheit | 1 |
| `share_transfer_control_deficit` | `gesellschaftsvertrag` | Unwiderrufliche Registervollmacht | 1 |
| `share_transfer_control_deficit` | `gesellschaftsvertrag` | Vesting und Leaver-Regelung | 1 |
| `share_transfer_control_deficit` | `gesellschaftsvertrag` | Vorkaufsrecht mit Registervollmacht | 1 |
| `share_transfer_control_deficit` | `gesellschaftsvertrag` | Vorkaufsrecht mit sehr kurzer Ausübungsfrist | 1 |
| `software_escrow_deficit` | `lizenz_saas_nda` | Escrow nur auf Kundenkosten | 1 |
| `software_escrow_deficit` | `lizenz_saas_nda` | Fehlende Quellcode-Hinterlegung | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Automatische Nachlizenzierung bei Nutzerüberschreitung | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Automatisierte Entscheidung ohne Überprüfung | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Begrenzte Beteiligung des Urhebers an der Verwertung | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Datenverwertung per Anlagenverweis | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Einbeziehung der Bedingungen erst nach Vertragsschluss (§ 305 Abs. 2 BGB) | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Genehmigungsvorbehalt für Ausfuhr | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Meistbeguenstigungsklausel | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Nacherfüllung erst nach vollständiger Zahlung (§ 309 Nr. 8 lit. b dd BGB) | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Nutzungsrecht nur für die bezeichnete interne Verwendung | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Residualklausel ohne Einschraenkung | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Rückführung auf Mindestumfang ohne Entgeltanpassung (§ 307 Abs. 2 Nr. 2 BGB) | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Support nur für die neueste Version | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Verbot von Leistungsvergleichen | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Veröffentlichung von Benchmarkdaten | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Wirksamkeit nur durch Einstellung in das Benachrichtigungsportal | 1 |
| `software_license_terms_deficit` | `lizenz_saas_nda` | Zurückbehaltung nur im selben Abrechnungszeitraum | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Abzug eines Verwaltungskostenanteils vom Entgelt | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Anrechnung von Eingliederungszuschüssen auf das Entgelt | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Einbehalt von Unterkunftskosten | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Einsatzdauer über achtzehn Monate hinaus | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Equal Pay durch Haustarifvertrag des Verleihers abbedungen | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Mehrarbeit ohne Zuschlag abgegolten | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Personalgestellung ohne Bezeichnung als Überlassung | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Rückforderung von Schulungskosten | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Scheinwerkvertrag auf der Baustelle ohne Erlaubnis | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Schutzausrüstung auf den Leiharbeitnehmer abgewälzt | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Sonderzahlungen nur für die Stammbelegschaft | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Sonn- und Feiertagsarbeit pauschal abgegolten | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Überlassung durch eine Konzerngesellschaft ohne Erlaubnis | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Überlassung in das Bauhauptgewerbe ohne Tarifbindung | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Unbeschränktes Austauschverlangen des Entleihers | 1 |
| `staffing_terms_deficit` | `arbeitnehmerueberlassung` | Vergütung bei abgesagtem Einsatz ohne Anrechnung | 1 |
| `statute_of_limitations` | `anteilskauf_spa` | Verjährung der Garantieansprüche binnen sechs Monaten | 1 |
| `statute_of_limitations` | `arbeitsvertrag` | Ausschlussfrist von drei Monaten | 1 |
| `statute_of_limitations` | `arbeitsvertrag` | Ausschlussfrist von sechs Wochen | 1 |
| `statute_of_limitations` | `arbeitsvertrag` | Verfallklausel für Entgeltansprüche | 1 |
| `statute_of_limitations` | `arbeitsvertrag` | Verjährung aller Ansprüche in drei Monaten | 1 |
| `statute_of_limitations` | `arbeitsvertrag` | Verjährungsklausel über alle Ansprüche | 1 |
| `statute_of_limitations` | `arbeitsvertrag` | Verkürzte Geltendmachungsfrist für Benachteiligungen | 1 |
| `statute_of_limitations` | `aufhebungs_abfindung` | Verfallsklausel für Abfindungsansprüche | 1 |
| `statute_of_limitations` | `aufhebungs_abfindung` | Verkürzte Verjährung ab Beendigungstag | 1 |
| `statute_of_limitations` | `b2b_agb` | Geltendmachungsfrist von 30 Tagen | 1 |
| `statute_of_limitations` | `b2b_agb` | Verfall bei Fristversäumnis von dreißig Tagen | 1 |
| `statute_of_limitations` | `b2b_agb` | Verfall der Mängelansprüche in drei Monaten | 1 |
| `statute_of_limitations` | `b2b_agb` | Verfallklausel nach drei Monaten | 1 |
| `statute_of_limitations` | `b2b_agb` | Verjährung von Sachmängelansprüchen auf sechs Monate | 1 |
| `statute_of_limitations` | `b2b_agb` | Verjährung von sechs Monaten | 1 |
| `statute_of_limitations` | `b2b_agb` | Verwirkung bei kurzer Geltendmachungsfrist (§ 307 Abs. 1 S. 1 BGB) | 1 |
| `statute_of_limitations` | `b2c_agb` | Bonuspunkte | 1 |
| `statute_of_limitations` | `b2c_agb` | Erlöschen von Ansprüchen nach Vertragsende | 1 |
| `statute_of_limitations` | `b2c_agb` | Verfall von Bonuspunkten | 1 |
| `statute_of_limitations` | `b2c_agb` | Verfallklausel | 1 |
| `statute_of_limitations` | `b2c_agb` | Verjährungsverkürzung | 1 |
| `statute_of_limitations` | `b2c_agb` | Verkürzte Verjährung mit Körperschaden-Ausnahme | 1 |
| `statute_of_limitations` | `bautraegervertrag` | Verjährung der Mängelansprüche nach zwei Jahren | 1 |
| `statute_of_limitations` | `dach_varianten` | Verfall von Urlaubsansprüchen | 1 |
| `statute_of_limitations` | `dach_varianten` | Verkürzung der Gewährleistungsfrist | 1 |
| `statute_of_limitations` | `dach_varianten` | Verwirkungsfrist für Mängelansprüche | 1 |
| `statute_of_limitations` | `gesellschaftsvertrag` | Verfallsklausel für Gesellschafteransprüche | 1 |
| `statute_of_limitations` | `gesellschaftsvertrag` | Verjährung von Gesellschafteransprüchen in sechs Monaten | 1 |
| `statute_of_limitations` | `lizenz_saas_nda` | Verjährung in sechs Monaten | 1 |
| `statute_of_limitations` | `mietvertrag` | Verjährung von Mieteransprüchen | 1 |
| `statute_of_limitations` | `mietvertrag` | Verjährungsverkürzung für Mängelansprüche | 1 |
| `statute_of_limitations` | `mietvertrag` | Verlängerte Verjährung der Ersatzansprüche des Vermieters | 1 |
| `statute_of_limitations` | `pflege_behandlungsvertrag` | Verjährung von Behandlungsfehleransprüchen in sechs Monaten | 1 |
| `statute_of_limitations` | `versicherungsvertrag` | Verjährung von Ansprüchen binnen sechs Monaten | 1 |
| `statute_of_limitations` | `werkvertrag_kaufvertrag` | Erlöschen von Mängelansprüchen binnen zehn Werktagen | 1 |
| `statute_of_limitations` | `werkvertrag_kaufvertrag` | Verfall aller Ansprüche nach drei Monaten | 1 |
| `statute_of_limitations` | `werkvertrag_kaufvertrag` | Verjährung der Mängelansprüche auf sechs Monate | 1 |
| `statute_of_limitations` | `werkvertrag_kaufvertrag` | Verjährungsverkürzung beim Verbrauchsgüterkauf (§ 475a BGB) | 1 |
| `statute_of_limitations` | `werkvertrag_kaufvertrag` | Verkürzte Mängelverjährung | 1 |
| `statute_of_limitations` | `werkvertrag_kaufvertrag` | Verkürzter Verjährungsbeginn im Regressverkauf | 1 |
| `statute_of_limitations` | `werkvertrag_kaufvertrag` | VOB-Abweichung bei der Verjährung | 1 |
| `subcontractor_uncontrolled` | `b2b_agb` | Subunternehmereinsatz ohne Ankündigung | 1 |
| `subcontractor_uncontrolled` | `b2c_agb` | Subunternehmer | 1 |
| `subcontractor_uncontrolled` | `dach_varianten` | Subunternehmereinsatz ohne Widerspruchsrecht | 1 |
| `subcontractor_uncontrolled` | `gesellschaftsvertrag` | Subunternehmereinsatz ohne Zustimmung | 1 |
| `subcontractor_uncontrolled` | `lizenz_saas_nda` | Unkontrollierter Subunternehmereinsatz | 1 |
| `subcontractor_uncontrolled` | `lizenz_saas_nda` | Verbot der Unterlizenzierung und Weitergabe | 1 |
| `subcontractor_uncontrolled` | `spedition_lager` | Weitergabe ohne Zustimmung und ohne Zurechnung | 1 |
| `subcontractor_uncontrolled` | `telekommunikationsvertrag` | Einsatz Dritter mit Haftungsausschluss | 1 |
| `subcontractor_uncontrolled` | `werkvertrag_kaufvertrag` | Unangekündigter Subunternehmereinsatz | 1 |
| `tax_indemnity_shift` | `anteilskauf_spa` | Umfassende Steuerfreistellung des Käufers | 1 |
| `tax_indemnity_shift` | `b2b_agb` | Rückwirkende Steuernachforderungsabwälzung | 1 |
| `tax_indemnity_shift` | `lizenz_saas_nda` | Abwälzung von Steuernachforderungen | 1 |
| `tax_indemnity_shift` | `werkvertrag_kaufvertrag` | Abwälzung nachträglicher Steuernachforderungen | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Abnutzungspauschale | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Betriebskostennachforderung außerhalb der Frist | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Betriebskostenpauschale ohne Abrechnung und ohne Rückerstattung | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | CO2-Kosten vollständig auf den Mieter umgelegt | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Endrenovierung unabhängig vom Zustand bei Einzug | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Heizkostenabrechnung nach Schätzung des Vermieters | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Instandhaltungslasten vollständig beim Mieter | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kaution in Höhe von vier Nettokaltmieten in zwölf Raten | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kaution über drei Nettokaltmieten | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kautionsabrechnung erst sechs Monate nach Auszug | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kautionsraten mit Bearbeitungspauschale | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kleinreparaturklausel mit überhöhtem Einzelbetrag | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kleinreparaturklausel ohne Jahresgrenze | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kleinreparaturklausel ohne jährliche Obergrenze | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kleinreparaturklausel ohne Obergrenze | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kosten des Schlossaustauschs | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Kostenfolge bei verspäteter Mängelanzeige | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Laufende Instandhaltungspflicht des Mieters | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Nachforderungsvorbehalt über 36 Monate | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Quotenabgeltung bei Auszug | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Quotenabgeltung für unterlassene Schönheitsreparaturen | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Quotenabgeltungsklausel | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Rückbau von Einbauten auf Kosten des Mieters | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Schönheitsreparaturen (starre Fristen) | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Starre Fristen für Schönheitsreparaturen | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Starre Renovierungsfristen | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Übergabe erst nach zusätzlicher Sicherheit | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Überhöhte Mietkaution (§ 551 BGB) | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Überhöhte und unverzinste Kaution | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Übernahme der Instandhaltung durch den Mieter (§ 535 BGB) | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Umfassende Rückbaupflicht | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Umlage von Sonderumlagen und Instandhaltungsrücklagen | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Umlegung von Modernisierungskosten ohne Instandsetzungsanteil | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Unbeschränkte Verrechnung der Kaution | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Versicherungsbeiträge einschließlich Rechtsschutz | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Verwaltungskostenpauschale | 1 |
| `tenancy_deposit_repair` | `mietvertrag` | Verwaltungskostenpauschale als Betriebskosten | 1 |
| `tenancy_operating_cost_transparency` | `mietvertrag` | Ausschluss von Einsichtsrechten in Abrechnungen | 1 |
| `tenancy_operating_cost_transparency` | `mietvertrag` | Nicht ausgewiesener Möblierungszuschlag | 1 |
| `tenancy_termination_imbalance` | `mietvertrag` | Eigenbedarfskündigung mit pauschalem Bedarfsvorbehalt | 1 |
| `tenancy_use_restriction` | `mietvertrag` | Duldung einer Photovoltaikanlage | 1 |
| `tenancy_use_restriction` | `mietvertrag` | Generelles Untervermietungsverbot | 1 |
| `tenancy_use_restriction` | `mietvertrag` | Unterschiedsloses Tierhaltungsverbot | 1 |
| `tenancy_use_restriction` | `mietvertrag` | Untervermietungsverbot ohne Versagungsgründe | 1 |
| `tenancy_use_restriction_deficit` | `mietvertrag` | Gewerbliche Nutzung nur mit Zustimmung des Vermieters | 1 |
| `tenancy_use_restriction_deficit` | `mietvertrag` | Kündigung zur anderweitigen Verwertung mit kurzer Frist | 1 |
| `tenancy_use_restriction_deficit` | `mietvertrag` | Ladeeinrichtung nur mit Zustimmung und Rückbaupflicht | 1 |
| `tenancy_use_restriction_deficit` | `mietvertrag` | Nutzung nur durch Mieter und Angehörige | 1 |
| `tenancy_use_restriction_deficit` | `mietvertrag` | Verbot der Kurzzeitvermietung an Reisende | 1 |
| `tenancy_use_restriction_deficit` | `mietvertrag` | Werbeanlagen nur mit widerruflicher Zustimmung | 1 |
| `third_party_indemnity` | `arbeitsvertrag` | Verschuldensunabhängige Arbeitnehmerfreistellung (§ 307 BGB) | 1 |
| `third_party_indemnity` | `arbeitsvertrag` | Verschuldensunabhängige Freistellung durch den Arbeitnehmer | 1 |
| `third_party_indemnity` | `b2b_agb` | Freistellung von Bußgeldern | 1 |
| `third_party_indemnity` | `b2b_agb` | Verschuldensunabhängige Drittfreistellung | 2 |
| `third_party_indemnity` | `dach_varianten` | Verschuldensunabhängige Drittfreistellung | 1 |
| `third_party_indemnity` | `en_law_msa_sow_dpa` | Verschuldensunabhängige Freistellung (englischsprachig) | 1 |
| `third_party_indemnity` | `en_law_msa_sow_dpa` | Verteidigungs- und Freistellungspflicht des Kunden (englischsprachig) | 1 |
| `third_party_indemnity` | `mietvertrag` | Freistellung von Ansprüchen Dritter | 1 |
| `third_party_indemnity` | `werkvertrag_kaufvertrag` | Verschuldensunabhängige Drittfreistellung | 1 |
| `transaction_price_determination_deficit` | `anteilskauf_spa` | Change-of-Control-Zahlung an den Verkäufer | 1 |
| `transaction_price_determination_deficit` | `anteilskauf_spa` | Einseitig steuerbares Earn-out | 1 |
| `transaction_price_determination_deficit` | `anteilskauf_spa` | Verbindliches Schiedsgutachten des Verkäufers zum Kaufpreiszuschlag | 1 |
| `transaction_protection_deficit` | `anteilskauf_spa` | Auflagen der Fusionskontrolle zulasten des Veräußerers | 1 |
| `transaction_protection_deficit` | `anteilskauf_spa` | Aufrechnungsverbot im Anteilskaufvertrag | 1 |
| `transaction_protection_deficit` | `anteilskauf_spa` | Aufschiebende Bedingung mit Frist über ein Jahr | 1 |
| `transaction_protection_deficit` | `anteilskauf_spa` | Grundloser Rücktrittsvorbehalt des Käufers | 1 |
| `transaction_protection_deficit` | `anteilskauf_spa` | Kaufpreisverwahrung mit einseitigem Offenhalten | 1 |
| `transaction_protection_deficit` | `anteilskauf_spa` | Unwiderrufliche Übertragungsvollmacht des Verkäufers | 1 |
| `transaction_warranty_limitation_deficit` | `anteilskauf_spa` | Garantien nur bei positiver Kenntnis des Verkäufers | 1 |
| `transaction_warranty_limitation_deficit` | `anteilskauf_spa` | Kumulierte Bagatellgrenze, Freigrenze und Haftungsobergrenze | 1 |
| `transaction_warranty_limitation_deficit` | `anteilskauf_spa` | No-reliance-Klausel mit Rechtsbehelfsbeschränkung | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Anreise zum Flughafen auf Kosten des Reisenden | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Anzahlung von dreißig Prozent bei Buchung | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Einreisedokumente auf Verantwortung des Reisenden | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Einseitige Streichung zugesagter Zusatzoptionen | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Erstattung erst nach Abschluss des Insolvenzverfahrens | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Erstattung erst nach achtwöchiger Prüfung | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Haftungsausschluss für Fremdleistungen | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Mängelanzeige nur am Urlaubsort | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Restzahlung vor Aushändigung des Sicherungsscheins | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Umbuchungsentgelt mit Rücktrittsfolge | 1 |
| `travel_terms_imbalance` | `reisevertrag` | Verspätungen dem Luftfrachtführer zugewiesen | 1 |
| `unilateral_change` | `arbeitsvertrag` | Einseitige Ausweitung der Arbeitszeit | 1 |
| `unilateral_change` | `arbeitsvertrag` | Einseitige Kürzung von Vergütungsbestandteilen | 1 |
| `unilateral_change` | `arbeitsvertrag` | Einseitiger Anpassungsvorbehalt | 1 |
| `unilateral_change` | `arbeitsvertrag` | Zustimmungsfiktion bei Änderungen | 1 |
| `unilateral_change` | `aufhebungs_abfindung` | Änderungsvorbehalt für Sonderzahlungen | 1 |
| `unilateral_change` | `b2b_agb` | § 308 Nr. 5 BGB — Kostenfreigabefiktion | 1 |
| `unilateral_change` | `b2b_agb` | Änderbarer Verhaltenskodex | 1 |
| `unilateral_change` | `b2b_agb` | Änderungsvorbehalt (§ 308 Nr. 4 BGB) | 1 |
| `unilateral_change` | `b2b_agb` | Einseitige Leistungsänderung ohne Minderungsrecht | 1 |
| `unilateral_change` | `b2b_agb` | Funktionsänderung ohne Minderungsrecht (§ 308 Nr. 4 BGB) | 1 |
| `unilateral_change` | `b2b_agb` | Genehmigung durch Weiternutzung (§ 308 Nr. 5 BGB) | 1 |
| `unilateral_change` | `b2b_agb` | Kostenfreigabefiktion (§ 308 Nr. 5 BGB) | 1 |
| `unilateral_change` | `b2b_agb` | Kostenfreigabefiktion bis zwanzig Prozent | 1 |
| `unilateral_change` | `b2b_agb` | Leistungsbestimmung nach billigem Ermessen (§ 308 Nr. 4 BGB) | 1 |
| `unilateral_change` | `b2b_agb` | Zustimmungsfiktion durch Schweigen | 1 |
| `unilateral_change` | `b2c_agb` | Änderungsvorbehalt mit Weiternutzung | 1 |
| `unilateral_change` | `b2c_agb` | Preis- und Leistungsanpassung mit Genehmigungsfiktion | 1 |
| `unilateral_change` | `b2c_agb` | Tarifbeschreibung als unkontrollierbare Hauptleistung | 1 |
| `unilateral_change` | `b2c_agb` | Weiternutzungsfiktion | 1 |
| `unilateral_change` | `b2c_agb` | Zustimmungsfiktion | 1 |
| `unilateral_change` | `b2c_agb` | Zustimmungsfiktion durch Schweigen (§ 308 Nr. 5 BGB) | 1 |
| `unilateral_change` | `bausparvertrag` | Einseitige Erhöhung der Bausparsumme | 1 |
| `unilateral_change` | `dach_varianten` | Kostenfreigabefiktion bei Budgetüberschreitung | 1 |
| `unilateral_change` | `dach_varianten` | Mietzinsanpassung und Anfechtungsverzicht (Art. 269a OR) | 1 |
| `unilateral_change` | `en_law_msa_sow_dpa` | Einseitige Vertragsänderung durch Veröffentlichung | 1 |
| `unilateral_change` | `en_law_msa_sow_dpa` | Vorrang der SOW und einseitige Änderung | 1 |
| `unilateral_change` | `franchisevertrag` | Einseitig änderbares Systemhandbuch | 1 |
| `unilateral_change` | `gesellschaftsvertrag` | Einseitiger Änderungsvorbehalt bei der Pensionszusage | 1 |
| `unilateral_change` | `gesellschaftsvertrag` | Einseitiger Änderungsvorbehalt für den Gesellschaftsvertrag | 1 |
| `unilateral_change` | `gesellschaftsvertrag` | Schweigen als Zustimmung zu geänderter Gewinnverteilung | 1 |
| `unilateral_change` | `kommission` | Einseitige Änderung des Provisionssatzes mit Zustimmungsfiktion | 1 |
| `unilateral_change` | `leasingvertrag` | Einseitige Anpassung der Leasingraten | 1 |
| `unilateral_change` | `leasingvertrag` | Zinsgleitklausel ohne überprüfbaren Maßstab | 1 |
| `unilateral_change` | `lizenz_saas_nda` | Einverständnis durch Anmeldung im Portal | 1 |
| `unilateral_change` | `lizenz_saas_nda` | Funktionsentkernung ohne Minderungsrecht | 1 |
| `unilateral_change` | `mietvertrag` | Anpassung der Nutzungszeiten durch den Vermieter | 1 |
| `unilateral_change` | `mietvertrag` | Ausschluss der Minderung des Mietzinses | 1 |
| `unilateral_change` | `mietvertrag` | Einseitige Änderung der Hausordnung mit Zustimmungsfiktion | 1 |
| `unilateral_change` | `mietvertrag` | Einseitige Änderungsklausel für Klarstellungen | 1 |
| `unilateral_change` | `mietvertrag` | Einseitiges Leistungsänderungsrecht des Vermieters | 1 |
| `unilateral_change` | `mietvertrag` | Stellplatz nur leihweise ohne Zuweisungsanspruch | 1 |
| `unilateral_change` | `mietvertrag` | Umlageschlüssel nach Ermessen des Vermieters | 1 |
| `unilateral_change` | `pflege_behandlungsvertrag` | Heimentgelt per Zustimmungsfiktion | 1 |
| `unilateral_change` | `telekommunikationsvertrag` | Einseitige Tarifänderung mit Zustimmungsfiktion | 1 |
| `unilateral_change` | `werkvertrag_kaufvertrag` | Änderung des Leistungsverzeichnisses durch den Auftragnehmer | 1 |
| `unilateral_change` | `werkvertrag_kaufvertrag` | Einseitige Änderung der Spezifikationen | 1 |
| `unilateral_code_of_conduct_deficit` | `b2b_agb` | Einseitig änderbarer Verhaltenskodex mit Kündigungsfolge | 1 |
| `unilateral_code_of_conduct_deficit` | `lizenz_saas_nda` | Kündigung wegen Verstoßes gegen Verhaltenskodex | 1 |
| `unilateral_convenience_termination` | `b2b_agb` | Ordentliches Kündigungsrecht nur für den Anbieter | 2 |
| `unilateral_convenience_termination` | `b2c_agb` | Einseitiges Kündigungsrecht | 1 |
| `unilateral_convenience_termination` | `dach_varianten` | Einseitige Auflösung und Ausschluss des Ersatzes zur Unzeit | 1 |
| `unilateral_convenience_termination` | `insolvenzplan_starug` | Stillhaltezusage mit einseitigem Beendigungsrecht | 1 |
| `unilateral_convenience_termination` | `lizenz_saas_nda` | Einseitiges ordentliches Kündigungsrecht | 1 |
| `unilateral_convenience_termination` | `werkvertrag_kaufvertrag` | Einseitiges ordentliches Kündigungsrecht | 1 |
| `unilateral_instruction` | `bausparvertrag` | Kosten der Nachbelehnung | 1 |
| `unreasonable_audit` | `arbeitsvertrag` | Jederzeitige Auswertung dienstlicher Systeme | 1 |
| `unreasonable_audit` | `aufhebungs_abfindung` | Prüfungsrecht ohne Vorankündigung | 1 |
| `unreasonable_audit` | `b2b_agb` | Unangekündigtes Auditrecht mit Kostenabwälzung | 1 |
| `unreasonable_audit` | `en_law_msa_sow_dpa` | Auditrecht jederzeit ohne Ankündigung | 1 |
| `unreasonable_audit` | `lizenz_saas_nda` | Auditrecht ohne Vorankuendigung auf Kundenkosten | 1 |
| `unreasonable_audit` | `lizenz_saas_nda` | Lizenzprüfung durch Systemabfragen | 1 |
| `unreasonable_audit` | `mietvertrag` | Besichtigungsrecht ohne Vorankündigung | 1 |
| `unreasonable_audit` | `mietvertrag` | Jederzeitiger Zutritt zu Ablesevorrichtungen | 1 |
| `unreasonable_audit` | `werkvertrag_kaufvertrag` | Jederzeitiges Kontrollrecht auf Kosten des Bestellers | 1 |
| `unverbindliche_sla_falle` | `b2b_agb` | Unverbindliche Verfügbarkeitszusage | 1 |
| `unverbindliche_sla_falle` | `b2c_agb` | Dienstverfügbarkeit | 1 |
| `unverbindliche_sla_falle` | `b2c_agb` | Verfügbarkeitszusage | 1 |
| `unverbindliche_sla_falle` | `lizenz_saas_nda` | Scheingarantie Verfuegbarkeit | 1 |
| `unverbindliche_sla_falle` | `werkvertrag_kaufvertrag` | Unverbindlicher Liefertermin | 1 |
| `vicarious_agents` | `aufhebungs_abfindung` | Haftung für Erfüllungsgehilfen nur bei Auswahlverschulden | 1 |
| `vicarious_agents` | `b2b_agb` | Erfüllungsgehilfen nur Auswahlverschulden | 1 |
| `vicarious_agents` | `b2b_agb` | Freizeichnung für Erfüllungsgehilfen (§ 278 BGB) | 1 |
| `vicarious_agents` | `b2b_agb` | Haftung für Erfüllungsgehilfen nur bei Auswahlverschulden | 1 |
| `vicarious_agents` | `b2b_agb` | Haftungsausschluss für Subunternehmer | 1 |
| `vicarious_agents` | `dach_varianten` | Freizeichnung für Hilfspersonen und Unterakkordanten | 1 |
| `vicarious_agents` | `dach_varianten` | Haftung nur für Auswahlverschulden bei Hilfspersonen (Art. 101 OR) | 1 |
| `vicarious_agents` | `en_law_msa_sow_dpa` | Freizeichnung für Erfüllungsgehilfen und Subunternehmer | 1 |
| `vicarious_agents` | `gesellschaftsvertrag` | Haftung für Erfüllungsgehilfen nur bei Auswahlverschulden | 1 |
| `vicarious_agents` | `lizenz_saas_nda` | Auswahlverschulden bei Erfüllungsgehilfen | 1 |
| `vicarious_agents` | `mietvertrag` | Beschränkung der Erfüllungsgehilfenhaftung | 1 |
| `vicarious_agents` | `werkvertrag_kaufvertrag` | Haftung nur bei Auswahlverschulden | 1 |
| `warranty_exclusion` | `b2c_agb` | Aktualisierungspflicht fuer digitale Produkte abbedungen | 1 |
| `warranty_exclusion` | `b2c_agb` | Beschränkung auf Scheingarantie (§ 479 BGB) | 1 |
| `warranty_exclusion` | `b2c_agb` | Garantieabwicklung über Hersteller | 1 |
| `warranty_exclusion` | `b2c_agb` | Haltbarkeitsgarantie | 1 |
| `warranty_exclusion` | `b2c_agb` | Haltbarkeitsgarantie entwertet | 1 |
| `warranty_exclusion` | `b2c_agb` | Scheingarantie | 1 |
| `warranty_exclusion` | `b2c_agb` | Unverbindliche Haltbarkeitsangabe | 1 |
| `warranty_exclusion` | `b2c_agb` | Verkürzte Garantiefrist | 1 |
| `warranty_exclusion` | `b2c_agb` | Werbeaussagen ohne Zusicherung | 1 |
| `warranty_exclusion` | `mietvertrag` | Minderungsausschluss bei Mängeln | 1 |
| `warranty_exclusion` | `reisevertrag` | Minderung auf den anteiligen Tagespreis beschränkt | 1 |
| `warranty_exclusion` | `werkvertrag_kaufvertrag` | Entwertete selbstständige Garantie | 1 |
| `withdrawal_restriction` | `b2c_agb` | Erlöschen des Widerrufsrechts | 1 |
| `withdrawal_restriction` | `b2c_agb` | Rückabwicklungspauschale | 1 |
| `withdrawal_restriction` | `b2c_agb` | Rücksendekosten | 1 |
| `withdrawal_restriction` | `b2c_agb` | Verbundener Vertrag | 1 |
| `withdrawal_restriction` | `b2c_agb` | Verkürzung der Widerrufsfrist (§ 355 BGB) | 1 |
| `withdrawal_restriction` | `b2c_agb` | Verzicht auf das Widerrufsrecht (§ 312g BGB) | 1 |
| `withdrawal_restriction` | `b2c_agb` | Vorzeitiger Leistungsbeginn | 1 |
| `withdrawal_restriction` | `b2c_agb` | Wertersatz | 1 |
| `withdrawal_restriction` | `b2c_agb` | Wertersatz bei Teilnutzung | 1 |
| `withdrawal_restriction` | `b2c_agb` | Widerrufsausschluss bei digitalen Inhalten | 1 |
| `withdrawal_restriction` | `b2c_agb` | Widerrufsbelehrung | 1 |
| `withdrawal_restriction` | `b2c_agb` | Widerrufsform | 1 |
| `withdrawal_restriction` | `b2c_agb` | Widerrufsfrist | 1 |
| `withdrawal_restriction` | `b2c_agb` | Widerrufsfrist ohne Belehrung | 1 |
| `withdrawal_restriction` | `b2c_agb` | Widerrufsverzicht gegen Sofortrabatt | 1 |
| `written_form_trap` | `anteilskauf_spa` | Beurkundungserfordernis auch für Nebenabreden | 1 |
| `written_form_trap` | `arbeitsvertrag` | Erschwerte Kündigungsform | 1 |
| `written_form_trap` | `arbeitsvertrag` | Kündigung nur per Einschreiben mit Rückschein | 1 |
| `written_form_trap` | `arbeitsvertrag` | Qualifizierte Schriftformklausel | 1 |
| `written_form_trap` | `aufhebungs_abfindung` | Ausschluss mündlicher Nebenabreden | 1 |
| `written_form_trap` | `aufhebungs_abfindung` | Erschwerte Form für Erklärungen | 1 |
| `written_form_trap` | `b2b_agb` | Ausschluss der Textform (§ 309 Nr. 13 BGB) | 1 |
| `written_form_trap` | `b2b_agb` | Doppelte Schriftformklausel | 1 |
| `written_form_trap` | `b2b_agb` | Kündigung per Einschreiben mit Rückschein | 2 |
| `written_form_trap` | `b2b_agb` | Kündigungserschwerung per Rückschein (§ 309 Nr. 13 BGB) | 1 |
| `written_form_trap` | `b2b_agb` | Schriftform unter Ausschluss der Textform | 1 |
| `written_form_trap` | `b2c_agb` | Doppelte Schriftformklausel | 1 |
| `written_form_trap` | `b2c_agb` | Kündigungsform | 1 |
| `written_form_trap` | `b2c_agb` | Widerruf nur per Einschreiben | 1 |
| `written_form_trap` | `dach_varianten` | Doppelte Schriftformklausel | 1 |
| `written_form_trap` | `dach_varianten` | Formerfordernis für die Aufkündigung | 1 |
| `written_form_trap` | `gesellschaftsvertrag` | Doppelte Schriftformklausel | 1 |
| `written_form_trap` | `gesellschaftsvertrag` | Notariell beglaubigte Form für Gesellschaftererklärungen | 1 |
| `written_form_trap` | `lizenz_saas_nda` | Erschwerte Kündigungsform | 1 |
| `written_form_trap` | `lizenz_saas_nda` | Unwirksamkeit mündlicher Nebenabreden | 1 |
| `written_form_trap` | `mietvertrag` | Ausschluss von Textform und elektronischer Form | 1 |
| `written_form_trap` | `mietvertrag` | Kündigung nur per Einschreiben mit Rückschein | 1 |
| `written_form_trap` | `mietvertrag` | Kündigung per Einschreiben mit Rückschein und Ausschluss der Textform | 1 |
| `written_form_trap` | `mietvertrag` | Langzeitmiete ohne Schriftform mit Bindungswirkung | 1 |
| `written_form_trap` | `mietvertrag` | Nachweisform für Mängelanzeigen des Mieters | 1 |
| `written_form_trap` | `versicherungsvertrag` | Ausschließlich elektronischer Versicherungsschein mit Zugangsfiktion | 1 |

## Zugeteilt, aber blind — Regel vorhanden, reagiert nicht auf die Formulierung

Diese 0 Klauseln (0% aller Klauseln mit beanspruchter Regel) benennen eine Regel fuer ihren Klauseltyp, die auf ihre konkrete Formulierung nicht reagiert. Sie zaehlen nicht als abgedeckt.

| id | Dokumentfamilie | Klauseltyp | beanspruchter Detektor | Fremdtreffer |
|---|---|---|---|---|

## Als Abdeckungsluecke gefuehrt, aber mit Fremdtreffer

| id | Dokumentfamilie | Klauseltyp | Fremdtreffer |
|---|---|---|---|---|
| `dach-011` | `dach_varianten` | Erhaltungs- und Verbesserungspflichten des Mieters | tenancy_deposit_repair |
| `dach-016` | `dach_varianten` | Weitergabe- und Untermietverbot | tenancy_use_restriction |
| `dach-027` | `dach_varianten` | Verzicht auf Ansprüche aus missbräuchlicher Auflösung | statute_of_limitations |
| `dach-038` | `dach_varianten` | Betriebskostenpauschale ohne Abrechnung | tenancy_deposit_repair |
| `nodet-014` | `b2c_agb` | Sprachklausel mit Vorrang der englischen Fassung | language_control_deficit |
| `spt-026` | `telekommunikationsvertrag` | Datenrate bis zu ohne Mindestbandbreite | unilateral_change |
| `sweep308-020` | `en_law_msa_sow_dpa` | Unilateral amendment by posting (englischsprachig) | unilateral_change |

