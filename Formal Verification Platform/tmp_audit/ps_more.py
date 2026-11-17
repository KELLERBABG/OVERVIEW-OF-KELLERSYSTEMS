import json, io, re, collections

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
fs = [f for f in B['findings'] if f['class'] == 'ps-unchecked-error']


def enclosing_text(lines, idx, look=60):
    start = max(0, idx - look)
    return '\n'.join(lines[start:idx])


def function_of(lines, idx):
    for j in range(idx, -1, -1):
        if re.match(r'\s*function\s+[A-Za-z_-]', lines[j], re.I):
            return j
    return 0


splat = collections.Counter()
test_path = []
wrapper = []
for f in fs:
    src = io.open(ROOT + '/' + f['file'], encoding='utf-8', errors='replace').read().splitlines()
    idx = f['line'] - 1
    stmt = f['message'].split(': ', 1)[1]
    fs_start = function_of(src, idx)
    scope = '\n'.join(src[fs_start:idx + 1]).lower()
    variables = re.findall(r'\$([A-Za-z_]\w*)', stmt)
    tp = [v for v in variables if re.search(r'test-path[^\n]*\$' + v.lower() + r'\b', scope)]
    if tp:
        test_path.append((f['file'].split('\\')[-1], f['line'], tp, stmt[:70]))
    # script block argument: look back for `-Action {` / `-ScriptBlock {` within 6 lines
    ctx = '\n'.join(src[max(0, idx - 6):idx]).lower()
    if re.search(r'-(action|scriptblock|processor)\s*\{\s*$', ctx) or re.search(r'-(action|scriptblock)\s*\{', ctx):
        wrapper.append((f['file'].split('\\')[-1], f['line'], stmt[:70]))
print('Test-Path auf dieselbe Variable im Funktions-Scope:', len(test_path))
for t in test_path[:15]:
    print('   ', t[0], t[1], t[2], '|', t[3])
print('in Scriptblock-Argument (-Action/-ScriptBlock):', len(wrapper))
for t in wrapper[:10]:
    print('   ', t[0], t[1], '|', t[2])
