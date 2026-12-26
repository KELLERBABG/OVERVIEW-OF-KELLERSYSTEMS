# Zero-Egress-Architektur — Attestation mit vollständigem Egress-Inventar

**Stand:** 2026-11-28 · **Version:** 1.0 · **Geltungsbereich:** ClauseLens v1.0 (CLI, lokaler Server, Docker)
**Zweck:** Nachweis für CISO/DPO, dass (a) keine Vertragsdaten das Kundennetz verlassen und
(b) jede verbleibende Verbindung benannt, begründet und abschaltbar ist.

---

## 1. Behauptung

> **Die Vertragsanalyse erzeugt keinen ausgehenden Netzwerkverkehr. Die einzige Netzwerkverbindung
> der CLI ist die Lizenz-/Seat-Prüfung, die ausschließlich Lizenz-Metadaten überträgt.**

Diese Datei listet **jede** Stelle im ausgelieferten Code auf, die einen Netzwerkaufruf auslösen
kann — inklusive der Stellen, die im Kanzleibetrieb abgeschaltet oder geblockt werden müssen.

## 2. Vollständiges Egress-Inventar (ausgelieferter Code)

| # | Stelle | Richtung | Inhalt | Wann | Im air-gapped Betrieb |
|---|---|---|---|---|---|
| E1 | `src/account.js` `verifySeatOnline()` → `fetch(<authServer>/api/v1/seats/verify)` | ausgehend | E-Mail, Lizenzschlüssel, Geräte-Fingerprint, OS-Plattform, Zeitstempel, IP | nur `clauselens login` (und erneute Aktivierung) | abschaltbar: Aktivierung einmalig außerhalb des Air-Gaps, danach 7 Tage gültig |
| E2 | `src/account.js` `deactivateSeatOnline()` → `fetch(<authServer>/api/v1/seats/deactivate)` | ausgehend | Lizenzschlüssel, Seat-/Geräte-ID | nur `clauselens logout` | nicht erforderlich |
| E3 | `src/polar.js` `verifySeat()` → `fetch(<base>/api/v1/seats/verify)` | ausgehend | wie E1, aus dem Browser (Studio/Index) | nur bei Aktivierung in der Weboberfläche | deaktivierbar (CLI-Betrieb) |
| E4 | `src/ocr_client.mjs` → `fetch(process.env.CLAUSELENS_OCR_URL)` | **intern** | PDF-Bytes an einen **selbst betriebenen** OCR-Container | nur wenn `CLAUSELENS_OCR_URL` gesetzt ist | nicht gesetzt ⇒ inaktiv; andernfalls Ziel im Kundennetz |
| E5 | `src/archil.js` (optional `disk`-Paket) | ausgehend | Datei-Persistenz auf einem Cloud-Disk-Dienst | nur wenn Archil konfiguriert ist (`ARCHIL_*`) | **muss aus bleiben**; im Standardpfad nicht importiert |
| E6 | `worker/index.js` (Cloudflare Worker) | Server-seitig | Lizenzausstellung, Polar-Webhooks, Resend-Mail | Betrieb durch Keller Systems, **nicht** beim Kunden | nicht Teil des Kunden-Deployments |
| E7 | `src/sarif.js` `$schema`-String | keine | statische URL im JSON (wird nicht abgerufen) | — | unkritisch |
| E8 | `src/pdfreport.js` / `src/sarif.js` Druck-URL | keine | statischer Text im PDF/JSON | — | unkritisch |
| E9 | `pricing.html` → `buy.polar.sh` | Browser-Navigation | öffnet Checkout im neuen Tab | nur bei Kaufklick | nicht im Kanzleibetrieb |

**Nicht vorhanden (verifiziert):** keine Telemetrie, keine Crash-Reports, keine Analytics, keine
Google Fonts, keine CDNs, keine externen Bilder, keine Update-Phoning-Home, keine QR-APIs in
ausgelieferten Seiten.

**Ehemals repo-hygienisch offen, inzwischen entfernt (2026-11-28):** Die Akquise-Briefe unter
`outreach/letters/*.html` luden QR-Bilder von `api.qrserver.com`. Dieses Material (106 Dateien,
inklusive Empfänger-Daten) sowie die erzeugenden Skripte und `_ci_log.zip` wurden aus dem
Repository entfernt; die Anwendung hatte sie nie ausgeliefert oder importiert. Damit existiert
im Repository keine Datei mehr, die eine Fremdressource lädt.

## 3. Warum die Analyse selbst nicht sendet

1. `bin/clauselens.js` ruft im Analysepfad `requireActiveAccount()` und `resolveActiveLicense()`.
   Beide arbeiten auf der lokalen Datei `~/.clauselens/account.json` und prüfen die RS256-Signatur
   des Tokens gegen den **eingebetteten öffentlichen Schlüssel** (`src/licence-token.js`). Ein
   öffentlicher Schlüssel genügt zur lokalen Prüfung; es wird nichts abgefragt.
2. `analyzeContract()` (`src/analyze.js`) ist eine reine Funktion über Text + Konfiguration. Sie
   importiert keine Netzwerkmodule.
3. `extractText()` (`src/textio.js`) liest ausschließlich lokale Dateien; `pdfjs-dist` läuft
   lokal (keine Font-/CMap-Downloads, keine externen Ressourcen).
4. Der lokale HTTP-Server (`src/server.js`) dient der Kanzlei selbst; er spricht nur mit
   `127.0.0.1`/dem konfigurierten Bind und mit dem Lizenzserver (CSP `connect-src`).

## 4. Bekannte Abweichungen (vor Kanzlei-Freigabe zu schließen)

| ID | Abweichung | Risiko | Maßnahme | Status |
|---|---|---|---|---|
| D1 | Zweite Egress-Domain aus einem persönlichen `*.workers.dev`-Konto als 403-Fallback in `src/account.js` und `src/polar.js` | unerwünschter Egress zu einer Domain, die keine Kanzlei whitelisten kann | **behoben 2026-11-28:** Fallback entfernt; CLI und Browser sprechen genau einen Origin an (`LICENSE_SERVER`/`DEFAULT_LICENSE_SERVER`). Ein 403 wird als Bot-Schutz gemeldet, mit Hinweis auf die nötige WAF-Ausnahme statt stillem Ausweichen. Die Gegenprobe, dass der Worker dadurch nicht unerreichbar wird: `worker/wrangler.toml` nennt die Custom-Domain-Route `license.kellersystems.dev` (`custom_domain = true`), `workers_dev = false` steht also nicht allein; der Host löst im DNS auf. `test/worker.test.js` („deploy target: wrangler route, CLI/browser origin and CSP agree on one host“) pinnt Route, CLI-Default, Browser-Origin und CSP auf denselben Host. Regressionstest für den 403: `test/polar.test.js` („a 403 is surfaced as blocked and never retried on another host“) | **behoben** |
| D2 | CSP erlaubt `img-src https:` | theoretisch externe Bildladung bei eingeschleustem Markup | auf `'self' data:` verengen und im Browser testen | **behoben** (2026-11-28): `img-src 'self' data:` in `_headers` und in der Laufzeit-CSP (`src/server.js`); `test/worker.test.js` (statisch) und `test/server_hardening.test.js` (Response-Header) pinnen die Verengung |
| D3 | Kein Offline-Lizenzzertifikat (Ed25519) | 7-Tage-Online-Frist verhindert echten Dauer-Air-Gap | Enterprise-Zertifikat (M5) | **geplant (M5)** |
| D4 | Archil-Cloud-Persistenz optional vorhanden | versehentlicher Cloud-Egress bei Fehlkonfiguration | im Enterprise-Paket deaktivieren/dokumentieren | **dokumentiert** |
| D5 | Docker-Image bindet `HOST=0.0.0.0` | Zugriff aus dem Container-Netz; Portmapping entscheidet über Erreichbarkeit | `-p 127.0.0.1:3000:3000` verwenden | **dokumentiert** |
| D6 | Kubernetes-Deployment ohne Egress-Beschränkung | ein falsch konfigurierter Pod könnte doch nach außen sprechen | **behoben 2026-11-28:** `trust/zero-egress.networkpolicy.yaml` (Deny-All-Egress, `egress: []`); Lizenzaktivierung braucht eine bewusst ergänzte Regel auf den einen Lizenz-Endpunkt. Test: `test/trust_assets.test.js` pinnt Manifest und leere Egress-Liste | **behoben** |

## 5. Reproduzierbare Nachweise

```bash
# 0) Egress-Oberfläche: genau ein Lizenz-Origin, kein Ersatz-Hostname.
#    Der Test pinnt Route (custom_domain = true + workers_dev = false),
#    CLI-Default, Browser-Origin und CSP aufeinander.
node --test test/worker.test.js
git grep -n "https://.*workers.dev" -- src/ bin/ worker/ _headers \
  || echo "kein workers.dev-Origin im Code"

# 0b) Der konfigurierte Endpunkt existiert auch wirklich
node -e "require('node:dns').promises.lookup('license.kellersystems.dev',{all:true}).then(r=>console.log(r))"

# 0c) Kubernetes-Ebene: Deny-All-Egress als auslieferbares Manifest
kubectl apply --dry-run=client -f trust/zero-egress.networkpolicy.yaml
node --test test/trust_assets.test.js   # Existenz + leere egress-Liste gepinnt

# 1) Statische Prüfung: keine Fremd-Ressourcen in ausgelieferten Seiten
node --test test/trust_assets.test.js

# 2) Alle Netzwerkaufrufe im ausgelieferten Code auflisten
grep -rn "fetch(" src/ bin/

# 3) Laufzeitnachweis: Analyse ohne jede Netzwerkschnittstelle
# Voraussetzung: Image gebaut (docker build -t clauselens:local .).
# Login und Analyse müssen in DERSELBEN Container-Identität laufen: der
# Geräte-Fingerprint hasht Hostname, Benutzer, Plattform und Kernel-Architektur
# (src/account.js:16-26). Ein Login auf dem Host passt deshalb nie zu einem
# Container, und ein zufälliger Container-Hostname passt nie zum zweiten Lauf.
# Beide Aufrufe bekommen daher denselben --hostname und dasselbe Volume.
docker build -t clauselens:local .
docker run --rm -it --hostname clauselens-airgap \
  -v clauselens-home:/home/node/.clauselens \
  clauselens:local \
  node /app/bin/clauselens.js login --email pruefer@kanzlei.de --key "CL-..."

# Analyse ohne jede Netzwerkschnittstelle. -w /app bleibt der Arbeitsordner des
# Images; die Dokumente liegen unter /data.
docker run --rm --network=none --hostname clauselens-airgap \
  -v clauselens-home:/home/node/.clauselens \
  -v "$PWD":/data \
  clauselens:local \
  node /app/bin/clauselens.js analyze /data/vertrag.docx --json /data/out.json
# Ab M5 ersetzt ein Ed25519-Offline-Zertifikat den Login; dann entfällt der
# Login-Lauf und der Nachweis ist ein einzelner Befehl.
# Prüfstatus: dokumentiert, nicht gegen einen laufenden Docker-Daemon ausgeführt.

# 4) SBOM (CycloneDX) aus der CI bzw. lokal
npx --yes @cyclonedx/cyclonedx-npm@7.0.1 --output-file sbom.cdx.json
```

## 6. Was diese Attestation nicht behauptet

- Sie behauptet **keine** Zertifizierung (kein ISO 27001, kein SOC 2).
- Sie behauptet **keinen** externen Penetrationstest. Dieser ist beauftragt/zu beauftragen gemäß
  [`pentest-scope-owasp-asvs-l2.md`](pentest-scope-owasp-asvs-l2.md).
- Sie behauptet **keine** Unverletzbarkeit des Endgeräts. Kompromittierte Clients, Makros,
  Bildschirmaufzeichnung und Malware liegen außerhalb des Produktscopes.

## 7. Bestätigung

Ort, Datum: ................................................

Keller Systems — Lukas Negenborn, Inhaber

Unterschrift: ................................................
