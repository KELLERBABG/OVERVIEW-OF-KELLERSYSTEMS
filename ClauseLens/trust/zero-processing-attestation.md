# Zero-Processing-Attestation
### Für den On-Premise- und Air-Gapped-Betrieb von ClauseLens

**Ausgestellt für:** [KANZLEI / UNTERNEHMEN]
**Ausgestellt von:** Keller Systems, ClauseLens · Lukas Negenborn
**Datum:** [DATUM] · **Version:** 1.0 · **Gültigkeit:** 12 Monate

---

## 1. Erklärung

Keller Systems erklärt für den Betrieb von ClauseLens in der lokalen/On-Premise-Betriebsform:

> **ClauseLens verarbeitet Vertragsinhalte ausschließlich auf der Hardware des Kunden.
> Es findet keine Übermittlung von Vertragstexten, Klauselinhalten, Analyseergebnissen,
> Dateinamen oder Mandatsmetadaten an Keller Systems oder an Dritte statt. Keller Systems
> wird für diese Daten nicht als Auftragsverarbeiter oder Verantwortlicher tätig; ein
> Auftragsverarbeitungsvertrag nach Art. 28 DSGVO ist für Vertragsinhalte daher nicht
> erforderlich.**

Diese Erklärung stützt sich auf die Produktarchitektur und ist im Quellcode sowie durch
Netzwerkmessung nachprüfbar (§ 4).

## 2. Was verarbeitet wird — und was nicht

| Datenkategorie | Verarbeitung beim Kunden | Übermittlung an Keller Systems |
|---|---|---|
| Vertragstext, Klauseln, Anlagen | im Arbeitsspeicher des Endgeräts | **keine** |
| Analyseergebnisse, Excerpts, Redlines | lokal/beim Kunden | **keine** |
| Dateinamen, Mandatsnummern, Verzeichnisstrukturen | lokal | **keine** |
| Lizenz-E-Mail, Lizenzschlüssel, Geräte-Fingerprint, OS-Plattform, Zeitstempel, IP-Adresse | nur für die Seat-Prüfung | **ja, ausschließlich zur Lizenzprüfung** |
| Nutzungsverhalten, Telemetrie, Absturzberichte | — | **keine** (nicht implementiert) |

## 3. Technische Grundlage

1. **Analysepfad ohne Netzwerkzugriff.** `analyze`, `batch` und `compare` lesen die Datei lokal,
   segmentieren den Text und führen die Regelengine aus. Der einzige Lizenzzugriff im Analysepfad
   ist die **lokale** Prüfung des gespeicherten RS256-Sitzungstokens gegen den eingebetteten
   öffentlichen Schlüssel (`src/account.js` → `resolveActiveLicense()` → `verifyLicenseToken()`
   in `src/licensing.js`). Es entsteht dabei kein Netzwerkaufruf.
2. **Netzwerk nur bei `login`/`logout`.** Ausschließlich diese beiden Befehle rufen den
   Lizenzserver auf (`src/account.js`: `verifySeatOnline`, `deactivateSeatOnline`). Das
   Sitzungstoken ist **7 Tage** gültig (`src/licence-token.js`, `LICENSE_TOKEN_TTL_SECONDS`), danach
   ist eine erneute Online-Prüfung nötig.
3. **Kein Dokumenten-Upload im Browser-Studio.** Das lokale Studio sendet die Datei an den
   **lokalen** Endpunkt `127.0.0.1` desselben Rechners; der Server hält sie im Speicher und
   schreibt sie nicht auf Platte.
4. **Optionale Komponenten sind opt-in und dokumentiert:** OCR-Sidecar (nur wenn
   `CLAUSELENS_OCR_URL` gesetzt ist, typischerweise ein Container im selben Netz) und optionale
   Archil-Disk-Persistenz (nur wenn konfiguriert; im air-gapped Betrieb **abzuschalten**). Beide
   sind nicht Teil des Standard-Analysepfads.
5. **Keine Fremd-Ressourcen in der Benutzeroberfläche.** Schriftarten liegen in `assets/fonts/`,
   es gibt keine Google-Fonts-, Tracker- oder CDN-Aufrufe. CI-Gate: `test/trust_assets.test.js`.

## 4. Wie Sie diese Erklärung selbst prüfen

**Variante A — Netzwerkisolation (empfohlen, beweisend):**

```bash
# Container ohne jede Netzwerkschnittstelle starten
# Voraussetzung: Image gebaut (docker build -t clauselens:local .). Nötig ist
# das ClauseLens-Image, nicht node:20-alpine: PDF-Extraktion braucht pdfjs-dist,
# und `analyze` prüft das lokal gespeicherte RS256-Token.
# Login und Analyse laufen in derselben Container-Identität (gleicher --hostname,
# gleiches Volume), weil der Geräte-Fingerprint Hostname, Benutzer, Plattform und
# Kernel-Architektur hasht; ein Host-Login passt zu keinem Container.
docker run --rm -it --hostname clauselens-airgap \
  -v clauselens-home:/home/node/.clauselens \
  clauselens:local \
  node /app/bin/clauselens.js login --email pruefer@kanzlei.de --key "CL-..."

docker run --rm -i --network=none --hostname clauselens-airgap \
  -v clauselens-home:/home/node/.clauselens \
  -v "$PWD":/data \
  clauselens:local \
  node /app/bin/clauselens.js analyze /data/vertrag.docx --json /data/out.json
# Prüfstatus: dokumentiert, nicht gegen einen laufenden Docker-Daemon ausgeführt.
```

Erwartetes Ergebnis: Analyse läuft vollständig durch, solange ein gültiges Sitzungstoken vorliegt
(innerhalb der 7-Tage-Frist). Schlägt die Analyse mit einem Lizenzfehler fehl, ist die
Token-Frist abgelaufen — dann ist eine Online-Erneuerung nötig (siehe § 3.2), nicht aber für die
Vertragsdaten.

**Variante B — Verkehrsmitschnitt:**

```bash
sudo tcpdump -n -i any 'tcp and not port 22' &
node bin/clauselens.js analyze vertrag.pdf
# Beobachtung: kein ausgehender Verkehr während der Analyse
```

**Variante C — Quelltextprüfung:** Alle ausgehenden Aufrufe sind im Repository auffindbar:
`grep -rn "fetch(" src/ bin/`. Die vollständige Liste steht in
[`zero-egress-architektur.md`](zero-egress-architektur.md) § 2.

## 5. Grenzen dieser Erklärung (bewusst offengelegt)

1. **Lizenz-Metadaten werden übertragen.** Diese Erklärung betrifft Vertragsinhalte. Für die
   Lizenzprüfung werden E-Mail-Adresse, Lizenzschlüssel und Geräte-Fingerprint an
   `license.kellersystems.dev` (Cloudflare Workers) übermittelt; Rechtsgrundlage ist Art. 6 Abs. 1
   lit. b DSGVO. Details: [`toms-art-32-dsgvo.md`](toms-art-32-dsgvo.md).
2. **Ein vollständig offline betreibbares Lizenzverfahren (Ed25519-Jahreszertifikat) existiert
   noch nicht**; es ist als Enterprise-Funktion geplant (M5). Bis dahin gilt die 7-Tage-Frist.
3. **Es gibt genau einen Lizenz-Origin.** Der frühere 403-Fallback auf eine persönliche
   `*.workers.dev`-Adresse wurde am 2026-11-28 entfernt (`src/account.js`, `src/polar.js`,
   `worker/wrangler.toml` mit `workers_dev = false`). Die CLI spricht ausschließlich
   `https://license.kellersystems.dev` (oder den per `CLAUSELENS_AUTH_SERVER` konfigurierten
   Origin) an; Antwortet die Zone mit 403, wird der Fehler mit Hinweis auf die WAF-Ausnahme
   gemeldet. Damit bleibt die Whitelist einer Kanzlei auf einen Host beschränkt.
   `worker/wrangler.toml` bindet den Worker über eine Custom-Domain-Route an genau diesen Host
   (`routes = [{ pattern = "license.kellersystems.dev", custom_domain = true }]`), deshalb ist
   `workers_dev = false` zulässig; ein Test (`test/worker.test.js`, „deploy target: …“) hält
   Route, CLI-Default, Browser-Origin und CSP deckungsgleich, damit kein toter Endpunkt
   deployt wird.
4. **Exportdateien** (`--json`, `--report`, `--html`, `--pdf`) entstehen auf Wunsch des Bedieners
   auf der lokalen Platte. Für deren Schutz (Festplattenverschlüsselung, Ablageort, Löschung) ist
   der Kunde verantwortlich.

## 6. Bestätigung

Diese Attestation beschreibt den Stand des Produkts zum Ausstellungsdatum. Änderungen an der
Architektur, die Vertragsdaten betreffen, werden dem Kunden vorab in Textform mitgeteilt.

Ort, Datum: ................................................

Keller Systems — Lukas Negenborn, Inhaber

Unterschrift: ................................................
