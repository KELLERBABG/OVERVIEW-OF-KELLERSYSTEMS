#!/usr/bin/env python3
"""Aggregate the Rust benchmark snapshots written by `scripts/bench-rust.sh`.

Reads `reports/rust-bench/<crate>.run.json` (coverage) and
`<crate>.findings.json` (per-finding detail), prints the per-crate table and the
weighted decided rate, optionally with the reason histogram:

    py -3 scripts/bench-total.py [--reasons N] [--crate NAME]
"""
import json
import os
import re
import sys
from collections import Counter

CRATES = ["bstr", "glam-rs", "image-png", "nalgebra", "nom", "rayon",
          "rust-snappy", "rustls", "winnow", "zip2"]
snap = "rust-bench"
if "--dir" in sys.argv:
    snap = sys.argv[sys.argv.index("--dir") + 1]
here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "reports", snap)
wanted = None
top = 0
if "--crate" in sys.argv:
    wanted = sys.argv[sys.argv.index("--crate") + 1]
if "--reasons" in sys.argv:
    top = int(sys.argv[sys.argv.index("--reasons") + 1])


def norm(text):
    text = re.sub(r"`[^`]*`", "`X`", text or "")
    text = re.sub(r"\d+", "#", text)
    return re.sub(r"\s+", " ", text).strip()[:150]


rows = []
tot = Counter()
for crate in CRATES:
    run = os.path.join(here, crate + ".run.json")
    find = os.path.join(here, crate + ".findings.json")
    if not os.path.exists(run):
        print(f"{crate:<12} (no snapshot)")
        continue
    with open(run, encoding="utf-8") as fh:
        cov = json.load(fh).get("coverage_summary", {})
    enc, dec = cov.get("encountered", 0), cov.get("decided", 0)
    und, uns = cov.get("undecided", 0), cov.get("unsupported", 0)
    ext = cov.get("external_boundaries", 0)
    assumed = cov.get("assumed", 0)
    rows.append((crate, enc, dec, und, uns, ext, assumed))
    for key, value in (("enc", enc), ("dec", dec), ("und", und), ("uns", uns),
                       ("ext", ext), ("assumed", assumed)):
        tot[key] += value
    if wanted and wanted != crate:
        continue
    if top and os.path.exists(find):
        with open(find, encoding="utf-8") as fh:
            data = json.load(fh)
        findings = data if isinstance(data, list) else data.get("findings", [])
        for status in ("WARN", "UNSUPPORTED"):
            msgs = Counter()
            for f in findings:
                if f.get("status") != status:
                    continue
                msgs[(f.get("kind"), norm(f.get("details")))] += 1
            if not msgs:
                continue
            print(f"--- {crate} {status} ({sum(msgs.values())}) ---")
            for (kind, msg), count in msgs.most_common(top):
                print(f"{count:5d} [{kind}] {msg}")

print()
print(f"{'crate':<12}{'enc':>7}{'decided':>8}{'undec':>7}{'unsup':>7}{'ext':>6}{'assumed':>8}{'rate':>8}")
for crate, enc, dec, und, uns, ext, assumed in rows:
    rate = f"{100.0 * dec / enc:.1f}%" if enc else "-"
    print(f"{crate:<12}{enc:>7}{dec:>8}{und:>7}{uns:>7}{ext:>6}{assumed:>8}{rate:>8}")
rate = f"{100.0 * tot['dec'] / tot['enc']:.2f}%" if tot["enc"] else "-"
print(f"{'TOTAL':<12}{tot['enc']:>7}{tot['dec']:>8}{tot['und']:>7}{tot['uns']:>7}{tot['ext']:>6}{tot['assumed']:>8}{rate:>8}")
