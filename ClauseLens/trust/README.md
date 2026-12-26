# ClauseLens — Trust & Procurement Pack („CISO Folder")

**Stand:** 2026-11-28 · **Version:** 1.0 · **Ziel-Milestone:** M6 (Tier-1-Großkanzlei & Corporate Legal)
**Herausgeber:** Keller Systems, ClauseLens · **Kontakt:** info@kellersystems.dev

Dieser Ordner enthält die Unterlagen, die eine *Großkanzlei*, ein DPO oder ein Procurement-Lead
für die Freigabe eines €25k–€100k+ Jahresvertrags benötigt. Er ist **kein Marketing-Material**:
jedes Dokument benennt den belastbaren Stand, den Prüfweg und – wo vorhanden – die offene Lücke.

> **Rechtlicher Hinweis:** Die Vertragsmuster in diesem Ordner sind Entwürfe zur juristischen
> Freigabe. Sie sind keine Rechtsberatung. M6 verlangt ausdrücklich die Zeichnung durch einen
> zugelassenen Rechtsanwalt (Legal Advisory Board) vor der ersten Verwendung gegenüber einer Kanzlei.

---

## 1. Dokumentenregister

| # | Dokument | Zweck | Status | Freigabe |
|---|---|---|---|---|
| 1 | [`vertraulichkeitsvereinbarung-43e-brao-203-stgb.md`](vertraulichkeitsvereinbarung-43e-brao-203-stgb.md) | Mitwirkende-Person-Vertraulichkeitsvereinbarung nach § 43e BRAO / § 203 Abs. 4 StGB — die Voraussetzung dafür, dass eine Kanzlei überhaupt einen externen Dienstleister einsetzen darf | **Entwurf, unterschriftsreif** | Volljurist + Geschäftsführung |
| 2 | [`avv-art-28-dsgvo.md`](avv-art-28-dsgvo.md) | Auftragsverarbeitungsvertrag nach Art. 28 DSGVO für die optionale EU-gehostete Betriebsform und den Lizenzserver | **Entwurf, unterschriftsreif** | Volljurist + DPO |
| 3 | [`zero-processing-attestation.md`](zero-processing-attestation.md) | Zero-Processing-Attestation für On-Prem/Air-Gapped-Betrieb: warum für Vertragsinhalte kein AVV erforderlich ist | **Entwurf, mit Prüfanleitung** | Volljurist + DPO |
| 4 | [`toms-art-32-dsgvo.md`](toms-art-32-dsgvo.md) | TOMs-Dossier nach Art. 32 DSGVO, gemappt auf konkrete Code- und Betriebsmaßnahmen | **Entwurf, technisch geprüft** | DPO |
| 5 | [`eu-ai-act-risikoklassifizierung.md`](eu-ai-act-risikoklassifizierung.md) | Risikoklassifizierungs-Memo zur VO (EU) 2024/1689 (KI-Verordnung) | **Entwurf** | Volljurist |
| 6 | [`zero-egress-architektur.md`](zero-egress-architektur.md) | Zero-Egress-Attestation mit vollständigem Egress-Inventar, Code-Referenzen und Reproduktionsbefehlen | **technisch verifiziert** | Geschäftsführung |
| 7 | [`pentest-scope-owasp-asvs-l2.md`](pentest-scope-owasp-asvs-l2.md) | Scoping-Paket für den externen Penetrationstest (OWASP ASVS L2, Gray-Box) | **beauftragbar** | externer Dienstleister |
| 8 | [`iso-27001-readiness.md`](iso-27001-readiness.md) | ISO/IEC 27001:2022-Readiness-Audit (Gap-Analyse, kein Zertifikat) | **Gap-Analyse** | Zertifizierer (später) |

---

## 2. Was heute belastbar ist (technisch belegt)

Diese Aussagen sind im Repository nachprüfbar, nicht nur behauptet:

| Aussage | Beleg |
|---|---|
| Vertragsanalyse läuft vollständig lokal; `analyze`/`batch`/`compare` senden keine Vertragsdaten | [`zero-egress-architektur.md`](zero-egress-architektur.md) § 3; `bin/clauselens.js` nutzt `resolveActiveLicense()` (lokale RS256-Prüfung) |
| Keine Fremd-Ressourcen in ausgelieferten Seiten (keine Google Fonts, keine Tracker, keine QR-APIs) | `test/trust_assets.test.js` (CI-Gate), Schriftarten aus `assets/fonts/` |
| Lizenzprüfung ist die einzige Netzwerkverbindung der CLI, gebunden an Gerät + Schlüssel, 7 Tage gültig | `src/account.js`, `src/licence-token.js` (`LICENSE_TOKEN_TTL_SECONDS`) |
| Lizenzprüfung spricht **genau einen** Origin an (kein Ersatz-Hostname, `workers_dev = false` nur neben einer echten Custom-Domain-Route); ein 403 wird gemeldet statt umgeleitet | `src/account.js`, `src/polar.js`, `worker/wrangler.toml`, `test/polar.test.js`, `test/worker.test.js` |
| Kein Akquise-/Lead-Material (Empfängerdaten, QR-Dienste) im Repository | `outreach/` und `_ci_log.zip` am 2026-11-28 entfernt; `.gitignore` blockiert erneutes Hinzufügen |
| Kein Lizenz-Bypass über Umgebungsvariablen | `src/account.js` (`setLicenseOverride()` nur prozessintern); `CLAUSELENS_TEST_ACCOUNT` existiert nicht mehr |
| Lokaler HTTP-Server liefert nur eine explizite Allowlist aus, bindet standardmäßig auf Loopback, begrenzt Bodies auf 15 MB | `src/server.js` (`PUBLIC_FILES`, `PUBLIC_DIR_EXTENSIONS`, `hostHeaderAllowed`, `MAX_BODY_BYTES`) |
| Lizenzschlüssel werden maskiert ausgegeben; Signaturvergleich in konstanter Zeit | `src/server.js` (`maskLicenseKey`), `src/licensing.js` (`timingSafeEqual`) |
| SBOM (CycloneDX) wird in CI erzeugt | `.github/workflows/ci.yml` |
| Lizenzsignatur ist 128 Bit lang (32 Hex); kürzere Signaturen werden verworfen | `src/licensing.js` (`LICENSE_MAC_HEX`), `worker/index.js`; `test/licensing.test.js` |
| Laufzeit-Abhängigkeiten ohne Advisories mit Schweregrad high/critical (CI-Gate) | `.github/workflows/ci.yml` (`npm audit --omit=dev --audit-level=high`); Lockfile `disk@1.15.1` |
| Öffentliches Trust Center mit belegten Aussagen und offen benannten externen Prüfungen | [`../trust.html`](../trust.html); `test/trust_assets.test.js` |

## 3. Was extern fehlt (nicht durch Code zu liefern)

M6 ist ohne diese Schritte **nicht** abschließbar. Sie sind bewusst hier aufgeführt, damit kein
Vertriebsgespräch sie stillschweigend voraussetzt:

1. **Gesellschaftsrecht:** Umwandlung von *Keller Systems (Einzelunternehmen, § 19 UStG)* in eine
   **GmbH** inkl. Handelsregister, **USt-IdNr.**, echte Geschäftsanschrift (statt `c/o Block Services`).
2. **Versicherung:** **Vermögensschadenhaftpflicht + Cyber** (Ziel €5 Mio., erweiterbar €10 Mio.).
3. **Externer Penetrationstest** nach [`pentest-scope-owasp-asvs-l2.md`](pentest-scope-owasp-asvs-l2.md)
   inkl. sauberem Re-Test-Attest.
4. **ISO/IEC 27001** Zertifizierung bzw. Readiness-Audit nach [`iso-27001-readiness.md`](iso-27001-readiness.md)
   (heute: Gap-Analyse, kein Zertifikat).
5. **Legal Advisory Board:** 1–2 zugelassene deutsche Volljuristen (IT-Recht) für die vierteljährliche
   Prüfung von Normen-/Rechtsprechungszitaten und die Freigabe der drei Vertragsmuster.
6. **Technische M5-Abhängigkeiten**, die in Kanzlei-Ausschreibungen regelmäßig gefordert werden und
   heute **nicht** existieren: SSO (OIDC/SAML), RBAC, unveränderliches Audit-Log/SIEM, Word-Add-in,
   `.docx`-Track-Changes-Export, Ed25519-Offline-Lizenz, Helm-Chart/NetworkPolicy.

## 4. Verwendung im Beschaffungsprozess

1. NDA/§ 43e-Vereinbarung ([Dokument 1](vertraulichkeitsvereinbarung-43e-brao-203-stgb.md)) — vor jedem Testzugang.
2. Sicherheits- und Datenschutzfragen: [Dokument 3](zero-processing-attestation.md), [4](toms-art-32-dsgvo.md), [6](zero-egress-architektur.md).
3. Juristische Prüfung: [Dokument 5](eu-ai-act-risikoklassifizierung.md) plus RDG-Hinweis in jedem Bericht.
4. InfoSec: [Dokument 7](pentest-scope-owasp-asvs-l2.md) (Beauftragung) und [8](iso-27001-readiness.md) (Reifegrad).
5. Nur bei gehostetem Betrieb zusätzlich [Dokument 2](avv-art-28-dsgvo.md).

## 5. Dokumentenkontrolle

| Feld | Wert |
|---|---|
| Geltungsdauer | 12 Monate ab Freigabe, danach Re-Zertifizierung |
| Nächste planmäßige Prüfung | mit dem M6-Abschluss (Pen-Test-Re-Test + Volljuristen-Zeichnung) |
| Änderungsverfahren | Änderung nur mit Versionssprung und Eintrag in [`../DEV/M6_STATUS.md`](../DEV/M6_STATUS.md) |
| Aufbewahrung | signierte Exemplare beim Geschäftsführer; keine Vertragsdaten in diesem Ordner |
