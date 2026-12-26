import test from "node:test";
import assert from "node:assert/strict";
import { analyzeContract } from "../src/analyze.js";
import { loadDatabase } from "../src/clausedb.js";

const cases = [
  ["agency_commission_exclusion", "Ein Direktauftrag eines Kunden aus dem zugewiesenen Gebiet begründet keine Provision.", "Der Handelsvertreter erhält keine Provision für die Vermittlung von Versicherungen, die nicht zum Vertragsgegenstand gehören."],
  ["agency_goodwill_waiver", "Nach dem Vertragsende besteht kein Anspruch auf Ausgleich für den aufgebauten Kundenstamm.", "Ein gesetzlicher Ausgleichsanspruch nach § 89b HGB bleibt unberührt."],
  ["international_data_processing", "Personenbezogene Daten werden auf Servern außerhalb der Europäischen Union verarbeitet.", "Personenbezogene Daten werden ausschließlich innerhalb des Europäischen Wirtschaftsraums verarbeitet."],
  ["mandatory_expert_determination", "Bei Rechnungsstreitigkeiten wird zunächst ein Sachverständigenverfahren durchgeführt. Die Kosten des Verfahrens sind vom Kunden vorzustrecken; der Rechtsweg ist erst nach Abschluss eröffnet.", "Die Parteien können vor einem Gerichtsverfahren freiwillig einen unabhängigen Sachverständigen konsultieren; jede Partei trägt ihre Kosten selbst."],
  ["service_credit_forfeiture", "Werden kritisch eingestufte Aktualisierungen nicht binnen 24 Stunden eingespielt, entfällt der Anspruch auf vereinbarte Gutschriften.", "Sicherheitsupdates werden zeitnah installiert. Bereits erworbene Service-Gutschriften bleiben davon unberührt."],
  ["early_termination_charge", "Bei vorzeitiger Beendigung schuldet der Besteller eine pauschale Abstandszahlung von 25 Prozent der offenen Vergütung.", "Bei ordnungsgemäßer Beendigung fällt keine zusätzliche Zahlung an; nachgewiesene Schäden bleiben nach Gesetz ersatzfähig."],
  ["maintenance_conditional_shutdown", "Der Auftragnehmer darf die Anlage nach zwei Jahren abschalten, wenn kein Wartungsvertrag abgeschlossen wurde.", "Ein Wartungsvertrag kann zusätzlich abgeschlossen werden; sein Fehlen berechtigt nicht zur Abschaltung der Anlage."],
  ["contract_transfer_without_consent", "Der Vertrag kann ohne Zustimmung des Kunden auf einen Dritten übertragen werden.", "Eine Übertragung bedarf der vorherigen schriftlichen Zustimmung des Kunden; ohne Zustimmung bleibt der Vertrag unberührt."],
  ["handover_fee", "Die Herausgabe des Quellcodes erfolgt nur gegen Zahlung einer Ablösegebühr.", "Der Quellcode wird nach Vertragsende ohne zusätzliches Entgelt herausgegeben."],
  ["withdrawal_restriction", "Bei Widerruf behält der Verkäufer eine pauschale Bearbeitungsgebühr ein.", "Bei Widerruf werden alle Zahlungen innerhalb von 14 Tagen erstattet; gesetzliche Rücksendekosten bleiben unberührt."],
  ["renovation_obligation", "Der Mieter muss unabhängig vom Grad der Abnutzung sämtliche Mieträume neu streichen und tapezieren.", "Schönheitsreparaturen sind nach dem tatsächlichen Bedarf und dem Zustand bei Übergabe auszuführen."],
  ["third_party_use_ban", "Dem Leasingnehmer ist untersagt, das Fahrzeug durch Ehegatten führen zu lassen.", "Der Leasingnehmer darf das Fahrzeug mit Zustimmung an Familienangehörige überlassen."],
  ["waiver_fiction", "Verzichtet der Kunde einmal, gilt dies als endgültiger Rechtsverzicht für alle künftigen Fälle.", "Ein einmaliger Verzicht auf eine Frist lässt gesetzliche Rechte unberührt."],
  ["abandoned_property_forfeiture", "Zurückgelassene Gegenstände gehen sofort entschädigungslos in das Eigentum des Betreibers über.", "Zurückgelassene Gegenstände werden nach Ankündigung und angemessener Frist gegen Kostenerstattung herausgegeben."],
  ["success_fee_without_causation", "Der Kunde schuldet eine Erfolgsprovision, gleich aus welchem Grund der Umsatz steigt.", "Eine Erfolgsprovision fällt nur bei nachweislich vermittelten Verträgen an."],
  ["price_parity", "Dem Händler ist untersagt, seine Waren auf anderen Plattformen zu einem günstigeren Preis anzubieten.", "Der Händler bestimmt seine Preise auf allen Kanälen selbst."],
  ["exclusive_dealing", "Der Auftraggeber verpflichtet sich, sämtliche künftigen Standorte ausschließlich durch den Anbieter bewachen zu lassen.", "Der Auftraggeber kann weitere Standorte nach eigenem Ermessen beauftragen."],
  ["landlord_lien", "Der Vermieter hat ein Pfandrecht an sämtlichen Einrichtungsgegenständen ohne gerichtlichen Titel.", "Ein Pfandrecht besteht nur an Sachen, die der Vermieter rechtmäßig in Besitz genommen hat."],
  ["litigation_cost_shift", "Unabhängig vom Ausgang trägt der Kunde sämtliche Kosten beider Parteien.", "Jede Partei trägt ihre Kosten; bei Obsiegen erstattet die Gegenseite die gesetzlichen Kosten."],
  ["employment_unwaivable_right", "Der Arbeitnehmer muss die Kosten der Weiterbildung zurückzahlen, wenn er innerhalb von drei Jahren kündigt, unabhängig vom Grund.", "Weiterbildungskosten werden vom Arbeitgeber getragen; eine Rückzahlung ist nicht vereinbart."],
  ["tenancy_deposit_repair", "Der Mieter leistet eine Kaution von vier Nettokaltmieten; eine Verzinsung ist nicht vorgesehen.", "Die Kaution beträgt drei Nettokaltmieten und wird verzinst."],
  ["consumer_ordering_deficit", "Der Bestellbutton trägt die Beschriftung „Weiter“ und lässt die Zahlungspflicht nicht erkennen.", "Der Bestellbutton ist mit „Jetzt kaufen“ beschriftet und weist die Zahlungspflicht aus."],
  ["arbitration_access_barrier", "Der Kunde muss die gesamten Schiedskosten unabhängig vom Ausgang vorstrecken.", "Die Schiedskosten werden nach Obsiegen und Unterliegen verteilt."],
  ["withdrawal_restriction", "Das Widerrufsrecht erlischt, wenn die Ware nicht innerhalb von 14 Tagen zurückgesendet wird.", "Der Verbraucher hat 14 Tage Widerrufsrecht; die gesetzlichen Rücksendekosten trägt er."],
  ["warranty_exclusion", "Die Haltbarkeitsgarantie gilt nur bei Registrierung und jährlicher Wartung; Verschleiß und Folgeschäden sind ausgenommen.", "Die Garantie gilt unabhängig von einer Registrierung; die gesetzliche Mängelhaftung bleibt unberührt."],
  ["consumer_ordering_deficit", "Die Versandkosten und weitere Preisbestandteile werden erst nach der Bestellung per E-Mail mitgeteilt.", "Der Gesamtpreis einschließlich Versandkosten wird vor der Bestellung angezeigt."],
  ["data_grant", "Der Anbieter darf Interessen, Standortdaten und Nutzungshäufigkeiten nutzen, um anderen werbenden Unternehmen Zielgruppenprofile anzubieten.", "Der Anbieter verarbeitet die Daten ausschließlich zur Erfüllung des Vertrags."],
  ["data_processing_deficit", "Die Bonitätsprüfung erfolgt automatisiert; eine Erläuterung der Entscheidung oder eine Überprüfung durch eine natürliche Person ist nicht vorgesehen.", "Bei der automatisierten Bonitätsprüfung kann der Kunde eine Erläuterung und eine menschliche Überprüfung verlangen."],
  ["liability", "The Supplier's total aggregate liability is capped at the fees paid in the three months before the claim, and this applies even to gross negligence.", "The Supplier remains fully liable for gross negligence and wilful misconduct; the ordinary cap applies only to simple negligence."],
  ["data_grant", "Provider may collect technical and usage data from the Customer environment and use it for product development and benchmarking.", "Provider processes aggregated service metrics that contain no Customer Data solely to operate the service."],
  ["data_processing_deficit", "Processor may engage sub-processors without prior notice and the Customer waives any right to object.", "Processor names each sub-processor in advance and the Customer may object on data-protection grounds."],
  ["unilateral_change", "Provider may update these terms by posting a revised version on its website, and continued use constitutes acceptance.", "Provider may amend these terms only with the Customer's prior written agreement."],
  ["asymmetric_termination", "Provider may terminate the agreement for convenience on thirty days' notice; Customer may not terminate for convenience before the end of the term.", "Either party may terminate for convenience on thirty days' written notice."],
  ["data_lockin", "A data retrieval fee of 5,000 EUR is payable before the Customer's export is released.", "The Customer may export all data in a standard format at no charge during and after the term."],
  ["early_termination_charge", "If a change of control occurs, Provider may terminate and charge the fees for the remainder of the term.", "A change of control does not trigger a termination fee; the Customer may continue the agreement."],
  ["service_credit_forfeiture", "The delay credit is the Customer's sole compensation and no other claim may be asserted for late delivery.", "The delay credit is without prejudice to the Customer's statutory damages claims."],
  ["burden_of_proof", "Customer shall reimburse travel expenses at a flat daily rate without substantiating the actual costs.", "Travel expenses are reimbursed against receipts up to the agreed cap."],
  ["unreasonable_audit", "Provider may inspect the Customer's premises and books at any time without prior notice.", "Provider may audit the Customer once per year on ten business days' notice during business hours."],
  ["arbitration_access_barrier", "Alle Streitigkeiten entscheidet ein Schiedsgericht; der Antragsteller leistet einen Kostenvorschuss von 25.000 EUR.", "Die Schiedskosten werden nach Obsiegen und Unterliegen verteilt; ein Vorschuss ist nicht erforderlich."],
  ["excessive_survival", "The confidentiality restrictions continue after termination without any time limitation.", "The confidentiality restrictions continue for three years after termination."],
  ["employment_unwaivable_right", "Die Leistungszulage kann jederzeit ohne Angabe von Gründen widerrufen werden; ein Anspruch für die Zukunft besteht nicht.", "Die Leistungszulage kann nur aus sachlichem Grund und mit vier Wochen Vorankündigung angepasst werden."],
  ["statute_of_limitations", "Gutscheine verfallen nach zwölf Monaten; eine Barauszahlung oder Verlängerung ist ausgeschlossen.", "Gutscheine behalten ihre Gültigkeit; eine Barauszahlung ist nach den gesetzlichen Regeln möglich."],
  ["statute_of_limitations", "Ansprüche des Kunden sind innerhalb von 30 Tagen nach Kenntnis schriftlich geltend zu machen; andernfalls erlöschen sie.", "Für Ansprüche gilt die gesetzliche Verjährungsfrist von drei Jahren."],
  ["withdrawal_restriction", "Der Kunde erhält einen Sofortrabatt und verzichtet im Gegenzug auf sein Widerrufsrecht.", "Der Sofortrabatt wird gewährt, ohne dass der Kunde auf sein Widerrufsrecht verzichtet."],
  ["employment_unwaivable_right", "Die bereitgestellte Dienstkleidung wird auf den gesetzlichen Mindestlohn angerechnet; eine gesonderte Vergütung erfolgt nicht.", "Dienstkleidung wird unentgeltlich gestellt; der Mindestlohn wird gesondert und vollständig ausgezahlt."],
  ["employment_unwaivable_right", "Der Urlaubsanspruch verfällt am Jahresende; ein Hinweis des Arbeitgebers auf den Verfall ist nicht erforderlich.", "Der Arbeitgeber weist rechtzeitig auf den Verfall hin; nicht genommener Urlaub wird übertragen."],
  ["tenancy_deposit_repair", "Der Mieter trägt die Reparaturkosten für Installationsgegenstände bis zu 300 EUR je Einzelfall; eine Jahresobergrenze ist nicht vereinbart.", "Der Mieter trägt Kleinreparaturen bis 100 EUR je Einzelfall, höchstens 8 Prozent der Jahresmiete."],
  ["tenancy_deposit_repair", "Der Mieter renoviert die Wohnung nach drei Jahren, nach fünf Jahren und nach sieben Jahren unabhängig vom Zustand.", "Der Mieter trägt Kleinreparaturen bis 100 EUR je Einzelfall, höchstens 8 Prozent der Jahresmiete."],
  ["statute_of_limitations", "Gutscheine verfallen vier Wochen nach Ausstellung; eine Barauszahlung oder Verlängerung ist ausgeschlossen.", "Gutscheine sind drei Jahre gültig; eine Barauszahlung ist nach den gesetzlichen Regeln möglich."],
  ["liability", "Der Kunde verpflichtet sich, ausschließlich positive Bewertungen abzugeben; für jede öffentliche negative Bewertung wird eine Aufwandsentschädigung fällig.", "Der Kunde darf öffentlich Kritik äußern; eine Aufwandsentschädigung für Bewertungen ist nicht vereinbart."],
  ["salvatorische_klausel_falle", "Unwirksame Bestimmungen werden durch die Regelung ersetzt, die der Verwender nach billigem Ermessen für angemessen hält.", "Unwirksame Bestimmungen werden durch die gesetzlichen Vorschriften ersetzt; im Übrigen bleibt der Vertrag wirksam."],
  ["consumer_ordering_deficit", "Aktionspreise gelten nur für die ausgewiesene Restmenge; eine Nachlieferung zum Aktionspreis ist nicht geschuldet.", "Aktionspreise gelten für alle Bestellungen, solange der Vorrat reicht; eine Nachlieferung erfolgt zum regulären Preis."],
  ["consumer_ordering_deficit", "Mit dem Klick auf „Weiter“ kommt der Vertrag zustande; die Schaltfläche lässt die Zahlungspflicht nicht erkennen.", "Der Button „Jetzt kaufen“ weist vor dem Klick auf die Zahlungspflicht hin."],
  ["liability", "The cap applies to all claims, including breaches caused by the Provider's gross negligence.", "The cap does not apply to gross negligence or wilful misconduct."],
  ["non_compete", "During the Term and for eighteen months thereafter the Customer shall not develop or market any competing product anywhere in the world.", "The Customer may develop competing products after the Term; no worldwide restriction applies."],
  ["default_interest", "Overdue invoices bear interest of one and a half percent per month plus a late payment fee of fifty euro per reminder.", "Overdue invoices bear statutory interest; no additional late payment fee is charged."],
  ["assignment_restriction", "Neither party may assign this Agreement without the prior written consent of the other party.", "Either party may assign this Agreement to an affiliate without consent."],
  ["deemed_acceptance", "Deliverables are deemed accepted if the Customer does not raise written objections within five business days; acceptance is final.", "Deliverables are accepted only after the Customer's written sign-off; silence does not constitute acceptance."],
  ["data_lockin", "Personal data will be deleted only after payment of all outstanding invoices.", "Personal data is deleted at the end of the term regardless of any outstanding invoice."],
  ["price_parity", "Der Händler darf die Produkte Endkunden nicht unter dem vom Anbieter festgelegten Mindestverkaufspreis anbieten.", "Der Händler bestimmt seine Endkundenpreise selbst."],
  ["statute_of_limitations", "Ansprüche des Kunden verfallen, wenn sie nicht innerhalb von zwei Wochen nach Rechnungsstellung geltend gemacht werden.", "Für Ansprüche des Kunden gilt die gesetzliche Verjährungsfrist."],
  ["unilateral_change", "The Provider may modify these Terms by posting a revised version on its website.", "Amendments require the Customer's prior written consent."],
  ["commercial_agent_settlement_deficit", "Der Unternehmer behält zwanzig Prozent jeder Provision als Stornoreserve ein und belastet dem Handelsvertreter bereits ausgezahlte Provisionen zurück; für diese Rückbelastung wird kein Ausgleich gewährt.", "Der Handelsvertreter erhält eine monatliche Abrechnung, Einsicht in die Provisionsunterlagen und eine angemessene Delkredereprovision."],
  ["franchise_system_dependency", "Ein Gebietsschutz besteht nicht; die Franchisegeberin ist berechtigt, weitere Franchisenehmer im Umkreis von 500 Metern zuzulassen und selbst Kunden im Vertragsgebiet zu beliefern.", "Die Franchisegeberin legt Systemstandards transparent fest; der Franchisenehmer kann gleichwertige Waren frei beziehen."],
  ["logistics_custody_deficit", "Fracht- und Nebenkostenvorlagen werden mit einem pauschalen Aufschlag von fünfzehn Prozent abgerechnet; einzelne Vorlagen müssen nicht belegt werden, und der Nachweis eines geringeren Aufwands ist ausgeschlossen.", "Der Spediteur belegt Frachtvorlagen und trägt das Inventarrisiko nach den gesetzlichen Vorschriften."],
  ["consumer_credit_cost_transparency", "Wertet die Bank die gestellten Sicherheiten später als nicht mehr ausreichend, kann sie die sofortige Rückzahlung des gesamten Darlehens verlangen; eine Prüfung der Zumutbarkeit findet nicht statt.", "Die Bank weist Bearbeitungsentgelte, Versicherungen und Widerrufsfolgen vollständig aus; Sondertilgung bleibt zulässig."],
  ["travel_terms_imbalance", "Mängel sind ausschließlich gegenüber der örtlichen Reiseleitung unverzüglich anzuzeigen. Anzeigen, die nicht am Urlaubsort erhoben wurden, begründen keine Ansprüche; nach der Rückkehr ist jede Mängelrüge ausgeschlossen.", "Der Reiseveranstalter erstattet unverzüglich und trägt die gesetzliche Verantwortung für Fremdleistungen."],
  ["leasing_risk_allocation_deficit", "Der Leasingnehmer garantiert dem Leasinggeber einen Restwert; unterschreitet der Verwertungserlös diesen Betrag, gleicht der Leasingnehmer die Differenz unabhängig vom Zustand des Objekts aus.", "Der Leasinggeber trägt das Restwertrisiko; ein Mindererlös wird nicht auf den Leasingnehmer abgewälzt."],
  ["consumer_marketing_consent_deficit", "Mit Abschluss des Vertrages willigt der Kunde in Werbung per E-Mail und Telefon ein; die Einwilligung erstreckt sich auf sämtliche verbundenen Unternehmen.", "Der Kunde kann Werbung getrennt und jederzeit widerruflich zustimmen; die Einwilligung gilt nur für den benannten Anbieter."],
  ["consumer_ancillary_fee_deficit", "Für jede verspätete Zahlung berechnet der Anbieter eine Mahnpauschale; ein höherer Verzugsschaden bleibt vorbehalten, während der Nachweis eines geringeren Schadens dem Kunden vorbehalten bleibt.", "Bei Zahlungsverzug werden nur die gesetzlichen Verzugszinsen berechnet; eine Mahnpauschale ist nicht vorgesehen."],
  ["employment_severance_settlement_deficit", "Die Abfindung wird nur ausgezahlt, wenn der Arbeitnehmer auf eine Klage verzichtet und eine Ausgleichsquittung unterschreibt.", "Die Abfindung wird ohne Bedingung ausgezahlt; Klage und Ausgleichsquittung bleiben unberührt."],
  ["employment_variable_pay_clawback_deficit", "Das Weihnachtsgeld wird unter dem Vorbehalt gewährt, dass der Arbeitnehmer am 31. März noch beschäftigt ist; andernfalls ist es vollständig zurückzuzahlen.", "Das Weihnachtsgeld wird dem Arbeitnehmer ohne Rückzahlungsvorbehalt gewährt; ein Anspruch besteht auch bei späterem Ausscheiden."],
  ["employment_working_time_flexibility_deficit", "Der Arbeitgeber kann die Wochenarbeitszeit einseitig verkürzen; die Zustimmung des Arbeitnehmers ist nicht erforderlich.", "Die Wochenarbeitszeit bleibt unverändert; Überstunden werden vollständig erfasst und vergütet."],
  ["employment_fixed_term_deficit", "Die Befristung wird zweimal um zwölf Monate verlängert, ohne Angabe eines sachlichen Grundes.", "Die Befristung erfolgt mit sachlichem Grund; nach Ablauf besteht ein Anspruch auf Weiterbeschäftigung."],
  ["corporate_shareholder_exit_deficit", "Scheidet ein Gesellschafter aus, wird sein Geschäftsanteil zum hälftigen Buchwert abgefunden und stille Reserven bleiben außer Betracht.", "Die Abfindung wird zum Verkehrswert gezahlt; der Gesellschafter erhält eine nachvollziehbare Bewertung."],
  ["corporate_shareholder_governance_deficit", "Die Gesellschafter verpflichten sich, ihr Stimmrecht nach den Weisungen des Mehrheitsgesellschafters auszuüben.", "Die Gesellschafterversammlung entscheidet mit einfacher Mehrheit; Informationsrechte der Minderheit bleiben unberührt."],
  ["consumer_price_renewal_asymmetry", "Die Preisgarantie gilt nur für die ersten zwölf Monate; danach werden die Preise ohne Sonderkündigungsrecht neu festgelegt.", "Die Preise bleiben für die gesamte Laufzeit fest; Änderungen bedürfen der Zustimmung des Kunden."],
  ["consumer_stored_value_forfeiture_deficit", "Ein Restguthaben verfällt ersatzlos, wenn der Kunde nicht innerhalb von 30 Tagen die Auszahlung beantragt.", "Restguthaben wird nach Vertragsende vollständig ausgezahlt."],
  ["consumer_withdrawal_scope_deficit", "Es besteht kein Widerrufsrecht für standardisierte Anfertigungen.", "Der Verbraucher hat 14 Tage Widerrufsrecht; gesetzliche Ausnahmen bleiben unberührt."],
  ["commercial_agent_commission_territory_deficit", "Der Unternehmer kann den Provisionssatz einseitig ändern; der Handelsvertreter kann nicht widersprechen.", "Der Provisionssatz kann nur einvernehmlich geändert werden."],
  ["construction_acceptance_defect_deficit", "Die Verjährung von Mängelansprüchen wird durch Nachbesserungsverhandlungen nicht gehemmt.", "Die Verjährung wird durch Nachbesserungsverhandlungen gehemmt."],
  ["construction_payment_security_deficit", "Der Besteller leistet eine Anzahlung von 60 Prozent; eine Sicherheit wird nicht gestellt.", "Die Anzahlung wird durch eine Bankbürgschaft gesichert."],
  ["delivery_risk_allocation_deficit", "Die Gefahr geht bereits mit Bereitstellung der Ware in den Werkshallen auf den Besteller über; Transport und Lagerung trägt der Besteller.", "Die Gefahr geht erst mit Ablieferung beim Besteller über; Transport und Lagerung trägt der Lieferant."],
  ["consumer_post_term_lock_in_deficit", "Das Endgerät bleibt nach dem Vertragsende für andere Netze gesperrt; eine Entsperrung ist nur gegen Zahlung einer weiteren Gebühr möglich.", "Das Endgerät wird nach dem Vertragsende unverzüglich für andere Netze entsperrt."],
  ["share_transfer_control_deficit", "Die übrigen Gesellschafter haben ein Vorkaufsrecht, das innerhalb von zwei Wochen auszuüben ist.", "Das Vorkaufsrecht ist innerhalb von drei Monaten auszuüben; die Frist beginnt mit der Mitteilung."],
  ["distribution_restriction_deficit", "Der Händler darf Abnehmer außerhalb des Vertragsgebiets nicht beliefern; Direktgeschäfte des Herstellers bleiben vorbehalten.", "Der Händler darf Kunden außerhalb des Vertragsgebiets beliefern; Gebietsschutz besteht nicht."],
  ["consumer_credit_cost_transparency", "Solange sich der Darlehensnehmer mit zwei Raten in Rückstand befindet, belastet die Bank zusätzlich zum gesetzlichen Verzugszinssatz eine monatliche Verzugsgebühr von 25 Euro.", "Bei Zahlungsverzug berechnet die Bank ausschließlich den gesetzlichen Verzugszins; eine zusätzliche Verzugsgebühr ist nicht vorgesehen."],
  ["commercial_agent_settlement_deficit", "Übernimmt der Handelsvertreter die Einziehung der Kaufpreisforderungen, trägt er das Ausfallrisiko; eine Inkassoprovision wird nicht gewährt.", "Übernimmt der Handelsvertreter die Einziehung der Kaufpreisforderungen, erhält er eine angemessene Inkassoprovision; das Ausfallrisiko trägt der Unternehmer."],
  ["logistics_custody_deficit", "Der Lagerhalter ist nicht verpflichtet, das Lagergut zu versichern; die Versicherungsprämie trägt der Einlagerer.", "Der Lagerhalter versichert das Lagergut auf eigene Kosten; die Versicherungsprämie trägt er selbst."],
  ["employment_unwaivable_right", "Jede Nebentätigkeit bedarf der vorherigen Zustimmung des Arbeitgebers; die Zustimmung kann ohne Begründung verweigert werden.", "Jede Nebentätigkeit bedarf der vorherigen Zustimmung des Arbeitgebers; die Zustimmung kann nur aus sachlichem Grund verweigert werden."],
  ["construction_acceptance_defect_deficit", "Der Erwerber nimmt die Wohnung unter Vorbehalt aller gerügten Mängel ab und zahlt die restlichen fünf Prozent unabhängig von ihrer Beseitigung.", "Der Erwerber nimmt die Wohnung unter Vorbehalt der gerügten Mängel ab; die Restzahlung wird erst nach ihrer Beseitigung fällig."],
  ["performance_withholding_deficit", "Der Anbieter darf die Leistung ohne Angabe von Gründen verweigern; Ansprüche des Kunden sind auf die Nachholung beschränkt.", "Der Anbieter darf die Leistung nur bei wesentlichem Zahlungsverzug nach Mahnung und Frist aussetzen; nach Ausgleich wird sie sofort fortgesetzt."],
  ["software_escrow_deficit", "Der Quellcode wird nicht bei einem Treuhänder hinterlegt; bei Ausfall des Anbieters erhält der Kunde keinen Zugriff.", "Der Quellcode wird auf Kosten des Anbieters bei einem unabhängigen Treuhänder hinterlegt und bei Insolvenz herausgegeben."],
  ["construction_variation_authority_deficit", "Sonderwünsche werden nach Aufwand abgerechnet; eine Planungspauschale fällt auch dann an, wenn der Wunsch nicht ausgeführt wird.", "Sonderwünsche werden nur nach schriftlicher Bestätigung und tatsächlicher Ausführung nach Aufwand abgerechnet."],
  ["corporate_shareholder_burden_deficit", "Die Nachschusspflicht ist der Höhe nach unbegrenzt und kann durch Mehrheitsbeschluss ausgeweitet werden.", "Die Nachschusspflicht ist auf einen festen Betrag begrenzt; weitergehende Beiträge bedürfen der Zustimmung des Gesellschafters."],
  ["post_termination_customer_restriction_deficit", "Der Arbeitnehmer darf für achtzehn Monate nach Beendigung keine Kunden betreuen; ein Ausgleich wird nicht gewährt.", "Der Arbeitnehmer erhält für den zwölfmonatigen Kundenschutz eine angemessene Karenzentschädigung."],
  ["transaction_warranty_limitation_deficit", "Sämtliche Garantien des Verkäufers gelten nur bei positiver Kenntnis seiner Geschäftsleitung; eine Garantie ist nur dann verletzt, wenn die Unrichtigkeit dem Verkäufer bekannt war.", "Der Verkäufer gewährleistet die Richtigkeit der Garantien unabhängig von seiner Kenntnis; Bagatellgrenzen gelten nur für offengelegte Einzelpositionen."],
  ["transaction_price_determination_deficit", "Der Kaufpreiszuschlag wird von einem vom Verkäufer benannten Wirtschaftsprüfer verbindlich festgestellt; eine gerichtliche Überprüfung des Gutachtens ist ausgeschlossen.", "Der Kaufpreiszuschlag wird von einem gemeinsamen, unabhängigen Wirtschaftsprüfer festgestellt; gegen das Gutachten ist der Rechtsweg eröffnet."],
  ["post_termination_data_return_deficit", "Der Anbieter stellt bei Vertragsende nur die Stammdaten als Dateiexport bereit; Verlaufsdaten und Auswertungen werden nicht exportiert.", "Der Anbieter stellt alle Kundendaten einschließlich Verlaufsdaten und Auswertungen als maschinenlesbaren Export bereit und bestätigt die Löschung schriftlich."],
  ["green_claim_substantiation_deficit", "Der Anbieter bezeichnet seine Produkte als klimaneutral; die Angaben beruhen auf Kompensationsmaßnahmen, deren Wirksamkeit nicht nachgewiesen ist.", "Die Klimaneutralitätsangabe beruht auf einem nach ISO 14067 geprüften Fußabdruck; Prüfbericht und Kompensationsnachweise werden offengelegt."],
  ["unilateral_code_of_conduct_deficit", "Der Kunde verpflichtet sich zur Einhaltung des Verhaltenskodex; ein Verstoß berechtigt den Anbieter zur fristlosen Kündigung.", "Der Verhaltenskodex wird einvernehmlich fortentwickelt; ein Verstoß berechtigt erst nach Abmahnung und angemessener Frist zur Kündigung."],
  ["energy_supply_terms_deficit", "Der Messstellenbetrieb wird mit einem gesonderten Entgelt berechnet; die gesetzlichen Preisobergrenzen sind nicht anzuwenden.", "Der Messstellenbetrieb wird zu den gesetzlichen Preisobergrenzen abgerechnet; die Grundversorgung beginnt erst nach Mitteilung, und nach Ausgleich des Rückstands wird die Belieferung fortgesetzt."],
  ["insurance_coverage_forfeiture", "Verletzt der Versicherungsnehmer eine Obliegenheit, ist der Versicherer von der Leistung vollständig frei; auf den Nachweis der Kausalität wird ausdrücklich verzichtet.", "Bei einer Obliegenheitsverletzung bleibt der Versicherer nur leistungsfrei, wenn die Verletzung den Versicherungsfall kausal verursacht hat; die Kausalität wird im Einzelfall geprüft."],
  ["staffing_terms_deficit", "Das Arbeitsentgelt des Leiharbeitnehmers richtet sich nach dem Haustarifvertrag des Verleihers; ein Anspruch auf das Entgelt vergleichbarer Stammarbeitnehmer besteht nicht.", "Der Leiharbeitnehmer erhält nach der Einführungsphase das Entgelt vergleichbarer Stammarbeitnehmer; der Verleiher trägt die Arbeitgeberkosten vollständig."],
  ["medical_care_terms_deficit", "Die Aufklärung über Chancen und Risiken erfolgt ausschließlich durch die ausgehändigte Informationsbroschüre; ein persönliches Aufklärungsgespräch ist nicht vorgesehen.", "Die Aufklärung erfolgt in einem persönlichen Gespräch; die Broschüre ergänzt das Gespräch, ersetzt es aber nicht."],
  ["bauspar_terms_deficit", "Bei einem Tarifwechsel verringert sich das Bausparguthaben um einen Abschlag von zwei Prozent der Bausparsumme; ein Nachweis der dadurch entstandenen Kosten wird nicht geführt.", "Bei einem Tarifwechsel entstehen keine pauschalen Abschläge; tatsächlich nachgewiesene Kosten werden transparent abgerechnet."],
  ["insolvency_plan_deficit", "Der Gläubiger tritt mit seiner gesamten Forderung im Rang hinter alle übrigen Gläubiger zurück; eine Rückzahlung ist auch dann ausgeschlossen, wenn die Gesellschaft später wieder Gewinne erwirtschaftet.", "Der Rangrücktritt gilt nur für den Krisenzeitraum; bei nachhaltiger Besserung der Vermögensverhältnisse lebt die Forderung nach dem Besserungsschein wieder auf."],
  ["construction_terms_deficit", "Der Besteller verzichtet auf sein Recht zur jederzeitigen Kündigung des Werkvertrags nach § 648 BGB; eine Beendigung vor Fertigstellung ist nur gegen Zahlung der vollen vereinbarten Vergütung möglich.", "Das Kündigungsrecht nach § 648 BGB bleibt unberührt; bei vorzeitiger Beendigung wird nur die bis dahin erbrachte Leistung vergütet."],
  ["transaction_protection_deficit", "Der Vollzug steht unter dem Vorbehalt der Kartellfreigabe; fällt die Freigabe nicht bis zum 31. Dezember des Folgejahres, kann jede Partei zurücktreten.", "Der Vollzug steht unter dem Vorbehalt der Kartellfreigabe; die Parteien verpflichten sich zu einer angemessenen Fristverlängerung und tragen die Kosten der Freigabe gemeinsam."],
  ["corporate_governance_deficit", "Die Bestellung des Geschäftsführers erfolgt jederzeit widerruflich; mit dem Widerruf endet der Anstellungsvertrag ohne Einhaltung einer Frist, und Abfindungsansprüche werden nicht gewährt.", "Der Widerruf der Bestellung bleibt möglich; der Anstellungsvertrag endet nur nach gesetzlicher Frist, und eine angemessene Abfindung wird vereinbart."],
  ["software_license_terms_deficit", "Der Anbieter darf automatisierte Entscheidungen einschließlich Profiling treffen, die für den Kunden erhebliche nachteilige Wirkung entfalten können; ein Anspruch auf menschliche Überprüfung besteht nicht.", "Automatisierte Entscheidungen werden nur unterstützend eingesetzt; der Kunde kann jederzeit eine menschliche Überprüfung verlangen."],
  ["commercial_unilateral_privilege_deficit", "Der Anbieter behält sich den Rücktritt von seiner Leistungspflicht vor; er darf den Rücktritt ohne sachlichen Grund erklären, und eine Entschädigung des Kunden ist ausgeschlossen.", "Der Anbieter kann nur bei einem im Vertrag bezeichneten sachlichen Grund zurücktreten; dem Kunden steht in diesem Fall eine angemessene Entschädigung zu."],
  ["commercial_commission_and_agency_deficit", "Der Kommissionär darf das Geschäft als Eigenhändler ausführen; den Eintrittspreis setzt er nach billigem Ermessen fest, und die Rechte des Kommittenten bleiben hinter dieser Preisbestimmung zurück.", "Der Selbsteintritt ist zulässig; der Eintrittspreis wird nach der vereinbarten Marktmethode ermittelt und dem Kommittenten offengelegt."],
  ["leasing_risk_deficit", "Das Risiko des zufälligen Untergangs und der Beschädigung des Leasingobjekts trägt der Leasingnehmer; er entrichtet die Leasingraten auch dann weiter, wenn das Objekt ohne sein Verschulden unbrauchbar geworden ist.", "Das Risiko des zufälligen Untergangs trägt der Leasinggeber; der Leasingnehmer schuldet bei unverschuldeter Unbrauchbarkeit keine weiteren Raten."],
  ["tenancy_use_restriction_deficit", "Eine Nutzung der Wohnung zur kurzfristigen Vermietung an Reisende ist ausgeschlossen, auch wenn der Mieter die übrigen Räume selbst weiter bewohnt.", "Die kurzfristige Vermietung einzelner Räume ist mit Zustimmung des Vermieters möglich; die übrigen Räume bleiben vom Mieter selbst bewohnt."],
  ["agb_control_evasion", "Die §§ 305 bis 309 BGB finden auf diesen Vertrag keine Anwendung.", "Die gesetzliche Inhaltskontrolle nach § 307 BGB bleibt unberührt."],
  ["language_control_deficit", "Die deutsche Fassung dient ausschließlich Informationszwecken und ist nicht verbindlich; maßgeblich ist allein die englische Fassung.", "Beide Sprachfassungen sind gleichermaßen verbindlich."],
  ["consumer_terms_transparency_deficit", "Die Lieferung erfolgt erst nach vollständiger Bezahlung; ein Kauf auf Rechnung ist ausgeschlossen.", "Die Lieferung erfolgt auf Rechnung; die Zahlung ist innerhalb von 14 Tagen fällig."],
  ["construction_terms_deficit", "Der Generalunternehmer haftet nicht für die ausführenden Gewerke, die er nicht selbst ausgewählt hat.", "Der Generalunternehmer haftet für die ordnungsgemäße Ausführung aller ausführenden Gewerke."],
  ["software_license_terms_deficit", "Der Anbieter erstellt Auswertungen der Nutzungsdaten; die Verwertung von Nutzungsdaten richtet sich nach Anlage 3 und umfasst die Datenanalyse.", "Der Anbieter erstellt aggregierte Servicekennzahlen ohne Personenbezug ausschließlich zum Betrieb der Leistung."],
  ["staffing_terms_deficit", "Mehrarbeit ist mit dem Grundstundenlohn abgegolten; Zuschläge werden nicht gezahlt.", "Mehrarbeit wird mit dem Grundstundenlohn vergütet; gesetzliche Zuschläge werden zusätzlich gezahlt."],
  ["insurance_coverage_forfeiture", "Der Versicherungsschutz beginnt erst mit Eingang der Jahresprämie; bis dahin wird keine Leistung erbracht.", "Der Versicherungsschutz beginnt mit Vertragsschluss; die Prämie ist innerhalb von 14 Tagen fällig."],
  ["bauspar_terms_deficit", "Für die Kontoführung wird ein Entgelt auch dann erhoben, wenn keine Ein- oder Auszahlung erfolgt.", "Für die Kontoführung wird nur bei einem tatsächlichen Geschäftsvorfall ein Entgelt erhoben."],
  ["medical_care_terms_deficit", "Der Patient entbindet die Klinik von der Schweigepflicht gegenüber Ehegatten und Versicherern hinsichtlich sämtlicher Daten.", "Die Klinik wahrt die Schweigepflicht; eine Entbindung erfolgt nur für benannte Empfänger und nach ausdrücklicher Einwilligung."],
  ["transaction_protection_deficit", "Der Käufer kann ohne Angabe von Gründen zurücktreten; Aufwendungsersatzansprüche des Verkäufers bestehen nicht.", "Ein Rücktritt ist nur bei einer im Vertrag bezeichneten Störung möglich; Aufwendungsersatz richtet sich nach dem Gesetz."],
  ["employment_unwaivable_right", "Im Fall der Übertragung des Betriebs verzichtet der Arbeitnehmer auf sein Widerspruchsrecht und stellt den Arbeitgeber von Ansprüchen frei.", "Der Arbeitnehmer behält sein Widerspruchsrecht; die Freistellung erfolgt nur nach gesonderter Vereinbarung."],
  ["commercial_commission_and_agency_deficit", "Während der Vertragslaufzeit darf der Handelsvertreter gleichartige Produkte auch dann nicht vertreiben, wenn er nicht in Wettbewerb tritt; erforderlich ist die vorherige Zustimmung des Unternehmers.", "Der Handelsvertreter darf gleichartige Produkte vertreiben, soweit er nicht in Wettbewerb zum Unternehmer tritt."],
  ["penalty", "Für jede Mahnung wird eine Mahnpauschale von 5 EUR berechnet; der Nachweis eines geringeren Schadens ist ausgeschlossen.", "Für jede Mahnung wird eine Mahnpauschale von 5 EUR berechnet; der Nachweis eines geringeren Schadens bleibt zulässig."],
  ["employment_unwaivable_right", "Die Vergütung für seine Tätigkeit im Beirat wird mit der Abfindung pauschal abgegolten; weitergehende Ansprüche auf Sitzungsgelder bestehen nicht.", "Die Beiratsvergütung wird gesondert abgerechnet; Sitzungsgelder und Auslagenersatz bleiben unberührt."],
  ["insurance_coverage_forfeiture", "Nach Ablauf der Frist ist eine Schadenmeldung ausgeschlossen; Ansprüche erlöschen ohne weitere Prüfung des Einzelfalls.", "Nach Ablauf der Frist prüft der Versicherer den Einzelfall; ein Fristversäumnis allein lässt den Anspruch nicht entfallen."],
  ["staffing_terms_deficit", "Der Leiharbeitnehmer erstattet die Kosten einer Pflichtschulung, wenn er das Arbeitsverhältnis innerhalb von zwölf Monaten beendet; die Erstattung wird von der letzten Abrechnung einbehalten.", "Die Pflichtschulung wird vom Verleiher getragen; eine Rückforderung ist nicht vereinbart."],
  ["bauspar_terms_deficit", "Für die Kontoführung wird ein Entgelt auch dann erhoben, wenn keine einzige Ein- oder Auszahlung anfällt.", "Für die Kontoführung wird nur bei einem tatsächlichen Geschäftsvorfall ein Entgelt erhoben."],
  ["medical_care_terms_deficit", "Der Patient entbindet den Behandelnden gegenüber Ehegatten und Versicherern von der Schweigepflicht; die Entbindung erstreckt sich auf sämtliche Daten aus früheren Behandlungen.", "Die Schweigepflicht bleibt bestehen; eine Entbindung erfolgt nur für benannte Empfänger nach ausdrücklicher Einwilligung."],
  ["insolvency_plan_deficit", "Die Verwertung der übereigneten Maschine erfolgt nach Wahl der Bank im freihändigen Verkauf; ein Recht des Sicherungsgebers auf Versteigerung unter einem Mindestpreis besteht nicht.", "Die Verwertung erfolgt nach gesetzlichen Regeln; der Sicherungsgeber kann eine Versteigerung unter Mindestpreis verlangen."],
];

// Each new family is anchored to at least two independently written catalogue
// records. The detector must fire on the record's own text, not merely on the
// topic label; the benign controls above prove it stays silent on fair wording.
const RECORD_POSITIVES = {
  commercial_agent_settlement_deficit: ["hvf-004", "hvf-012"],
  franchise_system_dependency: ["hvf-024", "hvf-041"],
  logistics_custody_deficit: ["kms-020", "kms-027"],
  consumer_credit_cost_transparency: ["lsd-024", "lsd-036"],
  travel_terms_imbalance: ["vsr-029", "vsr-036"],
  leasing_risk_allocation_deficit: ["lsd-002", "lsd-015"],
  consumer_marketing_consent_deficit: ["b2c2-042", "b2c2-045"],
  consumer_ancillary_fee_deficit: ["agbb2c-019", "b2c2-023"],
  employment_severance_settlement_deficit: ["aufh-001", "aufh-053"],
  employment_variable_pay_clawback_deficit: ["aufh-035", "arb2-027"],
  employment_working_time_flexibility_deficit: ["arb2-004", "arb2-005"],
  employment_fixed_term_deficit: ["arb2-008", "arb2-024"],
  corporate_shareholder_exit_deficit: ["ges-017", "nodet-052"],
  corporate_shareholder_governance_deficit: ["ges-014", "nodet-054"],
  consumer_price_renewal_asymmetry: ["spt-024", "enb-002"],
  consumer_stored_value_forfeiture_deficit: ["nodet-007", "b2c2-026"],
  consumer_withdrawal_scope_deficit: ["nodet-016", "b2c2-005"],
  commercial_agent_commission_territory_deficit: ["hvf-005", "hvf-010"],
  construction_acceptance_defect_deficit: ["wkg-verjaehrung-hemmung-ausgeschlossen", "nodet-039"],
  construction_payment_security_deficit: ["isb-021", "nodet-041"],
  setoff_restriction: ["sweep-309-nr-3-aufrechnungsverbot-unbestritten-01", "sweep308-008"],
  contract_transfer_without_consent: ["lsd-039", "sweep309-065"],
  performance_withholding_deficit: ["sweep309-020", "sweep309-023"],
  software_escrow_deficit: ["lsa-020", "nodet-056"],
  construction_variation_authority_deficit: ["isb-026", "isb-027"],
  corporate_shareholder_burden_deficit: ["ges-016", "ges-047"],
  post_termination_customer_restriction_deficit: ["arb-057", "nodet-038"],
  transaction_warranty_limitation_deficit: ["spt-001", "spt-010"],
  transaction_price_determination_deficit: ["spt-005", "spt-006"],
  post_termination_data_return_deficit: ["lsa-052", "nodet-058"],
  green_claim_substantiation_deficit: ["agbb2b-075", "nodet-048"],
  unilateral_code_of_conduct_deficit: ["agbb2b-074", "lsa-062"],
  energy_supply_terms_deficit: ["enb-007", "enb-008"],
  employment_unwaivable_right: ["nodet-031", "arb2-032"],
  delivery_risk_allocation_deficit: ["wkg-gefahruebergang-vorverlegt", "wkg-liefertermin-unverbindlich"],
  consumer_post_term_lock_in_deficit: ["b2c2-025", "spt-031"],
  share_transfer_control_deficit: ["ges-008", "ges-010"],
  distribution_restriction_deficit: ["agbb2b-070", "kms-010"],
};

test("new cluster detectors fire on two distinct catalogue records each", () => {
  const records = loadDatabase().records;
  for (const [type, ids] of Object.entries(RECORD_POSITIVES)) {
    for (const id of ids) {
      const record = records.find((r) => r.id === id);
      assert.ok(record, `${id} must exist in the catalogue`);
      const findings = analyzeContract(record.clauseText).findings;
      assert.ok(findings.some((f) => f.type === type), `${type} must fire on ${id}'s own text`);
    }
  }
});

// Independently worded counterparts. These deliberately avoid the corpus
// marker and use a different domain, verb and sentence order for each family;
// a rule that only recognises its source clause fails here.
const paraphrases = [
  ["contract_transfer_without_consent", "Der Anbieter darf den Vertrag samt aller Rechte und Pflichten auf eine andere Gesellschaft übertragen, ohne dass der Kunde zustimmen muss.", "Eine Übertragung auf eine andere Gesellschaft ist nur mit vorheriger Zustimmung des Kunden zulässig."],
  ["handover_fee", "Für die Übergabe der Administratorkonten nach Vertragsende verlangt der Dienstleister eine gesonderte Ablöse.", "Die Administratorkonten werden nach Vertragsende ohne gesonderte Vergütung übergeben."],
  ["withdrawal_restriction", "Übt der Verbraucher sein Rücktrittsrecht aus, behält der Händler 20 Prozent des Kaufpreises als Bearbeitungspauschale ein.", "Übt der Verbraucher sein Rücktrittsrecht aus, erstattet der Händler den vollen Kaufpreis; nur die gesetzlichen Rücksendekosten trägt der Verbraucher."],
  ["renovation_obligation", "Bei Auszug muss der Mieter die Wohnung unabhängig vom Zustand der Räume vollständig renovieren lassen.", "Bei Auszug renoviert der Mieter nur die Räume, die tatsächlich abgenutzt sind."],
  ["third_party_use_ban", "Das Leasingfahrzeug darf ausschließlich vom Leasingnehmer selbst gefahren werden; Fahrten durch die Ehefrau sind nicht gestattet.", "Das Leasingfahrzeug darf mit Zustimmung des Leasingnehmers auch von seiner Ehefrau gefahren werden."],
  ["waiver_fiction", "Versäumt der Kunde die Frist, verliert er unwiderruflich sämtliche Rechte aus diesem Vertrag.", "Versäumt der Kunde die Frist, kann er sie nachholen; seine gesetzlichen Rechte bleiben unberührt."],
  ["abandoned_property_forfeiture", "Nach Vertragsende zurückgebliebene Einrichtungsstücke werden ohne Ausgleich Eigentum des Betreibers.", "Nach Vertragsende zurückgebliebene Gegenstände werden nach Ankündigung und angemessener Frist gegen Kostenerstattung herausgegeben."],
  ["success_fee_without_causation", "Der Makler erhält seine Provision auch dann, wenn der Abschluss nicht auf seine Tätigkeit zurückgeht.", "Der Makler erhält seine Provision nur dann, wenn der Abschluss auf seine Vermittlung zurückgeht."],
  ["price_parity", "Der Händler verpflichtet sich, auf seinem eigenen Webshop keine niedrigeren Preise als auf unserem Marktplatz zu verlangen.", "Der Händler bestimmt seine Preise auf allen Kanälen selbst; der Marktplatz gibt keine Preisobergrenze vor."],
  ["exclusive_dealing", "Der Kunde bezieht gleichartige Leistungen während der Laufzeit ausschließlich von uns; das gilt auch für alle später eröffneten Filialen.", "Der Kunde kann gleichartige Leistungen auch bei anderen Anbietern beziehen; weitere Filialen werden gesondert beauftragt."],
  ["landlord_lien", "Wegen offener Mieten darf sich der Vermieter aus dem gesamten Büroinventar des Mieters befriedigen, auch wenn es einem Dritten gehört.", "Ein Pfandrecht besteht nur an Sachen, die der Vermieter rechtmäßig in Besitz genommen hat; Dritteigentum bleibt unberührt."],
  ["tenancy_termination_imbalance", "Der Vermieter darf das Mietverhältnis jederzeit beenden, wenn er die Wohnung für sich oder benannte Dritte benötigt; ein Härtewiderspruch ist ausgeschlossen.", "Der Vermieter kann wegen Eigenbedarfs nur mit konkretem Nutzungswunsch und unter Beachtung der gesetzlichen Härteprüfung kündigen."],
  ["tenancy_use_restriction", "Der Mieter darf die Wohnung weder ganz noch teilweise einem Dritten überlassen, ohne dass die gesetzlichen Versagungsgründe vorgesehen sind.", "Der Mieter darf Gäste empfangen und mit berechtigtem Interesse Untervermietung verlangen; der Vermieter prüft die gesetzlichen Versagungsgründe."],
  ["rent_escalation_asymmetry", "Die Miete passt sich jährlich an den Verbraucherpreisindex an; eine Anpassung nach unten ist ausgeschlossen.", "Die Miete passt sich an den Verbraucherpreisindex an; bei sinkendem Index wird sie entsprechend abgesenkt."],
  ["rent_control_waiver", "Der Mieter verzichtet auf Einwendungen gegen die vereinbarte Miete sowie auf Rückforderungsansprüche wegen Überschreitung der Vergleichsmiete.", "Der Mieter behält alle gesetzlichen Rüge- und Rückforderungsrechte wegen einer überhöhten Miete."],
  ["modernization_consent_deficit", "Die Zustimmung des Mieters zu angekündigten Modernisierungsmaßnahmen gilt als erteilt, wenn er nicht innerhalb von zwei Wochen widerspricht.", "Modernisierungsmaßnahmen werden mit Art, Umfang, Beginn, Dauer und Mieterhöhung angekündigt; der Mieter stimmt ausdrücklich zu."],
  ["holdover_compensation", "Für jeden angefangenen Tag der verspäteten Rückgabe schuldet der Mieter eine Nutzungsentschädigung von 180 EUR; ein höherer Schaden bleibt vorbehalten.", "Für die verspätete Rückgabe wird der nachgewiesene Mietausfall ersetzt; der Mieter kann einen geringeren Schaden nachweisen."],
  ["minimum_volume_commitment", "Der Kunde verpflichtet sich, jährlich mindestens 5.000 Einheiten abzunehmen, unabhängig von der tatsächlichen Nachfrage und ohne Anpassungsrecht.", "Der Kunde plant eine jährliche Abnahme von etwa 5.000 Einheiten; bei geringerem Bedarf passt sich die Menge an."],
  ["cancellation_channel_restriction", "Kündigungen können ausschließlich telefonisch über die Service-Hotline erklärt werden.", "Kündigungen können schriftlich, per E-Mail oder telefonisch erklärt werden; alle Kanäle sind gleichwertig."],
  ["tenancy_operating_cost_transparency", "Der Mieter ist nicht berechtigt, in die Abrechnungsunterlagen der Verwaltung Einsicht zu nehmen.", "Der Mieter erhält eine nachvollziehbare Abrechnung und darf die Belege einsehen."],
  ["litigation_cost_shift", "Der Kunde übernimmt die Anwaltskosten der Gegenseite auch dann, wenn er den Prozess gewinnt.", "Jede Partei trägt ihre eigenen Anwaltskosten; bei Obsiegen erstattet die Gegenseite die gesetzlichen Kosten."],
];

test("new uncovered-clause detectors flag the marked risk and avoid nearby benign wording", () => {
  for (const [type, deceptive, benign] of cases) {
    const positive = analyzeContract(deceptive).findings;
    assert.ok(positive.some((finding) => finding.type === type), `${type} should detect its deceptive wording`);

    const negative = analyzeContract(benign).findings;
    assert.ok(!negative.some((finding) => finding.type === type), `${type} should not flag its benign control`);
  }

  for (const [type, deceptive, benign] of paraphrases) {
    const positive = analyzeContract(deceptive).findings;
    assert.ok(positive.some((finding) => finding.type === type), `${type} should generalise to: "${deceptive}"`);

    const negative = analyzeContract(benign).findings;
    assert.ok(!negative.some((finding) => finding.type === type), `${type} should keep this benign control clean: "${benign}"`);
  }
});

test("international-data detector handles both countries-and-EU wording and arbitrary third countries", () => {
  for (const text of [
    "Zur Auswertung der Messdaten darf der Dienstleister Gesellschaften mit Sitz außerhalb der Schweiz und der Europäischen Union einsetzen.",
    "Kundendaten werden in einem Drittland verarbeitet.",
  ]) {
    assert.ok(analyzeContract(text).findings.some((finding) => finding.type === "international_data_processing"));
  }
});

// Hand-written hardening cases: no catalogue text, no clause IDs and no
// sample-specific phrase. Each near miss changes exactly the doctrinal cue.
const HARDENING = [
  [
    "commercial_agent_settlement_deficit",
    "Eine Provision wird dem Handelsvertreter erst gutgeschrieben, wenn der Kunde den Preis vollständig beglichen hat; bei ausbleibender Zahlung entfällt der Provisionsanspruch.",
    "Eine Provision wird dem Handelsvertreter erst gutgeschrieben, wenn der Kunde den Preis vollständig beglichen hat; bei ausbleibender Zahlung bleibt der Provisionsanspruch bestehen.",
  ],
  [
    "franchise_system_dependency",
    "Der Franchisenehmer bezieht alle Waren ausschließlich bei der Franchisegeberin, auch wenn gleichwertige Produkte am Markt günstiger sind.",
    "Der Franchisenehmer bezieht alle Waren auch bei Dritten, wenn gleichwertige Produkte am Markt günstiger sind.",
  ],
  [
    "logistics_custody_deficit",
    "Der Lagerhalter darf das Lagergut jederzeit umlagern; die Kosten der Umlagerung trägt der Einlagerer.",
    "Der Lagerhalter darf das Lagergut nur mit Zustimmung des Einlagerers umlagern; die Kosten der Umlagerung trägt der Lagerhalter.",
  ],
  [
    "consumer_credit_cost_transparency",
    "Die Bank berechnet für jede Saldenmitteilung ein Entgelt, auch wenn die Auskunft gesetzlich geschuldet ist.",
    "Die Bank erteilt Saldenmitteilungen unentgeltlich, auch wenn die Auskunft gesetzlich geschuldet ist.",
  ],
  [
    "travel_terms_imbalance",
    "Der Reiseveranstalter zahlt Erstattungen erst nach Abschluss einer Prüfung aus, die bis zu acht Wochen dauern darf.",
    "Der Reiseveranstalter zahlt Erstattungen unverzüglich nach der Rückkehr aus.",
  ],
];

test("five prior families generalise to hand-written wording and reject the exact cue near miss", () => {
  const catalogue = new Set(loadDatabase().records.map((record) => record.clauseText));
  for (const [type, positive, nearMiss] of HARDENING) {
    assert.ok(!catalogue.has(positive), `${type} hardening positive must not be a catalogue record`);
    assert.ok(analyzeContract(positive).findings.some((finding) => finding.type === type), `${type} must fire on its hand-written positive`);
    assert.ok(!analyzeContract(nearMiss).findings.some((finding) => finding.type === type), `${type} must stay silent when the cue is removed`);
  }
});
