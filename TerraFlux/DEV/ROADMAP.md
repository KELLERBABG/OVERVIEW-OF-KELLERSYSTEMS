# TerraFlux — Development Roadmap & Action Tasks

> This file mirrors the task queue in `DEV/TASKS.json`. **All three tasks are completed.**
> The status of every item below is verified by the test suite (`pytest -q` → 142 passing,
> 20 test files, ruff clean, 82 % coverage).
>
> **Language:** `Python`
> **Summary:** A Python precision viticulture and micro-irrigation platform (`src/core/advisor.py`, `water_balance.py`, `models.py`, `api/main.py`, `scheduler.py`, `bot/handler.py`, `bot/telegram_client.py`, `bot/twilio_client.py`, `ingestion/lorawan_decoder.py`, `weather.py`, `actuation/controller.py`) with 20 passing test suites in `tests/`.

## Task Queue

- [x] **TASK-01: Enforce FAO-56 RAW depletion bounds and deep percolation prevention in water_balance.py** — *completed 2026-11-10*
  - **Implementation:** the recommendation is bounded per event to `min(0.9 × RAW, 0.8 × depletion)` and further capped by what one 6-hour irrigation window can apply and what the soil can infiltrate. Larger refills carry a "split over N cycles" instruction instead of pretending one event restores `Dr ≤ RAW`.
  - **Tests:** `tests/test_advisor.py`, `tests/test_agronomy_rules.py`

- [x] **TASK-02: Implement phenological growth stage Kc curve and Regulated Deficit Irrigation (RDI)** — *completed 2026-11-10*
  - **Implementation:** `K_c` per growth stage comes from `config/crops.yaml` (`WaterBalanceEngine.get_crop_kc`). RDI is modelled the FAO-56 way, by raising the management-allowed depletion fraction (`p + 0.15`, capped at 0.80) in the late stages — not by clamping `K_c`.
  - **Tests:** `tests/test_agronomy_rules.py`

- [x] **TASK-03: Harden two-way bot command state machine and audit log in bot/handler.py** — *completed 2026-12-01*
  - **Implementation:** `DONE`/`YES` is idempotent. Only a `PENDING` advisory with a positive depth can be consumed; an `ACCEPTED`/`AUTO_LOGGED` advisory is never replayed; a repeat confirmation inside a 12 h window returns an "already recorded" reply instead of writing a second irrigation event. Zone-scoped confirmations are deduplicated per zone, and the explicit `WATER <mm>` command bypasses the guard for additional waterings.
  - **Tests:** `tests/test_bot_handler.py` (6 tests)
