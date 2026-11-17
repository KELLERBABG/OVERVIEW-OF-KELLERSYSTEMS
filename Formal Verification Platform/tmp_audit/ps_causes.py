import json, io, re, collections

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
fs = [f for f in B['findings'] if f['class'] == 'ps-unchecked-error']
print('ps-unchecked-error findings:', len(fs))

splat_stop = collections.Counter()
cand = collections.Counter()
for f in fs:
    msg = f['message'].split(': ', 1)[1]
    low = msg.lower()
    src = io.open(ROOT + '/' + f['file'], encoding='utf-8', errors='replace').read()
    lows = src.lower()
    tags = []
    if re.search(r'-ea\s+(stop|0|[$@])', low) or re.search(r'-ea:\s*stop', low):
        tags.append('ea-stop')
    if re.search(r'-erroraction', low):
        tags.append('erroraction')
    if re.search(r'\$\$?ErrorActionPreference\s*=\s*[\'"]stop', lows):
        tags.append('eap-file-case-insens')
    for m in re.finditer(r'@([A-Za-z_]\w*)', msg):
        name = m.group(1).lower()
        if re.search(r'\$' + name + r'\s*=\s*@\{', lows):
            body = lows.split('$' + name + ' = @{', 1)[1][:600]
            if 'erroraction' in body and 'stop' in body:
                tags.append('splat-erroraction-stop')
                splat_stop[name] += 1
    cand[tuple(tags)] += 1
    if tags:
        print(' ', f['file'].split('\\')[-1], f['line'], tags, '|', msg[:80])

print()
for k, v in cand.most_common():
    print(v, k)
