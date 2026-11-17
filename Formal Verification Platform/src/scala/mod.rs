//! Scala formal verification frontend (`lang-scala`).
//!
//! Analyses Scala sources for:
//! 1. `scala-null-deref` -- `.get` on `None` or unguarded `Option[T]` (models `.isDefined`,
//!    `.nonEmpty`, `.getOrElse(...)`) and `null` dereferences.
//! 2. `scala-empty-head` -- `.head` on `List.empty` / `Nil` or unguarded collections
//!    (models `.nonEmpty`, `!xs.isEmpty`).
//! 3. `scala-div-by-zero` -- `/` and `%` by zero (with interval + `!= 0` path sensitivity + Z3 BV).
//! 4. `scala-oob` -- `arr(i)` array indexing out-of-bounds (models `0 until arr.length`,
//!    `0 until N`, fixed `Array(...)` literals, and Z3 BV fallback).

use crate::langaudit::{collect_files, Finding, LangAudit};
use crate::python::solver::SolverVerdict;
use crate::vir::ast::{VirBinaryOp, VirExpr};
use crate::vir::obligations::discharge_vir_obligation_bv;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

const IV_MIN: i64 = -1_000_000_000;
const IV_MAX: i64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptState {
    DefinitelyEmpty, // None / Nil / List.empty / null
    MaybeEmpty,      // Option[T] / List[T]
    NonEmpty,        // Some(...) / guarded isDefined / nonEmpty
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval {
    min: i64,
    max: i64,
}

impl Interval {
    fn top() -> Self {
        Self { min: IV_MIN, max: IV_MAX }
    }
    fn exact(v: i64) -> Self {
        Self { min: v, max: v }
    }
    fn contains(&self, v: i64) -> bool {
        self.min <= v && v <= self.max
    }


    fn add(self, rhs: Self) -> Self {
        Self {
            min: self.min.saturating_add(rhs.min).max(IV_MIN),
            max: self.max.saturating_add(rhs.max).min(IV_MAX),
        }
    }
    fn sub(self, rhs: Self) -> Self {
        Self {
            min: self.min.saturating_sub(rhs.max).max(IV_MIN),
            max: self.max.saturating_sub(rhs.min).min(IV_MAX),
        }
    }
    fn mul(self, rhs: Self) -> Self {
        let prods = [
            self.min.saturating_mul(rhs.min),
            self.min.saturating_mul(rhs.max),
            self.max.saturating_mul(rhs.min),
            self.max.saturating_mul(rhs.max),
        ];
        Self {
            min: (*prods.iter().min().unwrap_or(&IV_MIN)).max(IV_MIN),
            max: (*prods.iter().max().unwrap_or(&IV_MAX)).min(IV_MAX),
        }
    }
}

impl ScalaEnv {
    /// Forget facts that rest on an `assert` about an accessor chain (`a.b`): the next
    /// statement may call into `a` and let it answer differently, so such a fact only
    /// survives while nothing but further assertions happen.
    fn clear_fragile(&mut self) {
        for k in std::mem::take(&mut self.fragile) {
            self.opts.remove(&k);
            self.lists.remove(&k);
            self.intervals.remove(&k);
            self.non_zero_vars.remove(&k);
        }
    }

    /// Join the state after a branch back into `self`: a fact survives only when both
    /// sides agree, and intervals keep the union of both sides. Mutating `x` inside one
    /// arm of an `if` or inside a loop body must not leave an exact value behind.
    fn join_from(&mut self, other: &ScalaEnv) {
        let keys: Vec<String> = self
            .intervals
            .keys()
            .chain(other.intervals.keys())
            .cloned()
            .collect();
        for k in keys {
            let iv = match (self.intervals.get(&k).copied(), other.intervals.get(&k).copied()) {
                (Some(a), Some(b)) => Interval {
                    min: a.min.min(b.min),
                    max: a.max.max(b.max),
                },
                _ => Interval::top(),
            };
            self.intervals.insert(k, iv);
        }
        // The key sets are unioned: a fact the other path never had at all disagrees
        // with this one just as a fact with a different value does.
        let opts: Vec<String> = self
            .opts
            .keys()
            .chain(other.opts.keys())
            .cloned()
            .collect();
        for k in opts {
            if self.opts.get(&k) != other.opts.get(&k) {
                self.opts.remove(&k);
            }
        }
        let lists: Vec<String> = self
            .lists
            .keys()
            .chain(other.lists.keys())
            .cloned()
            .collect();
        for k in lists {
            if self.lists.get(&k) != other.lists.get(&k) {
                self.lists.remove(&k);
            }
        }
        self.non_zero_vars = self
            .non_zero_vars
            .iter()
            .filter(|n| other.non_zero_vars.contains(*n))
            .cloned()
            .collect();
        self.fragile.retain(|k| other.fragile.contains(k));
    }
}

#[derive(Debug, Clone, Default)]
struct ScalaEnv {
    opts: HashMap<String, OptState>,
    lists: HashMap<String, OptState>,
    intervals: HashMap<String, Interval>,
    array_lens: HashMap<String, i64>,
    /// `var -> array_name` when bounded by `0 until arr.length`.
    loop_bounds: HashMap<String, String>,
    non_zero_vars: HashSet<String>,
    /// Keys whose fact came from a bare `assert` about an accessor chain.
    fragile: HashSet<String>,
}

#[derive(Debug, Clone)]
struct ScalaFunction {
    name: String,
    params: Vec<(String, String)>,
    body_lines: Vec<(usize, String)>,
}

#[derive(Debug, Clone, Default)]
struct ScalaCalleeSummary {
    can_return_none: bool,
    can_return_zero: bool,
}

type ScalaSummaries = HashMap<String, ScalaCalleeSummary>;

pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("scala", path);
    let files = collect_files(path, &["scala"]);
    if files.is_empty() {
        audit.notes.push("no .scala files found under path".to_string());
        return Ok(audit);
    }

    let mut parsed_files = Vec::new();
    for f in &files {
        audit.files_scanned += 1;
        let Ok(src) = fs::read_to_string(f) else {
            audit.files_unparsed += 1;
            continue;
        };
        let funcs = extract_functions(&src);
        let (consts, poisoned) = collect_file_consts(&src);
        parsed_files.push((
            f.display().to_string(),
            funcs,
            consts,
            poisoned,
            collect_java_like_names(&src),
        ));
    }

    // Constants are often declared in one file (`DateTimeConstants.NANOS_PER_MILLIS`)
    // and used in another, so the collected values are shared across the audit — a name
    // two files disagree about is dropped rather than guessed.
    let mut global_consts: HashMap<String, i64> = HashMap::new();
    let mut conflicts: HashSet<String> = HashSet::new();
    for (_f, _funcs, consts, _p, _jl) in &parsed_files {
        for (k, v) in consts {
            match global_consts.get(k) {
                Some(old) if old != v => {
                    conflicts.insert(k.clone());
                }
                Some(_) => {}
                None => {
                    global_consts.insert(k.clone(), *v);
                }
            }
        }
    }
    for k in &conflicts {
        global_consts.remove(k);
    }

    let mut summaries = ScalaSummaries::default();
    for (_file, funcs, _consts, _p, _jl) in &parsed_files {
        for func in funcs {
            summaries.insert(func.name.clone(), summarize_function(func));
        }
    }

    for (file, funcs, file_consts, poisoned, java_like) in parsed_files {
        let mut consts = global_consts.clone();
        for p in &poisoned {
            consts.remove(p);
        }
        consts.extend(file_consts);
        let mut engine = ScalaAnalyzer {
            file,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
            consts,
            shadowed: HashSet::new(),
            mutated: HashSet::new(),
            java_like,
            map_like: HashSet::new(),
            match_snapshot: None,
        };
        for func in &funcs {
            audit.functions_lowered += 1;
            engine.analyze_function(func);
        }
        audit.obligations_total += engine.obligations_total;
        audit.obligations_proved_safe += engine.obligations_proved_safe;
        audit.findings.extend(engine.findings);
    }

    Ok(audit)
}

fn summarize_function(func: &ScalaFunction) -> ScalaCalleeSummary {
    let mut s = ScalaCalleeSummary::default();
    if let Some((_ln, last)) = func.body_lines.last() {
        let t = last.trim().strip_prefix("return ").unwrap_or(last.trim()).trim();
        if t == "None" || t == "null" {
            s.can_return_none = true;
        }
        if t == "0" {
            s.can_return_zero = true;
        }
    }
    s
}

fn strip_scala_comments(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut in_block = false;
    for (idx, raw) in src.lines().enumerate() {
        let mut s = raw.to_string();
        if in_block {
            if let Some(end) = s.find("*/") {
                s = s[end + 2..].to_string();
                in_block = false;
            } else {
                out.push((idx + 1, String::new()));
                continue;
            }
        }

        while let Some(start) = s.find("/*") {
            if let Some(end) = s[start + 2..].find("*/") {
                let mut next = s[..start].to_string();
                next.push(' ');
                next.push_str(&s[start + 2 + end + 2..]);
                s = next;
            } else {
                s.truncate(start);
                in_block = true;
                break;
            }
        }
        if let Some(sl) = find_line_comment(&s) {
            s.truncate(sl);
        }
        out.push((idx + 1, s));
    }
    out
}

fn find_line_comment(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_str = false;
    let mut esc = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn extract_functions(src: &str) -> Vec<ScalaFunction> {
    let lines = strip_scala_comments(src);
    let mut funcs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (ln, ref text) = lines[i];
        let trimmed = text.trim();
        if let Some(sig_rest) = trimmed.strip_prefix("def ") {
            if let Some((name, params)) = parse_scala_sig(sig_rest) {
                if let Some((_lhs, rhs_after_eq)) = trimmed.split_once('=') {
                    let rhs_t = rhs_after_eq.trim();
                    // Single-line `def foo(...): Int = if (...) ...`
                    if !rhs_t.starts_with('{') && !rhs_t.is_empty() {
                        funcs.push(ScalaFunction {
                            name,
                            params,
                            body_lines: vec![(ln, rhs_t.to_string())],
                        });
                        i += 1;
                        continue;
                    }
                }
                let mut brace_depth = count_braces(trimmed);
                let mut body = Vec::new();
                if brace_depth == 0 {
                    let mut j = i + 1;
                    while j < lines.len() {
                        brace_depth += count_braces(&lines[j].1);
                        if brace_depth > 0 {
                            i = j;
                            break;
                        }
                        j += 1;
                    }
                }
                let mut k = i + 1;
                while k < lines.len() && brace_depth > 0 {
                    let (bln, ref btxt) = lines[k];
                    brace_depth += count_braces(btxt);
                    if brace_depth > 0 {
                        body.push((bln, btxt.clone()));
                    } else if let Some(pos) = btxt.rfind('}') {
                        let pre = btxt[..pos].trim();
                        if !pre.is_empty() {
                            body.push((bln, pre.to_string()));
                        }
                    }
                    k += 1;
                }
                funcs.push(ScalaFunction {
                    name,
                    params,
                    body_lines: body,
                });
                i = k;
                continue;
            }
        }

        i += 1;
    }
    funcs
}

fn parse_scala_sig(sig: &str) -> Option<(String, Vec<(String, String)>)> {
    let lp = sig.find('(')?;
    let name = sig[..lp].trim().to_string();
    let rp = sig[lp + 1..].find(')')? + lp + 1;
    let params_str = &sig[lp + 1..rp];
    let mut params = Vec::new();
    for raw_p in params_str.split(',') {
        let p = raw_p.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((pname, ty)) = p.split_once(':') {
            let clean_name = pname.trim();
            if !clean_name.is_empty() {
                params.push((clean_name.to_string(), ty.trim().to_string()));
            }
        }
    }
    Some((name, params))
}

fn count_braces(s: &str) -> isize {
    let mut d = 0isize;
    let mut in_str = false;
    let mut esc = false;
    for b in s.bytes() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => d += 1,
            b'}' => d -= 1,
            _ => {}
        }
    }
    d
}

struct ScalaAnalyzer<'a> {
    file: String,
    obligations_total: usize,
    obligations_proved_safe: usize,
    findings: Vec<Finding>,
    summaries: &'a ScalaSummaries,
    /// File-wide `val NAME = <constant expression>` values declared at object level.
    consts: HashMap<String, i64>,
    /// Names a `val`/`var` in the current function shadows, so a file constant of the
    /// same name must not be used there.
    shadowed: HashSet<String>,
    /// Names assigned somewhere in the current function. A `var` that is written again —
    /// possibly by an earlier iteration of the enclosing loop — keeps no exact value at a
    /// divisor, so a "divides by the constant 0" claim must not be made for it.
    mutated: HashSet<String>,
    /// Names declared with a thread-local / atomic / concurrent type: `.get` on them is
    /// not `Option.get`.
    java_like: HashSet<String>,
    /// Local names whose declared type is a `Map`/`HashMap`: a bare `.get` on them is not
    /// `Option.get` either. Only declarations stating the type are recorded.
    map_like: HashSet<String>,
    /// State at the `match` whose alternatives are being walked, so a fact one `case`
    /// establishes cannot reach the next one.
    match_snapshot: Option<ScalaEnv>,
}

impl<'a> ScalaAnalyzer<'a> {
    fn emit(&mut self, line: usize, class: &str, verdict: &str, message: String) {
        self.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: verdict.to_string(),
            message,
        });
    }

    fn analyze_function(&mut self, func: &ScalaFunction) {
        self.shadowed = local_binding_names(&func.body_lines);
        self.mutated = assigned_names(&func.body_lines);
        self.map_like.clear();
        self.match_snapshot = None;
        // A receiver that is written through (`.set`, `.update`, …) cannot be an immutable
        // `Option`, so its `.get` is a value accessor rather than `Option.get`.
        for (_, raw) in &func.body_lines {
            for op in [
                ".set(",
                ".update(",
                ".getAndSet(",
                ".incrementAndGet(",
                ".compareAndSet(",
                ".setIfAbsent(",
            ] {
                if let Some(pos) = raw.find(op) {
                    let chain = trailing_chain(&raw[..pos]);
                    if !chain.is_empty() {
                        self.java_like.insert(chain.to_string());
                    }
                }
            }
        }
        let mut base_env = ScalaEnv::default();
        for (pname, pty) in &func.params {
            let pty = pty.trim();
            if is_map_type(pty) {
                self.map_like.insert(pname.clone());
            }
            if pty.starts_with("Option[") {
                base_env.opts.insert(pname.clone(), OptState::MaybeEmpty);
            } else if pty.starts_with("List[")
                || pty.starts_with("Seq[")
                || pty.starts_with("Vector[")
                || pty.starts_with("IndexedSeq[")
                || pty.starts_with("ArrayBuffer[")
            {
                base_env.lists.insert(pname.clone(), OptState::MaybeEmpty);
            } else {
                base_env.opts.insert(pname.clone(), OptState::NonEmpty);
            }
            base_env.intervals.insert(pname.clone(), Interval::top());
        }
        // Object-level thread-locals / atomics are not Options.
        for n in self.java_like.clone() {
            if !base_env.opts.contains_key(&n) {
                base_env.opts.insert(n, OptState::NonEmpty);
            }
        }
        self.analyze_block(&func.body_lines, base_env);
    }

    fn analyze_block(&mut self, lines: &[(usize, String)], mut env: ScalaEnv) -> ScalaEnv {
        let mut i = 0;
        // Parentheses still open from the previous line: the statement continues.
        let mut pending_parens = 0i32;
        while i < lines.len() {
            let (ln, ref raw) = lines[i];
            let t = raw.trim();
            if t.is_empty() {
                i += 1;
                continue;
            }

            // `for (i <- 0 until arr.length)`
            if t.starts_with("for ") || t.starts_with("for(") {
                let mut loop_env = env.clone();
                apply_scala_for_loop(t, &mut loop_env);
                if t.contains('{') {
                    let (body, next_i) = collect_brace_block(lines, i);
                    self.analyze_block(&body, loop_env);
                    i = next_i;
                } else {
                    i += 1;
                }
                continue;
            }

            // `if (a.nonEmpty &&` opens a condition that continues on the next lines.
            if (t.starts_with("if ") || t.starts_with("if(")) && count_parens(t) > 0 {
                i = self.analyze_multiline_if(lines, i, &env);
                continue;
            }

            // Single-line `if (cond) thenExpr else elseExpr`
            if t.starts_with("if ") || t.starts_with("if(") {
                if !t.contains('{') {
                    if let Some((cond_part, rest)) = extract_if_paren(t) {
                        let mut then_env = env.clone();
                        let mut else_env = env.clone();
                        then_env = self.check_condition(cond_part, &env, ln);
                        apply_scala_cond(cond_part, &mut then_env, &mut else_env);
                        if let Some((then_expr, else_expr)) = rest.split_once(" else ") {
                            self.check_stmt(then_expr.trim(), &then_env, ln);
                            self.check_stmt(else_expr.trim(), &else_env, ln);
                        } else if statement_exits(rest.trim()) {
                            // `if (xs.isEmpty) return` is a guard clause: the statements
                            // after it run only when the condition was false.
                            env = else_env;
                        } else {
                            self.check_stmt(rest.trim(), &then_env, ln);
                        }
                    }
                    i += 1;
                    continue;
                }

                let (then_body, after_then) = collect_brace_block(lines, i);
                let mut then_env = env.clone();
                let mut else_env = env.clone();
                if let Some((cond_part, _)) = extract_if_paren(t) {
                    then_env = self.check_condition(cond_part, &env, ln);
                    apply_scala_cond(cond_part, &mut then_env, &mut else_env);
                }
                self.analyze_block(&then_body, then_env.clone());

                // `if (cond) { throw ... }` with no `else` is a guard clause: the
                // statements after it run only when `cond` was false, so the negation
                // of the condition holds there. Without this, a `lines.isEmpty` /
                // `x == null` pre-check followed by `lines.head` looked unguarded.
                let then_terminates = scala_block_terminates(&then_body);
                let closing_line = if after_then > 0 && after_then <= lines.len() {
                    lines[after_then - 1].1.trim()
                } else {
                    ""
                };
                let has_else = (closing_line.contains("else") && closing_line.contains('{'))
                    || (after_then < lines.len() && lines[after_then].1.trim().starts_with("else"));
                if closing_line.contains("else") && closing_line.contains('{') {
                    let (else_body, after_else) = collect_brace_block(lines, after_then - 1);
                    self.analyze_block(&else_body, else_env.clone());
                    i = after_else;
                } else if after_then < lines.len() && lines[after_then].1.trim().starts_with("else") {
                    let (else_body, after_else) = collect_brace_block(lines, after_then);
                    self.analyze_block(&else_body, else_env.clone());
                    i = after_else;
                } else {
                    i = after_then;
                }
                if then_terminates && !has_else {
                    env = else_env;
                } else {
                    // Neither arm may be assumed: join what the branches did so a `var`
                    // assigned inside one of them loses its exact value.
                    let mut merged = env.clone();
                    merged.join_from(&then_env);
                    if has_else {
                        merged.join_from(&else_env);
                    }
                    env = merged;
                }
                continue;
            }

            // `val x = if (cond) { ... }` and `} else if (cond) { ... }`: the condition
            // still splits the arms, so analyse from the `if` on with the same machinery.
            if let Some(pos) = find_stmt_if(t) {
                // Neither arm's value is known here.
                self.update_state(t, &mut env);
                let mut synth: Vec<(usize, String)> = Vec::with_capacity(lines.len() - i);
                synth.push((ln, t[pos..].to_string()));
                synth.extend(lines[i + 1..].iter().cloned());
                return self.analyze_block(&synth, env);
            }

            // `p.children.length > 1 && { ... }`: the block runs only when the left
            // conjunct held, so its facts hold inside.
            if t.ends_with('{') {
                if let Some(bpos) = t.rfind('{') {
                    if let Some(cond) = t[..bpos].trim_end().strip_suffix("&&") {
                        let cond = cond.trim_end();
                        if !cond.is_empty() {
                            let mut guarded = env.clone();
                            let mut negated = env.clone();
                            apply_scala_cond(cond, &mut guarded, &mut negated);
                            let (body, next_i) = collect_brace_block(lines, i);
                            self.analyze_block(&body, guarded);
                            i = next_i;
                            continue;
                        }
                    }
                }
            }

            // `require(...)` / `assert(...)` throw when false, so everything after them
            // executes with the condition true (no branch, so no state split).
            if let Some(cond) = require_condition(t) {
                let mut positive = env.clone();
                let mut negative = env.clone();
                apply_scala_cond(cond, &mut positive, &mut negative);
                for k in chain_keys_in_cond(cond) {
                    positive.fragile.insert(k);
                }
                env = positive;
                self.check_stmt(t, &env, ln);
                self.update_state(t, &mut env);
                i += 1;
                continue;
            }

            // The branches of a `match` are alternatives, not consecutive statements: a
            // fact one case establishes must not reach the next case. Joining with the
            // state at the `match` keeps only facts that hold on both paths, which drops
            // the leaked ones without ever adding a fact.
            if t.contains("match {") {
                self.match_snapshot = Some(env.clone());
            } else if t.starts_with("case ")
                && !t.starts_with("case class ")
                && !t.starts_with("case object ")
            {
                if let Some(snap) = self.match_snapshot.clone() {
                    env.join_from(&snap);
                }
            }

            // `case xs @ h :: t =>`: the matched list is non-empty.
            if let Some(bound) = case_nonempty_binding(t) {
                env.lists.insert(bound, OptState::NonEmpty);
            }

            // A `.get` that ends the statement and whose `(` opens on the next line is a
            // method call (`m.get(\n  key)`), not a bare `Option.get`.
            let joined;
            let stmt_text: &str = if t.trim_end().ends_with(".get") {
                let mut j = i + 1;
                while j < lines.len() && lines[j].1.trim().is_empty() {
                    j += 1;
                }
                if j < lines.len() && lines[j].1.trim_start().starts_with('(') {
                    joined = format!("{} {}", t, lines[j].1.trim());
                    joined.as_str()
                } else {
                    t
                }
            } else {
                t
            };
            self.check_stmt(stmt_text, &env, ln);
            // A block opened here (`try {`, `} catch {`, `} finally {`, a closure body, a
            // `match`, `synchronized {`) is not a straight-line part of this path: its
            // lines may not run at all, may run many times, and a `return` inside it ends
            // the whole method. Analyse it on a copy and join back, so nothing it
            // establishes escapes into the statements that follow.
            // `xs.map { x =>` opens its block on this line. A bare lambda parameter line
            // (`x =>`) inside an already collected block must not count: it has no `{`, so
            // collecting from it would swallow every following line.
            let opens_block = t.ends_with('{') || (t.ends_with("=>") && t.contains('{'));
            if opens_block && !t.starts_with("case ") {
                let (body, next_i) = collect_brace_block(lines, i);
                let inner = self.analyze_block(&body, env.clone());
                env.join_from(&inner);
                self.update_state(t, &mut env);
                pending_parens = 0;
                i = next_i;
                continue;
            }
            self.update_state(t, &mut env);
            // A finished statement may have called something that changes an accessor
            // chain; a statement still open on the next line has not called yet.
            pending_parens = (pending_parens + count_parens(t)).max(0);
            if pending_parens == 0 {
                env.clear_fragile();
            }
            i += 1;
        }
        env
    }

    /// Checks the conjuncts of an `if` condition in source order: each one is evaluated
    /// only when the ones before it held, so it is checked with their facts and then adds
    /// its own. Returns the environment that holds when the whole condition held.
    fn check_condition(&mut self, cond: &str, env: &ScalaEnv, line: usize) -> ScalaEnv {
        let mut cenv = env.clone();
        for part in split_and_conjuncts(cond) {
            self.check_stmt(part, &cenv, line);
            let mut pos = cenv.clone();
            let mut neg = cenv.clone();
            apply_scala_cond(part, &mut pos, &mut neg);
            cenv = pos;
        }
        cenv
    }

    /// `if (hasMaxPartitioner.nonEmpty && (isEligible(hasMaxPartitioner.get, rdds) ||`
    /// continues on the next line with `default <= hasMaxPartitioner.get.getNumPartitions)) {`.
    /// Every continuation line runs only when the conjuncts before it held, so check it
    /// with the facts accumulated so far and then fold in its own conjuncts. Returns the
    /// index just past the whole `if` statement.
    fn analyze_multiline_if(
        &mut self,
        lines: &[(usize, String)],
        start: usize,
        env: &ScalaEnv,
    ) -> usize {
        let (ln0, ref raw0) = lines[start];
        let head = raw0.trim();
        let mut cenv = env.clone();
        let mut depth = count_parens(head);
        if let Some(p) = head.find('(') {
            cenv = self.check_condition(head[p + 1..].trim(), &cenv, ln0);
        }
        let mut j = start;
        while depth > 0 && j + 1 < lines.len() {
            j += 1;
            let (ln, ref txt) = lines[j];
            let (cond_piece, tail, left) = split_cond_continuation(txt.trim(), depth);
            depth = left;
            cenv = self.check_condition(cond_piece, &cenv, ln);
            if depth <= 0 {
                let tail = tail.trim_start_matches(')').trim();
                if tail.contains('{') {
                    let (body, after) = collect_brace_block(lines, j);
                    self.analyze_block(&body, cenv.clone());
                    let closing = lines[after - 1].1.trim();
                    if closing.contains("else") && closing.contains('{') {
                        let (else_body, after_else) = collect_brace_block(lines, after - 1);
                        self.analyze_block(&else_body, env.clone());
                        return after_else;
                    }
                    if after < lines.len() && lines[after].1.trim().starts_with("else") {
                        let (else_body, after_else) = collect_brace_block(lines, after);
                        self.analyze_block(&else_body, env.clone());
                        return after_else;
                    }
                    return after;
                }
                return j + 1;
            }
        }
        j + 1
    }

    fn check_stmt(&mut self, t: &str, env: &ScalaEnv, line: usize) {
        self.check_option_get(t, env, line);
        self.check_list_head(t, env, line);
        self.check_div_by_zero(t, env, line);
        self.check_oob(t, env, line);
    }

    fn check_option_get(&mut self, t: &str, env: &ScalaEnv, line: usize) {
        let mut idx = 0;
        while let Some(pos) = t[idx..].find(".get") {
            let abs = idx + pos;
            let after = &t[abs + 4..];
            // Ignore `.getOrElse(...)`, `.getPath(...)`, `.get(key)` (Map/Java getter), etc.
            if after.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '(') {
                idx = abs + 4;
                continue;
            }
            let var = extract_trailing_ident(&t[..abs]);
            // The receiver is the whole dotted chain (`task.taskMetrics.get`), so a guard
            // written on `task.taskMetrics` matches it, while `a.value` never stands in
            // for `b.value`. A `.get` on a thread-local, atomic or map is not Option.get.
            // `m.get(key)` / `attrs.get(name)` is a Map lookup that returns an `Option`, not
            // an `Option.get` on the receiver: `Option.get` takes no arguments.
            if t[abs + 4..].trim_start().starts_with('(') {
                idx = abs + 4;
                continue;
            }
            let recv = trailing_chain(&t[..abs]);
            let is_java_or_companion = recv.is_empty()
                || recv == "_"
                || recv.chars().next().is_some_and(|c| c.is_ascii_uppercase());
            if !is_java_or_companion
                && !self.java_like.contains(recv)
                && !self.map_like.contains(recv)
            {
                self.obligations_total += 1;
                let st = env.opts.get(recv).copied().unwrap_or(OptState::Unknown);
                match st {
                    OptState::NonEmpty => self.obligations_proved_safe += 1,
                    OptState::DefinitelyEmpty => self.emit(
                        line,
                        "scala-null-deref",
                        "proved-defect",
                        format!("`{var}.get` called on empty Option (`None`)"),
                    ),
                    OptState::MaybeEmpty | OptState::Unknown => self.emit(
                        line,
                        "scala-null-deref",
                        "possible-defect",
                        format!("Unguarded `{var}.get` on Option without `isDefined`/`getOrElse`"),
                    ),
                }
            }
            idx = abs + 4;
        }
    }

    fn check_list_head(&mut self, t: &str, env: &ScalaEnv, line: usize) {
        let mut idx = 0;
        while let Some(pos) = t[idx..].find(".head") {
            let abs = idx + pos;
            let after = &t[abs + 5..];
            // `.header`, `.headers`, `.headOption` are different members.
            if after
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                idx = abs + 5;
                continue;
            }
            let var = extract_trailing_ident(&t[..abs]);
            let recv = trailing_chain(&t[..abs]);
            // A capitalised receiver is not a reason to drop the check: a companion or
            // thread-local member holds a real `Seq` as often as a local does
            // (`AnalysisContext.get.catalogAndNamespace.head`). Only a missing receiver and
            // a `.head(...)` method call carry no list obligation.
            let no_receiver = recv.is_empty() || recv == "_";
            if !no_receiver && !after.starts_with('(') {
                self.obligations_total += 1;
                let st = env.lists.get(recv).copied().unwrap_or(OptState::Unknown);
                match st {
                    OptState::NonEmpty => self.obligations_proved_safe += 1,
                    OptState::DefinitelyEmpty => self.emit(
                        line,
                        "scala-empty-head",
                        "proved-defect",
                        format!("`{var}.head` called on empty collection"),
                    ),
                    OptState::MaybeEmpty | OptState::Unknown => self.emit(
                        line,
                        "scala-empty-head",
                        "possible-defect",
                        format!("Unguarded `{var}.head` without `nonEmpty` check"),
                    ),
                }
            }
            idx = abs + 5;
        }
    }

    fn check_div_by_zero(&mut self, t: &str, env: &ScalaEnv, line: usize) {
        // `" / "`, `s"${n}%"` and friends: operators inside a literal are text, not code.
        let code = strip_string_literals(t);
        let is_path_expr = code.contains("os.")
            || code.contains("RelPath")
            || code.contains("SubPath")
            || code.contains("Path")
            || code.contains("pwd")
            || code.contains("root")
            || code.contains("up /")
            || code.contains("this /")
            || code.contains(".relativeTo")
            || self.file.contains("\\os-lib\\")
            || self.file.contains("/os-lib/");
        for op in [" / ", " % "] {
            if op == " / " && is_path_expr {
                continue;
            }
            if let Some((_lhs, rhs)) = code.split_once(op) {
                let rhs_lead = rhs.trim_start();
                let mut rhs_tok = extract_leading_expr(rhs_lead);
                // `n / (math.abs(x) - 1)`: the divisor opens with a parenthesis, which the
                // identifier scan stops at. Take the whole parenthesised group instead of
                // dropping the division from the audit.
                if rhs_tok.is_empty() && rhs_lead.starts_with('(') {
                    if let Some(close) = matching_paren(&rhs_lead[1..]) {
                        rhs_tok = strip_wrapping_parens(&rhs_lead[..close + 2]);
                    }
                }
                if rhs_tok.is_empty() {
                    continue;
                }
                self.obligations_total += 1;
                if nonzero_compound_divisor(rhs) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                if env.non_zero_vars.contains(rhs_tok) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                // A numeric literal that is not zero: `1000.0`, `2.0f`, `1e6`, `1000L`.
                if is_nonzero_numeric_literal(rhs_tok) {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                // `xs.length` / `xs.size` is non-zero exactly when the collection is not
                // empty, which the guard tracking already knows about.
                let size_base = [
                    ".length()",
                    ".size()",
                    ".length",
                    ".size",
                ]
                .iter()
                .find_map(|suf| rhs_tok.strip_suffix(suf))
                .map(|b| b.trim())
                .or_else(|| rhs_tok.strip_suffix(".length").map(|b| b.trim()));
                if let Some(base) = size_base {
                    if !base.is_empty() && env.lists.get(base) == Some(&OptState::NonEmpty) {
                        self.obligations_proved_safe += 1;
                        continue;
                    }
                }
                // `CONST.toDouble` / `x.toLong` keep the operand's value.
                let base_tok = strip_numeric_conversions(rhs_tok);
                if (base_tok != rhs_tok && env.non_zero_vars.contains(base_tok))
                    || self.const_value(base_tok).map_or(false, |v| v != 0)
                {
                    self.obligations_proved_safe += 1;
                    continue;
                }
                let iv = if self.mutated.contains(base_tok.rsplit('.').next().unwrap_or(base_tok)) {
                    Interval::top()
                } else {
                    self.eval_interval(rhs_tok, env)
                };
                if iv.min == 0 && iv.max == 0 {
                    self.emit(
                        line,
                        "scala-div-by-zero",
                        "proved-defect",
                        format!("Division/modulo by zero: `{rhs_tok}` is 0"),
                    );
                } else if !iv.contains(0) {
                    self.obligations_proved_safe += 1;
                } else {
                    let assumptions = vec![
                        VirExpr::Binary(
                            VirBinaryOp::Ge,
                            Box::new(VirExpr::Var(rhs_tok.to_string())),
                            Box::new(VirExpr::ConstInt(iv.min as i128, 32)),
                        ),
                        VirExpr::Binary(
                            VirBinaryOp::Le,
                            Box::new(VirExpr::Var(rhs_tok.to_string())),
                            Box::new(VirExpr::ConstInt(iv.max as i128, 32)),
                        ),
                    ];
                    let viol = VirExpr::Binary(
                        VirBinaryOp::Eq,
                        Box::new(VirExpr::Var(rhs_tok.to_string())),
                        Box::new(VirExpr::ConstInt(0, 32)),
                    );
                    match discharge_vir_obligation_bv(
                        &assumptions,
                        &viol,
                        &[rhs_tok.to_string()],
                        32,
                        true,
                        500,
                    ) {
                        SolverVerdict::Pass => self.obligations_proved_safe += 1,
                        _ => self.emit(
                            line,
                            "scala-div-by-zero",
                            "possible-defect",
                            format!("Potential division/modulo by zero: `{rhs_tok}` may be 0"),
                        ),
                    }
                }
            }
        }
    }

    fn check_oob(&mut self, t: &str, env: &ScalaEnv, line: usize) {
        // Check `arr(idx)` for known arrays or loop-bounded arrays
        for (arr, &len) in &env.array_lens {
            let pat = format!("{arr}(");
            if let Some(pos) = t.find(&pat) {
                // Skip `Array(...)` constructor
                if pos > 0 && t[..pos].ends_with("= ") {
                    continue;
                }
                let after = &t[pos + pat.len()..];
                if let Some(rp) = after.find(')') {
                    let idx_expr = after[..rp].trim();
                    self.obligations_total += 1;
                    let idx_iv = self.eval_interval(idx_expr, env);
                    if idx_iv.min >= 0 && idx_iv.max < len {
                        self.obligations_proved_safe += 1;
                    } else if idx_iv.min >= len || idx_iv.max < 0 {
                        self.emit(
                            line,
                            "scala-oob",
                            "proved-defect",
                            format!("Index `{idx_expr}` out of bounds for `{arr}` (length {len})"),
                        );
                    } else {
                        let assumptions = vec![
                            VirExpr::Binary(
                                VirBinaryOp::Ge,
                                Box::new(VirExpr::Var("idx".to_string())),
                                Box::new(VirExpr::ConstInt(idx_iv.min as i128, 32)),
                            ),
                            VirExpr::Binary(
                                VirBinaryOp::Le,
                                Box::new(VirExpr::Var("idx".to_string())),
                                Box::new(VirExpr::ConstInt(idx_iv.max as i128, 32)),
                            ),
                        ];
                        let viol = VirExpr::Binary(
                            VirBinaryOp::Or,
                            Box::new(VirExpr::Binary(
                                VirBinaryOp::Lt,
                                Box::new(VirExpr::Var("idx".to_string())),
                                Box::new(VirExpr::ConstInt(0, 32)),
                            )),
                            Box::new(VirExpr::Binary(
                                VirBinaryOp::Ge,
                                Box::new(VirExpr::Var("idx".to_string())),
                                Box::new(VirExpr::ConstInt(len as i128, 32)),
                            )),
                        );
                        match discharge_vir_obligation_bv(
                            &assumptions,
                            &viol,
                            &["idx".to_string()],
                            32,
                            true,
                            500,
                        ) {
                            SolverVerdict::Pass => self.obligations_proved_safe += 1,
                            _ => self.emit(
                                line,
                                "scala-oob",
                                "possible-defect",
                                format!("Index `{idx_expr}` may be out of bounds for `{arr}` (length {len})"),
                            ),
                        }
                    }
                }
            }
        }
        // Loop-bounded array parameter `arr(i)` where `i` is in `0 until arr.length`
        for (idx_var, arr_name) in &env.loop_bounds {
            if env.array_lens.contains_key(arr_name) {
                continue;
            }
            let pat = format!("{arr_name}({idx_var})");
            if t.contains(&pat) {
                self.obligations_total += 1;
                let iv = self.eval_interval(idx_var, env);
                if iv.min >= 0 {
                    self.obligations_proved_safe += 1;
                } else {
                    self.emit(
                        line,
                        "scala-oob",
                        "possible-defect",
                        format!("Unverified index `{idx_var}` into `{arr_name}`"),
                    );
                }
            }
        }
    }

    fn update_state(&mut self, stmt: &str, env: &mut ScalaEnv) {
        let s = stmt.trim_end_matches(';').trim();
        // `x += e` (typically inside a loop body) invalidates every fact about `x`.
        if let Some(name) = compound_assign_target(s) {
            env.intervals.insert(name.to_string(), Interval::top());
            env.non_zero_vars.remove(name);
            env.opts.remove(name);
            env.lists.remove(name);
            env.array_lens.remove(name);
            return;
        }
        let decl = s
            .strip_prefix("lazy val ")
            .or_else(|| s.strip_prefix("val "))
            .or_else(|| s.strip_prefix("var "))
            .unwrap_or(s);
        if let Some((lhs_raw, rhs_raw)) = decl.split_once('=') {
            if lhs_raw.ends_with('!') || lhs_raw.ends_with('=') || lhs_raw.ends_with('<') || lhs_raw.ends_with('>') || rhs_raw.starts_with('=') {
                return;
            }
            let var_name = lhs_raw.split(':').next().unwrap_or("").trim().to_string();
            if var_name.is_empty() {
                return;
            }
            let declared_ty = lhs_raw.split_once(':').map(|(_, ty)| ty).unwrap_or("");
            if is_map_type(declared_ty) || is_map_type(rhs_raw) {
                self.map_like.insert(var_name.clone());
            }
            // Re-assigning a name replaces whatever the previous value was; a fact kept
            // from before the assignment would be about a different value.
            env.opts.remove(&var_name);
            env.lists.remove(&var_name);
            env.non_zero_vars.remove(&var_name);
            let rhs = rhs_raw.trim();
            if rhs == "None" || rhs == "null" {
                env.opts.insert(var_name, OptState::DefinitelyEmpty);
                return;
            }
            if rhs.starts_with("Some(") {
                env.opts.insert(var_name, OptState::NonEmpty);
                return;
            }
            if rhs == "List.empty" || rhs == "Nil" || rhs == "List()" {
                env.lists.insert(var_name, OptState::DefinitelyEmpty);
                return;
            }
            // Non-empty collection constructors and concatenations.
            let mut seq_ctor = None;
            for ctor in [
                "List(",
                "Seq(",
                "Vector(",
                "IndexedSeq(",
                "ArrayBuffer(",
                "Buffer(",
                "Array(",
            ] {
                if let Some(inner) = rhs.strip_prefix(ctor).and_then(|r| r.strip_suffix(')')) {
                    seq_ctor = Some((ctor, inner));
                    break;
                }
            }
            if let Some((ctor, inner)) = seq_ctor {
                let n = count_top_level_args(inner);
                if ctor == "Array(" {
                    env.array_lens.insert(var_name.clone(), n as i64);
                }
                env.lists.insert(
                    var_name,
                    if n > 0 { OptState::NonEmpty } else { OptState::DefinitelyEmpty },
                );
                return;
            }
            // `xs ::: ys` / `xs ++ ys`: non-empty when either side is.
            if let Some((l, r)) = rhs.split_once(":::").or_else(|| rhs.split_once("++")) {
                let ls = env.lists.get(l.trim()).copied().unwrap_or(OptState::Unknown);
                let rs = env.lists.get(r.trim()).copied().unwrap_or(OptState::Unknown);
                let st = if ls == OptState::NonEmpty || rs == OptState::NonEmpty {
                    OptState::NonEmpty
                } else if ls == OptState::DefinitelyEmpty && rs == OptState::DefinitelyEmpty {
                    OptState::DefinitelyEmpty
                } else {
                    OptState::MaybeEmpty
                };
                env.lists.insert(var_name, st);
                return;
            }
            if let Some(lp) = rhs.find('(') {
                let callee = rhs[..lp].trim();
                if let Some(sum) = self.summaries.get(callee) {
                    if sum.can_return_none {
                        env.opts.insert(var_name.clone(), OptState::MaybeEmpty);
                    }
                    if sum.can_return_zero {
                        env.intervals.insert(var_name, Interval::exact(0));
                    } else {
                        env.intervals.insert(var_name, Interval::top());
                    }
                    return;
                }
            }
            let iv = self.eval_interval(rhs, env);
            env.intervals.insert(var_name, iv);
        }
    }

    fn eval_interval(&self, expr: &str, env: &ScalaEnv) -> Interval {
        let e = expr.trim();
        // `CONST.toDouble` / `n.toLong` keep the operand's value.
        let base = strip_numeric_conversions(e);
        if base != e {
            return self.eval_interval(base, env);
        }
        if let Some(v) = parse_num_literal(e) {
            if v.is_finite() && v.fract() == 0.0 && (IV_MIN as f64..=IV_MAX as f64).contains(&v) {
                return Interval::exact(v as i64);
            }
            return Interval::top();
        }
        if let Some(&iv) = env.intervals.get(e) {
            return iv;
        }
        if let Some(v) = self.const_value(e) {
            return Interval::exact(v.clamp(IV_MIN, IV_MAX));
        }
        if let Some((l, r)) = e.split_once(" + ") {
            return self.eval_interval(l, env).add(self.eval_interval(r, env));
        }
        if let Some((l, r)) = e.split_once(" - ") {
            return self.eval_interval(l, env).sub(self.eval_interval(r, env));
        }
        if let Some((l, r)) = e.split_once(" * ") {
            return self.eval_interval(l, env).mul(self.eval_interval(r, env));
        }
        Interval::top()
    }

    /// A file-level `val` constant, unless the current function shadows it.
    fn const_value(&self, name: &str) -> Option<i64> {
        if self.shadowed.contains(name) {
            return None;
        }
        self.consts.get(name).copied()
    }
}

fn apply_scala_for_loop(header: &str, env: &mut ScalaEnv) {
    // `for (i <- 0 until arr.length)`
    let Some((cond_inner, _)) = extract_if_paren(header) else {
        return;
    };
    let Some((var_p, range_p)) = cond_inner.split_once("<-") else {
        return;
    };
    let var = var_p.trim().to_string();
    let range = range_p.trim();
    if let Some((lo_s, hi_s)) = range.split_once(" until ") {
        let lo = lo_s.trim().parse::<i64>().unwrap_or(0);
        let hi_t = hi_s.trim();
        if let Some(arr) = hi_t.strip_suffix(".length") {
            let arr_name = arr.trim().to_string();
            env.loop_bounds.insert(var.clone(), arr_name.clone());
            let max = env.array_lens.get(&arr_name).map(|l| l - 1).unwrap_or(IV_MAX);
            env.intervals.insert(var, Interval { min: lo, max });
        } else if let Ok(hi) = hi_t.parse::<i64>() {
            env.intervals.insert(var, Interval { min: lo, max: hi - 1 });
        } else {
            env.intervals.insert(var, Interval { min: lo, max: IV_MAX });
        }
    }
}

/// True when a block cannot fall through: its last statement throws or returns.
/// Used to turn `if (c) { throw }` into the `!c` facts that hold afterwards.
///
/// Statements are tracked by parenthesis depth so a multi-line call keeps counting as
/// the statement it started (`throw new Exception(\n  msg\n)`), and a nested block
/// leaves the head of its last inner statement, which is not a top-level exit.
fn scala_block_terminates(body: &[(usize, String)]) -> bool {
    let mut depth = 0i32;
    let mut last_head = String::new();
    for (_, line) in body {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if depth == 0 {
            last_head = t
                .split(|c: char| c.is_whitespace() || c == '(' || c == '{')
                .next()
                .unwrap_or("")
                .to_string();
        }
        depth += count_parens(t);
        depth = depth.max(0);
    }
    matches!(
        last_head.as_str(),
        "throw" | "return" | "continue" | "sys.error" | "exit" | "???"
    )
}

fn count_parens(s: &str) -> i32 {
    let mut d = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for b in s.bytes() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'(' => d += 1,
            b')' => d -= 1,
            _ => {}
        }
    }
    d
}

fn apply_scala_cond(cond: &str, then_env: &mut ScalaEnv, else_env: &mut ScalaEnv) {
    let cond = cond.trim();
    // `!p` is the guard `p` with the two sides exchanged. Only a whole condition can be
    // flipped: inside `!p && q` the `!` belongs to the first conjunct alone.
    if !cond.contains("&&") {
        if let Some(inner) = cond.strip_prefix('!') {
            let mut flipped_then = else_env.clone();
            let mut flipped_else = then_env.clone();
            apply_scala_cond(inner.trim(), &mut flipped_then, &mut flipped_else);
            *then_env = flipped_else;
            *else_env = flipped_then;
            return;
        }
    }
    // `assert(x.isDefined, s"…")` keeps only the condition. The negation of a conjunction
    // is a disjunction, so `p && q` being false says nothing about `p` or `q` alone: the
    // `else` facts stay in `else_facts` and are committed only for a single condition.
    let parts: Vec<&str> = cond
        .split("&&")
        .map(|part| strip_message_arg(part.trim()))
        .collect();
    let mut else_facts = else_env.clone();
    for p in &parts {
        if let Some(var) = p
            .strip_suffix(".isEmpty")
            .map(str::trim)
            .filter(|v| is_chain_like(v))
        {
            then_env.opts.insert(var.to_string(), OptState::DefinitelyEmpty);
            then_env.lists.insert(var.to_string(), OptState::DefinitelyEmpty);
            else_facts.opts.insert(var.to_string(), OptState::NonEmpty);
            else_facts.lists.insert(var.to_string(), OptState::NonEmpty);
        } else if let Some(var) = p
            .strip_suffix(".isDefined")
            .map(str::trim)
            .filter(|v| is_chain_like(v))
        {
            then_env.opts.insert(var.to_string(), OptState::NonEmpty);
            else_facts
                .opts
                .insert(var.to_string(), OptState::DefinitelyEmpty);
        } else if let Some((var, op, n)) = parse_list_size_comparison(p) {
            apply_list_size_guard(&var, op, n, then_env, &mut else_facts);
        } else if let Some(var) = p
            .strip_suffix(".nonEmpty")
            .map(str::trim)
            .filter(|v| is_chain_like(v))
        {
            then_env.opts.insert(var.to_string(), OptState::NonEmpty);
            then_env.lists.insert(var.to_string(), OptState::NonEmpty);
            else_facts
                .opts
                .insert(var.to_string(), OptState::DefinitelyEmpty);
            else_facts
                .lists
                .insert(var.to_string(), OptState::DefinitelyEmpty);
        } else if let Some((var, then_iv, else_iv)) = parse_int_comparison(p) {
            if let Some(iv) = then_iv {
                if !iv.contains(0) {
                    then_env.non_zero_vars.insert(var.clone());
                }
                then_env.intervals.insert(var.clone(), iv);
            }
            if let Some(iv) = else_iv {
                if !iv.contains(0) {
                    else_facts.non_zero_vars.insert(var.clone());
                }
                else_facts.intervals.insert(var.clone(), iv);
            }
        } else if let Some((lhs, rhs)) = p.split_once("!=") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "0" {
                then_env.non_zero_vars.insert(l.to_string());
                else_facts.intervals.insert(l.to_string(), Interval::exact(0));
            }
        } else if let Some((lhs, rhs)) = p.split_once("==") {
            let l = lhs.trim();
            let r = rhs.trim();
            if r == "0" {
                then_env.intervals.insert(l.to_string(), Interval::exact(0));
                else_facts.non_zero_vars.insert(l.to_string());
            }
        }
    }
    if parts.len() == 1 {
        *else_env = else_facts;
    }
}

fn extract_if_paren(t: &str) -> Option<(&str, &str)> {
    let lp = t.find('(')?;
    let mut depth = 0isize;
    for (idx, b) in t[lp..].bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    let cond = &t[lp + 1..lp + idx];
                    let rest = &t[lp + idx + 1..];
                    return Some((cond, rest));
                }
            }
            _ => {}
        }
    }
    None
}

/// Lines of the `{ … }` block that opens on `start_idx`, and the index just past it.
///
/// The block ends at the `}` that brings the depth back to zero — so a `} else {` line
/// closes the block (its braces cancel) instead of being counted as another opener, which
/// previously swallowed the `else` body into the `then` branch.
/// Splits one continuation line of an `if (...)` condition. `depth` is the parenthesis
/// depth still open when the line starts. Returns the condition text on this line, the
/// text after the parenthesis that closes the condition, and the depth left open.
fn split_cond_continuation(line: &str, depth: i32) -> (&str, &str, i32) {
    let mut d = depth;
    for (j, b) in line.bytes().enumerate() {
        match b {
            b'(' => d += 1,
            b')' => {
                d -= 1;
                if d <= 0 {
                    return (line[..j].trim_end(), line[j + 1..].trim(), 0);
                }
            }
            _ => {}
        }
    }
    (line, "", d)
}

/// The `&&` conjuncts of a condition fragment, in source order, so a `.get` is only
/// proved by a guard written before it.
fn split_and_conjuncts(cond: &str) -> Vec<&str> {
    let b = cond.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut last = 0usize;
    let mut k = 0usize;
    while k < b.len() {
        match b[k] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'&' if depth == 0 && k + 1 < b.len() && b[k + 1] == b'&' => {
                let part = cond[last..k].trim();
                if !part.is_empty() {
                    parts.push(part);
                }
                k += 2;
                last = k;
                continue;
            }
            _ => {}
        }
        k += 1;
    }
    let rest = cond[last..].trim();
    if !rest.is_empty() {
        parts.push(rest);
    }
    parts
}

fn collect_brace_block(lines: &[(usize, String)], start_idx: usize) -> (Vec<(usize, String)>, usize) {
    let mut body = Vec::new();
    let mut depth = 0i32;
    let mut seen_open = false;
    let mut k = start_idx;
    while k < lines.len() {
        let (ln, ref txt) = lines[k];
        let mut in_str = false;
        let mut esc = false;
        let mut seg_start = 0usize;
        for (j, b) in txt.bytes().enumerate() {
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
                continue;
            }
            match b {
                b'"' => in_str = true,
                b'{' => {
                    if seen_open {
                        depth += 1;
                    } else {
                        // A `}` before this `{` belongs to the previous block, as in the
                        // `} else {` that opens an `else` arm.
                        seen_open = true;
                        depth = 1;
                        seg_start = j + 1;
                    }
                }
                b'}' => {
                    if seen_open {
                        depth -= 1;
                        if depth <= 0 {
                            let pre = txt[seg_start..j].trim();
                            if !pre.is_empty() {
                                body.push((ln, pre.to_string()));
                            }
                            return (body, k + 1);
                        }
                    }
                }
                _ => {}
            }
        }
        if seen_open {
            let pre = txt[seg_start..].trim();
            if !pre.is_empty() {
                body.push((ln, pre.to_string()));
            }
        }
        k += 1;
    }
    (body, k)
}

fn extract_trailing_ident(s: &str) -> &str {
    let t = s.trim_end();
    let bytes = t.as_bytes();
    let mut start = bytes.len();
    while start > 0 {
        let b = bytes[start - 1];
        if b.is_ascii_alphanumeric() || b == b'_' {
            start -= 1;
        } else {
            break;
        }
    }
    &t[start..]
}

fn extract_leading_expr(s: &str) -> &str {
    let t = s.trim_start();
    let bytes = t.as_bytes();
    let mut end = 0;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
            end += 1;
        } else {
            break;
        }
    }
    &t[..end]
}

/// The dotted chain a member is called on: `task.taskMetrics.get` -> `task.taskMetrics`.
fn trailing_chain(s: &str) -> &str {
    let t = s.trim_end();
    let bytes = t.as_bytes();
    let mut start = bytes.len();
    while start > 0 {
        let b = bytes[start - 1];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
            start -= 1;
        } else {
            break;
        }
    }
    t[start..].trim_start_matches('.')
}

/// A simple dotted name, the only shape a guard fact is stored under.
fn is_chain_like(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// `Map[K, V]`, `mutable.HashMap[...]`, `Map(...)`: `.get` on it is keyed access, not
/// `Option.get`. Only a type that is written down somewhere counts.
fn is_map_type(ty: &str) -> bool {
    let t = ty.trim();
    t.contains("Map[")
        || t.contains("HashMap")
        || t.contains("TrieMap")
        || t.contains("Map(")
        || t.contains(".toMap")
        || t.contains("BitSet")
        || t.contains("Try[")
        || t.starts_with("Try(")
        || t.starts_with("Try {")
}

/// A statement that leaves the enclosing block, so `if (c) <this>` guards what follows.
fn statement_exits(s: &str) -> bool {
    let head = s
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("");
    matches!(
        head,
        "return" | "throw" | "continue" | "sys.error" | "exit" | "???"
    )
}

/// Position of an `if (...)` that does not start the statement: `val x = if (...) `,
/// `} else if (...)`, `case _ => if (...)`.
fn find_stmt_if(t: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(p) = t[from..].find("if ") {
        let pos = from + p;
        let before = t[..pos].trim_end();
        let follows_expr = before.ends_with('=')
            || before.ends_with("else")
            || before.ends_with("=>")
            || before.ends_with('{')
            || before.ends_with('(')
            || before.ends_with(',');
        if follows_expr && t[pos + 2..].trim_start().starts_with('(') {
            return Some(pos);
        }
        from = pos + 1;
    }
    None
}

/// Index of the `)` closing an already-open parenthesis in `rest`.
fn matching_paren(rest: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// `s` without one pair of parentheses that wraps the whole expression.
fn strip_wrapping_parens(s: &str) -> &str {
    let mut cur = s.trim();
    loop {
        if !(cur.starts_with('(') && cur.ends_with(')')) {
            return cur;
        }
        match matching_paren(&cur[1..]) {
            Some(close) if close + 2 == cur.len() => cur = cur[1..cur.len() - 1].trim(),
            _ => return cur,
        }
    }
}

/// Only whitespace or a closing delimiter may follow a proven non-zero divisor.
fn tail_is_trivial(rest: &str) -> bool {
    let r = rest.trim_start();
    r.is_empty()
        || r.starts_with(')')
        || r.starts_with(';')
        || r.starts_with(',')
        || r.starts_with(']')
}

fn is_positive_int_literal(tok: &str) -> bool {
    matches!(parse_num_literal(tok), Some(v) if v.is_finite() && v.fract() == 0.0 && v >= 1.0)
}

/// Divisors that are non-zero without any overflow assumption: `math.abs(e) + k` and
/// `e.max(k)` / `math.max(e, k)` for an integer `k >= 1`.
///
/// `abs` yields either a non-negative value or the type minimum, never `-k` for a
/// positive `k`, so `abs(e) + k` cannot wrap to zero; `max` with a positive literal is at
/// least that literal.
fn nonzero_compound_divisor(rhs: &str) -> bool {
    let r = strip_wrapping_parens(rhs);
    let mut idx = 0;
    while let Some(p) = r[idx..].find(".max(") {
        let inner_start = &r[idx + p + 5..];
        let Some(close) = matching_paren(inner_start) else {
            break;
        };
        if tail_is_trivial(&inner_start[close + 1..]) {
            let k = inner_start[..close].rsplit(',').next().unwrap_or("").trim();
            if is_positive_int_literal(k) {
                return true;
            }
        }
        idx += p + 5;
    }
    for ctor in ["math.abs(", "Math.abs(", "math.abs (", "Math.abs ("] {
        if let Some(inner_start) = r.strip_prefix(ctor) {
            let Some(close) = matching_paren(inner_start) else {
                continue;
            };
            let rest = inner_start[close + 1..].trim_start();
            if let Some(tail) = rest.strip_prefix('+') {
                let tail = tail.trim_start();
                let ktok = extract_leading_expr(tail);
                if is_positive_int_literal(ktok) && tail_is_trivial(&tail[ktok.len()..]) {
                    return true;
                }
            }
        }
    }
    false
}

/// Numeric literal value, accepting Scala's suffixes and separators:
/// `1000`, `1000L`, `1_000`, `1000.0`, `2.0f`, `1e6`, `1.5e-3d`, `0x1F`.
fn parse_num_literal(tok: &str) -> Option<f64> {
    let t = tok.trim();
    if t.is_empty() {
        return None;
    }
    let t = t.strip_suffix(['f', 'F', 'd', 'D', 'l', 'L']).unwrap_or(t);
    let t: String = t.chars().filter(|&c| c != '_').collect();
    if t.is_empty() {
        return None;
    }
    if let Ok(v) = t.parse::<i64>() {
        return Some(v as f64);
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok().map(|v| v as f64);
    }
    t.parse::<f64>().ok()
}

/// `1000.0`, `2.0f`, `1e6`: a literal whose value is provably not zero.
fn is_nonzero_numeric_literal(tok: &str) -> bool {
    matches!(parse_num_literal(tok), Some(v) if v.is_finite() && v != 0.0)
}

/// `x.toDouble`, `x.toFloat`, `x.toLong`, `x.toInt`, … keep the operand's value.
fn strip_numeric_conversions(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        let mut next = None;
        for suf in [
            ".toDouble",
            ".toFloat",
            ".toLong",
            ".toInt",
            ".toShort",
            ".toByte",
        ] {
            if let Some(base) = t.strip_suffix(suf) {
                next = Some(base.trim());
                break;
            }
        }
        match next {
            Some(b) if !b.is_empty() => t = b,
            _ => return t,
        }
    }
}

/// String literals reduced to spaces; `${…}` interpolation bodies are kept because
/// they are evaluated as code.
fn strip_string_literals(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    out.push(' ');
                    let start = i + 2;
                    let mut depth = 0i32;
                    let mut j = start;
                    while j < bytes.len() {
                        match bytes[j] {
                            b'{' => depth += 1,
                            b'}' => {
                                if depth == 0 {
                                    break;
                                }
                                depth -= 1;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    out.push_str(&s[start..j.min(s.len())]);
                    out.push(' ');
                    i = (j + 1).min(bytes.len());
                    continue;
                }
                out.push(' ');
                i += 1;
            }
            out.push(' ');
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// The condition of `require(...)` / `assert(...)` / `assume(...)`, if this statement is
/// one: they throw when the condition is false, so it holds for everything after them.
fn require_condition(t: &str) -> Option<&str> {
    for kw in ["require(", "assert(", "assume(", "Predef.require(", "Predef.assert("] {
        if let Some(rest) = t.strip_prefix(kw) {
            let mut depth = 0i32;
            for (i, c) in rest.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        if depth == 0 {
                            return Some(&rest[..i]);
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
            }
        }
    }
    None
}

/// `case xs @ h :: t =>` binds `xs` to a non-empty list.
fn case_nonempty_binding(t: &str) -> Option<String> {
    let rest = t.strip_prefix("case ")?;
    if !rest.contains("::") {
        return None;
    }
    let pat = rest.split("=>").next()?;
    let (bound, _) = pat.split_once('@')?;
    let name = bound.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(name.to_string())
}

/// Accessor chains a condition states something about (`a.b`), so a fact derived from a
/// bare `assert` can be marked as resting on that single evaluation.
fn chain_keys_in_cond(cond: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in cond.split("&&") {
        let p = strip_message_arg(part.trim());
        for suf in [".isEmpty", ".isDefined", ".nonEmpty"] {
            if let Some(v) = p.strip_suffix(suf) {
                let v = v.trim();
                if v.contains('.') && is_chain_like(v) {
                    out.push(v.to_string());
                }
            }
        }
        if let Some((var, _, _)) = parse_list_size_comparison(p) {
            if var.contains('.') {
                out.push(var);
            }
        }
        if let Some((var, _, _)) = parse_int_comparison(p) {
            if var.contains('.') {
                out.push(var);
            }
        }
    }
    out
}

/// An `assert`/`require` condition may carry a message: keep the part before a comma that
/// is not nested inside parentheses or a string.
fn strip_message_arg(s: &str) -> &str {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in s.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => return s[..i].trim_end(),
            _ => {}
        }
    }
    s
}

/// `n > 0`, `n >= 1`, `n < 0`: an integer comparison against a literal, together with the
/// intervals that hold on each side.
fn parse_int_comparison(p: &str) -> Option<(String, Option<Interval>, Option<Interval>)> {
    for op in [">=", "<=", ">", "<"] {
        let Some((l, r)) = p.split_once(op) else {
            continue;
        };
        let lhs = l.trim();
        if !is_chain_like(lhs) {
            continue;
        }
        let rhs = r.trim();
        let Some(v) = parse_num_literal(rhs) else {
            continue;
        };
        if !v.is_finite() || v.fract() != 0.0 || v.abs() > IV_MAX as f64 {
            continue;
        }
        let n = v as i64;
        // The interval domain is clamped, so a bound outside it collapses onto the clamp
        // point — still an honest statement about a non-zero value.
        let clamp = |iv: Interval| Interval {
            min: iv.min.min(iv.max).clamp(IV_MIN, IV_MAX),
            max: iv.max.clamp(IV_MIN, IV_MAX),
        };
        let (then_iv, else_iv) = match op {
            ">" => (
                Interval { min: n + 1, max: IV_MAX },
                Interval { min: IV_MIN, max: n },
            ),
            ">=" => (
                Interval { min: n, max: IV_MAX },
                Interval { min: IV_MIN, max: n - 1 },
            ),
            "<" => (
                Interval { min: IV_MIN, max: n - 1 },
                Interval { min: n, max: IV_MAX },
            ),
            _ => (
                Interval { min: IV_MIN, max: n },
                Interval { min: n + 1, max: IV_MAX },
            ),
        };
        return Some((lhs.to_string(), Some(clamp(then_iv)), Some(clamp(else_iv))));
    }
    None
}

/// `xs.length > 0` / `xs.size == 3`: a collection-size comparison against a constant.
fn parse_list_size_comparison(p: &str) -> Option<(String, &'static str, i64)> {
    for op in [">=", "<=", "==", "!=", ">", "<"] {
        if let Some((lhs, rhs)) = p.split_once(op) {
            let l = lhs.trim();
            let Some(base) = l.strip_suffix(".length").or_else(|| l.strip_suffix(".size")) else {
                continue;
            };
            let var = base.trim();
            if var.is_empty()
                || !var
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
            {
                continue;
            }
            if let Ok(n) = rhs.trim().parse::<i64>() {
                return Some((var.to_string(), op, n));
            }
        }
    }
    None
}

/// Facts from `size <op> n`; `len >= 1` is exactly non-emptiness.
fn apply_list_size_guard(
    var: &str,
    op: &str,
    n: i64,
    then_env: &mut ScalaEnv,
    else_env: &mut ScalaEnv,
) {
    let ne = Some(OptState::NonEmpty);
    let em = Some(OptState::DefinitelyEmpty);
    let (t, e) = match op {
        ">" => (ne.filter(|_| n >= 0), em.filter(|_| n == 0)),
        ">=" => (ne.filter(|_| n >= 1), em.filter(|_| n <= 1)),
        "==" => (
            if n >= 1 { ne } else { em.filter(|_| n == 0) },
            if n == 0 { ne } else { None },
        ),
        "!=" => (ne.filter(|_| n == 0), em.filter(|_| n == 0)),
        "<" => (em.filter(|_| n <= 1), ne.filter(|_| n >= 1)),
        "<=" => (em.filter(|_| n <= 0), ne.filter(|_| n >= 0)),
        _ => (None, None),
    };
    if let Some(st) = t {
        then_env.lists.insert(var.to_string(), st);
        then_env.opts.insert(var.to_string(), st);
    }
    if let Some(st) = e {
        else_env.lists.insert(var.to_string(), st);
        else_env.opts.insert(var.to_string(), st);
    }
}

/// The target of a compound assignment (`x += e`, `x *= e`, …).
fn compound_assign_target(t: &str) -> Option<&str> {
    for op in [" += ", " -= ", " *= ", " /= ", " %= ", " |= ", " &= ", " ^= "] {
        if let Some((l, _)) = t.split_once(op) {
            let name = l.trim();
            if !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
            {
                return Some(name);
            }
        }
    }
    None
}

fn count_top_level_args(inner: &str) -> usize {
    let inner = inner.trim();
    if inner.is_empty() {
        return 0;
    }
    let mut depth = 0i32;
    let mut n = 1usize;
    let mut in_str = false;
    let mut esc = false;
    for c in inner.chars() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => n += 1,
            _ => {}
        }
    }
    n
}

/// Object-level `val NAME = <constant expression>` values. Only declarations at indent
/// <= 2 are considered; a name bound twice with different values is dropped, and any
/// function-local binding of the same name shadows it.
fn collect_file_consts(src: &str) -> (HashMap<String, i64>, HashSet<String>) {
    let lines = strip_scala_comments(src);
    let mut consts: HashMap<String, i64> = HashMap::new();
    let mut poison: HashSet<String> = HashSet::new();
    for _round in 0..4 {
        let mut changed = false;
        for (_, raw) in &lines {
            let indent = raw.len() - raw.trim_start().len();
            if indent > 2 {
                continue;
            }
            let t = raw.trim();
            let rest = [
                "private final val ",
                "protected final val ",
                "final val ",
                "private val ",
                "protected val ",
                "override val ",
                "lazy val ",
                "val ",
            ]
            .iter()
            .find_map(|p| t.strip_prefix(p));
            let Some(rest) = rest else { continue };
            let Some((name_part, value_part)) = rest.split_once('=') else {
                continue;
            };
            let name = name_part.split(':').next().unwrap_or("").trim().to_string();
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            if poison.contains(&name) {
                continue;
            }
            let Some(v) = eval_const_expr(value_part, &consts) else {
                continue;
            };
            match consts.get(&name) {
                Some(old) if *old != v => {
                    consts.remove(&name);
                    poison.insert(name.clone());
                    changed = true;
                }
                Some(_) => {}
                None => {
                    consts.insert(name, v);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    (consts, poison)
}

fn eval_const_expr(expr: &str, consts: &HashMap<String, i64>) -> Option<i64> {
    let mut e = expr.trim();
    if let Some(pos) = e.find("//") {
        e = &e[..pos];
    }
    let e = e.trim().trim_end_matches(';').trim();
    if e.is_empty() {
        return None;
    }
    let e = strip_numeric_conversions(e);
    if let Some(v) = parse_num_literal(e) {
        if v.is_finite() && v.fract() == 0.0 && v.abs() <= 9.0e15 {
            return Some(v as i64);
        }
        return None;
    }
    if let Some(v) = consts.get(e) {
        return Some(*v);
    }
    for op in [" * ", " + ", " - "] {
        if let Some((l, r)) = e.split_once(op) {
            let a = eval_const_expr(l, consts)?;
            let b = eval_const_expr(r, consts)?;
            return match op {
                " * " => Some(a.saturating_mul(b)),
                " + " => Some(a.saturating_add(b)),
                _ => Some(a.saturating_sub(b)),
            };
        }
    }
    None
}

/// Names assigned inside a function body (`x = e`, `x += e`, …).
fn assigned_names(lines: &[(usize, String)]) -> HashSet<String> {
    let mut out = HashSet::new();
    for (_, raw) in lines {
        let t = raw.trim();
        if t.starts_with("val ") || t.starts_with("var ") || t.starts_with("lazy val ") {
            continue;
        }
        if let Some(name) = compound_assign_target(t) {
            out.insert(name.rsplit('.').next().unwrap_or(name).to_string());
        }
        let Some((l, r)) = t.split_once('=') else {
            continue;
        };
        let l = l.trim();
        // An assignment target is a single token; `case t if t < second =>` and
        // `if (a == b)` are not assignments.
        if r.trim_start().starts_with('=')
            || r.trim_start().starts_with('>')
            || l.ends_with('!')
            || l.ends_with('>')
            || l.ends_with('<')
            || l.ends_with('=')
            || l.contains('(')
            || l.split_whitespace().count() != 1
        {
            continue;
        }
        let name = l.rsplit('.').next().unwrap_or(l);
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.insert(name.to_string());
        }
    }
    out
}

/// Names a `val`/`var` statement binds inside a function body.
fn local_binding_names(lines: &[(usize, String)]) -> HashSet<String> {
    let mut out = HashSet::new();
    for (_, raw) in lines {
        let t = raw.trim();
        let rest = t
            .strip_prefix("lazy val ")
            .or_else(|| t.strip_prefix("val "))
            .or_else(|| t.strip_prefix("var "));
        let Some(rest) = rest else { continue };
        let name = rest
            .split(|c: char| c == ':' || c == '=' || c.is_whitespace())
            .next()
            .unwrap_or("");
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.insert(name.to_string());
        }
    }
    out
}

/// Names declared with a thread-local / atomic / concurrent type: `.get` on them is a
/// value accessor, not `Option.get`.
fn collect_java_like_names(src: &str) -> HashSet<String> {
    const TYPES: [&str; 8] = [
        "ThreadLocal",
        "InheritableThreadLocal",
        "AtomicReference",
        "AtomicInteger",
        "AtomicBoolean",
        "AtomicLong",
        "AtomicReferenceArray",
        "ConcurrentHashMap",
    ];
    let mut out = HashSet::new();
    for (_, raw) in strip_scala_comments(src) {
        let t = raw.trim();
        if !TYPES.iter().any(|p| t.contains(p)) {
            continue;
        }
        let after = t.split("val ").nth(1).or_else(|| t.split("var ").nth(1));
        let Some(after) = after else { continue };
        let name = after
            .split(|c: char| c == ':' || c == '=' || c.is_whitespace())
            .next()
            .unwrap_or("");
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.insert(name.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_length_divisor_needs_a_non_empty_collection() {
        // `xs.length` is a safe divisor once `xs` is known non-empty; a String parameter is
        // not known non-empty, so its `.length` stays reported.
        let v = analyze_src(
            "object A {\n  def f(pad: String, xs: List[Int]): Int = {\n    val a = 100 % pad.length\n    require(xs.nonEmpty)\n    val b = 100 / xs.length\n    a + b\n  }\n}\n",
        );
        let msgs: Vec<String> = v
            .findings
            .iter()
            .filter(|f| f.class == "scala-div-by-zero")
            .map(|f| f.message.clone())
            .collect();
        assert!(
            msgs.iter().all(|m| m.contains("pad.length")),
            "only the unknown-length divisor may stay open: {msgs:?}"
        );
        assert_eq!(msgs.len(), 1, "expected exactly one open divisor: {msgs:?}");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_map_get_is_not_option_get() {
        // `m.get("k")` takes an argument, so it is a Map lookup and not `Option.get`.
        let v = analyze_src(
            "object A {\n  def f(m: Map[String, Int]): Int = {\n    val d = m.get(\"k\")\n    0\n  }\n}\n",
        );
        let nulls: Vec<_> = v
            .findings
            .iter()
            .filter(|f| f.class == "scala-null-deref")
            .collect();
        assert!(
            nulls.is_empty(),
            "a Map lookup is not an Option deref: {:?}",
            nulls.iter().map(|f| f.message.clone()).collect::<Vec<_>>()
        );
    }

    fn analyze_src(src: &str) -> LangAudit {
        let funcs = extract_functions(src);
        let mut summaries = ScalaSummaries::default();
        for f in &funcs {
            summaries.insert(f.name.clone(), summarize_function(f));
        }
        let mut a = ScalaAnalyzer {
            file: "test.scala".to_string(),
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            summaries: &summaries,
            consts: HashMap::new(),
            shadowed: HashSet::new(),
            mutated: HashSet::new(),
            java_like: HashSet::new(),
            map_like: HashSet::new(),
            match_snapshot: None,
        };
        for f in &funcs {
            a.analyze_function(f);
        }
        LangAudit {
            language: "scala".to_string(),
            root: "test.scala".to_string(),
            files_scanned: 1,
            files_unparsed: 0,
            functions_lowered: funcs.len(),
            obligations_total: a.obligations_total,
            obligations_proved_safe: a.obligations_proved_safe,
            findings: a.findings,
            notes: Vec::new(),
        }
    }

    #[test]
    fn test_scala_option_and_head() {
        let safe = analyze_src("object S {\n  def ok(xs: List[Int]): Int = if (xs.nonEmpty) xs.head else 0\n  def opt(x: Option[Int]): Int = x.getOrElse(0)\n}\n");
        assert!(safe.findings.is_empty(), "expected safe scala, got {:?}", safe.findings);

        let vuln = analyze_src("object V {\n  def bad(): Int = {\n    val x: Option[Int] = None\n    x.get\n  }\n  def badHead(): Int = {\n    val xs = List.empty\n    xs.head\n  }\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "scala-null-deref" && f.verdict == "proved-defect"));
        assert!(vuln.findings.iter().any(|f| f.class == "scala-empty-head" && f.verdict == "proved-defect"));
    }

    #[test]
    fn test_scala_guard_clauses_and_divisors() {
        let src = "object S {\n  def early(xs: List[Int]): Int = {\n    if (xs.isEmpty) return 0\n    xs.head\n  }\n  def nested(xs: List[Int]): Int = {\n    val h = if (xs.isEmpty) 0 else xs.head\n    h\n  }\n  def chain(p: Plan): Boolean = {\n    p.children.length > 1 && {\n      p.children.head.nonEmpty\n    }\n  }\n  def receiver(o: Holder): Int = {\n    if (o.value.isDefined) o.value.get else 0\n  }\n  def divAbs(a: Int, b: Int): Int = a / (math.abs(b) + 1)\n  def divMax(a: Int, b: Int): Int = a / b.max(2)\n}\n";
        let safe = analyze_src(src);
        assert!(safe.findings.is_empty(), "expected guarded scala, got {:?}", safe.findings);

        // The same shapes *unguarded* must keep reporting.
        let unguarded = analyze_src("object U {\n  def early(xs: List[Int]): Int = {\n    if (xs.isEmpty) println(0)\n    xs.head\n  }\n  def receiver(o: Holder): Int = {\n    if (o.value.isDefined) 0 else o.value.get\n  }\n}\n");
        assert!(
            unguarded.findings.iter().any(|f| f.class == "scala-empty-head"),
            "unguarded head must still report, got {:?}",
            unguarded.findings
        );
        assert!(
            unguarded.findings.iter().any(|f| f.class == "scala-null-deref"),
            "else-branch get must still report, got {:?}",
            unguarded.findings
        );
    }

    #[test]
    fn test_scala_guard_clause_negative_controls() {
        // (a) A `return` inside a closure body runs only when the closure is applied, so
        // it must not guard the code that follows the closure.
        let closure = analyze_src(
            "object A {\n  def f(xs: List[Int]): Int = {\n    xs.foreach { x =>\n      if (xs.isEmpty) return 0\n    }\n    xs.head\n  }\n}\n",
        );
        assert!(
            closure
                .findings
                .iter()
                .any(|f| f.class == "scala-empty-head"),
            "a `return` inside a closure must not guard what follows it, got {:?}",
            closure.findings
        );

        // (b) A `return` inside a `try` body may be skipped by the exception, so a `catch`
        // that continues leaves the following code unguarded.
        let caught = analyze_src(
            "object B {\n  def f(xs: List[Int]): Int = {\n    try {\n      if (xs.isEmpty) return 0\n    } catch {\n      case _: Exception =>\n    }\n    xs.head\n  }\n}\n",
        );
        assert!(
            caught
                .findings
                .iter()
                .any(|f| f.class == "scala-empty-head"),
            "a `return` inside a `try` must not guard the code after the `catch`, got {:?}",
            caught.findings
        );
    }

    #[test]
    fn test_scala_divisor_and_receiver_negative_controls() {
        // (c) `max(0)`, `math.max(x, 0)` and `math.abs(x) - 1` are zero for some inputs.
        let divisors = analyze_src(
            "object C {\n  def a(x: Int, n: Int): Int = n / x.max(0)\n  def b(x: Int, n: Int): Int = n / math.max(x, 0)\n  def c(x: Int, n: Int): Int = n / (math.abs(x) - 1)\n}\n",
        );
        let div_findings = divisors
            .findings
            .iter()
            .filter(|f| f.class == "scala-div-by-zero")
            .count();
        assert_eq!(div_findings, 3, "all three divisors must be reported: {:?}", divisors.findings);

        // (d) Only map/try receivers lose their `.get` obligation; an `Option` keeps it.
        let receivers = analyze_src(
            "object D {\n  def opt(o: Option[Int]): Int = {\n    val x: Option[Int] = o\n    x.get\n  }\n  def m(m: Map[String, Int]): Int = m.get(\"k\").get\n  def m2(): Option[Int] = {\n    val hm: scala.collection.mutable.HashMap[String, Int] = null\n    hm.get(\"k\")\n  }\n}\n",
        );
        assert!(
            receivers
                .findings
                .iter()
                .any(|f| f.class == "scala-null-deref"),
            "an Option-typed local must keep its `.get` obligation, got {:?}",
            receivers.findings
        );

        // (e) A constant whose definition is not in the audited sources proves nothing.
        let imported = analyze_src(
            "object E {\n  def f(a: Int): Int = a / IMPORTED_MICROS_PER_DAY.toDouble\n  def g(a: Int): Int = {\n    val d = IMPORTED_MICROS_PER_DAY\n    a / d\n  }\n}\n",
        );
        let imported_div = imported
            .findings
            .iter()
            .filter(|f| f.class == "scala-div-by-zero")
            .count();
        assert_eq!(
            imported_div, 2,
            "an invisible constant must stay unproved: {:?}",
            imported.findings
        );
        assert_eq!(imported.obligations_proved_safe, 0, "no proof from an invisible constant");
    }

    #[test]
    fn test_scala_else_and_match_isolation() {
        // `} else {` on its own line must hand the `else` branch its facts, not swallow
        // that branch into the `then` side.
        let multi = analyze_src(
            "object S {\n  def f(x: Holder): String = {\n    if (x.value.isEmpty) {\n      \"none\"\n    } else {\n      raw(x.value.get)\n    }\n  }\n}\n",
        );
        assert!(
            multi.findings.is_empty(),
            "else branch should be guarded, got {:?}",
            multi.findings
        );

        // A fact one `case` establishes must not carry into the next alternative, and a
        // state-mutating statement ends an `assert` about an accessor chain.
        let leaked = analyze_src(
            "object S {\n  def g(flag: Int, opt: Option[Int]): Int = {\n    flag match {\n      case 0 =>\n        if (opt.isDefined) {\n          throw new IllegalStateException(\"x\")\n        }\n      case _ =>\n    }\n    opt.get\n  }\n}\n",
        );
        assert!(
            leaked.findings.iter().any(|f| f.class == "scala-null-deref"),
            "the leaked `not defined` fact must not prove this safe, got {:?}",
            leaked.findings
        );
    }

    #[test]
    fn test_scala_div_and_oob() {
        let safe = analyze_src("object S {\n  def div(a: Int, b: Int): Int = if (b != 0) a / b else 0\n  def sum(arr: Array[Int]): Int = {\n    var s = 0\n    for (i <- 0 until arr.length) {\n      s = s + arr(i)\n    }\n    s\n  }\n}\n");
        assert!(safe.findings.is_empty(), "expected safe div/arr, got {:?}", safe.findings);

        let vuln = analyze_src("object V {\n  def badDiv(a: Int): Int = {\n    val d = 0\n    a / d\n  }\n  def badArr(): Int = {\n    val arr = Array(1, 2, 3)\n    arr(5)\n  }\n}\n");
        assert!(vuln.findings.iter().any(|f| f.class == "scala-div-by-zero" && f.verdict == "proved-defect"));
        assert!(vuln.findings.iter().any(|f| f.class == "scala-oob" && f.verdict == "proved-defect"));
    }
}
