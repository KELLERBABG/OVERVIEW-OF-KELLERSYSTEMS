import io, sys

P = 'src/powershell/mod.rs'
with io.open(P, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')


def sub(old, new, count=1):
    global s
    if s.count(old) != count:
        print('FAIL count=%d for %r' % (s.count(old), old[:90]))
        sys.exit(1)
    s = s.replace(old, new)


NON_CODE = r'''/// Blank out everything that is not code, keeping the line count (and therefore every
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

/// `-ErrorAction Stop` in every spelling PowerShell accepts, including the `-EA` alias
/// and the `-ErrorAction:Stop` / `-ErrorAction=Stop` forms.
fn error_action_stops(lower: &str) -> bool {
    for pat in ["-erroraction", "-ea"] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(pat) {
            let start = from + pos + pat.len();
            let rest = lower[start..].trim_start_matches([':', '=', ' ', '\t']);
            if rest.starts_with("stop") {
                return true;
            }
            from = start;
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

'''

sub(
    "pub fn extract_functions(src: &str) -> Vec<PsFunc> {",
    NON_CODE + "pub fn extract_functions(src: &str) -> Vec<PsFunc> {",
)

# --- audit_path: work on code only, robust EAP detection --------------------
sub(
    """        let has_eap_stop = src.contains("$ErrorActionPreference = 'Stop'")
            || src.contains("$ErrorActionPreference = \\"Stop\\"");""",
    """        let src = strip_non_code(&src);
        let has_eap_stop = sets_eap_stop(&src);""",
)

# --- check_unchecked_error: command position, -EA alias, creator flow -------
OLD_CHECK = '''    fn check_unchecked_error(
        &mut self,
        line_no: usize,
        stmt: &str,
        in_try: bool,
        env: &PsEnv,
        audit: &mut LangAudit,
    ) {
        let lower = stmt.to_lowercase();
        let critical_cmdlets = [
            "get-content",
            "set-content",
            "remove-item",
            "copy-item",
            "move-item",
            "invoke-webrequest",
            "invoke-restmethod",
        ];
        let is_critical = critical_cmdlets.iter().any(|c| lower.contains(c));
        if !is_critical {
            return;
        }
        // A path a preceding `Test-Path` guard proved exists cannot make the cmdlet
        // fail, so a missing `-ErrorAction` is not an unchecked error there.
        let guarded_exists = first_variable_after_cmdlet(&lower, &critical_cmdlets)
            .map(|v| env.existing.contains(&v))
            .unwrap_or(false);
        if self.eap_stop || in_try || lower.contains("-erroraction") || guarded_exists {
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
'''

NEW_CHECK = '''    /// True when the statement carries its own error handling: a stopping
    /// `-ErrorAction` (any spelling, `-EA` included), being lexically inside a `try`,
    /// a file-level `$ErrorActionPreference = 'Stop'`, or a path a preceding guard
    /// proved to exist.
    fn statement_is_guarded(&self, stmt: &str, in_try: bool, env: &PsEnv) -> bool {
        let lower = stmt.to_lowercase();
        self.eap_stop
            || in_try
            || error_action_stops(&lower)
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
'''

sub(OLD_CHECK, NEW_CHECK)

# --- analyze_statement: apply the file-existence facts ----------------------
sub(
    """        self.check_command_injection(*line_no, stmt, audit);
        self.check_null_deref(*line_no, stmt, env, audit);
        self.check_unchecked_error(*line_no, stmt, in_try, env, audit);
        *i += 1;""",
    """        self.check_command_injection(*line_no, stmt, audit);
        self.check_null_deref(*line_no, stmt, env, audit);
        self.check_unchecked_error(*line_no, stmt, in_try, env, audit);
        self.update_path_facts(stmt, in_try, env);
        *i += 1;""",
)

if crlf:
    s = s.replace('\n', '\r\n')
with io.open(P, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('powershell patched')
