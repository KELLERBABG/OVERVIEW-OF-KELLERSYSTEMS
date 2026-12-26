# TerraFlux / FieldSense — Full Project Assessment

**Assessed:** 2026-12-02
**Code state:** commit `d68e012` (2026-11-28) plus an uncommitted working tree: 11 modified files, 2 untracked files (including this assessment)
**Scope:** the entire repository — `src/` (5,923 lines of Python), `tests/` (20 files, 142 tests), 9 database tables, 34 endpoints across 29 distinct paths, a 1,222-line dashboard, 15 Markdown documents (14 pre-existing plus this assessment), hardware/firmware specifications, deployment and CI configuration
**Method:** full read of `src/`, `tests/`, `config/`, `migrations/`, `docs/` and the root documents; execution of the test suite, lint and Alembic drift check; a scripted probe against a throwaway SQLite database (no writes to the real `fieldsense.db`); re-computation of the economics model. No source code was modified. Details in §2 and Appendix C.

---

## 0. Verdict at a glance

> **TerraFlux is a credible, unusually complete technical MVP — and not yet a product that should be put in front of a paying grower.**
>
> The vertical slice is real: a LoRaWAN uplink is decoded, weighted into a root-zone moisture value, compared against an FAO-56 RAW threshold, turned into a gross/net irrigation recommendation, delivered over Telegram with scoped buttons, confirmed by the grower, and written into an audit trail. That is more than most agri-tech prototypes ever reach.
>
> What blocks deployment is not missing features. It is **trust**: a default administrator password printed on the public login page, predictable invite tokens that let a stranger take over a block's advisory channel, plausible-looking sensor values fabricated when data is missing or stale, and deliveries that can silently be "simulated" while the system reports success.

| Audience | Readiness | Score |
| :--- | :--- | :---: |
| Demo / technical evaluation | Works well; impressive breadth | **8.5 / 10** |
| Supervised pilot, 1–5 friendly farms | Blocked by six P0 issues; viable after the ~4-week Phases 0–1 | **4.5 / 10** now → **8 / 10** after Phases 0–1 |
| Commercial SaaS (paying customers, support, billing) | Missing operational, legal and commercial layers | **3 / 10** |
| Shippable hardware product | Reference design only; the repository's own `HARDWARE.md` says not to build it yet | **2 / 10** |
| **Overall, weighted (§3)** | Strong prototype, weak production system | **5.9 / 10** |

**One-sentence recommendation:** keep the software, run a small supervised pilot on commercial off-the-shelf probes, fix the six P0s first, and treat every savings or payback figure as a hypothesis until a season of field data exists.

---

## 1. What the project actually is

TerraFlux (the code and API call it "FieldSense Engine") is a Python 3.12 / FastAPI / SQLModel service for precision irrigation of vineyards and orchards. Its promise is a single actionable message per day instead of a dashboard:

> *"Run the drip for 12.0 mm tomorrow at 06:00 — 40 minutes on V4, zone B2."*

The implemented flow, verified in code and tests:

1. **Ingest** — `POST /api/v1/telemetry/ttn` accepts a TTN v3 / ChirpStack uplink, checks a pre-shared secret, and decodes Dragino LSE01, Cayenne LPP or a 12-byte multi-depth frame.
2. **Normalise** — optional 15/30/60 cm readings are weighted 25/50/25 (renormalised over reported depths) into one root-zone VWC; a 60 cm rise > 2 % is flagged as deep percolation.
3. **Model** — `WaterBalanceEngine` derives TAW, RAW, the critical VWC threshold, depletion and a stress index from `config/crops.yaml` and `config/soils.yaml`.
4. **Decide** — `AgronomicAdvisor` combines today's/tomorrow's ET₀ from Open-Meteo, rain forecasts, crop stage, RDI strategy and soil infiltration limits into a net depth, a gross depth, a duration and a start time.
5. **Deliver** — an `AdvisoryAlertModel` row is written, then `AdvisoryDispatcher` sends Telegram (primary) and/or Twilio WhatsApp (secondary), retrying failures and logging every attempt.
6. **Close the loop** — `DONE`, `STATUS`, `WATER 15mm`, `DELAY 1D`, `PAUSE 3D` are parsed from replies or inline buttons; a confirmation consumes the pending advisory and writes an `IrrigationEventModel`.
7. **Audit** — advisories, irrigations, dispatches and valve commands have their own tables and read endpoints. A scheduler lock elects one worker for the daily dispatch; the weekly digest and escalation check bypass it.

### Component map

| Layer | Main modules | Lines | Maturity |
| :--- | :--- | ---: | :--- |
| Agronomy | `core/water_balance.py`, `core/advisor.py` | 509 | Good core, several simplifying assumptions (§6) |
| Persistence | `core/models.py`, `api/database.py`, `migrations/` | 1,216 | Works on SQLite; Postgres unproven; dual migration path |
| HTTP API | `api/main.py` | 1,808 | Complete surface, but monolithic and duplicated |
| Scheduling | `api/scheduler.py` | 481 | Thoughtful lease/idempotency, some races remain |
| Messaging | `bot/handler.py`, `formatter.py`, `dispatch.py`, clients | 1,033 | Functional; delivery semantics are misleading (§5) |
| Ingestion | `ingestion/lorawan_decoder.py`, `weather.py` | 283 | Works; malformed-payload handling is unsafe |
| Actuation | `actuation/` | 227 | Clean boundary; simulated by default; no flow feedback |
| Dashboard | `src/ui/templates/index.html` | 1,222 | Rich operator console; no onboarding UI; production gaps |
| Tests | `tests/` | 2,627 | Strong for logic/API, thin on concurrency and clients |
| Docs | 15 Markdown files | — | Extensive, but internally contradictory (§12) |

### Repository metrics

| Metric | Value |
| :--- | :--- |
| Python in `src/` | 5,923 lines |
| Python including tests and migrations | 9,098 lines |
| Test suite | **142 passed in 6.28 s** |
| Statement coverage | **82 %** |
| Lint | `ruff check src tests` → clean (`E`, `F`; `E501` ignored) |
| Migrations | 4 Alembic revisions; `alembic check` → no drift |
| HTTP endpoints | 34 across 29 distinct paths (35 `@app.` decorators include the middleware) |
| Database tables | 9 |
| Dependencies | 11 runtime, pinned; no lockfile with hashes |
| Licence | **none present** |

---

## 2. Verification performed

| Check | Command | Result |
| :--- | :--- | :--- |
| Test suite | `python -m pytest -q --cov=src` | **142 passed, 6.28 s, 82 %** |
| Lint | `python -m ruff check src tests` | **All checks passed** |
| Schema drift | `python -m alembic check` | **No new upgrade operations detected** |
| Public page | `TestClient` GET `/` | Contains the literal string `[retired published password]` |
| Empty WhatsApp POST | `TestClient` POST `/api/v1/whatsapp/webhook`, empty form | **200**, returns live status of the seeded Kaiserstuhl field |
| Invite-token rebind | POST Telegram update `/start kaiser_alpha` from chat `555000111` | **200**; the seeded field's `farmer_chat_id` becomes `555000111` |
| Simulation bounds | `POST /simulation/run?days=0` and `days=-3` | **500 Internal Server Error** both |
| PATCH null | `PATCH /fields/1 {"paused_until": null}` | **200** but `updated: []` — the value is silently ignored |
| Auth on fields | `GET /api/v1/fields` without token | **401** (correct) |
| Economics re-run | `BOMEconomicsModel.evaluate_economics(20, 3, 1.20)` | €14,850 baseline, €4,353 savings, €447 year-1 cost, 1.2-month payback, 1,518 % 3-year ROI |

**What was not verified, and therefore is not claimed:** real Telegram/Twilio/Open-Meteo traffic, the Docker image build, PostgreSQL, browser rendering or interaction, hardware, load/concurrency behaviour, and a real grower confirming a watering. Those remain code-read findings or open risks, labelled as such below.

---

## 3. Scorecard

| Dimension | Weight | Score | Rationale |
| :--- | ---: | :---: | :--- |
| Product definition and differentiation | 15 % | 8.0 | Sharp problem, specific promise, clear persona. The "one message, one millimetre" idea is genuinely good. |
| Agronomic model | 20 % | 6.0 | Real FAO-56 vocabulary and sensible gross/net handling, but probe-anchored rather than a true daily balance, and several assumptions are unvalidated. |
| Software engineering | 15 % | 6.5 | Clean layer boundaries and readable code, undermined by a 1,808-line API module, decision logic duplicated in four places and import-time side effects. |
| Security and privacy | 15 % | 3.5 | Many correct controls (tenant checks, token revocation, webhook secrets) coexist with public admin credentials, 32-bit invite takeover, development-mode webhooks and no GDPR surface. |
| Reliability and operations | 10 % | 5.0 | Good ideas (lease, idempotency, audit tables) but SQLite + two workers, blocking async webhooks, digest races and no observability. |
| Tests and CI | 10 % | 7.5 | 142 deterministic, offline tests and three CI gates are above average; concurrency, clients, Postgres and UI are untested. |
| Documentation and honesty | 10 % | 5.5 | Voluminous and often excellent (`HARDWARE.md`), but the whitepaper, runbook, test counts and hardware pitch contradict the code. |
| Commercial readiness | 5 % | 4.0 | No billing, no pilot data, no certification, no support model; ROI is a spreadsheet with an unvalidated 18 % assumption. |
| **Weighted total** | **100 %** | **5.9** | A strong prototype, not a production product. |

Readiness is not one number, because the failure modes differ by stage: the demo is convincing, a supervised pilot is close, and a commercial launch is months away.

---

## 4. What is genuinely good

1. **The vertical slice is complete and coherent.** Ingest → decode → root-zone weighting → water balance → decision → message → reply → audit all exist and are exercised by tests. Most projects at this stage have a model *or* a bot, not both.
2. **The agronomy is not cosmetic.** TAW/RAW, the FAO-56 threshold, stage-specific Kc, RDI via a raised depletion fraction, infiltration caps, split-cycle advice, zone-level selection and a strict gross/net distinction are all implemented. That is a real domain model.
3. **Depth conventions are explicit.** The code and README agree that advisories speak in **gross** millimetres and store **net** millimetres, with the gross value and efficiency preserved in event notes. This is the kind of detail that usually rots.
4. **Tenant isolation is mostly correct.** `require_field_access` is applied to field-scoped reads and writes; contact data and invite tokens are hidden from non-owners; self-registration cannot create an admin; role changes require an admin token.
5. **Authentication is better than typical prototype grade.** PBKDF2-HMAC-SHA256 with per-user salt, constant-time comparison, signed tokens with expiry, a `token_version` that gives server-side logout, login lockout and rate limits.
6. **Webhook security is fail-closed in production.** TTN requires a shared secret, Telegram requires its secret header, Twilio requires an HMAC signature, and missing configuration returns 503 rather than accepting traffic.
7. **The test suite is real and deterministic.** A throwaway SQLite database, `httpx.MockTransport` for Open-Meteo with all other hosts blocked, 142 tests in ~6 seconds, plus lint, coverage and migration-drift gates in CI.
8. **Audit trails exist.** `dispatch_logs`, `actuation_events`, advisory statuses and irrigation events make it possible to answer "what was advised, what was delivered, what was applied" — the right instinct for a safety-adjacent product.
9. **`HARDWARE.md` is excellent and unusually honest.** It argues against building custom hardware in year one, names the RED/WEEE/BattG burden, explains why cheap capacitive probes drift under fertigation, and lists specific electrical errors in the repository's own hardware and firmware specs. That document is more valuable than the marketing page.
10. **The code is readable.** Dataclasses for value objects, clear module names, consistent logging, no clever abstractions. A new engineer can follow the flow.

---

## 5. Findings

Severity is about **harm in the intended use**, not code style.

- **P0 — blocker:** can cause account takeover, wrong irrigation advice, or silent non-delivery. Fix before any real farm.
- **P1 — pilot hardening:** will bite within weeks of real use; fix before a paid pilot.
- **P2 — scale/commercial:** limits growth, compliance or maintainability.
- **P3 — polish:** confusing or untidy, low immediate risk.

### 5.1 P0 — blockers

#### P0-1. Default administrator credentials are public, and cannot be changed through the product

**Evidence:**
- `src/api/database.py:244-256` seeds `admin@terraflux.ag` with password `[retired published password]` on every fresh database.
- `src/ui/templates/index.html:1217` prints those credentials in the login modal of the public `/` page.
- `docs/WALKTHROUGH.md:86` repeats them.
- The route inventory contains **no** password-change, password-reset or user-administration endpoint beyond role assignment.
- Verified: `GET /` contains `[retired published password]`; login with those credentials succeeds.

**Impact:** anyone who can reach a default deployment owns the administrator account, sees every field and contact record, can dispatch messages to growers and execute valve plans. Because there is no password-change route, an operator cannot fix this through the UI. The production boot check refuses the default `SECRET_KEY` but says nothing about the default admin password.

**Fix (≈0.5–1 day):** require `ADMIN_EMAIL`/`ADMIN_PASSWORD` (or a one-time setup token) in production; refuse to boot with the default; remove the credentials from the UI and docs; add `POST /api/v1/auth/password` and an admin user list/deactivate endpoint; force rotation on first login.

#### P0-2. Predictable, non-expiring invite tokens allow advisory-channel takeover

**Evidence:**
- `FieldModel.invite_token` is generated with `secrets.token_hex(4)` — **32 bits** — and is not unique-constrained.
- The seed uses fixed, guessable tokens: `kaiser_alpha`, `wachau_gala`.
- `WhatsAppCommandHandler` `/start <token>` binds the sender's chat id to the field with no confirmation, no expiry and no single-use rule.
- Verified: a POST from chat `555000111` with `/start kaiser_alpha` returned a welcome message and changed the seeded field's `farmer_chat_id` to `555000111`.
- The same link is displayed in the dashboard and documented as the onboarding mechanism.
- Every successful `/start` writes the token in plaintext to the log (`bot/handler.py:130`: `via token '{token}'`), so anyone with log access can replay the link.

**Impact:** an attacker who guesses, sees or receives a leaked invite link — including anyone with read access to the application log — silently becomes the grower's channel. They receive the advisories (including soil and location data), can answer `DONE`/`DELAY`/`WATER` in the field's name, and the real grower stops receiving messages. There is no notification to the previous chat id and no audit of the rebind.

**Fix (≈1 day):** 128-bit tokens; unique constraint; expiry and single-use; a confirmation step ("this will replace the current device"); notify the previous chat id; record the binding in an audit table; remove fixed seed tokens; redact tokens in logs. Treat an invite token as a bearer credential.

#### P0-3. The system fabricates plausible sensor values when data is missing or stale

This is the most consequential agronomic defect. There is no "no data" state:

| Situation | What the code does | Where |
| :--- | :--- | :--- |
| Field has no probe | Advisory is evaluated at **22.0 %** (scheduler) or **20.0 %** (manual endpoint) | `api/scheduler.py:417`, `api/main.py:1511` |
| Dashboard reads a field without a probe | Shows **22.0 %** moisture | `api/main.py:621` |
| A probe is registered but has never reported | `last_moisture_pct = 22.5`, `last_seen = now` | `core/models.py:120-122` |
| A TTN uplink contains no soil fields (heartbeat, decoder miss) | Moisture/temp/battery default to **22.0 % / 20.5 °C / 3.65 V** and are written as real telemetry | `ingestion/lorawan_decoder.py` (`_as_float`) |
| A probe last reported days ago | Correction is capped at **48 h** of ET/rain, then advice proceeds normally | `core/advisor.py:36-46`, `123` |

**Impact:** the product gives irrigation advice without a measurement, and the message does not disclose the probe's age or that the value is synthetic. In a drought, a dead probe can produce a confident "no watering needed" at 22 %. In a heartbeat-only uplink, a fake 22 % overwrites the real reading and can suppress or trigger an advisory. This is exactly the failure mode a grower cannot detect and will not forgive.

**Fix (≈2–3 days):** add `has_data`/`data_quality`/`last_reading_source`; refuse to advise when no probe exists or the last reading is older than a configurable threshold; never default to a plausible value — use `None` and an explicit "insufficient data" message; only update sensor state when the payload actually contains a soil measurement; show probe age and confidence in the advisory; add regression tests for all four rows above.

#### P0-4. Delivery can be "simulated" while the system reports success

**Evidence:**
- `TelegramBotClient.send_message` returns `{"status": "simulated"}` when `TELEGRAM_BOT_TOKEN` is unset; Twilio does the same without credentials.
- `DispatchResult.delivered` is `failures == 0`, so an all-simulated or all-skipped dispatch reports **delivered: true**.
- `docker-compose.yml` passes `TELEGRAM_BOT_TOKEN=${TELEGRAM_BOT_TOKEN:-}` — optional.
- The dispatch log records `simulated`, but nothing raises an alarm; the dashboard counts only `error/exception/failed` as failed.

**Impact:** with a **missing** token or credentials, the scheduler runs, writes an advisory and reports success while no grower receives anything. (An *expired* token takes the `error` path and is counted as a failure, so it is visible in `dispatch_logs`; the silent case is a blank channel configuration.) In an irrigation product this means the crop is not watered and nobody knows. The ops runbook tells operators to grep for `SCHEDULED DISPATCH`, which will look healthy.

**Fix (≈0.5 day):** fail closed in production when no delivery channel is configured; distinguish `sent` from `simulated` in `delivered`; surface `simulated` as a warning in the dashboard and dispatch endpoint; add a startup check and a health signal for channel configuration.

#### P0-5. Development-mode webhooks trust unauthenticated callers; WhatsApp defaults to a real grower

**Evidence:**
- `handle_whatsapp_webhook` initialises `from_number = '+4915123456789'` and `body = 'STATUS'` before parsing. Verified: an empty form POST returns the live status of the seeded Kaiserstuhl field, including moisture, temperature, battery and last uplink.
- `handle_telegram_webhook` enforces `X-Telegram-Bot-Api-Secret-Token` only when `ENFORCE_WEBHOOK_AUTH` is set or `ENVIRONMENT == 'production'`; both default to development.
- `receive_ttn_uplink` checks `X-TTN-Webhook-Secret` only when `TTN_WEBHOOK_SECRET` is set, and fails closed only in production; the secret defaults to `None` and `ENVIRONMENT` to `development`. The suite itself posts an unauthenticated multi-depth uplink and expects 200 (`tests/test_multidepth.py:107-121`).
- The seeded chat ids (`900000001`, `900000002`) are in `database.py`. All three ingestion/command handlers are therefore unauthenticated on a default deployment.

**Impact:** unauthenticated read of a tenant's live telemetry through WhatsApp, unauthenticated `DONE`/`DELAY`/`WATER` commands through Telegram, and unauthenticated injection of fake soil readings through TTN, all on a dev/default deployment. The TTN path is the most dangerous: fabricated readings steer the agronomic model and the resulting advice. The known chat ids make the Telegram path directly exploitable. It is also a correctness bug — a malformed payload should never be interpreted as a command from someone else.

**Fix (≈2–3 hours):** default to empty; reject missing sender with 400; never fall back to seeded contact data; require Twilio signature validation plus Telegram and TTN secrets whenever the channel is configured, with an explicit test-only bypass; keep seeded chat ids in fixtures only.

#### P0-6. Any authenticated grower can claim an orphaned probe

**Evidence:** `bind_sensor` checks ownership only when the sensor already has a `field_id`. For an unbound probe it skips straight to checking the target field, so any grower can bind any unbound DevEUI to their own block. `update_sensor` correctly restricts unbound probes to admins, so the two routes disagree.

**Impact:** a probe that uplinks before it is registered (the documented TTN flow) can be stolen by another tenant, or blocked for its rightful owner because DevEUI is globally unique. The thief then controls the readings that drive advice. DevEUIs are transmitted over the air and are not secrets.

**Fix (≈0.5 day):** require a per-probe claim code, a pre-registration record, or admin-only binding; make `bind` and `update` consistent; audit who bound what.

### 5.2 P1 — fix before a paid pilot

| # | Finding | Evidence | Impact | Fix |
| :--- | :--- | :--- | :--- | :--- |
| P1-1 | **Twilio signature can fail behind a TLS proxy.** The signature is computed over `str(request.url)`; uvicorn trusts forwarded headers only from `forwarded_allow_ips` (loopback by default), and the image does not set `FORWARDED_ALLOW_IPS`. | `api/main.py` (`validate_signature(str(request.url), …)`), Dockerfile CMD | In a typical container/cloud proxy the app sees `http://…`, Twilio signed `https://…` → inbound WhatsApp returns 403. | Set `FORWARDED_ALLOW_IPS`/`--forwarded-allow-ips` for the proxy, or validate against a configured public URL; test with a real Twilio request. |
| P1-2 | **"Meta WhatsApp" is not implemented.** The JSON branch reads top-level `From`/`Body`; Meta Cloud API nests messages under `entry[0].changes[0].value`. There is no Graph API client. | `api/main.py:1582-1600`, no `graph.facebook` in `src/` | The README and architecture claim Meta support; a Meta webhook will be ignored or misread. | Either implement Meta Cloud API properly or remove the claim. |
| P1-3 | **WhatsApp 24-hour template is half-wired.** `TWILIO_ADVISORY_CONTENT_SID` is sent, but `content_variables` is never passed by the dispatcher. | `bot/twilio_client.py:28-54`, `bot/dispatch.py` call site | An approved utility template with placeholders will be rejected by Twilio; the 24-hour-window problem the feature was meant to solve remains. | Build the template variables from the decision and pass them; add a fallback and a test. |
| P1-4 | **Confirmation shows a different number than the grower entered.** `WATER 15mm` is treated as gross, logged as 13.5 mm net at the default 90 % efficiency (the seeded orchard uses 92 %), and the reply says "Logged 13.5mm". `DONE` on a 12.0 mm gross advisory replies "10.8mm". | `bot/handler.py` (`format_confirmation_reply(field.name, net_depth, …)`), `bot/formatter.py` | The grower cannot reconcile the message with the valve they ran; erodes trust in every later number. | Say both: "15.0 mm gross ≈ 13.5 mm net at 90 % efficiency"; same for advisory confirmations. |
| P1-5 | **Unscoped Telegram status buttons.** The status keyboard sends `WATER 10mm` and `DELAY 1D` without a field/zone, unlike advisory buttons. | `bot/formatter.py` (`format_telegram_status`) | A multi-block grower can pause the wrong block or log water against the first matching field. | Use the same action + field id + zone payload everywhere. |
| P1-6 | **Stored XSS in the dashboard via field name.** The field selector builds `<option>` HTML with unescaped `f.name`; a grower can name a field `<img src=x onerror=…>` and execute script in an admin's session. | `ui/templates/index.html:584-586` | Token theft from `localStorage`, full account takeover of the admin who opens the selector. | Escape/`textContent`, or build options with DOM APIs; add a CSP; move the token out of `localStorage` if possible. |
| P1-7 | **The dashboard simulator cannot work in production.** Quick replies POST to `/api/v1/telegram/webhook` without the `X-Telegram-Bot-Api-Secret-Token` header, which is required when the secret is configured. | `ui/templates/index.html` (`sendQuickReply`, `handleUserChatSubmit`) | The advertised virtual phone returns 401 when the secret is set (503 when it is missing); the "confirm done" demo silently does nothing. | Route simulator messages through an authenticated development-only endpoint, or label it dev-only and hide it in production. |
| P1-8 | **The simulator can act on the wrong field.** It uses `field.farmer_phone` as the chat id and falls back to the demo phone when a field has no phone. | `ui/templates/index.html:542,598,936,971` | A grower-created field with no phone sends `DONE`/`DELAY` to the seeded demo field. | Use the field's real `farmer_chat_id` and fail visibly when it is absent. |
| P1-9 | **No password change, reset, email verification or team model.** Fields belong directly to one user; there is no organisation, no sharing and no per-farm agronomist. | Route inventory, `FieldModel.user_id` | Self-serve customers cannot recover accounts; a farm with an owner and an agronomist must share one login. | Add password change/reset, email verification, and an org/team layer (or explicitly position as single-operator). |
| P1-10 | **Async webhooks perform blocking work.** `handle_whatsapp_webhook` and `handle_telegram_webhook` are `async def` but call synchronous SQLModel sessions, and Telegram sends the reply with a synchronous `httpx.Client` (8 s timeout), on the event loop. | `api/main.py` webhook handlers, `bot/telegram_client.py` | Under load, one slow Telegram call stalls every request in that worker. The scheduler was fixed with `asyncio.to_thread`; webhooks were not. | Make the handlers sync (`def`) so FastAPI uses the threadpool, or use `await asyncio.to_thread` / an async client. |
| P1-11 | **Rate limiting is per process and spoofable.** `client_key` trusts `X-Forwarded-For` unconditionally; counters live in memory; two uvicorn workers have separate counters and separate lockouts. | `api/main.py:52-58`, `core/rate_limit.py` | Per-IP limits are bypassed by rotating the header; account lockout allows roughly twice the attempts; a restart clears everything. | Trust XFF only from configured proxies; back the limiter with Redis for multi-worker; key lockout by account, not process. |
| P1-12 | **Weekly digest and escalation bypass the dispatch lease.** `run_weekly_digest` and `run_escalation_check` run hourly in every worker outside `_acquire_dispatch_lock`; digest idempotency is a read-then-write with no unique constraint. | `api/scheduler.py` (`_scheduler_loop`, digest/escalation methods) | Duplicate weekly digests and duplicate escalation messages; the digest logs `sent` even when both channels failed; escalation marks the alert `ESCALATED` regardless of outcome, and it is Twilio-only, so a Telegram-first deployment never reaches the second contact. | Put both behind the same lease/leader election; add a unique dispatch key; record real channel outcomes. |
| P1-13 | **No observability.** No metrics, tracing, JSON logs, error tracking or alerting. Failures are visible only by querying `/dispatches` or grepping stdout. | `core/logger.py`, no metrics dependency | An operator cannot answer "are advisories being delivered?" without manual SQL; no SLO can be measured. | Add structured logs with request id, counters for dispatch success/failure by channel, and an alert on failed dispatches or stale probes. |
| P1-14 | **No GDPR surface.** Phone numbers, names, coordinates, chat ids and telemetry are stored indefinitely; there is no privacy policy, export, erasure, retention or consent record; logs contain PII. | Models, logger, no endpoints | EU commercial deployment is legally exposed; a data-subject request cannot be satisfied through the product. | Add export/delete, retention policy, log redaction and a DPA/privacy pack before selling in the EU. |
| P1-15 | **Input validation gaps.** `area_ha`, `latitude`, `longitude`, `probes_count` and `days` are unbounded; timezone is unvalidated; `PATCH` uses `exclude_none`, so optional values cannot be cleared. | `api/main.py` request models, `FieldUpdateRequest`; verified `PATCH paused_until: null` returns `updated: []` | Nonsense geometry breaks weather and ROI; `days=0`/negative returns 500 (verified); a huge `days` allocates 24×days objects (DoS); a pause cannot be cleared via the API. | Add bounds and timezone validation; use `model_fields_set` instead of `exclude_none`; guard `days` at e.g. 1–90. |
| P1-16 | **Multi-probe history and zones are lossy.** Telemetry returns only the first probe of a field; `_zone_payload` is a dict keyed by zone, so two probes in one zone overwrite each other. | `api/main.py:1348`, `_zone_payload` | A 4-probe block shows one probe's history; per-zone status can silently drop a probe. | Return all probes or filter by sensor; aggregate multiple probes per zone instead of last-wins. |
| P1-17 | **Timestamps are UTC but displayed as local.** API payloads are naive UTC ISO strings; `new Date(iso)` treats them as local, and the chart uses the hour substring. | `ui/templates/index.html` (`formatTimestamp`, `renderChart`), API serialisers | History and chart times are shifted by the farm's offset; an operator can misread when an irrigation happened. | Serialise with `Z`/offset and convert in the browser; label the axis with the farm timezone. |
| P1-18 | **The Telegram bot username is hardcoded.** Every deep link is `https://t.me/TerraFluxBot?start=…`, but `docs/TELEGRAM_BOT_SETUP.md` tells the operator to create `terraflux_agro_bot`; there is no `TELEGRAM_BOT_USERNAME` setting. | `api/main.py:542,644,692,759,802`, `ui/templates/index.html:522,601` | Following the setup guide produces invite links that open the wrong bot, so onboarding fails. | Add a configured username and use it in every link and in the UI. |
| P1-19 | **Telegram interactive replies are sent as raw Markdown with `parse_mode="HTML"`.** Only the daily advisory runs `to_telegram_html`; status, help, welcome and confirmation replies pass Markdown strings straight to `send_message`. | `bot/handler.py:430,446`, `bot/formatter.py` (`format_telegram_status` is unused) | Growers see literal `*bold*`; a field name containing `&` or `<` makes Telegram return 400, so the command is acted on but the reply is lost. | Render replies to HTML like the advisory, or send them without `parse_mode`; add a test with `&`/`<`. |
| P1-20 | **No Telegram update deduplication.** `handle_telegram_update` ignores `update_id` and `callback_query.id`; only `DONE` has a 12-hour content dedup. | `bot/handler.py` | Telegram retries a slow webhook, so a duplicate `WATER 15mm` or `DELAY 1D` can be applied twice. | Persist processed update ids (unique constraint) and make command handling idempotent. |

### 5.3 P2 — scale and commercial

| # | Finding | Why it matters |
| :--- | :--- | :--- |
| P2-1 | **SQLite with two uvicorn workers.** Writes are serialised; `busy_timeout` is 5 s and the scheduler/webhooks write concurrently. | First contention symptom is `database is locked` 500s. Fine for a handful of farms; not for 50+. The Postgres path is advertised but untested. |
| P2-2 | **The dispatch lease can expire mid-run.** TTL is 300 s; a cold weather call times out at 8 s per coordinate, and dispatch retries can add 2+4 s per channel. | Around 30–40 fields that share the alert hour and have distinct coordinates can exceed the 300 s lease with a cold cache; a second worker can start and the per-field idempotency check is read-then-write. Measured arithmetic, not a load test. |
| P2-3 | **The lease acquisition is read-then-write.** Two workers can both see an expired lease, update it and commit, each believing it holds the lease. | Narrow race, but the lock is a core safety claim. Use a conditional `UPDATE … WHERE expires_at < now` or a DB advisory lock. |
| P2-4 | **Advisory logic is duplicated in four places.** The same sensor → critical zone → weather → decision → alert block appears in `scheduler._dispatch_fields`, `evaluate_field_advisory`, `create_field_actuation_plan` and `execute_field_actuation`. | Drift is inevitable; a fix in one path will miss the others. Extract one `AdvisoryService`. |
| P2-5 | **`main.py` is 1,808 lines and the dashboard is 1,222 lines of inline HTML/JS/CSS.** | Slow to review, test and secure. Split into routers and static assets; the codebase's own GAP_ANALYSIS recommends this. |
| P2-6 | **Two migration systems.** Alembic plus a ~200-line hand-rolled SQLite `ALTER TABLE` loop, executed by `create_db_and_tables()` at import time (which also seeds an admin). | Importing the app writes to the database; tests had to work around it; Postgres gets no backfills; the two paths can diverge. Make Alembic the only path and seeding explicit. |
| P2-7 | **No billing or subscription system.** The ROI model charges €60/probe/year; nothing in the product can collect it. | Monetisation is a spreadsheet, not a product. Need plans, metering, invoices/tax handling, dunning. |
| P2-8 | **No field trial or calibration data.** No accuracy figures, no comparison against a lysimeter or grower practice, no false-alarm rate. | The core value claim (18 % water saved) is unproven for this implementation. |
| P2-9 | **Hardware is a reference design, and the repository knows it.** The €55 BOM lacks a gateway, certification, per-site calibration and installation; `HARDWARE.md` recommends COTS instead. | Selling the €89 kit as-is is not viable; the two hardware strategies in the docs conflict (§12). |
| P2-10 | **No over-irrigation/saturation advice.** A reading above field capacity still reports "optimal"; deep percolation and EC are stored but never influence the decision or the message. | The system optimises for "not too dry", not "not too wet"; leaching and water waste are invisible to the grower. |
| P2-11 | **No flow/valve feedback.** Actuation is open-loop; a stuck valve, burst line or zero flow is undetectable. | The most dangerous failure in irrigation is water where it should not be. `HARDWARE.md` describes the closed loop; the code does not implement it. |
| P2-12 | **No backups, retention or archival.** The runbook's `sqlite3 .backup` is manual; telemetry grows without a retention policy. | A lost volume loses the audit trail and the soil history the model depends on. |
| P2-13 | **Tests miss the riskiest paths.** `telegram_client` 31 %, `twilio_client` 58 %, `database` 68 %, scheduler lease untested, no concurrency, no malformed-payload tests, no Postgres, no migration downgrade, no UI tests. | The 82 % headline overstates confidence in the integration edges. |
| P2-14 | **CI is decent but narrow.** Python 3.11/3.12, lint, tests, coverage, Alembic. No Docker build, no type check, no dependency vulnerability scan, no Postgres job, no Windows job, no scheduled run. | Regressions in packaging or platform behaviour reach `main` undetected. |
| P2-15 | **No licence.** No `LICENSE`, `SECURITY.md`, `CONTRIBUTING.md` or code of conduct. | "Open hardware" and public GitHub are ambiguous without a licence; commercial users cannot rely on it. |
| P2-16 | **`/history` totals count only the fetched page.** The endpoint applies `limit` to each list, then sets `summary.advisories = len(alerts)`, `irrigations = len(events)` and sums `depth_applied_mm` over that page. | The dashboard shows them as headline Advisories / Irrigations / Applied (net) figures with no window or "last N" label, but they silently cap at the page size (default 25), so the water figure is wrong. Use `COUNT`/`SUM` queries or label them with the window. |
| P2-17 | **`POST /simulation/run?persist=true` mutates a live sensor.** It overwrites `last_moisture_pct`, `last_temp_c`, `battery_volts`, `last_seen` and writes `source='simulation'` readings into the real probe's timeline. | The next advisory for that field is computed from synthetic state, and the audit trail mixes simulated and measured data. Require admin, or use a dedicated simulated sensor and never touch a real probe. |
| P2-18 | **TwiML reply is unescaped.** `reply_text` is interpolated into the XML response with an f-string. | A field name containing `&` or `<` produces invalid TwiML, so Twilio shows an error instead of the reply. Escape the text before interpolation. |

### 5.4 P3 — polish and correctness

| # | Finding |
| :--- | :--- |
| P3-1 | German copy error: `advisory.no_water` says **"KEIN BESSERN NÖTIG"** (not German) instead of "KEINE BEWÄSSERUNG NÖTIG"; other German lines are stiff ("Gut, Wasser zu sparen!"). |
| P3-2 | Status always prints battery **"(Healthy)"**, even at 3.1 V. |
| P3-3 | A "no watering needed" advisory is stored with status **`AUTO_LOGGED`**, which reads as if water was applied. |
| P3-4 | `DONE` with no pending advisory logs a **fabricated 10 mm** event and tells the grower it was logged. Deliberate (and tested), but it should ask for a depth instead. |
| P3-5 | `DONE` after the 12-hour dedup window with no advisory logs another 10 mm; there is no daily cap. |
| P3-6 | `README.md` quickstart still advertises a **"Virtual WhatsApp Smartphone Mockup"**; the UI is Telegram. |
| P3-7 | Test counts drift: `docs/WALKTHROUGH.md:62` says **136**, `GAP_ANALYSIS.md` says 136, actual **142**. |
| P3-8 | `docs/OPERATIONS_RUNBOOK.md:12-18` uses `fieldsense-api`; the compose service is **`terraflux-api`**. Copy-pasted commands fail. |
| P3-9 | `get_current_user_optional` is dead code. |
| P3-10 | `run_hourly_dispatch` stores `forecast_et0_mm=weather.et0_tomorrow_mm` but `forecast_rain_mm=weather.rain_next_48h_mm`; the digest then sums these as if they were the same window. |
| P3-11 | `optimal_start_time` is a string `'06:00'`/`'07:00'` in farm-local time; the valve controller receives it without a timezone. |
| P3-12 | No `updated_at`, `last_login` or `created_by` on mutable records; the request id is logged but never persisted. |
| P3-13 | The dashboard uses 10 px text, colour-only status and no ARIA labels on charts; accessibility is poor. |
| P3-14 | Tailwind, Chart.js and Font Awesome load from CDNs without SRI or a CSP; the app cannot render the dashboard offline and inherits third-party supply-chain risk. |
| P3-15 | `docs/ARCHITECTURE.md` still has WhatsApp-only sequence diagrams and omits the scheduler lease, digest and escalation flows. |
| P3-16 | There is no `RESUME` command. `PAUSE 3D` can be issued, but a grower cannot end a pause early through the bot; `PATCH` also refuses `paused_until: null` (P1-15). |

---

## 6. Agronomic review

### 6.1 What is scientifically sound

- **TAW/RAW definitions are correct.** `TAW = 1000 × (θFC − θWP) × Zr`; `RAW = p × TAW`; the threshold `θFC − p(θFC − θWP)` is computed correctly (`core/water_balance.py`).
- **Gross/net separation is consistent.** The advisory reports gross millimetres to run and net millimetres to the root zone; duration uses the net application rate; the event stores net and notes gross plus efficiency. This is better than most commercial tools.
- **Kc by stage and crop** comes from `config/crops.yaml` with plausible values (grapevine 0.30/0.60/0.75/0.45, apple 0.50/0.85/1.05/0.70, maize 0.40/0.80/1.15/0.60, olive 0.50/0.65/0.65/0.55).
- **Infiltration and window caps** prevent the classic "run the valve for 32 hours" recommendation and produce a split-cycle instruction. That is a real usability insight.
- **Zone selection** picks the probe with the smallest margin to its threshold, which is a defensible way to prioritise a block.
- **RDI** is modelled the FAO-56 way (raise the depletion fraction), not by clamping Kc — the right instinct.

### 6.2 Where the model departs from FAO-56

1. **It is a probe-anchored depletion estimate, not a daily water balance.** `D_r` is recomputed from the latest VWC reading versus field capacity every time; rain and ET between uplinks are only approximated. A true balance would carry `D_r(t) = D_r(t−1) − (P_eff + I − ET_c − DP)` forward and use the probe as a correction. The current approach is reasonable for a daily advisory, but the documentation should not call it a full balance.
2. **No water-stress coefficient (`Ks`).** FAO-56 reduces ETc when `D_r > RAW`: `ETc_adj = Ks × Kc × ET0`. The advisor always uses `Kc × ET0`; the simulator applies a crude `Ks`, but the advisory does not. Under severe deficit the model therefore overestimates tomorrow's demand.
3. **A single probe is treated as the mean of the crop's root depth** (1.2 m for grapevine; 0.9–1.1 m for the other crops in `crops.yaml`). Without multi-depth data, a 40 cm reading is extrapolated to the whole profile. Under drip, the wetting bulb is highly non-uniform; this can be wrong in both directions.
4. **Rain is credited before it falls.** `rain_next_24h_mm` is actually **today's calendar-day total** (`ingestion/weather.py:70`), and `adjust_moisture_for_weather` credits it in full as if it had already infiltrated (`advisor.py:123`). A morning advisory can therefore be suppressed by rain forecast for the evening, and the correction is not reversed if the forecast changes. This is a genuine bias toward under-irrigation.
5. **A 0.9 rain efficiency is applied to all soils and intensities.** Runoff, interception and intensity are ignored; 20 mm in 20 minutes is not 18 mm of root-zone water.
6. **No staleness gate.** The correction stops at 48 h but the advisory still runs on a week-old reading, and the message does not disclose the age. This is the most serious agronomic safety issue (P0-3).
7. **RDI is applied in `development` as well as `late_season`** (`advisor.py:108`). For grapevine, `development` is "Bloom to veraison", while the config text says "post-veraison". Either the stage list or the config text is wrong; only the late-season behaviour is tested. For olive, the `"moderate deficit tolerated"` string also triggers the `'deficit'` match, which may be intended.
8. **No over-irrigation state.** Above field capacity the message says "optimal"; there is no "saturated, hold" advice, no leaching warning to the grower, and deep percolation is stored but never used.
9. **EC is stored but not used.** Cheap capacitive probes drift under fertigation; `HARDWARE.md` explains this, but the software does not correct or qualify VWC using EC.
10. **The minimum event is 6 mm and the refill factor is 0.8.** A 1 mm deficit still produces a 6 mm recommendation, and the block is never fully refilled. This may be deliberate water-saving, but it is undocumented and can cause repeated small cycles.
11. **`max_by_infiltration` multiplies infiltration rate by irrigation efficiency**, double-counting losses: infiltration rate is already the soil's intake, while efficiency describes application uniformity/runoff.
12. **Growth stage is manually configured**, not derived from date, growing-degree days or phenology. A grower who forgets to advance the stage gets the wrong Kc indefinitely.

### 6.3 What field validation must prove

Before any savings claim is repeated to a customer:

- **Accuracy:** VWC error vs. gravimetric sampling or a lysimeter, per soil type and depth; drift under fertigation.
- **Water use:** metered applied volume vs. the grower's previous practice over a full season, not a modelled 18 %.
- **Agronomic outcome:** no increase in stress days, no yield/quality penalty; for winegrapes, Brix/pH/phenolics if RDI is claimed.
- **False alarms:** how often the system recommends water that the grower judges unnecessary, and vice versa.
- **Failure behaviour:** what happens with a dead probe, a gateway outage, a missed uplink and a wrong growth stage.

Until then, the honest claim is "designed to reduce over-irrigation by 15–22 % based on FAO RDI literature", not "saves 18 %".

---

## 7. Security and privacy review

### 7.1 Threat model

| Actor | Path | Current control | Gap |
| :--- | :--- | :--- | :--- |
| Anonymous internet | `/` login page | None | **Default admin password displayed** (P0-1) |
| Anonymous internet | Empty WhatsApp POST | Twilio signature in production | Defaults to a real grower in development (P0-5) |
| Anonymous internet | Telegram webhook (development) | Secret only when enforced or production | Forged `DONE`/`DELAY`/`WATER` with known seeded chat ids (P0-5) |
| Anonymous internet | TTN uplink (development) | Secret only when configured; production fails closed | Fake soil readings steer the advisory (P0-5) |
| Any Telegram user | `/start <invite_token>` | Token knowledge | 32-bit, fixed seeds, no expiry/confirmation (P0-2) |
| Authenticated grower | `POST /sensors/{id}/bind` | Target field ownership | Any unbound probe can be claimed (P0-6) |
| Malicious grower | Field name → admin dashboard | HTML escaping in some places | Stored XSS in `fieldSelect` (P1-6) |
| Network attacker | API tokens | HMAC-SHA256, 72 h, version revocation | No TLS enforcement in app, token in `localStorage` |
| Spoofing client | `X-Forwarded-For` | Trusted blindly | Rate-limit and lockout bypass (P1-11) |
| Replay | Telegram/Twilio webhooks | Secret/signature | No `update_id`/request dedup; DONE is deduped, DELAY is not |
| Insider/admin | All fields | Role check | No audit of who changed a field or bound a probe |
| Hardware attacker | DevEUI in the air | TTN secret on the webhook | Orphan probes claimable; no per-device attestation |

### 7.2 What is done well

- Tokens are signed, expiring and revocable; the role is re-read from the database, so a stale token cannot retain admin rights.
- Password hashing uses a per-user salt and constant-time comparison; login failures are counted for unknown accounts too, reducing enumeration.
- Field-scoped endpoints consistently call `require_field_access`; admin bypass is explicit.
- Contact data and invite tokens are hidden from non-owners in list responses.
- Production refuses the default `SECRET_KEY`; missing webhook secrets fail closed with 503.
- Dependencies are pinned; parameterised ORM queries are used throughout.

### 7.3 What is missing for a commercial product

- **Password lifecycle:** change, reset, email verification, session listing, MFA for admins.
- **Secret management:** environment variables only; no vault/KMS integration, no key rotation, no `kid`.
- **Password hashing strength:** PBKDF2-HMAC-SHA256 at 120,000 iterations is below current OWASP guidance (~600,000); Argon2id would be preferable.
- **Abuse controls:** per-tenant quotas, outbound message budgets, spam protection on `/start`.
- **Audit:** who changed a field, who bound a probe, who dispatched an advisory, who executed a valve. Request ids are not persisted.
- **Privacy:** GDPR export/erasure, retention, consent, sub-processor list, log redaction, data residency.
- **Supply chain:** no `pip-audit`/`Dependabot`, no hashes, no SBOM, CDN scripts without SRI.
- **Legal:** no licence, terms, privacy policy or security disclosure process.

---

## 8. Reliability, performance and scale

### 8.1 Concurrency model

| Path | Execution | Consequence |
| :--- | :--- | :--- |
| Ordinary `def` endpoints | FastAPI threadpool | Fine for SQLite/short calls |
| Scheduler | `asyncio.to_thread` | Correctly off the event loop |
| WhatsApp/Telegram webhooks | `async def` + sync DB/HTTP | **Blocks the event loop** during DB writes and Telegram sends (P1-10) |
| Dispatch retries | `time.sleep` in the calling thread | ~30 s per channel per field (3 × 8 s timeout + 2 s + 4 s backoff); both channels can make one field take ~60 s |
| SQLite | WAL, `busy_timeout=5000`, `timeout=15` | Concurrent writers serialise; lock errors surface as 500s |

### 8.2 Scheduler timing arithmetic

A cold weather lookup has an 8 s timeout. At 40 distinct field coordinates, one dispatch pass can spend **320 s** in weather calls alone, before any message retries. The dispatch lease lives for **300 s**. At roughly 30–40 fields that share the alert hour and have distinct coordinates, with a cold cache, the lease can expire while the first worker is still running; a second worker may then start, and the per-field idempotency check (read-then-write) is not atomic. This is arithmetic from the configured timeouts, not a load test, but it defines a realistic ceiling well below the "100+ farms" ambition.

### 8.3 Failure modes

| Failure | Current behaviour | Desired behaviour |
| :--- | :--- | :--- |
| Open-Meteo down | 8 s timeout per field; stale cache or a 3.5 mm/0 rain baseline; advisory still sent as if normal | Serve stale cache with an explicit "forecast unavailable" caveat; skip or degrade the advisory |
| Telegram/Twilio down | 3 retries, then `error` in `dispatch_logs`; no alert | Alert the operator, retry later from a queue, mark the grower as unreached |
| Probe dead | Last value reused indefinitely with a 48 h correction cap | Refuse advice, notify the operator, show "no data" |
| Database locked | 500 after 5 s | Retry/backoff, or move to Postgres |
| Process restart | In-memory rate limits/cache lost; scheduler re-runs the hour | Acceptable; document it |
| Two workers | Lease for dispatch; no lease for digest/escalation | One leader for every scheduled job |
| Clock/DST | Field timezone via `ZoneInfo`, naive UTC storage | Mostly correct; history display is wrong (P1-17) |
| Disk full | Writes fail; SQLite may corrupt | Monitoring, WAL checkpointing, backups |

### 8.4 Operations

- Docker runs as a non-root user, sets UTF-8, applies Alembic, exposes `/healthz` — good hygiene.
- The healthcheck is **liveness only**; a container with a broken database still reports healthy. `/readyz` exists but is unused.
- No metrics, tracing, structured logs, error tracking or alerting.
- No automated backups; the runbook command names the wrong container.
- No resource limits, no log rotation, no read-only filesystem, no graceful drain beyond uvicorn's default.

**Suggested SLOs for a pilot:** advisory dispatch success ≥ 99 % (excluding growers with no channel), advisory generated within 5 min of the configured hour, zero duplicate advisories per field per day, data freshness < 2 h before advice, API p95 < 300 ms.

---

## 9. Data and schema

**Strengths:** nine tables with sensible relationships; composite `(sensor_id, timestamp)` and `(field_id, timestamp)` indexes; provenance on telemetry (`source`); audit tables for dispatch and actuation; a scheduler lease table; soft-deactivation of fields.

**Gaps:**

- **No tenant/organisation layer.** Fields hang directly off users; no team, no per-farm role, no sharing. This is the single biggest schema limitation for the target segment.
- **No unique constraint on `invite_token`.** Collisions are possible (and `/start` takes `.first()`).
- **No enum/check constraints** on statuses, sources, roles or moisture ranges; free-form strings drift.
- **No data-quality columns** (`is_valid`, `quality`, `has_data`, `raw_payload`), which is the root of P0-3.
- **No `updated_at`/`created_by`** on mutable records; no audit of changes.
- **Hard delete of sensors** (and their telemetry) vs. soft delete of fields — inconsistent and irreversible.
- **Naive UTC storage** with `as_utc()` workarounds; works, but every new query must remember it.
- **Unbounded telemetry growth** with no retention/archival; small today, but the simulator and multi-depth probes increase it.
- **Dual migration systems** (Alembic + import-time ALTER loop) and import-time seeding.

---

## 10. Frontend and UX

The dashboard is an **operator console**, not a farmer app, and it is surprisingly capable: authentication, field switching, a live moisture chart with the RAW threshold, advisory/irrigation/dispatch history, an ROI calculator with COTS/gateway toggles, a simulation playground and a Telegram mockup. The responsive header and the "sign in required" state are handled.

**Problems that affect real use:**

- **No creation UI for fields or probes.** The API supports both, but a new grower cannot onboard a farm without curl. This is a product gap, not a cosmetic one.
- **The virtual phone is dev-only in practice** (P1-7/P1-8), yet it is presented as a core feature.
- **Stored XSS via field name** (P1-6) and **credentials on the login page** (P0-1).
- **Number mismatch on confirmation** (P1-4) — the most trust-damaging UX issue.
- **UTC timestamps shown as local** (P1-17).
- **No loading/error states** for several fetches; `data.reply` is appended without a guard; two `loadFieldData()` calls run on first load.
- **No accessibility**: 10 px text, colour-only status, unlabelled charts, focus states absent.
- **CDN dependency** (Tailwind, Chart.js, Font Awesome, Google Fonts) without SRI/CSP; the console is not self-contained.
- **Persona confusion:** the landing page says "no dashboard for the farmer", while the product ships a fairly complex dashboard. That is defensible (operator vs. grower), but the copy should name the two personas explicitly.

---

## 11. Tests and CI

### 11.1 What the suite does well

- **142 tests across 20 files**, all passing in ~6 s.
- **Isolated database:** `tests/conftest.py` points `DATABASE_URL` at a throwaway SQLite file and deletes stale WAL/SHM files before import.
- **Offline determinism:** `httpx.Client` is patched with a `MockTransport`; Open-Meteo returns a canned payload and every other host raises `ConnectError`.
- **Auth fixtures:** admin and grower tokens, isolated rate limiters per test.
- **Regression discipline:** `test_p0_regressions.py`, `test_bot_handler.py` and `test_zones_and_callbacks.py` encode specific past bugs.
- **CI gates:** lint, tests with `--cov-fail-under=75`, and `alembic check` on Python 3.11 and 3.12.

### 11.2 Coverage by risk area

| Area | Coverage | Comment |
| :--- | ---: | :--- |
| Advisor | 97 % | Good |
| Water balance | 96 % | Good |
| Models | 99 % | Good |
| Bot handler | 92 % | Good |
| Dispatch | 92 % | Good |
| Scheduler | 76 % | Digest and escalation are covered by `test_i18n_and_notifications.py`; the lease and some failure paths are untested |
| API | 78 % | Many error branches untested |
| Database/migrations | 68 % | Startup backfills largely untested |
| Actuation controller | 67 % | HTTP/simulated failure paths thin |
| Twilio client | 58 % | Signature edge cases thin |
| Telegram client | 31 % | Send/error/callback paths largely untested |

### 11.3 Gaps

- **Concurrency:** no test of two schedulers racing for the lease, no test of SQLite lock contention, no load test.
- **Malformed inputs:** no test that a TTN heartbeat cannot overwrite moisture; no test for `days=0`/negative; no fuzz testing of command parsing.
- **Postgres:** no CI job, no test; the advertised path is unproven.
- **Migration downgrade:** no `alembic downgrade` test.
- **UI:** no JavaScript tests, no DOM/E2E, no accessibility checks.
- **Clients:** Telegram/Twilio success and failure paths are mostly mocked away.
- **Isolation:** the session-scoped fixed temp DB (`terraflux_pytest.db`) means tests share state and can become order-dependent; `pytest-xdist` would collide.
- **Branch coverage** is not measured; statement coverage overstates confidence in error handling.
- **CI** lacks Docker build, type checking, dependency audit, Postgres, Windows and a scheduled run.

---

## 12. Documentation and claim audit

The repository has 15 Markdown documents (14 pre-existing plus this assessment), far more than most prototypes. The problem is not volume; it is that the documents describe **different products**.

| Claim | Where | Reality | Severity |
| :--- | :--- | :--- | :---: |
| "€89 retail / €55 BOM" is the product | `README.md`, `HARDWARE.md` intro, `docs/HARDWARE_GUIDE.md` | `HARDWARE.md` §1 argues **against** building it and recommends a €405 COTS kit at €690–890 + €249/yr; the DIY guide has electrical errors that `HARDWARE.md` itself lists | **P1** |
| 1,400 m³/ha baseline, €36,400 water bill, **24-day payback, 2,335 % ROI** | `docs/WHITEPAPER.md:270-293` | Code uses **450 m³/ha**, €14,850 baseline, €4,353 savings, **1.2-month payback, 1,518 % ROI** | **P1** |
| "Primary channel: zero-dashboard WhatsApp" | `docs/WHITEPAPER.md:6` | Telegram is primary in code, README and architecture; WhatsApp is secondary | **P1** |
| "Twilio / Meta WhatsApp API" | `README.md`, `api/main.py:1582` | Only Twilio is implemented; Meta's nested webhook shape and Graph API are absent | **P1** |
| "FAO-56 Penman-Monteith engine" computes ET₀ | `docs/ARCHITECTURE.md`, `docs/WHITEPAPER.md:2.2` | No Penman-Monteith code exists; ET₀ is fetched from Open-Meteo | **P1** |
| "Every public claim now matches the code" | `GAP_ANALYSIS.md` §7.4 | The whitepaper, walkthrough test count, runbook service name and hardware pitch contradict it | **P1** |
| "136 tests passing" | `docs/WALKTHROUGH.md:62`, `GAP_ANALYSIS.md` | **142 tests** pass (the roadmap's 142 is correct) | P2 |
| Postgres is a supported path | `docs/DEPLOYMENT_GUIDE.md:21` | No Postgres CI/test; SQLite-specific pragmas and naive-datetime workarounds | P2 |
| "One message a day" | `README.md`, landing page | Both channels send simultaneously when both are configured; the seeded fields have both | P2 |
| "Open hardware" | landing page (`index.html`) | No licence file; certification and WEEE/BattG not addressed | P2 |
| Valve actuation is real | README (qualified) | Simulated by default; HTTP controller exists; no flow feedback | OK |
| Deep percolation is "flagged" | README | Stored and displayed, not used in advice | OK |
| i18n English/German | README | Implemented, but the German no-water line is broken | P3 |

**The gap is fixable and cheap relative to its impact.** A documentation pass that deletes the old whitepaper or rewrites it from the current model, corrects the runbook and test counts, and states the COTS-first hardware strategy would remove most of the credibility risk. Right now, an investor who reads `WHITEPAPER.md` and then runs the code gets two different companies.

---

## 13. Commercial assessment

### 13.1 The thesis is sound

The segment is real: 20–100 ha European vineyards and orchards are too large for manual spot watering and too small for enterprise precision-ag suites. The insight that a grower wants **one millimetre figure and a runtime**, not another dashboard, is strong. A messaging-first product also removes the adoption barrier that kills most farm software.

### 13.2 The economics, re-run honestly

For a 20 ha vineyard at €1.20/m³, 450 m³/ha supplemental irrigation, €0.45/m³ pumping, 18 % water savings and 60 labour hours saved at €28/h:

| Line | Value |
| :--- | ---: |
| Baseline water | 9,000 m³/yr |
| Baseline bill | €14,850/yr |
| Water savings (18 %) | €2,673/yr |
| Labour savings | €1,680/yr |
| **Annual benefit** | **€4,353/yr** |
| Year-1 cost (3 DIY probes + subscription) | €447 |
| Payback | **1.2 months** |
| 3-year ROI | 1,518 % |

Sensitivity (same farm):

| Scenario | Annual benefit | Payback, DIY (€447) | Payback, COTS + gateway (€950) |
| :--- | ---: | ---: | ---: |
| 10 % water, no labour | €1,485 | 3.6 mo | 7.7 mo |
| 18 % water, full labour | €4,353 | **1.2 mo** | **2.6 mo** |
| 25 % water, full labour | €5,393 | 1.0 mo | 2.1 mo |

The conclusion survives a pessimistic case, which is genuinely encouraging. But three caveats matter:

1. **The headline payback is driven by labour, not water.** Remove the labour assumption and the 18 % case pays back in 4.3 months (COTS+gateway), not 2.6. Labour savings are plausible but unmeasured and easy to dispute.
2. **The default calculator excludes the gateway.** Without public TTN coverage — which `HARDWARE.md` says is absent in rural valleys — the true capex is €185 higher, and the COTS probe price is €195, not €89. The optimistic default is the one most users will see.
3. **The payback formula assumes savings accrue uniformly through the year**, while irrigation savings occur in a 20-week season. "1.2 months" really means "recovered within the first season", which is still good but should be said that way.

### 13.3 Commercial gaps

- **No pilot or field data.** No installed farms, no measured water savings, no yield/quality results, no churn/retention. The single most important number in the business plan is unvalidated.
- **No billing, invoicing, tax or dunning.** The subscription is modelled but not buildable.
- **No support model.** Who installs probes, who answers a 6 a.m. "no message" call, what is the SLA, what does an RMA cost?
- **Channel risk.** Farmers buy through agronomists, cooperatives and dealers, not direct SaaS sign-ups. No partnership or distribution plan exists.
- **Telegram adoption risk.** The primary channel is chosen for zero fees, but European farmer adoption of Telegram is materially lower than WhatsApp. The "zero-app" thesis is strongest on WhatsApp, which costs money and has a 24-hour template constraint. This is a strategic tension, not a detail.
- **Thin moat.** The agronomy is standard FAO-56, the messaging is replicable, the hardware is off-the-shelf. Defensibility would come from distribution, service, local calibration data and switching costs — none of which are built yet.
- **Hardware strategy unresolved.** The README sells a €89 custom kit; `HARDWARE.md` correctly says buy COTS and certify later. Until one strategy is chosen, COGS, certification cost and gross margin cannot be modelled.
- **Regulatory:** RED/EMC/RoHS/WEEE/BattG for hardware; GDPR for data; local water abstraction rules for claims. Only the first is discussed, and only as a warning.

### 13.4 Market sizing and positioning

The repository does not contain a TAM/SAM/SOM, competitor pricing, customer interviews or a pricing test. The whitepaper's numbers (94 % WhatsApp penetration, +30 % tariffs, €450–1,200 competitor probes) are plausible but unsourced. For an assessment, the honest statement is: **the thesis is credible, the evidence is not yet in the repository.**

A sharper position would be: *"Irrigation decisions for 20–100 ha vineyards, delivered where the grower already is, installed and supported by the local agronomist."* That is a service business with software leverage — which matches the economics and the segment better than a self-serve SaaS or a hardware brand.

---

## 14. Roadmap to a defensible pilot

### Phase 0 — Stop the bleeding (week 1)

1. Remove default admin credentials; require a secret at first boot; add password change/reset; purge credentials from UI and docs. (**P0-1**)
2. Replace invite tokens with 128-bit, expiring, single-use tokens; confirm rebinds; notify the previous chat; remove fixed seed tokens. (**P0-2**)
3. Introduce a real "no data" state; refuse advice without a fresh probe; stop fabricating 22 %/20.5 °C/3.65 V; only write telemetry for actual soil measurements. (**P0-3**)
4. Make delivery fail closed; separate `sent` from `simulated`; alert when no channel is configured. (**P0-4**)
5. Reject empty/unknown senders and require webhook secrets outside an explicit test mode. (**P0-5**)
6. Require a claim code or admin action to bind an orphan probe. (**P0-6**)

**Exit criterion:** a fresh production deployment cannot be accessed with published credentials, cannot give advice without data, and cannot silently fail to notify.

### Phase 1 — Pilot hardening (weeks 2–4)

7. Fix Twilio signature behind the proxy, or switch the pilot to Telegram-only; implement the template variables or drop the WhatsApp claim. (P1-1, P1-3)
8. Show gross **and** net in every confirmation; scope every Telegram button. (P1-4, P1-5)
9. Escape the field selector, add a CSP, and move the dashboard token out of `localStorage` if feasible. (P1-6)
10. Either make the virtual phone work through an authenticated endpoint or hide it outside development. (P1-7, P1-8)
11. Add field/probe onboarding to the UI; add password lifecycle. (P1-9)
12. Move blocking webhook work off the event loop; make rate limiting proxy-aware; use Redis if running more than one worker. (P1-10, P1-11)
13. Put digest/escalation behind the lease; record real outcomes. (P1-12)
14. Add metrics and an alert for failed dispatches and stale probes. (P1-13)
15. Add GDPR export/delete and log redaction before the first EU customer. (P1-14)
16. Add bounds/validation and fix `PATCH` null handling. (P1-15)

Also in Phase 1: fix the hardcoded bot username, render Telegram replies correctly and deduplicate update ids; return all probes / aggregate zones; display timestamps in the farm timezone; add the Meta path or drop the claim. (P1-2, P1-16–P1-20)

**Exit criterion:** a 5-farm pilot can be operated for a month without manual SQL, with delivery and data-quality alarms.

### Phase 2 — Supervised pilot (weeks 5–12)

17. Use COTS probes (Dragino LSE01 / SenseCAP S2105) and a real gateway; do not ship the €55 kit.
18. Instrument metered water use, advisory acceptance, override rate and probe uptime for 3–5 farms over at least 8 weeks.
19. Compare advice against the grower's practice; log every override reason.
20. Calibrate VWC per soil type; measure the false-alarm rate.
21. Replace SQLite with Postgres for the pilot if more than one worker or more than ~20 fields.
22. Add a simple operator runbook that matches the actual compose service and a backup job.

**Exit criterion:** measured water saving with no yield penalty, < 5 % false alarms, and a grower willing to pay.

### Phase 3 — Commercial (months 3–6)

23. Billing, plans, tax and dunning.
24. Organisation/team model and per-farm roles.
25. Certified hardware partner or COTS supply chain; decide the certification path.
26. Support SLA, RMA, installation playbook.
27. Postgres, observability, backups, disaster recovery, load test.
28. Licence, privacy policy, DPA, security disclosure.
29. A second language/region only after the first is profitable.

**Do not do yet:** custom PCB, multi-country rollout, an ML layer, a farmer mobile app, or a self-serve free tier. Each adds cost before the core claim is validated.

---

## 15. Final recommendation

**As an engineering artifact:** above average and worth continuing. The domain modelling, the end-to-end slice, the test isolation and the audit trail show real care. The code is readable and the commit history shows a team willing to revisit its own claims.

**As a product:** pilot-ready after roughly **four weeks** (Phases 0–1), not today. The blockers are concrete and fixable; none requires a redesign.

**As a commercial venture:** the thesis is credible but unproven. The decisive question is not whether the software can compute a recommendation — it can — but whether growers achieve measurable savings with this sensor placement, this probe quality, and this channel. That requires a season of field data, not more code.

**As an investment:** technical risk is moderate and falling; market and execution risk are high. The repository's own `HARDWARE.md` is the most commercially mature document in it, and it argues for a slower, COTS-first path. That is the right call.

**What would change this assessment upward:** a 3–5 farm pilot with metered water savings ≥ 15 %, probe uptime ≥ 98 %, false-alarm rate < 5 %, and at least one grower paying a real subscription. **What would change it downward:** another layer of features before the P0s are fixed, or a public launch that repeats the 24-day payback claim.

---

## Appendix A — HTTP surface (34 endpoints, 29 distinct paths)

All paths are under `/api/v1` unless noted; `/healthz`, `/readyz` and `/` are unprefixed.

**Health / UI:** `GET /healthz`, `GET /api/v1/health`, `GET /readyz`, `GET /`

**Auth:** `POST /auth/register`, `POST /auth/login`, `POST /auth/logout`, `GET /auth/me`, `POST /admin/users/{id}/role`

**Fields:** `GET /fields`, `POST /fields`, `GET /fields/{id}`, `PATCH /fields/{id}`, `DELETE /fields/{id}`, `POST /fields/{id}/invite-token`

**Probes:** `GET /fields/{id}/sensors`, `POST /fields/{id}/sensors`, `PATCH /sensors/{id}`, `POST /sensors/{id}/bind`, `DELETE /sensors/{id}`

**History / audit:** `GET /fields/{id}/advisories`, `GET /fields/{id}/irrigations`, `GET /fields/{id}/dispatches`, `GET /fields/{id}/history`, `GET /fields/{id}/actuation`

**Actuation:** `POST /fields/{id}/actuation/plan`, `POST /fields/{id}/actuation/execute`

**Telemetry / ingestion:** `GET /fields/{id}/telemetry`, `POST /telemetry/ttn`

**Decision / channels:** `POST /advisory/evaluate/{id}`, `POST /whatsapp/webhook`, `POST /telegram/webhook`

**Simulation / economics:** `POST /simulation/run`, `POST /economics/evaluate`

---

## Appendix B — Repository inventory

| Item | Count / value |
| :--- | :--- |
| Python modules in `src/` | 30 (including `__init__`) |
| Test files | 20 |
| Markdown documents | 15 (including this assessment) |
| Alembic revisions | 4 |
| Database tables | 9: `users`, `fields`, `sensors`, `telemetry_readings`, `irrigation_events`, `advisory_alerts`, `actuation_events`, `dispatch_logs`, `scheduler_locks` |
| Local demo database | 1 user, 2 fields, 2 sensors, 21 telemetry readings, 1 irrigation event, 0 advisories, 0 dispatches, 0 actuation events |
| Committed artefacts | No `.db`, `.coverage` or `.env` tracked; `.gitignore` covers them |
| Uncommitted work | 11 modified files, 2 untracked files (`tests/test_bot_handler.py`, this `ASSESSMENT.md`) — the DONE deduplication is not in `HEAD` |

---

## Appendix C — Reproduction

```bash
# 1. Tests, coverage, lint, schema drift
python -m pytest -q --cov=src --cov-report=term
python -m ruff check src tests
python -m alembic check

# 2. Probe the P0 behaviour against a throwaway database.
#    Sets DATABASE_URL to a temp file, disables the scheduler and uses TestClient;
#    it never opens fieldsense.db.
PYTHONPATH=. python - <<'PY'
import os, pathlib, tempfile
db = pathlib.Path(tempfile.gettempdir()) / 'tf_probe.db'
for suffix in ('', '-wal', '-shm'):
    pathlib.Path(str(db) + suffix).unlink(missing_ok=True)
os.environ['DATABASE_URL'] = f'sqlite:///{db}'
os.environ['AUTO_SCHEDULER_ENABLED'] = 'false'
from fastapi.testclient import TestClient
from src.api.main import app
c = TestClient(app, raise_server_exceptions=False)
print('empty WhatsApp:', c.post('/api/v1/whatsapp/webhook', data={}).status_code)
print('telegram /start:', c.post('/api/v1/telegram/webhook', json={'message': {'chat': {'id': 555000111}, 'text': '/start kaiser_alpha'}}).status_code)
login = c.post('/api/v1/auth/login', json={'email': 'admin@terraflux.ag', 'password': '[retired published password]'})
headers = {'Authorization': f"Bearer {login.json()['access_token']}"}
print('simulation days=0:', c.post('/api/v1/simulation/run?days=0', headers=headers).status_code)
PY

# 3. Recompute the economics
PYTHONPATH=. python - <<'PY'
from src.simulation.bom_economics import BOMEconomicsModel
r = BOMEconomicsModel.evaluate_economics(20, 3, 1.20, 'grapevine')
print(r.baseline_water_use_m3_yr, r.annual_financial_savings_eur,
      r.payback_period_months, r.three_year_roi_pct)
PY
```

The probe writes only to a temp file and disables the scheduler; these probes do not reach Open-Meteo.

---

## Appendix D — Limits of this assessment

- No real Telegram, Twilio or Open-Meteo request was made; messaging and weather behaviour is inferred from code and tests.
- No Docker build and no PostgreSQL run; container and Postgres claims are code-read.
- No browser interaction; dashboard findings are from source inspection.
- No hardware was tested; hardware findings rely on the repository's own specs and `HARDWARE.md`.
- No load test; the scheduler ceiling in §8.2 is arithmetic from configured timeouts, not a measurement.
- Commercial figures are model outputs, not observed farm results.
- Scores are judgement calls with stated weights; reasonable reviewers may differ by ±1 point per dimension.

*Assessment prepared from the repository as it stands on 2026-12-02. Findings are about the code and documents, not about the people who wrote them.*
