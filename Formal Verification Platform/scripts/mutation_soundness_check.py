#!/usr/bin/env python3
"""
P1 Verifier Guard-Mutation Soundness Check ("Fuzzing the Verifier").

For each pair:
  1. `safe` must verify with 0 findings and >= 1 proved-safe obligation.
  2. `mutated` (same code with a guard/bound/WHERE removed or weakened) MUST
     NOT verify as 0-finding Proved Safe (Soundness Violation Rate must stay 0%).
"""

import json
import pathlib
import subprocess
import sys
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
BIN = REPO_ROOT / "target" / "release" / "keller-verify.exe"

CASES = [
    # --- TypeScript ---
    {
        "name": "ts_remove_null_guard",
        "lang": "ts",
        "ext": ".ts",
        "safe": "export function f(x: { v: number } | null) {\n  if (x !== null) {\n    return x.v;\n  }\n  return 0;\n}\n",
        "mutated": "export function f(x: { v: number } | null) {\n  return x.v;\n}\n",
    },
    {
        "name": "ts_remove_div_zero_guard",
        "lang": "ts",
        "ext": ".ts",
        "safe": "export function f(a: number, d: number) {\n  if (d !== 0) {\n    return a / d;\n  }\n  return 0;\n}\n",
        "mutated": "export function f(a: number, d: number) {\n  return a / d;\n}\n",
    },
    {
        "name": "ts_weaken_oob_lt_to_le",
        "lang": "ts",
        "ext": ".ts",
        "safe": "export function f(i: number) {\n  const arr = [1, 2, 3];\n  if (i >= 0 && i < 3) {\n    return arr[i];\n  }\n  return 0;\n}\n",
        "mutated": "export function f(i: number) {\n  const arr = [1, 2, 3];\n  if (i >= 0 && i <= 3) {\n    return arr[i];\n  }\n  return 0;\n}\n",
    },
    {
        "name": "ts_remove_callable_guard",
        "lang": "ts",
        "ext": ".ts",
        "safe": "export function f(cb: unknown) {\n  if (typeof cb === 'function') {\n    return cb();\n  }\n  return 0;\n}\n",
        "mutated": "export function f(cb: unknown) {\n  return cb();\n}\n",
    },
    {
        "name": "ts_post_deref_reassigned_nullable",
        "lang": "ts",
        "ext": ".ts",
        "safe": "function nonNull(): { a(): void; b(): void } { return { a() {}, b() {} }; }\nexport function f(t: { a(): void; b(): void }) {\n  t.a();\n  t = nonNull();\n  t.b();\n}\n",
        "mutated": "function maybeNull(): { a(): void; b(): void } | null { return null; }\nexport function f(t: { a(): void; b(): void }) {\n  t.a();\n  t = maybeNull();\n  t.b();\n}\n",
    },
    # --- SQL ---
    {
        "name": "sql_remove_nullif_guard",
        "lang": "sql",
        "ext": ".sql",
        "safe": "SELECT a / NULLIF(b, 0) FROM t;\n",
        "mutated": "SELECT a / b FROM t;\n",
    },
    {
        "name": "sql_weaken_greatest_1_to_0",
        "lang": "sql",
        "ext": ".sql",
        "safe": "SELECT a / GREATEST(b, 1) FROM t;\n",
        "mutated": "SELECT a / GREATEST(b, 0) FROM t;\n",
    },
    {
        "name": "sql_remove_update_where",
        "lang": "sql",
        "ext": ".sql",
        "safe": "UPDATE users SET active = 0 WHERE id = 1;\n",
        "mutated": "UPDATE users SET active = 0;\n",
    },
    {
        "name": "sql_eq_col_to_eq_null",
        "lang": "sql",
        "ext": ".sql",
        "safe": "SELECT * FROM users WHERE deleted_at = archived_at;\n",
        "mutated": "SELECT * FROM users WHERE deleted_at = NULL;\n",
    },
    # --- C ---
    {
        "name": "c_remove_null_guard",
        "lang": "c",
        "ext": ".c",
        "safe": "int f(int cond) {\n  int x = 1;\n  int *p = cond ? &x : 0;\n  if (p != 0) {\n    return *p;\n  }\n  return 0;\n}\n",
        "mutated": "int f(int cond) {\n  int x = 1;\n  int *p = cond ? &x : 0;\n  return *p;\n}\n",
    },
    {
        "name": "c_weaken_bounds_lt_to_le",
        "lang": "c",
        "ext": ".c",
        "safe": "int f(int i) {\n  int a[4] = {1, 2, 3, 4};\n  if (i >= 0 && i < 4) {\n    return a[i];\n  }\n  return 0;\n}\n",
        "mutated": "int f(int i) {\n  int a[4] = {1, 2, 3, 4};\n  if (i >= 0 && i <= 4) {\n    return a[i];\n  }\n  return 0;\n}\n",
    },
    # --- Lua ---
    {
        "name": "lua_flip_nil_guard",
        "lang": "lua",
        "ext": ".lua",
        "safe": "local function f(x)\n  if x == nil then\n    return 0\n  else\n    return x.v\n  end\nend\n",
        "mutated": "local function f(x)\n  if x == nil then\n    return x.v\n  end\nend\n",
    },
    {
        "name": "lua_oob_index_2_to_0",
        "lang": "lua",
        "ext": ".lua",
        "safe": "local function f()\n  local a = {10, 20, 30}\n  return a[2]\nend\n",
        "mutated": "local function f()\n  local a = {10, 20, 30}\n  return a[0]\nend\n",
    },
]


def run_audit(lang: str, ext: str, code: str, tmpdir: pathlib.Path, tag: str) -> dict:
    case_dir = tmpdir / tag
    case_dir.mkdir(parents=True, exist_ok=True)
    src_file = case_dir / f"case{ext}"
    out_file = tmpdir / f"{tag}.json"
    src_file.write_text(code, encoding="utf-8")
    proc = subprocess.run(
        [str(BIN), "audit", "--lang", lang, "--out", str(out_file), str(case_dir)],
        cwd=str(REPO_ROOT),
        capture_output=True,
        text=True,
    )
    if proc.returncode not in (0, 1):
        raise RuntimeError(f"keller-verify failed ({proc.returncode}): {proc.stderr}")
    return json.loads(out_file.read_text(encoding="utf-8"))


def main() -> int:
    if not BIN.exists():
        print(f"Binary not found: {BIN}", file=sys.stderr)
        return 2

    violations = []
    safe_failures = []

    with tempfile.TemporaryDirectory() as td:
        tmpdir = pathlib.Path(td)
        for case in CASES:
            name = case["name"]
            safe_res = run_audit(case["lang"], case["ext"], case["safe"], tmpdir, f"{name}_safe")
            mut_res = run_audit(case["lang"], case["ext"], case["mutated"], tmpdir, f"{name}_mut")

            safe_findings = safe_res.get("findings", [])
            mut_findings = mut_res.get("findings", [])
            safe_proved = safe_res.get("obligations_proved_safe", 0)

            ok_safe = len(safe_findings) == 0 and safe_proved >= 1
            ok_mut = len(mut_findings) >= 1

            status = "PASS" if (ok_safe and ok_mut) else "FAIL"
            print(
                f"[{status}] {name:34s} | safe: findings={len(safe_findings)} proved={safe_proved} "
                f"| mutated: findings={len(mut_findings)}"
            )
            if not ok_safe:
                safe_failures.append((name, safe_findings, safe_proved))
            if not ok_mut:
                violations.append(name)

    print(
        f"\nSummary: {len(CASES)} cases | Soundness violations (mutated missed): {len(violations)} "
        f"| Safe baseline mismatches: {len(safe_failures)}"
    )
    if violations:
        print("SOUNDNESS VIOLATIONS:", violations)
    if safe_failures:
        print("SAFE BASELINE MISMATCHES:", safe_failures)
    return 1 if (violations or safe_failures) else 0


if __name__ == "__main__":
    raise SystemExit(main())
