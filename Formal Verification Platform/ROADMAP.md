# Keller-Verify 2027 Roadmap & Verification Pipeline

This roadmap tracks the 2027 engineering timeline for bringing every supported language frontend to production-grade decided coverage and integrating `keller-verify` into the **Rust Standard Library Verification Contest** ([`model-checking/verify-rust-std`](https://github.com/model-checking/verify-rust-std)).

## Timeline Overview

```mermaid
flowchart LR
    P0["2027-01-01<br/>Phase 0: Unified 23-Repo<br/>Benchmark Gate"] --> P1["2027-02-15<br/>Phase 1: Systems &amp; Scripting<br/>C / C++ / Asm / Bash / PS at MAX"]
    P1 --> P2["2027-05-01<br/>Phase 2: Enterprise &amp; Backend<br/>C# / Java / Go >= 85-90%"]
    P2 --> P3["2027-08-01<br/>Phase 3: Rust at MAX >= 93-95%<br/>+ verify-rust-std Contest"]
    P3 --> P4["2027-10-01<br/>Phase 4: Long-Tail Languages<br/>PHP / Zig / Ruby / Scala / Dart / Kotlin / Swift >= 80%"]
```

---

## Current Baseline (23-Repo-Per-Language Corpus, Dec 2026)

### `main` Branch (`--all-features`)

| Language | Repos | Decided / Obligations | Decided % | Notes |
| :--- | ---: | ---: | ---: | :--- |
| **Python** | `23 / 23` | `139,936 / 139,936` | **`100.00%`** | `48,636` PASS, `91,300` FAIL (`34,311` PROD / `56,989` TEST) |
| **SQL** | `23 / 23` | `57,516 / 57,638` | **`99.79%`** | `0` unparsed |
| **Lua** | `23 / 23` | `5,582 / 5,598` | **`99.71%`** | `0` unparsed |
| **C** | `23 / 23` | `611,779 / 614,299` | **`99.59%`** | `239 / 5,380` unparsed |
| **TypeScript** | `23 / 23` | `1,965,820 / 1,984,778` | **`99.04%`** | includes `vite` |
| **JavaScript** | `23 / 23` | `1,716,973 / 1,759,031` | **`97.61%`** | includes `monaco-editor` |
| **Luau** | `23 / 23` | `6,399 / 6,602` | **`96.93%`** | `0` unparsed |
| **Bash** | `23 / 23` | `70,494 / 72,967` | **`96.61%`** | `0` unparsed |
| **Rust** | `23 / 23` | `3,612 / 4,185` | **`86.31%`** | `88.08%` (`94.90%` assumed) on 10-crate suite; `97.7%` on Vantablack |

### `wip-all-langs` Branch (Gated Frontends)

| Language | Repos | Decided / Obligations | Decided % | Target Phase |
| :--- | ---: | ---: | ---: | :--- |
| **R** | `30 / 30` | `2,304 / 2,322` | **`99.22%`** | Baseline met |
| **Assembly** | `33 / 34` | `43,970 / 45,671` | **`96.28%`** | Phase 1 |
| **C++** | `23 / 23` | `44,267 / 49,146` | **`90.07%`** | Phase 1 (`0.41%` unparsed) |
| **PowerShell** | `83 / 85` | `1,757 / 2,234` | **`78.65%`** | Phase 1 |
| **Java** | `83 / 83` | `1,049,049 / 1,482,524` | **`70.76%`** | Phase 2 |
| **PHP** | `35 / 35` | `109,002 / 174,678` | **`62.40%`** | Phase 4 |
| **Zig** | `29 / 29` | `4,169 / 7,191` | **`57.98%`** | Phase 4 |
| **Ruby** | `45 / 45` | `6,970 / 12,477` | **`55.86%`** | Phase 4 |
| **C#** | `46 / 48` | `1,242,995 / 2,278,287` | **`54.56%`** | Phase 2 |
| **Go** | `47 / 47` | `23,731 / 60,666` | **`39.12%`** | Phase 2 |
| **Scala** | `29 / 29` | `902 / 2,697` | **`33.44%`** | Phase 4 |
| **Dart** | `27 / 27` | `3,937 / 17,922` | **`21.97%`** | Phase 4 |
| **Kotlin** | `57 / 57` | `1,722 / 8,408` | **`20.48%`** | Phase 4 |
| **Swift** | `60 / 60` | `1,760 / 9,276` | **`18.97%`** | Phase 4 |

---

## Milestones & Deliverables

### Phase 0 — `2027-01-01` → `2027-01-15`: Unified 23-Repo Benchmark Gate
- [ ] Consolidate `main` and `wip-all-langs` benchmark scripts under `scripts/`
- [ ] Generate automated per-language decided-rate summaries for every milestone PR

### Phase 1 — `2027-01-16` → `2027-02-15`: Systems & Scripting at MAX
- [ ] **C** (`99.59%` → `99.8%+`): close remaining macro/preprocessor parse gaps (`239` files) + add SV-COMP C subset as regression suite
- [ ] **C++** (`90.07%` → `96%+`): lift `mlx`, `typesense`, `folly`, `wsl` (`possible-defect` floating/class/bounds patterns)
- [ ] **Assembly** (`96.28%` → `99%`): fix UTF-8 BOM panic (`rufus`)
- [ ] **Bash** (`96.61%` → `99%+`): fix `"proved"` verdict mismatch in `proxmoxve`
- [ ] **PowerShell** (`78.65%` → `95%+`): fix UTF-8 char-boundary panics (`agency-agents-zh`, `psmux`)

### Phase 2 — `2027-02-16` → `2027-05-01`: High-Volume Enterprise (`C#`, `Java`, `Go`)
- [ ] **C#** (`54.56%`, `2.28M` obligations → `85–90%+`): fix parser/analyzer hangs (`contextmenumanager`, `ilspy`) + null/bounds tracking
- [ ] **Java** (`70.76%`, `1.48M` obligations → `90%+`): improve nullness, collection bounds, and method summaries
- [ ] **Go** (`39.12%`, `60k` obligations → `85%+`): slice length propagation, `err != nil` guards, nil-pointer tracking

### Phase 3 — `2027-05-01` → `2027-08-01`: Rust at MAX + `verify-rust-std` Contest
- [ ] **Rust** (`86.31%` / `88.08%` sound → `93–95%` sound): trait/generic value summaries, `&mut` mod-set precision, projection tracking
- [ ] **`#![no_std]` / `library/core` support**: verify `core::num::NonZero`, `core::slice`, `core::ptr`, `CStr`
- [ ] **`verify-rust-std` CI integration**: automated GitHub CI runner + first PR submission targeting UB-freedom challenges

### Phase 4 — `2027-08-01` → `2027-10-01`: Long-Tail Languages (`>= 80%`)
- [ ] **PHP** (`62.4%`), **Zig** (`58.0%`), **Ruby** (`55.9%`), **Scala** (`33.4%`), **Dart** (`22.0%`), **Kotlin** (`20.5%`), **Swift** (`19.0%`)
