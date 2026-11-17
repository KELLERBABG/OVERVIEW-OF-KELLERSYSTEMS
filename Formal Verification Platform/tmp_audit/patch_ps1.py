import io, sys

P = 'src/powershell/mod.rs'
with io.open(P, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')


def sub(old, new, count=1):
    global s
    if s.count(old) != count:
        print('FAIL count=%d for %r' % (s.count(old), old[:80]))
        sys.exit(1)
    s = s.replace(old, new)


# ---------------------------------------------------------------------------
# 1) Nicht-Code (Kommentare, Here-Strings) ist kein Code
# ---------------------------------------------------------------------------
NON_CODE = r'''
/// Blank out everything that is not code, keeping the line count (and therefore every
/// line number) intact: block comments (`<# ... #>`), here-string bodies (`@" ... "@`
/// and `@' ... '@`) and `#` comments outside quotes. A command inside a `.SYNOPSIS`
/// block is documentation, not an invocation; without this the examples in the help
/// text of a module were reported as unchecked cmdlet calls.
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
        // A here-string opener ends the line with `@"` or `@'` and must be the last
        // token on it (PowerShell requires the terminator to start a line).
        if trimmed.ends_with("@\"") || trimmed.ends_with("@'") {
            here_end = Some(if trimmed.ends_with("@\"") { "\"@" } else { "'@" });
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
    // Keep the text that was dropped invisible but preserved in length is not needed:
    // the statement text is only ever shown, never indexed by byte offset.
    kept.trim_end().to_string()
}

/// The commands a statement really invokes: the first word of the statement and of every
/// pipeline segment (`|`), and the right-hand side of an assignment, a brace or a
/// subexpression. `Mock Set-Content {}` declares a mock, `Should -Invoke Set-Content`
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
                // `$x = …` starts a new command after the assignment; a bare `$x` is a
                // value, not a command.
                let mut name = String::new();
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_alphanumeric() || n == '_' || n == ':' {
                        name.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let _ = name;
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
        if matches!(c, '|' | ';' | '{' | '}' | '(' | '&') {
            expect = true;
        } else if c == '=' {
            expect = true;
        }
    }
    tokens
}
'''

sub(
    "pub fn extract_functions(src: &str) -> Vec<PsFunc> {",
    NON_CODE.strip('\n') + "\n\npub fn extract_functions(src: &str) -> Vec<PsFunc> {",
)

# audit_path: analyse the stripped source
sub(
    """        let has_eap_stop = src.contains("$ErrorActionPreference = 'Stop'")
            || src.contains("$ErrorActionPreference = \\"Stop\\"");""",
    """        let src = strip_non_code(&src);
        let lowered = src.to_lowercase();
        let has_eap_stop = lowered.contains("$erroractionpreference")
            && lowered
                .split("$erroractionpreference")
                .skip(1)
                .any(|rest| rest.trim_start().starts_with('=') && rest.to_lowercase().contains("'stop'")
                    || rest.trim_start().starts_with('=') && rest.contains("\\"stop\\""));""",
)

# ---------------------------------------------------------------------------
# 2) `-not` ist `!`
# ---------------------------------------------------------------------------
sub(
    """    if let Some(inner) = c.strip_prefix('!') {
        apply_ps_guard(&strip_wrapping_parens(inner.trim()), !positive, env);
        return;
    }""",
    """    if let Some(inner) = c.strip_prefix('!') {
        apply_ps_guard(&strip_wrapping_parens(inner.trim()), !positive, env);
        return;
    }
    // PowerShell spells the negation both ways; `-not (Test-Path $p)` guards exactly like
    // `!(Test-Path $p)`.
    if let Some(inner) = c.strip_prefix("-not ").or_else(|| c.strip_prefix("-not(")) {
        let inner = if c.starts_with("-not(") {
            format!("({inner}")
        } else {
            inner.to_string()
        };
        apply_ps_guard(&strip_wrapping_parens(inner.trim()), !positive, env);
        return;
    }""",
)
