import io, re, sys

def load(p):
    with io.open(p, encoding='utf-8', newline='') as f:
        b = f.read()
    crlf = '\r\n' in b
    return b.replace('\r\n', '\n'), crlf

def save(p, s, crlf):
    if crlf:
        s = s.replace('\n', '\r\n')
    with io.open(p, 'w', encoding='utf-8', newline='') as f:
        f.write(s)

def rep(s, old, new, path):
    if s.count(old) != 1:
        print('FAIL %s: count=%d for %r' % (path, s.count(old), old[:70]))
        sys.exit(1)
    return s.replace(old, new)

# ---------------- lower.rs ----------------
p = 'src/cpp/lower.rs'
s, crlf = load(p)

NEW_FN = '''
/// Scalar types whose `T(x)` is a plain value conversion.
fn is_cpp_scalar_cast_type(name: &str) -> bool {
    matches!(
        name,
        "double"
            | "float"
            | "int"
            | "long"
            | "short"
            | "char"
            | "size_t"
            | "ssize_t"
            | "unsigned"
            | "signed"
            | "int8_t"
            | "int16_t"
            | "int32_t"
            | "int64_t"
            | "uint8_t"
            | "uint16_t"
            | "uint32_t"
            | "uint64_t"
            | "intmax_t"
            | "uintmax_t"
    )
}

/// Strip cast wrappers from a divisor expression. `static_cast<double>(x)`,
/// `double(x)` and `static_cast<uint64_t>(n)` all divide by the *value of* the
/// operand, so the division-by-zero obligation is about that operand and not
/// about the name of the cast target type.
pub(crate) fn cpp_divisor_strip_casts(expr: &str) -> String {
    let mut e = expr.trim();
    loop {
        let Some(open) = e.find('(') else { break };
        let head = e[..open].trim();
        let mut stripped = false;
        let head_without_args = head.split('<').next().unwrap_or(head).trim();
        if matches!(
            head_without_args,
            "static_cast" | "const_cast" | "reinterpret_cast" | "dynamic_cast"
        ) && head.ends_with('>')
        {
            stripped = true;
        } else {
            let base = head.split_whitespace().last().unwrap_or(head);
            if is_cpp_scalar_cast_type(base) {
                stripped = true;
            }
        }
        if !stripped {
            break;
        }
        match extract_paren_expr(&e[open..]) {
            Some((inner, rest)) if rest.trim().is_empty() && !inner.trim().is_empty() => {
                e = inner.trim();
            }
            _ => break,
        }
    }
    e.to_string()
}
'''

anchor = 'pub(crate) fn cpp_divisor_never_zero(expr: &str) -> bool {'
s = rep(s, anchor, NEW_FN.strip() + '\n\n' + anchor, p)
save(p, s, crlf)

# ---------------- analyzer.rs ----------------
p = 'src/cpp/analyzer.rs'
s, crlf = load(p)

# 1. import
s = rep(s,
    '    cpp_divisor_never_zero, extract_balanced_delim, extract_divisors_from_line,',
    '    cpp_divisor_never_zero, cpp_divisor_strip_casts, extract_balanced_delim,\n    extract_divisors_from_line,',
    p)

# 2. Analyzer field
s = rep(s,
    '''    pub summaries: ProgramSummaries,
    current_class: Option<String>,
}''',
    '''    pub summaries: ProgramSummaries,
    current_class: Option<String>,
    /// File-wide integer constants (`const int N = 5;`, `#define MOD 1000000007`).
    /// They are immutable, so a non-zero value proves the divisor non-zero.
    file_consts: HashMap<String, i64>,
}''',
    p)

s = rep(s,
    '''            summaries,
            current_class: None,
        }
    }
''',
    '''            summaries,
            current_class: None,
            file_consts: HashMap::new(),
        }
    }

    /// Record the file-wide integer constants collected from the source text.
    pub fn set_file_constants(&mut self, consts: HashMap<String, i64>) {
        self.file_consts = consts;
    }
''',
    p)

# 3. divisor: strip casts + resolve constants
s = rep(s,
    '''        let divisors = extract_divisors_from_line(line);
        for divisor in divisors {
            self.obligations_total += 1;
''',
    '''        let divisors = extract_divisors_from_line(line);
        for divisor_raw in divisors {
            self.obligations_total += 1;
            // `static_cast<double>(x)` / `double(x)` divide by the value of the
            // operand; the type name is not a variable.
            let divisor = cpp_divisor_strip_casts(&divisor_raw);
''',
    p)

s = rep(s,
    '''            let parsed_expr = parse_cpp_expr(&divisor);
            let iv_opt = parsed_expr''',
    '''            // A file-wide `const`/`constexpr`/`#define` integer with a literal
            // initialiser cannot change, so it either proves the divisor or is
            // itself the zero divisor. A local of the same name shadows it.
            if !env.local_vars.contains(divisor.trim()) {
                if let Some(&value) = self.file_consts.get(divisor.trim()) {
                    if value == 0 {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: line_num,
                            class: "cpp-div-by-zero".into(),
                            verdict: "proved-defect".into(),
                            message: format!(
                                "Division by zero: divisor '{}' is the constant 0",
                                divisor
                            ),
                        });
                    } else {
                        self.obligations_proved_safe += 1;
                    }
                    continue;
                }
            }

            let parsed_expr = parse_cpp_expr(&divisor);
            let iv_opt = parsed_expr''',
    p)

# 4. stale null state: reassignment from an untracked expression
s = rep(s,
    '''                        if let Some(src_ptr) = env.get_ptr_state(&src_norm) {
                            env.set_ptr_state(&target, src_ptr);
                        } else if is_ptr_decl || env.get_ptr_state(&target).is_some() {''',
    '''                        if let Some(src_ptr) = env.get_ptr_state(&src_norm) {
                            env.set_ptr_state(&target, src_ptr);
                        } else if env.is_guarded_ptr(&src_norm) {
                            // The source was checked non-null by an enclosing
                            // condition, so the copy is non-null too.
                            env.set_ptr_state(&target, PtrState::NonNull);
                        } else if is_ptr_decl || env.get_ptr_state(&target).is_some() {''',
    p)

s = rep(s,
    '''                    } else if is_ptr_decl {
                        if env.is_expr_nonzero(
                            rhs_expr,
                            container_sizes,
                            &self.summaries,
                            self.current_class.as_deref(),
                        ) {
                            env.set_ptr_state(&target, PtrState::NonNull);
                        } else {
                            env.set_ptr_state(&target, PtrState::Unknown);
                        }
                    }
''',
    '''                    } else if is_ptr_decl {
                        if env.is_expr_nonzero(
                            rhs_expr,
                            container_sizes,
                            &self.summaries,
                            self.current_class.as_deref(),
                        ) {
                            env.set_ptr_state(&target, PtrState::NonNull);
                        } else {
                            env.set_ptr_state(&target, PtrState::Unknown);
                        }
                    } else if env.get_ptr_state(&target).is_some() {
                        // Reassignment from an expression we cannot name (a call
                        // result, a member read, an index). The previous state -
                        // typically the `= nullptr` initialiser - says nothing
                        // about the new value, so it must not survive as a
                        // "definitely null" claim.
                        env.set_ptr_state(&target, PtrState::Unknown);
                    }
''',
    p)

# 5. division inside an evaluated condition proves its divisor non-zero
s = rep(s,
    '''    fn refine_cond(
        &self,
        env: &mut Env,
        expr: &CppExpr,
        is_true: bool,
        container_sizes: &HashMap<String, usize>,
    ) {
        match expr {''',
    '''    fn refine_cond(
        &self,
        env: &mut Env,
        expr: &CppExpr,
        is_true: bool,
        container_sizes: &HashMap<String, usize>,
    ) {
        // A guard such as `while (n / i >= 1)` or `if (a % b == 0)` was
        // evaluated before the branch is taken, so its divisor was non-zero on
        // every well-defined path into the branch.
        let mut cond_divisors = Vec::new();
        collect_cond_divisors(expr, &mut cond_divisors);
        for d in cond_divisors {
            env.mark_non_zero(&d);
        }
        match expr {''',
    p)

HELPER = '''
/// Divisors `d` of the `a / d` and `a % d` sub-expressions of a condition.
fn collect_cond_divisors(expr: &CppExpr, out: &mut Vec<String>) {
    match expr {
        CppExpr::Binary(op, lhs, rhs) => {
            if matches!(op, CppBinaryOp::Div | CppBinaryOp::Rem) {
                if let Some(name) = cpp_expr_canonical_name(rhs) {
                    if !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
            collect_cond_divisors(lhs, out);
            collect_cond_divisors(rhs, out);
        }
        CppExpr::Unary(_, inner) => collect_cond_divisors(inner, out),
        CppExpr::Call { args, .. } | CppExpr::MethodCall { args, .. } => {
            for a in args {
                collect_cond_divisors(a, out);
            }
        }
        CppExpr::Member { base, .. } => collect_cond_divisors(base, out),
        _ => {}
    }
}

/// Integer constants of a translation unit: `#define NAME <int>`, and
/// `const`/`constexpr` scalar declarations with a literal initialiser. Only
/// values that are literally written in the source are collected; anything
/// computed at run time is deliberately left out.
pub fn collect_file_int_constants(source: &str) -> HashMap<String, i64> {
    let mut map = HashMap::new();
    for raw in source.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix('#') {
            let rest = rest.trim_start();
            let Some(rest) = rest.strip_prefix("define") else {
                continue;
            };
            let mut parts = rest.split_whitespace();
            let Some(name) = parts.next() else { continue };
            if name.contains('(') {
                continue;
            }
            let value: String = parts.collect::<Vec<_>>().join(" ");
            if let Some(v) = parse_cpp_int_literal(&value) {
                map.insert(name.to_string(), v);
            }
            continue;
        }

        let mut s = line;
        let mut saw_const = false;
        loop {
            let mut advanced = false;
            for kw in ["static", "inline", "constexpr", "const"] {
                if let Some(rest) = s.strip_prefix(kw) {
                    if !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                        s = rest.trim_start();
                        saw_const = true;
                        advanced = true;
                        break;
                    }
                }
            }
            if !advanced {
                break;
            }
        }
        if !saw_const || s.contains('(') || s.contains('[') {
            continue;
        }
        let (lhs, rhs) = match s.split_once('=') {
            Some(pair) => pair,
            None => match s.split_once('{') {
                Some(pair) => pair,
                None => continue,
            },
        };
        let lhs = lhs.trim_end();
        let name: String = lhs
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let ty = lhs[..lhs.len() - name.len()].trim();
        if ty.is_empty() {
            continue;
        }
        let ty_word = ty.split_whitespace().last().unwrap_or(ty);
        if !is_cpp_scalar_cast_type(ty_word) && ty_word != "auto" {
            continue;
        }
        let value = rhs.split([';', '}']).next().unwrap_or("").trim();
        if let Some(v) = parse_cpp_int_literal(value) {
            map.insert(name, v);
        }
    }
    map
}

/// A single integer token: decimal/hex with optional `u`/`l` suffix and `'`
/// digit separators. Anything else (expressions, doubles) is rejected.
fn parse_cpp_int_literal(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let digits: String = s
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == 'x' || *c == 'X')
        .collect();
    if digits.is_empty() {
        return None;
    }
    let mut core = digits.as_str();
    while let Some(stripped) = core.strip_suffix(['u', 'U', 'l', 'L']) {
        core = stripped;
    }
    if core.is_empty() {
        return None;
    }
    let clean: String = core.chars().filter(|c| *c != '\\'').collect();
    if let Some(hex) = clean.strip_prefix("0x").or_else(|| clean.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else if clean.chars().all(|c| c.is_ascii_digit()) {
        clean.parse::<i64>().ok()
    } else {
        None
    }
}
'''

anchor2 = 'pub struct Analyzer {'
s = rep(s, anchor2, HELPER.strip() + '\n\n' + anchor2, p)
save(p, s, crlf)

# ---------------- mod.rs wiring ----------------
p = 'src/cpp/mod.rs'
s, crlf = load(p)
s = rep(s,
    '''        let mut analyzer = Analyzer::with_summaries(&file_str, summaries);
        analyzer.analyze_tu(&tu);

        audit.obligations_total += analyzer.obligations_total;''',
    '''        let mut analyzer = Analyzer::with_summaries(&file_str, summaries);
        analyzer.set_file_constants(analyzer::collect_file_int_constants(&source));
        analyzer.analyze_tu(&tu);

        audit.obligations_total += analyzer.obligations_total;''',
    p)
save(p, s, crlf)
print('patched')
