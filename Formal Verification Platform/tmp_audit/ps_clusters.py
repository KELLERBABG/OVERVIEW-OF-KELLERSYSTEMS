import json, io, re, os

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
fs = [f for f in B['findings'] if f['class'] == 'ps-unchecked-error']

not_guard = []
creator = []


def function_start(lines, idx):
    for j in range(idx, -1, -1):
        if re.match(r'\s*function\s+[A-Za-z_-]', lines[j], re.I):
            return j
    return 0


for f in fs:
    lines = io.open(os.path.join(ROOT, f['file']), encoding='utf-8', errors='replace').read().splitlines()
    idx = f['line'] - 1
    start = function_start(lines, idx)
    stmt = f['message'].split(': ', 1)[1]
    variables = []
    for v in re.findall(r'\$([A-Za-z_]\w*)', stmt):
        if v.lower() not in variables:
            variables.append(v.lower())
    scope = lines[start:idx]
    for j, ln in enumerate(scope):
        low = ln.lower()
        for v in variables:
            if re.search(r'(-not|!)\s*\(?\s*test-path[^\n]*\$' + v + r'\b', low):
                not_guard.append((os.path.basename(f['file']), f['line'], start + j + 1, v, stmt[:55]))
                break
        else:
            continue
        break
    for j, ln in enumerate(scope):
        low = ln.lower()
        if not re.match(r'\s*(set-content|add-content|out-file|new-item|export-csv|export-clixml|copy-item|move-item)\b', low):
            continue
        for v in variables:
            if re.search(r'-(path|destination|filepath)\s+\$' + v + r'\b', low):
                creator.append((os.path.basename(f['file']), f['line'], start + j + 1, v, stmt[:55]))
                break
        else:
            continue
        break

print('Kandidaten -not/! Test-Path:', len(not_guard))
for t in not_guard[:10]:
    print('   ', t[0], t[1], 'guard@%d' % t[2], t[3], '|', t[4])
print('Kandidaten Creator-Pfad (gleiche Variable, -Path/-Destination):', len(creator))
for t in creator[:12]:
    print('   ', t[0], t[1], 'creator@%d' % t[2], t[3], '|', t[4])
