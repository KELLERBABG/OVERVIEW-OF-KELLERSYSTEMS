import json, io, re, os

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
files = {}
for f in B['findings']:
    files[f['file']] = files.get(f['file'], 0) + 1

for path, n in sorted(files.items(), key=lambda kv: -kv[1]):
    src = io.open(os.path.join(ROOT, path), encoding='utf-8', errors='replace').read()
    lows = src.lower()
    hits = [m.group(1).strip()[:24] for m in re.finditer(r'\$erroractionpreference\s*=\s*([^\n;]*)', lows)]
    pspd = 'psdefaultparametervalues' in lows
    if hits or pspd:
        print(n, os.path.basename(path), '| EAP:', sorted(set(hits)), '| PSDefault:', pspd)
