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

patch('src/cpp/lower.rs', [
# divisor extraction: casts are not variable names
('''            let after = line[i + 1..].trim_start();
            if after.starts_with('(') {
                if let Some((inner, _)) = extract_paren_expr(after) {
                    let clean = inner.trim();
                    if !clean.is_empty() {
                        result.push(clean.to_string());
                    }
                }''',
 '''            let after = line[i + 1..].trim_start();
            if after.starts_with('(') {
                if let Some((inner, rest)) = extract_paren_expr(after) {
                    let clean = inner.trim();
                    // A C-style cast `(unsigned long)y` divides by `y`, not by
                    // the parenthesised type name.
                    let cast_operand = rest.trim_start();
                    if is_cpp_scalar_cast_type(clean)
                        && cast_operand
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    {
                        let operand = read_cpp_postfix_divisor(cast_operand);
                        if !operand.is_empty() {
                            result.push(operand);
                        }
                    } else if !clean.is_empty() {
                        result.push(clean.to_string());
                    }
                }'''),
('''            } else {
                let divisor = read_cpp_postfix_divisor(after);
                if !divisor.is_empty() {
                    result.push(divisor);
                }
            }''',
 '''            } else {
                let divisor = read_cpp_postfix_divisor(after);
                if !divisor.is_empty() {
                    // `static_cast<T>(x)` and friends name a cast, not a
                    // variable; the postfix reader stops at the `<`.
                    if matches!(
                        divisor.as_str(),
                        "static_cast" | "const_cast" | "reinterpret_cast" | "dynamic_cast"
                    ) {
                        if let Some(operand) = cpp_template_cast_operand(after, divisor.len()) {
                            result.push(operand);
                        }
                    } else {
                        result.push(divisor);
                    }
                }
            }'''),
# helper
('''/// `operator/` and `operator%` declare overloaded operators: the slash is part of the''',
 '''/// Operand of a `static_cast<T>(x)`-style cast: skips the balanced template
/// argument list and returns the parenthesised expression.
fn cpp_template_cast_operand(s: &str, name_len: usize) -> Option<String> {
    let bytes = s.as_bytes();
    let mut i = name_len;
    if i >= bytes.len() || bytes[i] != b'<' {
        return None;
    }
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => depth += 1,
            b'>' => {
                depth -= 1;
                if depth == 0 {
                    i += 1;
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let rest = s[i..].trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    extract_paren_expr(rest).and_then(|(inner, rest_after)| {
        let clean = inner.trim();
        if clean.is_empty() || !rest_after.trim().is_empty() {
            None
        } else {
            Some(clean.to_string())
        }
    })
}

/// `operator/` and `operator%` declare overloaded operators: the slash is part of the'''),
])

# test sources: locals carry a known size; reference parameters are not sized at all
patch('src/cpp/mod.rs', [
('''            void free_index(std::vector<int> &a, int j) {
                a[j] = 1;
            }
            void loop_guarded(std::vector<int> &b) {
                for (std::size_t i = 0; i < b.size(); i++) {
                    b[i] = 2;
                }
            }''',
 '''            void free_index(int j) {
                std::vector<int> a(5);
                a[j] = 1;
            }
            void loop_guarded() {
                std::vector<int> b(8);
                for (std::size_t i = 0; i < b.size(); i++) {
                    b[i] = 2;
                }
            }'''),
])
print('patched3')
