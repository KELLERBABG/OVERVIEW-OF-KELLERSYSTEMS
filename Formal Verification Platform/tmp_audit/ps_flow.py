import json, io, re, os

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
fs = [f for f in B['findings'] if f['class'] == 'ps-unchecked-error']
CREATORS = ('set-content', 'out-file', 'copy-item', 'new-item', 'move-item', 'export-clixml', 'add-content')

hits = []
for f in fs:
    src = io.open(os.path.join(ROOT, f['file']), encoding='utf-8', errors='replace').read().splitlines()
    idx = f['line'] - 1
    start = 0
    for j in range(idx, -1, -1):
        if re.match(r'\s*function\s+[A-Za-z_-]', src[j], re.I):
            start = j
            break
    stmt = f['message'].split(': ', 1)[1]
    variables = set(v.lower() for v in re.findall(r'\$([A-Za-z_]\w*)', stmt))
    found = None
    for j in range(start, idx):
        low = src[j].lower()
        if not any(c in low for c in CREATORS):
            continue
        for v in variables:
            if re.search(r'\$' + v + r'\b', low):
                found = (j + 1, src[j].strip()[:70], v)
                break
        if found:
            break
    if found:
        hits.append((os.path.basename(f['file']), f['line'], found, stmt[:60]))

print('Kandidaten (Pfad zuvor von einem Creator geschrieben):', len(hits))
for h in hits[:20]:
    print('  ', h[0], h[1], '| creator@%d %r -> %s' % (h[2][0], h[2][1], h[2][2]), '|', h[3])
