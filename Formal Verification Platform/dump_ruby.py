import json, os, io, sys

j = json.load(open(os.path.join(os.environ['TEMP'], 'ruby8.json'), encoding='utf-8-sig'))
cache = {}
sep = '/'


def lines(f):
    if f not in cache:
        cache[f] = io.open(f, encoding='utf-8-sig', errors='replace').read().splitlines()
    return cache[f]


for n, f in enumerate(sorted(j['findings'], key=lambda x: (x['file'], x['line'])), 1):
    ls = lines(f['file'])
    rel = f['file'].replace(chr(92), sep).split('repos/ruby')[-1].lstrip(sep)
    print('#%d %s:%d [%s] %s' % (n, rel, f['line'], f['class'], f['message']))
    for k in range(max(0, f['line'] - 3), min(len(ls), f['line'] + 2)):
        print('   %s%4d| %s' % ('>' if k == f['line'] - 1 else ' ', k + 1, ls[k].strip()[:110]))
