import sys

path = "src/falsify_record.rs"
src = open(path, encoding="utf-8").read().replace("\r\n", "\n")

old = (
    '    out.push_str("\\n| Opponent | complete sizes | excluded (engine/seed) | '
    'c(base) [95% t], R\u00b2 | c(cand) [95% t], R\u00b2 | \u0394% | fit points | verdict |'
    '\\n|---|---|---|---|---|---|---|---|\\n");\n'
    '    for row in &record.rows {\n'
    '        out.push_str(&format!(\n'
    '            "| {} | {} | {} | {} | {} | {} | {} | {}\\n",'
)

new = (
    '    out.push_str("\\n| Opponent | complete sizes | excluded (engine/seed) | '
    'c(base) [95% t], R\u00b2 | c(cand) [95% t], R\u00b2 | \u0394% | ops(cand) | '
    'ops/dec(cand) | fit points | verdict |\\n|---|---|---|---|---|---|---|---|---|---|\\n");\n'
    '    for row in &record.rows {\n'
    '        let (ops_total, ops_per_decision) = ops_cells(row);\n'
    '        out.push_str(&format!(\n'
    '            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {}\\n",'
)

if src.count(old) != 1:
    print("HEADER MATCHES:", src.count(old))
    sys.exit(1)

open(path, "w", encoding="utf-8", newline="\n").write(src.replace(old, new))
print("ok")
