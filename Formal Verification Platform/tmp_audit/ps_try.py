import json, io, re, collections

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
fs = [f for f in B['findings'] if f['class'] == 'ps-unchecked-error']


def code_only(src):
    """Lines with comment/here-string content blanked out, line numbers preserved."""
    out = []
    in_block = False
    here = None
    for raw in src.splitlines():
        s = raw.strip()
        if in_block:
            if '#>' in s:
                in_block = False
            out.append('')
            continue
        if here:
            if s.startswith(here):
                here = None
            out.append('')
            continue
        if s.startswith('<#'):
            if '#>' not in s[2:]:
                in_block = True
            out.append('')
            continue
        m = re.search(r'@(["\'])\s*$', s)
        if m:
            here = ('"' if m.group(1) == '"' else "'") + '@'
            out.append('')
            continue
        out.append(raw)
    return out


def brace_depth_before(lines, upto):
    depth = 0
    for ln in lines[:upto]:
        depth += ln.count('{') - ln.count('}')
    return depth


inside_try = 0
inside_trap = 0
neither = []
for f in fs:
    src = io.open(ROOT + '/' + f['file'], encoding='utf-8', errors='replace').read()
    lines = code_only(src)
    idx = f['line'] - 1
    target_depth = brace_depth_before(lines, idx)
    try_depth = None
    for j in range(idx - 1, -1, -1):
        low = lines[j].strip().lower()
        if re.match(r'try\b', low):
            d = brace_depth_before(lines, j)
            if d < target_depth:
                try_depth = d
                break
    if try_depth is not None:
        inside_try += 1
        continue
    # trap in the same scope
    scope_start = 0
    for j in range(idx - 1, -1, -1):
        if brace_depth_before(lines, j) < target_depth:
            scope_start = j
            break
    scope = '\n'.join(lines[scope_start:idx]).lower()
    if re.search(r'^\s*trap\s*\{', scope, re.M):
        inside_trap += 1
        continue
    neither.append((f['file'].split('\\')[-1], f['line'], f['message'].split(': ', 1)[1][:90]))

print('in try:', inside_try, 'in trap:', inside_trap, 'neither:', len(neither))
for n in neither[:45]:
    print('  ', n[0], n[1], '|', n[2])
