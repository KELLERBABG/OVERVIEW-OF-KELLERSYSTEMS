use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use crate::langaudit::{collect_files, Finding, LangAudit};

pub struct PsFunc {
    pub name: String,
    pub start_line: usize,
    pub body: Vec<(usize, String)>,
}

pub fn audit_path(path: &Path) -> LangAudit {
    let mut audit = LangAudit::new("powershell", path);

    // First pass: read every script and find the helpers that always terminate.
    // `if (!(Test-Path $x)) { abort '...' }` only guards the code after it when `abort`
    // really cannot return, and `abort` is defined in another file than the guard, so
    // this has to be a whole-tree fact rather than a per-file guess.
    let mut parsed: Vec<(String, bool, Vec<PsFunc>)> = Vec::new();
    let mut always_exits: HashSet<String> = HashSet::new();
    for file in collect_files(path, &["ps1", "psm1"]) {
        audit.files_scanned += 1;
        let src = match std::fs::read_to_string(&file) {
            Ok(s) => s,
            Err(_) => {
                audit.files_unparsed += 1;
                continue;
            }
        };
        let src = strip_non_code(&src);
        let has_eap_stop = sets_eap_stop(&src);
        let rel_file = file.strip_prefix(path).unwrap_or(&file);
        let funcs = extract_functions(&src);
        for func in &funcs {
            if func.body.iter().any(|(_, l)| line_has_exit(l)) {
                always_exits.insert(func.name.to_lowercase());
            }
        }
        parsed.push((rel_file.to_string_lossy().to_string(), has_eap_stop, funcs));
    }

    for (rel_file, has_eap_stop, funcs) in parsed {
        for func in funcs {
            audit.functions_lowered += 1;
            let mut analyzer = PsAnalyzer::new(rel_file.clone(), has_eap_stop);
            analyzer.always_exits = always_exits.clone();
            analyzer.analyze_function(&func, &mut audit);
        }
    }
    audit
}

/// Blank out everything that is not code, keeping the line count (and therefore every
/// line number) intact: block comments (`<# ... #>`), here-string bodies (`@" ... "@`
/// and `@' ... '@`) and `#` comments outside quotes. A command inside a `.SYNOPSIS`
/// block is documentation, not an invocation; without this the examples in a module's
/// help text were reported as unchecked cmdlet calls.
pub fn strip_non_code(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut in_block = false;
    let mut here_end: Option<&'static str> = None;
    for line in src.split_inclusive('\n') {
        let (content, newline) = match line.strip_suffix('\n') {
            Some(c) => (c, "\n"),
            None => (line, ""),
        };
        let trimmed = content.trim_start();
        if in_block {
            if content.contains("#>") {
                in_block = false;
            }
            out.push_str(newline);
            continue;
        }
        if let Some(end) = here_end {
            if trimmed.starts_with(end) {
                here_end = None;
            }
            out.push_str(newline);
            continue;
        }
        if trimmed.starts_with("<#") {
            if !content.contains("#>") {
                in_block = true;
            }
            out.push_str(newline);
            continue;
        }
        // A here-string opener is the last token on its line (`@"` / `@'`); its body is
        // string data, and PowerShell requires the closing marker at a line start.
        if trimmed.ends_with("@\"") {
            here_end = Some("\"@");
            out.push_str(newline);
            continue;
        }
        if trimmed.ends_with("@'") {
            here_end = Some("'@");
            out.push_str(newline);
            continue;
        }
        out.push_str(&strip_line_comment(content));
        out.push_str(newline);
    }
    out
}

/// Drop a `#` comment that starts outside of a quoted string.
fn strip_line_comment(line: &str) -> String {
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    let mut kept = String::with_capacity(line.len());
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            kept.push(c);
            if c == '`' {
                if let Some(next) = chars.next() {
                    kept.push(next);
                }
                continue;
            }
            if c == q {
                quote = None;
            }
            continue;
        }
        if c == '#' {
            break;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        }
        kept.push(c);
    }
    kept.trim_end().to_string()
}

/// The commands a statement really invokes: the first word of the statement, of every
/// pipeline segment (`|`), of every brace/paren block, and of every assignment's right
/// hand side. `Mock Set-Content {}` declares a mock, `Should -Invoke Set-Content`
/// asserts about one and `function Set-Content` defines one; none of them calls it.
pub fn command_position_tokens(stmt: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut expect = true;
    let mut quote: Option<char> = None;
    let mut chars = stmt.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == '`' {
                chars.next();
                continue;
            }
            if c == q {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            continue;
        }
        if c == '#' {
            break;
        }
        if c.is_whitespace() {
            continue;
        }
        if expect {
            if matches!(c, '|' | ';' | '{' | '}' | '(' | ')' | '&' | '=' | ',') {
                continue;
            }
            if c == '$' {
                // A bare `$name` in command position is a value, not a command.
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_alphanumeric() || n == '_' || n == ':' {
                        chars.next();
                    } else {
                        break;
                    }
                }
                continue;
            }
            let mut word = String::new();
            word.push(c);
            while let Some(&n) = chars.peek() {
                if n.is_ascii_alphanumeric() || n == '-' || n == '_' || n == ':' {
                    word.push(n);
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(word.to_lowercase());
            expect = false;
            continue;
        }
        if matches!(c, '|' | ';' | '{' | '}' | '(' | '&' | '=') {
            expect = true;
        }
    }
    tokens
}

/// Split `$lhs = rhs` at the first assignment outside quotes.
fn split_assignment(stmt: &str) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    let bytes = stmt.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if c == '=' {
            let prev = if i > 0 { bytes[i - 1] as char } else { ' ' };
            let next = if i + 1 < bytes.len() { bytes[i + 1] as char } else { ' ' };
            if prev != '-' && prev != '+' && prev != '!' && prev != '=' && next != '=' {
                return Some((&stmt[..i], &stmt[i + 1..]));
            }
        }
        i += 1;
    }
    None
}

/// `foreach ($item in $collection)` → (`item`, `collection`), both lower-cased.
fn foreach_header(stmt: &str) -> Option<(String, String)> {
    let lower = stmt.to_lowercase();
    let rest = lower.trim_start();
    let rest = rest.strip_prefix("foreach")?.trim_start();
    let rest = rest.strip_prefix('(')?.trim();
    let item = rest.strip_prefix('$')?;
    let item: String = item
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let after = rest[1 + item.len()..].trim_start();
    let after = after.strip_prefix("in")?.trim();
    let collection = after.strip_prefix('$')?;
    let collection: String = collection
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if item.is_empty() || collection.is_empty() {
        return None;
    }
    Some((item, collection))
}

/// The critical cmdlets this frontend holds to the "must handle its errors" contract.
pub fn critical_cmdlets() -> [&'static str; 7] {
    [
        "get-content",
        "set-content",
        "remove-item",
        "copy-item",
        "move-item",
        "invoke-webrequest",
        "invoke-restmethod",
    ]
}

/// An explicit `-ErrorAction` parameter in any spelling PowerShell accepts: the long
/// name (`-ErrorAction Stop`, `-ErrorAction:Stop`, `-ErrorAction=Stop`) and the `-EA`
/// alias. The value decides *how* errors are handled — `Stop` raises, `SilentlyContinue`
/// and `Ignore` suppress — but in all of them the author made a decision, so the cmdlet
/// is not unchecked. `-eachtest…`-style switch names must not count as the alias.
fn error_action_parameter(lower: &str) -> bool {
    if lower.contains("-erroraction") {
        return true;
    }
    let mut from = 0;
    while let Some(pos) = lower[from..].find("-ea") {
        let start = from + pos + 3;
        match lower[start..].chars().next() {
            None => return true,
            Some(c) if c.is_whitespace() || c == ':' || c == '=' => return true,
            _ => from = start,
        }
    }
    false
}

/// True when the file sets `$ErrorActionPreference` to a stopping value, in any spacing
/// or letter case (`= 'Stop'`, `= "stop"`, `='Stop'`).
fn sets_eap_stop(src: &str) -> bool {
    let lower = src.to_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("$erroractionpreference") {
        let start = from + pos + "$erroractionpreference".len();
        let rest = lower[start..].trim_start();
        if let Some(value) = rest.strip_prefix('=') {
            let value = value.trim_start();
            if value.starts_with("'stop'") || value.starts_with("\"stop\"") {
                return true;
            }
        }
        from = start;
    }
    false
}

/// The variable named by `-flag $var` in `lower`, when the argument really is a bare
/// variable (a parenthesised expression is not a path this pass can follow).
fn flag_variable(lower: &str, flag: &str) -> Option<String> {
    let mut from = 0;
    while let Some(pos) = lower[from..].find(flag) {
        let start = from + pos + flag.len();
        let rest = lower[start..].trim_start();
        if let Some(var) = rest.strip_prefix('$') {
            let name: String = var
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
        from = start;
    }
    None
}

/// The path a creating command makes exist: `-Destination` for the copy/move pair,
/// `-Path` (or the first positional path) for the writers.
fn created_path_variable(stmt: &str, command: &str) -> Option<String> {
    let lower = stmt.to_lowercase();
    match command {
        "copy-item" | "move-item" => flag_variable(&lower, "-destination"),
        "set-content" | "add-content" | "out-file" | "new-item" | "export-csv" | "export-clixml" => {
            flag_variable(&lower, "-path").or_else(|| flag_variable(&lower, "-filepath"))
        }
        _ => None,
    }
}

pub fn extract_functions(src: &str) -> Vec<PsFunc> {
    // Every entry point sees the same view: text inside comments and here-strings is
    // not code, so it can neither open a function nor be analysed as one.
    let code = strip_non_code(src);
    let mut funcs = Vec::new();
    let lines: Vec<&str> = code.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if trimmed.to_ascii_lowercase().starts_with("function ") {
            let rest = &trimmed[9..];
            // The parameter list may sit on the same line: `function abort($m) { ... }`.
            let name_end = rest
                .find(|c: char| c.is_whitespace() || c == '{' || c == '(')
                .unwrap_or(rest.len());
            let name = rest[..name_end].trim().to_string();
            if name.is_empty() {
                i += 1;
                continue;
            }
            let mut body = vec![(i + 1, line.to_string())];
            let mut depth = 0;
            let mut j = i;
            let mut found_open = false;
            while j < lines.len() {
                let l = lines[j];
                for ch in l.chars() {
                    if ch == '{' {
                        depth += 1;
                        found_open = true;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                body.push((j + 1, l.to_string()));
                j += 1;
                if found_open && depth <= 0 {
                    break;
                }
            }
            funcs.push(PsFunc {
                name,
                start_line: i + 1,
                body,
            });
            i = j;
        } else {
            i += 1;
        }
    }
    funcs
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NullState {
    MaybeNull,
    NonNull,
}

/// Facts that hold at a program point.
#[derive(Clone, Debug, Default)]
pub struct PsEnv {
    pub nulls: HashMap<String, NullState>,
    /// Variables proven to name an existing filesystem path: a `Test-Path` guard that
    /// returned true, the falling-through side of a "missing, so give up" check, or a
    /// loop variable over items that `Get-ChildItem` produced.
    pub existing: HashSet<String>,
    /// Variables holding a `Get-ChildItem` result: every item in such a collection is an
    /// existing path, so a `foreach` over it binds an existing path.
    pub path_collections: HashSet<String>,
}

pub struct PsAnalyzer {
    pub file: String,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub eap_stop: bool,
    /// Lower-cased names of helpers that always `exit`, so they never fall through.
    pub always_exits: HashSet<String>,
}

impl PsAnalyzer {
    pub fn new(file: String, eap_stop: bool) -> Self {
        Self {
            file,
            obligations_total: 0,
            obligations_proved_safe: 0,
            eap_stop,
            always_exits: HashSet::new(),
        }
    }

    fn emit(&mut self, audit: &mut LangAudit, line: usize, class: &str, verdict: &str, message: String) {
        self.obligations_total += 1;
        audit.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: verdict.to_string(),
            message,
        });
    }

    pub fn analyze_function(&mut self, func: &PsFunc, audit: &mut LangAudit) {
        let mut env = PsEnv::default();

        if let Some((_, params)) = func.body.first() {
            for p in params.split(',') {
                let name = p.trim().trim_start_matches('$').to_lowercase();
                if name.is_empty() {
                    continue;
                }
                if p.contains("[string]") || p.contains("string") {
                    env.nulls.insert(name, NullState::NonNull);
                } else {
                    env.nulls.insert(name, NullState::MaybeNull);
                }
            }
        }

        let before_total = self.obligations_total;
        let before_safe = self.obligations_proved_safe;
        let body = &func.body[1..];
        let mut i = 0;
        while i < body.len() {
            self.analyze_statement(body, &mut i, &mut env, false, audit);
        }
        let dt = self.obligations_total - before_total;
        let ds = self.obligations_proved_safe - before_safe;
        audit.obligations_total += dt;
        audit.obligations_proved_safe += ds;
    }

    /// Analyse one statement of a block, advancing `i` past any nested block it owns.
    fn analyze_statement(
        &mut self,
        lines: &[(usize, String)],
        i: &mut usize,
        env: &mut PsEnv,
        in_try: bool,
        audit: &mut LangAudit,
    ) {
        let (line_no, stmt) = &lines[*i];
        let trimmed = stmt.trim();

        if trimmed.is_empty() || trimmed.starts_with('#') {
            *i += 1;
            return;
        }

        if trimmed.to_lowercase().starts_with("try") {
            if let Some((body_start, body_end, close)) = find_brace_block(lines, *i) {
                let mut try_env = env.clone();
                let mut k = body_start;
                while k < body_end {
                    self.analyze_statement(lines, &mut k, &mut try_env, true, audit);
                }
                // `catch { ... }` / `finally { ... }` run whether or not the body raised.
                let mut next = close + 1;
                if next < lines.len() {
                    let nt = lines[next].1.trim().to_lowercase();
                    if nt.starts_with("catch") || nt.starts_with("finally") {
                        if let Some((cs, ce, cc)) = find_brace_block(lines, next) {
                            let mut catch_env = env.clone();
                            let mut k = cs;
                            while k < ce {
                                self.analyze_statement(lines, &mut k, &mut catch_env, true, audit);
                            }
                            next = cc + 1;
                        }
                    }
                }
                *i = next;
                return;
            }
            *i += 1;
            return;
        }

        if if_header_cond(trimmed).is_some() {
            if let Some(chain) = parse_if_chain(lines, *i) {
                // Facts that hold for the code after the whole chain: everything each
                // branch proved false. A branch that cannot fall through contributes
                // them to the following code.
                let mut rest_env = env.clone();
                let mut all_terminate = !chain.branches.is_empty();
                for (cond, range) in &chain.branches {
                    let mut branch_env = rest_env.clone();
                    apply_ps_guard(cond, true, &mut branch_env);
                    let mut k = range.start;
                    while k < range.end {
                        self.analyze_statement(lines, &mut k, &mut branch_env, in_try, audit);
                    }
                    if !self.block_terminates(&lines[range.clone()]) {
                        all_terminate = false;
                    }
                    apply_ps_guard(cond, false, &mut rest_env);
                }
                if let Some(range) = &chain.tail {
                    let mut k = range.start;
                    while k < range.end {
                        self.analyze_statement(lines, &mut k, &mut rest_env, in_try, audit);
                    }
                } else if all_terminate {
                    *env = rest_env;
                }
                *i = chain.next;
                return;
            }
        }

        if let Some(eq_pos) = assignment_position(trimmed) {
            let lhs = trimmed[..eq_pos].trim();
            if let Some(var_name) = lhs.strip_prefix('$') {
                let var_lower = var_name.split_whitespace().next().unwrap_or("").to_lowercase();
                if !var_lower.is_empty() {
                    let val_part = trimmed[eq_pos + 1..].trim();
                    if val_part.is_empty() || val_part == "$null" {
                        env.nulls.insert(var_lower.clone(), NullState::MaybeNull);
                    } else {
                        env.nulls.insert(var_lower.clone(), NullState::NonNull);
                    }
                    env.existing.remove(&var_lower);
                }
            }
        }

        self.check_command_injection(*line_no, stmt, audit);
        self.check_null_deref(*line_no, stmt, env, audit);
        self.check_unchecked_error(*line_no, stmt, in_try, env, audit);
        self.update_path_facts(stmt, in_try, env);
        *i += 1;
    }

    /// True when a block cannot fall through to the code after it.
    fn block_terminates(&self, body: &[(usize, String)]) -> bool {
        let last = body
            .iter()
            .map(|(_, l)| l.trim().to_lowercase())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .next_back();
        match last {
            Some(l) => {
                let head = l.split_whitespace().next().unwrap_or("");
                head == "return"
                    || head == "throw"
                    || head == "exit"
                    || head == "break"
                    || head == "continue"
                    || self.always_exits.contains(head)
            }
            None => false,
        }
    }

    fn check_command_injection(&mut self, line_no: usize, stmt: &str, audit: &mut LangAudit) {
        let lower = stmt.to_lowercase();
        let is_iex = lower.contains("invoke-expression")
            || lower.contains("iex ")
            || lower.starts_with("iex");
        if is_iex {
            self.emit(
                audit,
                line_no,
                "ps-command-injection",
                "proved",
                format!("Dynamic string evaluated as a command: {}", stmt.trim()),
            );
            return;
        }
        // The call operator `&` binds its arguments; it does not re-parse its operand as
        // command text (that is what `Invoke-Expression` does). `& $exe @args` is a plain
        // invocation with splatted arguments, so it is not command injection.
        if lower.contains("& $") || lower.contains("& (") {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
        }
    }

    fn check_null_deref(&mut self, line_no: usize, stmt: &str, env: &PsEnv, audit: &mut LangAudit) {
        let lower = stmt.to_lowercase();
        if lower.contains("$null") {
            return;
        }
        for (ident, state) in env.nulls.iter() {
            let ident_lower = ident.to_lowercase();
            if lower.contains(&format!("${}.property", ident_lower))
                || lower.contains(&format!("${}.method(", ident_lower))
            {
                match state {
                    NullState::MaybeNull => {
                        self.emit(
                            audit,
                            line_no,
                            "ps-null-deref",
                            "vuln",
                            format!("Possible null dereference on ${}", ident),
                        );
                    }
                    NullState::NonNull => {
                        self.obligations_total += 1;
                        self.obligations_proved_safe += 1;
                    }
                }
            }
        }
    }

    /// True when the statement carries its own error handling: a stopping
    /// `-ErrorAction` (any spelling, `-EA` included), being lexically inside a `try`,
    /// a file-level `$ErrorActionPreference = 'Stop'`, or a path a preceding guard
    /// proved to exist.
    fn statement_is_guarded(&self, stmt: &str, in_try: bool, env: &PsEnv) -> bool {
        let lower = stmt.to_lowercase();
        self.eap_stop
            || in_try
            || error_action_parameter(&lower)
            || first_variable_after_cmdlet(&lower, &critical_cmdlets())
                .map(|v| env.existing.contains(&v))
                .unwrap_or(false)
    }

    fn check_unchecked_error(
        &mut self,
        line_no: usize,
        stmt: &str,
        in_try: bool,
        env: &PsEnv,
        audit: &mut LangAudit,
    ) {
        let cmds = critical_cmdlets();
        let tokens = command_position_tokens(stmt);
        let invoked = cmds.iter().any(|c| tokens.iter().any(|t| t == c));
        if !invoked {
            // A cmdlet named in an argument, a mock declaration, a function definition
            // or a comment is not a call, so there is nothing to handle.
            return;
        }
        if self.statement_is_guarded(stmt, in_try, env) {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
        } else {
            self.emit(
                audit,
                line_no,
                "ps-unchecked-error",
                "proved",
                format!("Critical cmdlet without error handling: {}", stmt.trim()),
            );
        }
    }

    /// A creating cmdlet that is itself guarded cannot fail silently, so the path it
    /// writes exists for the rest of the function and a later `Get-Content` of it is in
    /// bounds. An unguarded creator proves nothing, and `Remove-Item $p` forgets the fact.
    fn update_path_facts(&self, stmt: &str, in_try: bool, env: &mut PsEnv) {
        // `$files = Get-ChildItem …` is a collection of things that exist, so a
        // `foreach ($file in $files) { Remove-Item $file.FullName }` removes paths whose
        // presence is not in doubt. Re-assigning the collection forgets the fact.
        if let Some((lhs, rhs)) = split_assignment(stmt) {
            let name = lhs
                .trim()
                .strip_prefix('$')
                .map(|n| n.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("").to_lowercase())
                .unwrap_or_default();
            if !name.is_empty() {
                env.path_collections.remove(&name);
                env.existing.remove(&name);
                let rhs_tokens = command_position_tokens(rhs);
                if rhs_tokens.first().map(String::as_str) == Some("get-childitem") {
                    env.path_collections.insert(name);
                }
            }
        }
        if let Some((item, collection)) = foreach_header(stmt) {
            if env.path_collections.contains(&collection) {
                env.existing.insert(item);
            }
        }
        let tokens = command_position_tokens(stmt);
        let command = tokens.first().map(String::as_str).unwrap_or("");
        let lower = stmt.to_lowercase();
        if command == "remove-item" {
            if let Some(var) = flag_variable(&lower, "-path")
                .or_else(|| first_variable_after_cmdlet(&lower, &["remove-item"]))
            {
                env.existing.remove(&var);
            }
            return;
        }
        let Some(var) = created_path_variable(stmt, command) else {
            return;
        };
        if self.statement_is_guarded(stmt, in_try, env) {
            env.existing.insert(var);
        }
    }
}

/// True when a line contains an `exit` statement. The `exit` may sit after the opening
/// brace of a one-line function (`function abort($m) { warn $m; exit 1 }`), so the
/// line is split on statement separators rather than only inspecting its first token.
fn line_has_exit(line: &str) -> bool {
    for segment in line.split([';', '{', '}']) {
        let t = segment.trim().to_lowercase();
        if t == "exit" || t.starts_with("exit ") || t.starts_with("exit(") {
            return true;
        }
    }
    false
}

/// `if (cond) {` / `} elseif (cond) {` / `else if (cond) {` -> `cond`.
fn if_header_cond(line: &str) -> Option<String> {
    let lower = line.to_lowercase();
    let trimmed_lower = lower.trim_start();
    let start = if trimmed_lower.starts_with("if")
        && trimmed_lower[2..].trim_start().starts_with('(')
    {
        lower.len() - trimmed_lower.len()
    } else if trimmed_lower.starts_with("} else")
        || trimmed_lower.starts_with("elseif")
        || trimmed_lower.starts_with("else if")
    {
        lower.find("if")?
    } else {
        return None;
    };
    let open = line[start..].find('(')? + start;
    let mut depth = 0i32;
    for (off, ch) in line[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(line[open + 1..open + off].trim().to_string());
                }
            }
            _ => {}
        }
    }
    None
}

struct IfChain {
    branches: Vec<(String, Range<usize>)>,
    tail: Option<Range<usize>>,
    next: usize,
}

/// Parse one `if` / `elseif` / `else` chain: the line range of every branch body and
/// the index of the first line after the chain.
fn parse_if_chain(lines: &[(usize, String)], start: usize) -> Option<IfChain> {
    let mut branches: Vec<(String, Range<usize>)> = Vec::new();
    let mut cur = start;
    for _ in 0..64 {
        let header = lines.get(cur)?.1.trim();
        let cond = if_header_cond(header)?;
        let (body_start, body_end, close) = find_brace_block(lines, cur)?;
        branches.push((cond, body_start..body_end));

        let after = after_last_brace(&lines[close].1);
        let after_lower = after.to_lowercase();
        if after_lower.starts_with("elseif") || after_lower.starts_with("else if") {
            // `} elseif (cond) {`: the same line carries the next header.
            cur = close;
            continue;
        }
        if after_lower.starts_with("else") {
            let (ts, te, tc) = find_brace_block(lines, close)?;
            return Some(IfChain {
                branches,
                tail: Some(ts..te),
                next: tc + 1,
            });
        }
        // An `else` / `elseif` on one of the following lines.
        let mut probe = close + 1;
        while probe < lines.len() && lines[probe].1.trim().is_empty() {
            probe += 1;
        }
        if probe < lines.len() {
            let nt = lines[probe].1.trim().to_lowercase();
            if nt.starts_with("elseif") || nt.starts_with("else if") {
                cur = probe;
                continue;
            }
            if nt.starts_with("else") {
                let (ts, te, tc) = find_brace_block(lines, probe)?;
                return Some(IfChain {
                    branches,
                    tail: Some(ts..te),
                    next: tc + 1,
                });
            }
        }
        return Some(IfChain {
            branches,
            tail: None,
            next: close + 1,
        });
    }
    None
}

fn after_last_brace(line: &str) -> String {
    match line.rfind('}') {
        Some(p) => line[p + 1..].trim().to_string(),
        None => line.trim().to_string(),
    }
}

/// Body of the brace block whose header is `header_idx`:
/// `(body_start, body_end_exclusive, closing_line_index)`.
fn find_brace_block(lines: &[(usize, String)], header_idx: usize) -> Option<(usize, usize, usize)> {
    // The opening `{` is on the header line, or on one of the next couple of lines
    // (`if (cond)` newline `{`).
    let mut open_line = None;
    for cand in header_idx..std::cmp::min(header_idx + 3, lines.len()) {
        if lines[cand].1.contains('{') {
            open_line = Some(cand);
            break;
        }
    }
    let open_line = open_line?;
    let mut depth = 0i32;
    let mut started = false;
    for idx in open_line..lines.len() {
        for ch in brace_delta_chars(&lines[idx].1) {
            if ch == '{' {
                depth += 1;
                started = true;
            } else if ch == '}' {
                depth -= 1;
                if started && depth <= 0 {
                    // A one-line block (`if ($x) { f }`) leaves an empty body, so clamp
                    // the end to the start to keep the range well-formed.
                    let body_start = open_line + 1;
                    return Some((body_start, std::cmp::max(idx, body_start), idx));
                }
            }
        }
    }
    None
}

/// The characters of a line with quoted strings and comments blanked, so braces inside
/// a string or a `@{ ... }` quoted key do not disturb brace counting.
fn brace_delta_chars(line: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(line.len());
    let mut in_sq = false;
    let mut in_dq = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' && (in_sq || in_dq) {
            chars.next();
            out.push(' ');
            continue;
        }
        match c {
            '\'' if !in_dq => {
                in_sq = !in_sq;
                out.push(' ');
            }
            '"' if !in_sq => {
                in_dq = !in_dq;
                out.push(' ');
            }
            '{' | '}' if !in_sq && !in_dq => out.push(c),
            '#' if !in_sq && !in_dq => break,
            _ => out.push(if in_sq || in_dq { ' ' } else { c }),
        }
    }
    out
}

/// The first `$variable` that appears after a critical cmdlet name.
fn first_variable_after_cmdlet(lower: &str, cmdlets: &[&str]) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for cmd in cmdlets {
        if let Some(pos) = lower.find(cmd) {
            let rest = &lower[pos + cmd.len()..];
            if let Some(dollar) = rest.find('$') {
                let name: String = rest[dollar + 1..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':')
                    .collect();
                let name = name.rsplit(':').next().unwrap_or("").to_string();
                if !name.is_empty() && best.as_ref().map_or(true, |(p, _)| pos < *p) {
                    best = Some((pos, name));
                }
            }
        }
    }
    best.map(|(_, n)| n)
}

/// Apply, or negate, the facts a PowerShell condition establishes.
fn apply_ps_guard(cond: &str, positive: bool, env: &mut PsEnv) {
    let c = cond.trim();
    if c.is_empty() {
        return;
    }
    if let Some(inner) = c.strip_prefix('!') {
        apply_ps_guard(&strip_wrapping_parens(inner.trim()), !positive, env);
        return;
    }
    // PowerShell spells the negation both ways: `-not (Test-Path $p)` guards exactly
    // like `!(Test-Path $p)`.
    if let Some(inner) = c.strip_prefix("-not") {
        apply_ps_guard(&strip_wrapping_parens(inner.trim()), !positive, env);
        return;
    }
    // `-and` splits a true conjunction; `-or` splits a false disjunction.
    let parts = if positive {
        split_top_level(c, "-and")
    } else {
        split_top_level(c, "-or")
    };
    for part in parts {
        let p = strip_wrapping_parens(part.trim());
        if p.is_empty() {
            continue;
        }
        if let Some(v) = test_path_target(&p) {
            if positive {
                env.existing.insert(v);
            } else {
                env.existing.remove(&v);
            }
            continue;
        }
        if let Some((l, r)) = p.split_once("-ne") {
            let (l, r) = (l.trim(), r.trim());
            if positive && (r == "$null" || r == "''" || r == "\"\"") {
                if let Some(v) = l.strip_prefix('$') {
                    env.nulls.insert(v.to_lowercase(), NullState::NonNull);
                }
            }
            continue;
        }
        if p.split_once("-eq").is_some() {
            continue;
        }
        // `if ($x)` is PowerShell truthiness: false for `$null`, so the branch sees non-null.
        if positive {
            if let Some(v) = p.strip_prefix('$') {
                let name = v
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                if !name.is_empty() {
                    env.nulls.insert(name.to_lowercase(), NullState::NonNull);
                }
            }
        }
    }
}

/// Remove one balanced pair of enclosing parentheses, if the whole string is wrapped.
fn strip_wrapping_parens(s: &str) -> &str {
    let t = s.trim();
    if !t.starts_with('(') || !t.ends_with(')') {
        return t;
    }
    let mut depth = 0i32;
    for (idx, ch) in t.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return if idx == t.len() - 1 { &t[1..t.len() - 1] } else { t };
                }
            }
            _ => {}
        }
    }
    t
}

fn test_path_target(cond: &str) -> Option<String> {
    let c = cond.trim();
    let lower = c.to_lowercase();
    let pos = lower.find("test-path")?;
    let rest = c[pos + "test-path".len()..].trim_start();
    // `Test-Path -Path $x -PathType Leaf` or `Test-Path($x)`.
    let arg = if let Some(after) = rest.strip_prefix("-Path ").or_else(|| rest.strip_prefix("-path ")) {
        after.trim_start()
    } else {
        rest.trim_start_matches('(').trim_start()
    };
    let dollar = arg.find('$')?;
    let name: String = arg[dollar + 1..]
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
        .collect();
    if name.is_empty() {
        None
    } else {
        Some(name.to_lowercase())
    }
}

fn split_top_level<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        if depth <= 0 && s[i..].to_lowercase().starts_with(sep) {
            out.push(&s[start..i]);
            i += sep.len();
            start = i;
            continue;
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

/// Position of the assignment `=` in a statement, ignoring `==`, `+=`, `-eq`, ... .
fn assignment_position(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'=' {
            continue;
        }
        let next = bytes.get(i + 1).copied();
        let prev = i.checked_sub(1).map(|p| bytes[p]);
        if next == Some(b'=') || prev == Some(b'=') {
            return None;
        }
        if matches!(
            prev,
            Some(b'+') | Some(b'-') | Some(b'*') | Some(b'/') | Some(b'!') | Some(b'<') | Some(b'>')
        ) {
            return None;
        }
        return Some(i);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn analyze(src: &str) -> LangAudit {
        let funcs = extract_functions(src);
        let mut analyzer = PsAnalyzer::new("test.ps1".to_string(), false);
        let mut audit = LangAudit::new("powershell", Path::new("test.ps1"));
        for f in &funcs {
            analyzer.analyze_function(f, &mut audit);
        }
        audit
    }

    #[test]
    fn test_ps_command_injection() {
        let mut analyzer = PsAnalyzer::new("test.ps1".to_string(), false);
        let mut audit = LangAudit::new("powershell", Path::new("test.ps1"));
        analyzer.check_command_injection(1, "Invoke-Expression $cmd", &mut audit);
        assert_eq!(audit.findings.last().unwrap().class, "ps-command-injection");
    }

    #[test]
    fn test_ps_call_operator_is_not_injection() {
        let mut analyzer = PsAnalyzer::new("test.ps1".to_string(), false);
        let mut audit = LangAudit::new("powershell", Path::new("test.ps1"));
        analyzer.check_command_injection(1, "& $git @ArgumentList", &mut audit);
        assert!(audit.findings.is_empty());
        assert_eq!(analyzer.obligations_proved_safe, 1);
    }

    #[test]
    fn test_ps_null_deref() {
        let mut analyzer = PsAnalyzer::new("test.ps1".to_string(), false);
        let mut audit = LangAudit::new("powershell", Path::new("test.ps1"));
        let mut env = PsEnv::default();
        env.nulls.insert("obj".to_string(), NullState::MaybeNull);
        analyzer.check_null_deref(1, "$obj.Property", &env, &mut audit);
        assert_eq!(audit.findings.last().unwrap().class, "ps-null-deref");
    }

    #[test]
    fn test_ps_unchecked_error() {
        let mut analyzer = PsAnalyzer::new("test.ps1".to_string(), false);
        let mut audit = LangAudit::new("powershell", Path::new("test.ps1"));
        let env = PsEnv::default();
        analyzer.check_unchecked_error(1, "Get-Content file.txt", false, &env, &mut audit);
        assert_eq!(audit.findings.last().unwrap().class, "ps-unchecked-error");
    }

    #[test]
    fn test_ps_test_path_guard_proves_cmdlet_safe() {
        let mut analyzer = PsAnalyzer::new("test.ps1".to_string(), false);
        let mut audit = LangAudit::new("powershell", Path::new("test.ps1"));
        let mut env = PsEnv::default();
        apply_ps_guard("Test-Path -Path $ShimPath -PathType Leaf", true, &mut env);
        assert!(env.existing.contains("shimpath"), "{:?}", env.existing);
        analyzer.check_unchecked_error(1, "Remove-Item $shimPath", false, &env, &mut audit);
        assert!(audit.findings.is_empty());
        assert_eq!(analyzer.obligations_proved_safe, 1);
    }

    #[test]
    fn test_ps_early_exit_guard_inverts_condition() {
        let audit = analyze(
            "function f($p) {\n    if (!(Test-Path $p)) {\n        return\n    }\n    Remove-Item $p\n}\n",
        );
        assert!(
            audit.findings.is_empty(),
            "existence guard should make Remove-Item safe, got {:?}",
            audit.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
    }

    #[test]
    fn test_ps_elseif_chain_analyzed() {
        let audit = analyze(
            "function f($a, $p) {\n    if ($a -and (Test-Path -Path $p -PathType Leaf)) {\n        Remove-Item $p\n    } elseif (Test-Path -Path $p -PathType Leaf) {\n        Move-Item $p 'x'\n    }\n}\n",
        );
        assert!(
            audit.findings.is_empty(),
            "both branches are guarded by Test-Path, got {:?}",
            audit.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
    }

    #[test]
    fn test_ps_documentation_is_not_a_cmdlet_call() {
        let audit = analyze(
            "function f($p) {\n    <#\n    .SYNOPSIS\n        Mock Set-Content {}\n        Remove-Item $p\n    #>\n    $text = @\"\n    Set-Content -Path $p\n\"@\n    Remove-Item $p\n}\n",
        );
        let msgs: Vec<&str> = audit.findings.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(msgs.len(), 1, "only the real call is a finding: {msgs:?}");
        assert!(msgs[0].contains("Remove-Item $p"), "{msgs:?}");
    }

    #[test]
    fn test_ps_cmdlet_in_argument_position_is_not_a_call() {
        let audit = analyze(
            "function f($p) {\n    Mock Set-Content {}\n    Should -Invoke Set-Content -Exactly 1\n    Write-Host 'Get-Content is fine here'\n    Remove-Item $p\n}\n",
        );
        let msgs: Vec<&str> = audit.findings.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(msgs.len(), 1, "only the real call is a finding: {msgs:?}");
        assert!(msgs[0].contains("Remove-Item $p"), "{msgs:?}");
    }

    #[test]
    fn test_ps_created_path_is_proved_for_later_reads() {
        // The copy is guarded, so if execution continues the destination exists and the
        // read cannot fail on a missing path.
        let guarded = analyze(
            "function f($src, $dst) {\n    Copy-Item -Path $src -Destination $dst -ErrorAction Stop\n    $c = Get-Content $dst\n}\n",
        );
        assert!(
            guarded.findings.is_empty(),
            "a guarded copy creates its destination: {:?}",
            guarded.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: without the guard nothing is known about the destination, and
        // both the copy and the read stay findings.
        let unguarded = analyze(
            "function f($src, $dst) {\n    Copy-Item -Path $src -Destination $dst\n    $c = Get-Content $dst\n}\n",
        );
        assert_eq!(unguarded.findings.len(), 2, "{:?}", unguarded.findings.len());
        // Counter-probe: removing the path forgets the fact again.
        let removed = analyze(
            "function f($src, $dst) {\n    Copy-Item -Path $src -Destination $dst -ErrorAction Stop\n    Remove-Item $dst -ErrorAction Stop\n    $c = Get-Content $dst\n}\n",
        );
        assert_eq!(removed.findings.len(), 1, "{:?}", removed.findings.len());
        assert!(removed.findings[0].message.contains("Get-Content"), "{:?}", removed.findings[0].message);
    }

    #[test]
    fn test_ps_not_is_the_same_negation_as_bang() {
        let guarded = analyze(
            "function f($p) {\n    if (-not (Test-Path $p)) {\n        return\n    }\n    Remove-Item $p\n}\n",
        );
        assert!(
            guarded.findings.is_empty(),
            "`-not (Test-Path)` guards like `!(Test-Path)`: {:?}",
            guarded.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: the same negation without a terminating branch proves nothing.
        let open = analyze(
            "function f($p) {\n    if (-not (Test-Path $p)) {\n        Write-Host 'missing'\n    }\n    Remove-Item $p\n}\n",
        );
        assert_eq!(open.findings.len(), 1, "{:?}", open.findings.len());
    }

    #[test]
    fn test_ps_error_action_alias_counts_as_handling() {
        let audit = analyze(
            "function f($p) {\n    Remove-Item $p -EA Stop\n    Remove-Item $p -ErrorAction SilentlyContinue\n    Set-Content -Path $p -Value 'x' -ea:stop\n}\n",
        );
        assert!(
            audit.findings.is_empty(),
            "every -EA / -ErrorAction spelling is handling: {:?}",
            audit.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: without any of them the call is still a finding.
        let bare = analyze("function f($p) {\n    Remove-Item $p\n}\n");
        assert_eq!(bare.findings.len(), 1, "{:?}", bare.findings.len());
    }

    #[test]
    fn test_ps_childitem_loop_binds_existing_paths() {
        // Everything `Get-ChildItem` yields exists, so the loop variable names an
        // existing path and removing it cannot fail on a missing file.
        let guarded = analyze(
            "function Clean($dir) {\n    $files = Get-ChildItem -Path $dir -Filter '*.log'\n    foreach ($file in $files) {\n        Remove-Item -Path $file.FullName -Force\n    }\n}\n",
        );
        assert!(
            guarded.findings.is_empty(),
            "a Get-ChildItem loop binds existing paths: {:?}",
            guarded.findings.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        // Counter-probe: a loop over anything else proves nothing.
        let unknown = analyze(
            "function Clean($names) {\n    foreach ($file in $names) {\n        Remove-Item -Path $file.FullName -Force\n    }\n}\n",
        );
        assert_eq!(unknown.findings.len(), 1, "{:?}", unknown.findings.len());
        // Counter-probe: re-assigning the collection forgets where it came from.
        let reassigned = analyze(
            "function Clean($dir, $other) {\n    $files = Get-ChildItem -Path $dir\n    $files = $other\n    foreach ($file in $files) {\n        Remove-Item -Path $file.FullName -Force\n    }\n}\n",
        );
        assert_eq!(reassigned.findings.len(), 1, "{:?}", reassigned.findings.len());
    }
}
