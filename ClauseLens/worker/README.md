# ClauseLens Lizenzserver (Cloudflare Worker)

Prüft signierte `CL-` Schlüssel, validiert Polar-Schlüssel (`CLA-`, `LENS-`) online und stellt gerätegebundene Sitzungstoken (RS256, 7 Tage) aus. Er ist der einzige Aussteller von `CL-` Schlüsseln.

## Endpunkte

- `GET /api/v1/health`
- `POST /api/v1/seats/verify` mit `{ licenseKey, machineId, email? }` – `email` ist optional, `licenseKey` und `machineId` sind Pflicht. Antwortet mit einem signierten Sitzungstoken (`token`), das CLI und Browser lokal prüfen. Bucht dabei einen Seat im Ledger und antwortet mit `seatLedger`, `seatsUsed` und `seatLimit`; bei belegten Seats 409, bei widerrufenem Schlüssel 403. Fehlt das `SEATS`-Binding, antwortet der Endpunkt mit 503 (fail closed): ohne Ledger lässt sich kein Seat verbindlich zählen, also wird auch keiner ausgegeben.
- `POST /api/v1/seats/deactivate` mit `{ licenseKey, machineId }` – gibt den Seat dieses Geräts frei (`clauselens logout` und der Logout im Browser rufen das auf). Antwortet mit `{ released, seatsUsed }`. Bei Polar-Schlüsseln (`CLA-`/`LENS-`) wird die Freigabe an Polar weitergereicht (`/license-keys/deactivate`) und zwar mit `activation_id`: die ID, die Polar beim Aktivieren vergibt und die als `seatId` in der Anmeldung gespeichert wird. Fehlt sie im Request, antwortet der Worker 400 statt still zu scheitern (Polar würde sonst 422 liefern und der Seat bliebe belegt). `released: false` heißt: es bestand schon keine Aktivierung.
- `POST /api/v1/webhook/polar` (Standard-Webhooks-Signatur). `order.created` stellt einen `CL-` Schlüssel aus, registriert ihn im Ledger und mailt ihn per Resend an `order.customer.email`. `order.refunded`, `order.canceled`, `subscription.canceled` und `subscription.revoked` widerrufen den zugehörigen Schlüssel und geben alle seine Seats frei.

## Seat-Ledger (KV-Binding `SEATS`)

Die Signatur beweist nur, dass wir einen `CL-` Schlüssel ausgestellt haben — nicht, auf wie vielen Geräten er läuft. Deshalb ist das KV-Namespace `SEATS` Pflicht: ohne Binding lehnt `verify` mit 503 ab, statt unbegrenzte Geräte zuzulassen (nur die Unit-Tests setzen `ALLOW_STATELESS_TEST=1`). Das Namespace hält fest, welche Geräte einen Seat belegen:

| Schlüssel | Inhalt |
|---|---|
| `key:<keyId>` | `{ tier, seatLimit, status: "active"\|"revoked", revokedAt, revokedReason, createdAt }` |
| `seat:<keyId>:<machineId>` | `{ seatId, email, tier, activatedAt, lastSeenAt }` |
| `order:<polarOrderId>` | `keyId` (mappt eine Rückerstattung auf den Schlüssel) |

`keyId` ist die ersten 32 Hex-Zeichen von `sha256(licenseKey)`; der Schlüssel selbst wird nicht im Namespace gespeichert. Seat-Limits: `pro`/`community` 1, `team` 5, `enterprise` unbegrenzt (`seatLimit: null`). Ein bereits vorhandener `key:`-Eintrag gewinnt, sodass ein manuell erhöhtes Limit oder ein Widerruf nicht überschrieben wird.

Anlegen und binden:

```bash
npx wrangler kv namespace create SEATS --config worker/wrangler.toml
# id in worker/wrangler.toml unter [[kv_namespaces]] eintragen (Block ist auskommentiert vorbereitet)
npx wrangler deploy --config worker/wrangler.toml
```

Notfall-Widerruf eines einzelnen Schlüssels (ohne Rückerstattung):

```bash
node -e "const c=require('node:crypto');const k=process.argv[1].trim();console.log(c.createHash('sha256').update(k).digest('hex').slice(0,32))" "CL-PRO-..."
npx wrangler kv key get "key:<keyId>" --namespace-id <ID> --config worker/wrangler.toml
npx wrangler kv key put "key:<keyId>" '{"tier":"pro","seatLimit":1,"status":"revoked","revokedAt":"2026-01-01T00:00:00Z","revokedReason":"manual"}' --namespace-id <ID> --config worker/wrangler.toml
```

Grenzen: KV ist eventual consistent (Reads bis ~60 s veraltet), und es gibt kein bedingtes Schreiben. Zwei gleichzeitige Aktivierungen können daher beide die Zählung passieren; der Verlierer löscht seinen Seat direkt wieder (kompensierende Prüfung) und erhält 409. Für hart lineare Garantien wäre D1 nötig. Bereits ausgestellte Sitzungstoken bleiben bis zu 7 Tage gültig — ein Widerruf wirkt sofort auf neue Aktivierungen und auf jede Verlängerung, nicht rückwirkend auf ein lokal gespeichertes Token.

## Deploy

```bash
npx wrangler deploy --config worker/wrangler.toml
npx wrangler secret put POLAR_WEBHOOK_SECRET
npx wrangler secret put RESEND_API_KEY       # Mailversand der Lizenzschlüssel
npx wrangler secret put LICENSE_SECRET       # HMAC-Secret für CL- Schlüssel (nur hier, nicht im Paket)
npx wrangler secret put LICENSE_SIGNING_KEY  # RSA-2048 PKCS8 (base64), signiert die Sitzungstoken
```

Secrets werden beim Lesen getrimmt: ein Zeilenumbruch, den `wrangler secret put` beim Durchpipen anhängt, ist damit unschädlich. Eine Rotation von `LICENSE_SECRET` macht bereits ausgestellte `CL-` Schlüssel ungültig (`CLA-`/`LENS-` Schlüssel von Polar bleiben gültig, weil sie online bei Polar geprüft werden).

Ohne `LICENSE_SIGNING_KEY` antwortet `/api/v1/seats/verify` mit 503, ohne `LICENSE_SECRET` verweigert der Webhook die Ausstellung. Der öffentliche Schlüssel zu `LICENSE_SIGNING_KEY` steht als `LICENSE_TOKEN_PUBLIC_KEY` in `src/licence-token.js` (re-exportiert aus `src/licensing.js`); beide müssen zusammengehören, sonst lehnen CLI und Browser die Token ab.

`wrangler.toml` bindet den Worker ausschließlich an die Custom Domain `license.kellersystems.dev`; die Zone muss im selben Cloudflare-Account liegen. `workers_dev = false` sorgt dafür, dass es keine zweite `*.workers.dev`-Adresse gibt — CLI und Browser sprechen genau einen Origin an, den eine Kanzlei whitelisten kann (`wrangler dev` läuft davon unberührt lokal).

**Betriebsvoraussetzung:** Bot Fight Mode der Zone beantwortet Aufrufe ohne Browser auf der Custom Domain mit HTTP 403. Damit CLI-Clients nicht blockiert werden, ist eine WAF-Ausnahme für `POST https://license.kellersystems.dev/api/v1/seats/*` nötig. Fehlt sie, meldet die CLI den 403 mit genau diesem Hinweis — sie weicht nicht mehr auf eine Ersatzdomain aus.

Im Polar-Dashboard den Webhook auf `https://license.kellersystems.dev/api/v1/webhook/polar` zeigen lassen.

Absender ist `ClauseLens <lizenz@kellersystems.dev>`, änderbar über `LICENSE_FROM_EMAIL`. Die Absenderdomain muss bei Resend verifiziert sein, sonst antwortet Resend mit HTTP 403 ("domain not verified"), der Worker gibt 502 zurück und Polar wiederholt die Zustellung. Ohne `RESEND_API_KEY` wird der Schlüssel weiter ausgestellt, aber nicht gemailt (`emailSent: false` im Delivery-Log).

## Lokal prüfen

```bash
node --test test/worker.test.js
npx wrangler dev worker/index.js --config worker/wrangler.toml
```
## Deploy aus dem DSH-Desktop (Windows)

Im DSH-Desktop läuft `node` als eingebettetes Electron (`process.versions.electron` gesetzt). Wranglers Argument-Parser erkennt dann die CLI-Argumente nicht (`Unknown arguments: <cli.js>, ...`, `yargs validation error`). Ein Preload neutralisiert die Electron-Marker für den Aufruf:

```js
// .secrets/wrangler-preload.cjs
try { delete process.versions.electron; } catch {}
try { delete process.versions.chrome; } catch {}
```

```powershell
npm.cmd install --no-save --no-package-lock wrangler@4
node --require ./.secrets/wrangler-preload.cjs node_modules\wrangler\bin\wrangler.js deploy --config worker/wrangler.toml
```

Der Preload wird an Wranglers Kindprozesse vererbt. Secrets genauso setzen, z. B. `$value | node --require ./.secrets/wrangler-preload.cjs node_modules\wrangler\bin\wrangler.js secret put NAME --config worker/wrangler.toml` (der Zeilenumbruch aus der Pipe wird beim Lesen getrimmt). `node_modules/` ist gitignored, `.secrets/` ebenfalls.
