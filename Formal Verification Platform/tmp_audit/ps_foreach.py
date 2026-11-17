import json, io, re, os

B = json.load(open('tmp_audit/ps2.json', encoding='utf-8-sig'))
ROOT = B['root']

hits = []
for f in B['findings']:
    lines = io.open(os.path.join(ROOT, f['file']), encoding='utf-8', errors='replace').read().splitlines()
    idx = f['line'] - 1
    stmt = f['message'].split(': ', 1)[1]
    vars_ = [v.lower() for v in re.findall(r'\$(\w+)', stmt)]
    start = 0
    for j in range(idx, -1, -1):
        if re.match(r'\s*function\s+[A-Za-z_-]', lines[j], re.I):
            start = j
            break
    found = None
    for j in range(start, idx):
        m = re.search(r'foreach\s*\(\s*\$(\w+)\s+in\s+([^)]*get-childitem[^)]*)\)', lines[j], re.I)
        if m and m.group(1).lower() in vars_:
            found = (j + 1, m.group(1), lines[j].strip()[:70])
    if found:
        hits.append((os.path.basename(f['file']), f['line'], found, stmt[:60]))

print('Kandidaten foreach ueber Get-ChildItem:', len(hits))
for h in hits:
    print('  ', h[0], h[1], 'loop@%d $%s' % (h[2][0], h[2][1]), '|', h[3])
