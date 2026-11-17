import json, io, re, collections

B = json.load(open('tmp_audit/ps0.json', encoding='utf-8-sig'))
ROOT = B['root']
fs = [f for f in B['findings'] if f['class'] == 'ps-unchecked-error']


def scan(src_lines):
    """Per line: (depth_at_start, open_kinds) where open_kinds is the stack of
    block kinds ('try','catch','other') still open at that point."""
    stack = []
    depth_at = []
    in_block = False
    here = None
    for raw in src_lines:
        s = raw.strip()
        depth_at.append((len(stack), list(stack)))
        if in_block:
            if '#>' in s:
                in_block = False
            continue
        if here:
            if s.startswith(here):
                here = None
            continue
        if s.startswith('<#'):
            if '#>' not in s[2:]:
                in_block = True
            continue
        m = re.search(r'@(["\'])\s*$', s)
        if m:
            here = ('"' if m.group(1) == '"' else "'") + '@'
            continue
        # scan characters, skipping quoted text and comments
        q = None
        i = 0
        head = s.split()[0].lower() if s.split() else ''
        pending_kind = None
        while i < len(s):
            c = s[i]
            if q:
                if c == '`':
                    i += 2
                    continue
                if c == q:
                    q = None
                i += 1
                continue
            if c in '"\'"':
                q = c
                i += 1
                continue
            if c == '#':
                break
            if c == '{':
                kind = pending_kind or 'other'
                if not stack:
                    kind = head if head in ('try', 'catch', 'finally', 'function', 'trap') else 'other'
                stack.append(kind)
                pending_kind = None
                i += 1
                continue
            if c == '}':
                if stack:
                    stack.pop()
                i += 1
                continue
            i += 1
        # a `try {` on this line is handled above through head; `} catch {` needs the
        # next line's head, so remember nothing here.
    return depth_at


counts = collections.Counter()
for f in fs:
    src = io.open(ROOT + '/' + f['file'], encoding='utf-8', errors='replace').read().splitlines()
    depth_at = scan(src)
    idx = f['line'] - 1
    if idx >= len(depth_at):
        continue
    kinds = depth_at[idx][1]
    if 'try' in kinds:
        counts['in try-body'] += 1
    elif 'trap' in kinds:
        counts['in trap-scope'] += 1
    elif kinds and kinds[-1] == 'other':
        counts['in if/loop body'] += 1
    else:
        counts['function body / top level'] += 1

print(dict(counts))
