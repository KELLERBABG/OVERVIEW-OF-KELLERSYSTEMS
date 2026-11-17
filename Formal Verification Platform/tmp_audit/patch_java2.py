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
    print('patched', p)

patch('src/java/lower.rs', [
    # A reused or shadowed local no longer equals the field it was copied from.
    (
        "fn invalidate_var(name: &str, env: &mut Env) {\n    invalidate_numeric_var(name, env);",
        "fn invalidate_var(name: &str, env: &mut Env) {\n    env.field_aliases.remove(name);\n    invalidate_numeric_var(name, env);",
    ),
    # Any method may write a numeric field, so a length relation stated about it
    # stops being a fact about every instance.
    (
        "            } else if mutated_fields.contains(&f.name) {\n"
        "                invalidate_numeric_var(&key, &mut type_env);\n"
        "                type_env.intervals.insert(key.clone(), Interval::unknown());\n"
        "            }",
        "            } else if mutated_fields.contains(&f.name) {\n"
        "                invalidate_numeric_var(&key, &mut type_env);\n"
        "                type_env.intervals.insert(key.clone(), Interval::unknown());\n"
        "                type_env\n"
        "                    .length_rel_assumptions\n"
        "                    .retain(|(_, _, vars)| !vars.iter().any(|v| v == &key));\n"
        "            }",
    ),
])
