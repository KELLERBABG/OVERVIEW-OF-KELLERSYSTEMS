import json, io, re, collections, sys

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
CMDS = ["get-content", "set-content", "remove-item", "copy-item", "move-item",
        "invoke-webrequest", "invoke-restmethod"]


def state_prefix(src, upto):
    in_block = False
    in_here = None
    for ln in src[:upto]:
        s = ln.strip()
        if in_block:
            if '#>' in s:
                in_block = False
            continue
        if in_here:
            if s.startswith(in_here):
                in_here = None
            continue
        if s.startswith('<#'):
            in_block = True
            continue
        m = re.search(r'@("|\')\s*$', s)
        if m:
            in_here = ('"' if m.group(1) == '"' else "'") + '@'
            continue
    return in_block, in_here


cat = collections.Counter()
samples = {}
for f in B['findings']:
    src = io.open(ROOT + '/' + f['file'], encoding='utf-8', errors='replace').read().splitlines()
    line = src[f['line'] - 1] if 0 <= f['line'] - 1 < len(src) else ''
    in_block, in_here = state_prefix(src, f['line'] - 1)
    s = line.strip()
    if in_block:
        k = 'blockkommentar'
    elif in_here:
        k = 'herestring'
    elif s.startswith('#'):
        k = 'zeilenkommentar'
    elif re.match(r'function\s+\S*(%s)' % '|'.join(CMDS), s, re.I):
        k = 'funktionsdefinition'
    elif re.match(r'(mock|should)\b', s, re.I):
        k = 'pester-dsl'
    else:
        first = (re.split(r'[\s|;=]+', s)[0] or '').lower()
        hit = any(c in s.lower() for c in CMDS)
        if hit and not any(c in first for c in CMDS):
            k = 'cmdlet-in-argumentposition'
        else:
            k = 'kommando'
    cat[k] += 1
    samples.setdefault(k, []).append((f['file'].split('\\')[-1], f['line'], s[:90]))

for k, n in cat.most_common():
    print(n, k)
    for s in samples[k][:4]:
        print('    ', s[0], s[1], '|', s[2])
