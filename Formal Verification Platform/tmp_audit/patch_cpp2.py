import io, sys

def patch(p, pairs):
    with io.open(p, encoding='utf-8', newline='') as f:
        b = f.read()
    crlf = '\r\n' in b
    s = b.replace('\r\n', '\n')
    for old, new in pairs:
        if s.count(old) != 1:
            print('FAIL %s count=%d %r' % (p, s.count(old), old[:70])); sys.exit(1)
        s = s.replace(old, new)
    if crlf:
        s = s.replace('\n', '\r\n')
    with io.open(p, 'w', encoding='utf-8', newline='') as f:
        f.write(s)

patch('src/cpp/analyzer.rs', [
# (b) assignment from a call / alias replaces the contents wholesale
('''                let target = env.normalize_path(&target_raw);
                if is_unsigned {
                    env.unsigned_vars.insert(target.clone());
                }
''',
 '''                let target = env.normalize_path(&target_raw);
                if is_unsigned {
                    env.unsigned_vars.insert(target.clone());
                }
                // `v = f(...)` or `v = other` replaces the whole contents, so a
                // size remembered from the declaration (usually 0) is no longer
                // a bound at any later index expression.
                if container_sizes.contains_key(&target_raw) {
                    let rhs_trimmed = rhs_raw.trim();
                    let rhs_is_call = rhs_trimmed.contains('(')
                        && !rhs_trimmed.starts_with('{');
                    let rhs_is_name = !rhs_trimmed.is_empty()
                        && rhs_trimmed
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_');
                    if rhs_is_call || rhs_is_name {
                        container_sizes.remove(&target_raw);
                        container_sizes.remove(&target);
                    }
                }
'''),
# (c) a Z3 counter-example needs a measured index domain
('''                let has_bound = vars.iter().any(|v| env.get_interval(v).is_bounded())
                    || Self::vir_uses_bitwise(&vir_idx)
                    || env.has_path_assumption_for(&vars);
                if has_bound {''',
 '''                // A solver counter-example is only evidence about this program
                // when the index domain is measured: with a free index
                // variable Z3 can always choose `i = size`, which says nothing
                // about any reachable index.
                let index_measured = !vars.is_empty()
                    && vars.iter().all(|v| env.get_interval(v).is_bounded());
                let has_bound = index_measured || Self::vir_uses_bitwise(&vir_idx);
                if has_bound {'''),
])
print('patched2')
