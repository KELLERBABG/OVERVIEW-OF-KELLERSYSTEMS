import json, os, collections

B = json.load(open('tmp_audit/ps2.json', encoding='utf-8-sig'))
print('proved', B['obligations_proved_safe'], 'total', B['obligations_total'], 'findings', len(B['findings']))
c = collections.Counter(os.path.basename(f['file']) for f in B['findings'])
print('Dateien:', len(c))
for name, n in c.most_common(10):
    print('  ', n, name)
print()
for f in B['findings']:
    print(' ', os.path.basename(f['file']), f['line'], '|', f['message'].split(': ', 1)[1][:96])
