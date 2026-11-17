import json, io, re

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
fs = [f for f in B['findings'] if f['class'] == 'ps-unchecked-error']


def code_only(src):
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


def depth_before(lines, upto):
    d = 0
    for ln in lines[:upto]:
        d += ln.count('{') - ln.count('}')
    return d


for f in fs:
    src = io.open(ROOT + '/' + f['file'], encoding='utf-8', errors='replace').read()
    lines = code_only(src)
    idx = f['line'] - 1
    target = depth_before(lines, idx)
    for j in range(idx - 1, -1, -1):
        if re.match(r'\s*try\b', lines[j], re.I) and depth_before(lines, j) < target:
            print('%-42s %5d  try@%5d depth %d->%d  tryline=%r' % (
                f['file'].split('\\')[-1], f['line'], j + 1,
                depth_before(lines, j), target, lines[j].strip()[:60]))
            break
