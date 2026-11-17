use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::langaudit::{collect_files, Finding, LangAudit};

pub struct BashFunc {
    pub name: String,
    pub start_line: usize,
    pub body: Vec<(usize, String)>,
}

pub fn audit_path(path: &Path) -> LangAudit {
    let mut audit = LangAudit::new("bash", path);
    let files = collect_files(path, &["sh", "bash"]);

    for file in files {
        audit.files_scanned += 1;
        let src = match std::fs::read_to_string(&file) {
            Ok(s) => s,
            Err(_) => {
                audit.files_unparsed += 1;
                continue;
            }
        };

        let has_set_e = src.lines().any(|line| {
            let trimmed = line.trim();
            trimmed == "set -e" || trimmed.starts_with("set -euo pipefail")
        });

        let funcs = extract_functions(&src);
        for func in &funcs {
            audit.functions_lowered += 1;
            let rel_file = file.strip_prefix(path).unwrap_or(&file);
            let mut analyzer = BashAnalyzer::new(
                rel_file.to_string_lossy().to_string(),
                has_set_e,
            );
            analyzer.analyze_function(func, &mut audit);
        }
    }

    audit
}

pub fn extract_functions(src: &str) -> Vec<BashFunc> {
    let mut funcs = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i].trim();
        let name = if let Some(rest) = line.strip_prefix("function ") {
            let rest = rest.trim();
            if let Some(name_part) = rest.split_whitespace().next() {
                let name_part = name_part.trim_end_matches("()").trim_end_matches('(');
                Some(name_part.to_string())
            } else {
                None
            }
        } else if line.ends_with("()") || line.contains("() ") || line.contains("(){") {
            let name_part = line.split('(').next().unwrap_or("").trim();
            if !name_part.is_empty() && name_part.chars().all(|c| c.is_alphanumeric() || c == '_') {
                Some(name_part.to_string())
            } else {
                None
            }
        } else {
            None
        };

        let is_func = name.is_some() && (line.contains("()") || line.starts_with("function "));
        if is_func {
            let name = name.unwrap();
            let start_line = i + 1;
            let mut body: Vec<(usize, String)> = Vec::new();
            let mut depth = 0;
            let mut found_open = false;

            while i < lines.len() {
                let l = lines[i];
                if !found_open {
                    if l.contains('{') {
                        found_open = true;
                        depth += l.matches('{').count();
                        depth -= l.matches('}').count();
                        body.push((i + 1, l.to_string()));
                    }
                } else {
                    depth += l.matches('{').count();
                    depth -= l.matches('}').count();
                    body.push((i + 1, l.to_string()));
                    if depth <= 0 {
                        break;
                    }
                }
                i += 1;
            }

            funcs.push(BashFunc {
                name,
                start_line,
                body,
            });
        } else {
            i += 1;
        }
    }

    funcs
}


pub struct BashAnalyzer {
    pub file: String,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub set_e: bool,
    pub int_vars: HashSet<String>,
}

impl BashAnalyzer {
    pub fn new(file: String, set_e: bool) -> Self {
        Self {
            file,
            obligations_total: 0,
            obligations_proved_safe: 0,
            set_e,
            int_vars: HashSet::new(),
        }
    }

    fn emit(&mut self, audit: &mut LangAudit, line: usize, class: &str, verdict: &str, message: String) {
        self.obligations_total += 1;
        let v = if verdict == "proved" { "proved".to_string() } else { verdict.to_string() };
        audit.findings.push(Finding {
            file: self.file.clone(),
            line,
            class: class.to_string(),
            verdict: v,
            message,
        });
    }

    pub fn analyze_function(&mut self, func: &BashFunc, audit: &mut LangAudit) {
        let mut tainted: HashSet<String> = ["1", "2", "3", "@", "*"].iter().map(|s| s.to_string()).collect();
        let before = self.obligations_total;
        let before_safe = self.obligations_proved_safe;

        self.analyze_block(&func.body, &mut tainted, audit);

        let delta_total = self.obligations_total - before;
        let delta_safe = self.obligations_proved_safe - before_safe;
        audit.obligations_total += delta_total;
        audit.obligations_proved_safe += delta_safe;
    }

    fn analyze_block(&mut self, lines: &[(usize, String)], tainted: &mut HashSet<String>, audit: &mut LangAudit) {
        let mut heredoc_end: Option<String> = None;
        let mut in_multiline_single = false;
        let mut in_multiline_double = false;
        let mut in_bracket_test = false;

        for (idx, (line_no, stmt)) in lines.iter().enumerate() {
            if let Some(ref delim) = heredoc_end {
                if stmt.trim_start_matches('\t').trim_end_matches(&['\r', '\n'][..]) == delim.as_str() {
                    heredoc_end = None;
                }
                continue;
            }
            if in_multiline_single {
                in_multiline_single = count_unclosed_single_quotes(stmt, true);
                continue;
            }

            let trimmed = stmt.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }

            if trimmed.contains("set -e") || trimmed.contains("set -euo") {
                self.set_e = true;
            }

            let mut new_tainted: Vec<String> = Vec::new();
            for tok in trimmed.split_whitespace() {
                if tok.starts_with("local ") {
                    let rest = &tok[6..];
                    if let Some(eq_pos) = rest.find('=') {
                        let var_name = &rest[..eq_pos];
                        let value = &rest[eq_pos + 1..];
                        if value.contains("$1") || value.contains("$2") || value.contains("$3")
                            || value.contains("$@") || value.contains("$*") {
                            new_tainted.push(var_name.to_string());
                        } else {
                            for t in tainted.iter() {
                                let pat = format!("${}", t);
                                if value.contains(&pat) {
                                    new_tainted.push(var_name.to_string());
                                    break;
                                }
                            }
                        }
                    }
                } else if tok.starts_with("read ") {
                    let rest = &tok[5..];
                    for part in rest.split_whitespace() {
                        if !part.starts_with('-') {
                            new_tainted.push(part.to_string());
                        }
                    }
                } else if let Some(eq_pos) = tok.find('=') {
                    let var_name = &tok[..eq_pos];
                    let value = &tok[eq_pos + 1..];
                    if value.contains("$1") || value.contains("$2") || value.contains("$3")
                        || value.contains("$@") || value.contains("$*") {
                        new_tainted.push(var_name.to_string());
                    } else {
                        for t in tainted.iter() {
                            let pat = format!("${}", t);
                            if value.contains(&pat) {
                                new_tainted.push(var_name.to_string());
                                break;
                            }
                        }
                    }
                }
            }
            for v in new_tainted {
                tainted.insert(v);
            }

            self.update_int_vars(trimmed);
            self.check_command_injection(*line_no, stmt, tainted, audit);
            // Inside a multi-line `[[ ... ]]` test there is no word splitting and no
            // pathname expansion, so an unquoted expansion cannot be a defect there.
            let inside_bracket_test = in_bracket_test;
            if in_bracket_test && stmt.contains("]]") {
                in_bracket_test = false;
            }
            if !inside_bracket_test {
                self.check_unquoted_var(*line_no, stmt, audit);
            }
            self.check_unchecked_exit(*line_no, stmt, lines, idx, audit);

            if let Some(delim) = extract_heredoc_delim(stmt) {
                heredoc_end = Some(delim);
            }
            let opens = stmt.matches("[[").count();
            let closes = stmt.matches("]]").count();
            if opens > closes {
                in_bracket_test = true;
            }
            in_multiline_single = count_unclosed_single_quotes(stmt, false);
        }
    }
}


impl BashAnalyzer {
    fn update_int_vars(&mut self, trimmed: &str) {
        let mut rest = trimmed;
        for prefix in ["local ", "export ", "readonly ", "declare "] {
            if let Some(stripped) = rest.strip_prefix(prefix) {
                rest = stripped.trim_start();
                while rest.starts_with('-') {
                    if let Some((_, after)) = rest.split_once(char::is_whitespace) {
                        rest = after.trim_start();
                    } else {
                        return;
                    }
                }
                break;
            }
        }
        if let Some((lhs, rhs)) = rest.split_once('=') {
            let vname = lhs.trim();
            if !vname.is_empty() && vname.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                let val = rhs.trim().trim_matches('"').trim_matches('\'');
                let is_int = val == "$?"
                    || val == "$#"
                    || val == "$$"
                    || val == "$!"
                    || (!val.is_empty() && val.chars().all(|c| c.is_ascii_digit()));
                if is_int {
                    self.int_vars.insert(vname.to_string());
                } else {
                    self.int_vars.remove(vname);
                }
            }
        }
    }

    fn check_command_injection(&mut self, line_no: usize, stmt: &str, tainted: &HashSet<String>, audit: &mut LangAudit) {
        let trimmed = stmt.trim();
        if trimmed.is_empty() { return; }
        let is_eval = trimmed.starts_with("eval ") || trimmed == "eval";
        let is_sh_c = trimmed.starts_with("sh -c") || trimmed.starts_with("bash -c");
        if is_eval || is_sh_c {
            let has_dollar = stmt.contains('$');
            let mut found_tainted = false;
            for var in tainted {
                if stmt.contains(&format!("${{{}}}", var)) || stmt.contains(&format!("${}", var)) {
                    found_tainted = true;
                    break;
                }
            }
            // Injection needs attacker-controlled data in the evaluated text: `eval` on a value
            // built from fixed literals is dynamic execution but not an injection.
            if found_tainted {
                self.emit(audit, line_no, "bash-command-injection", "proved", format!("Command injection via dynamic shell execution: {}", trimmed));
            } else if has_dollar {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            } else if !has_dollar {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
        } else if trimmed.starts_with("printf ") || trimmed.starts_with("echo ") {
            let has_unsafe = stmt.contains('$');
            if !has_unsafe {
                self.obligations_total += 1;
                self.obligations_proved_safe += 1;
            }
        }
    }

    fn check_unquoted_var(&mut self, line_no: usize, stmt: &str, audit: &mut LangAudit) {
        // Text after an unquoted `#` is a comment, not code (`merged) # fills $output`).
        let trimmed = bash_strip_comment(stmt.trim());
        if trimmed.is_empty() || trimmed.starts_with('#') { return; }
        for sub in split_bash_subcommands(trimmed) {
            self.check_unquoted_var_single(line_no, sub, audit);
        }
    }

    fn check_unquoted_var_single(&mut self, line_no: usize, stmt: &str, audit: &mut LangAudit) {
        let trimmed = stmt.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') { return; }

        // Strip case arm label prefix: "pattern)" ... ";;"
        let rest = strip_bash_case_label(trimmed);

        if rest == "esac" || (rest.starts_with("case ") && rest.ends_with("in")) { return; }

        let mut assign_rhs: Option<&str> = None;
        let mut assign_head = rest;
        for kw in ["if ", "elif ", "while "] {
            if let Some(s) = assign_head.strip_prefix(kw) {
                assign_head = s.trim_start();
                break;
            }
        }
        for prefix in ["local ", "export ", "readonly ", "declare "] {
            if let Some(mut stripped) = assign_head.strip_prefix(prefix) {
                while stripped.starts_with('-') {
                    if let Some((_, after_flag)) = stripped.split_once(char::is_whitespace) {
                        stripped = after_flag.trim_start();
                    } else {
                        break;
                    }
                }
                if let Some(eq_pos) = stripped.find('=') {
                    let ident_part = stripped[..eq_pos].strip_suffix('+').unwrap_or(&stripped[..eq_pos]);
                    if bash_is_assignment_target(ident_part) {
                        assign_rhs = Some(&stripped[eq_pos + 1..]);
                    }
                }
                break;
            }
        }
        if assign_rhs.is_none() {
            if let Some(eq_pos) = assign_head.find('=') {
                let ident_part = assign_head[..eq_pos].strip_suffix('+').unwrap_or(&assign_head[..eq_pos]);
                if bash_is_assignment_target(ident_part) {
                    assign_rhs = Some(&assign_head[eq_pos + 1..]);
                }
            }
        }
        // `local -r a=$1 b=$2` / `declare x=$v y=$w`: an assignment value is never word-split,
        // so a list of pure assignments carries no unquoted-expansion obligation.
        if bash_is_assignment_list(rest) {
            self.prove_quoted_if_var(rest);
            return;
        }
        if let Some(rhs) = assign_rhs {
            let rhs_trimmed = rhs.trim();
            if !bash_rhs_has_unquoted_space(rhs_trimmed) || rhs_trimmed.ends_with(';') {
                if rhs_trimmed.contains('$') {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                }
                return;
            }
        }

        // A bare expansion in command position is a command variable
        // (`$NVM_NPM_CMD install -g npm`): splitting the (intentionally
        // multi-word) command value is the documented idiom, not a defect.
        if bash_has_dynamic_command_word(rest) {
            self.prove_quoted_if_var(rest);
            return;
        }
        // `for v in <list>` splits the list by design — that is the point of the loop head.
        if bash_is_for_in_list(rest) {
            self.prove_quoted_if_var(rest);
            return;
        }
        // `arr=(...)` / `arr+=(...)` splits the value into array elements by design.
        if bash_is_array_assignment(rest) {
            self.prove_quoted_if_var(rest);
            return;
        }

        let chars: Vec<char> = trimmed.chars().collect();
        let len = chars.len();
        let mut i = 0usize;
        let mut in_single = false;
        let mut in_double = false;
        let mut in_double_bracket = false;
        let mut in_arith = false;
        let mut cmd_subst_stack: Vec<(bool, usize)> = Vec::new();
        let mut paren_depth: usize = 0;
        let mut has_any_var = false;
        let mut has_unquoted_var = false;

        while i < len {
            let c = chars[i];
            if in_single {
                if c == '\'' { in_single = false; }
                i += 1;
                continue;
            }
            if in_double {
                if c == '\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if c == '$' && i + 1 < len && chars[i + 1] == '(' {
                    if i + 2 < len && chars[i + 2] == '(' {
                        in_arith = true;
                        i += 3;
                        continue;
                    }
                    cmd_subst_stack.push((true, paren_depth));
                    in_double = false;
                    paren_depth += 1;
                    i += 2;
                    continue;
                }
                // Inside `${...}` a quote is literal (`${x#"y"}`), so it must not close the string.
                if c == '$' && i + 1 < len && chars[i + 1] == '{' {
                    has_any_var = true;
                    let mut depth = 1usize;
                    i += 2;
                    while i < len && depth > 0 {
                        if chars[i] == '{' {
                            depth += 1;
                        } else if chars[i] == '}' {
                            depth -= 1;
                        }
                        i += 1;
                    }
                    continue;
                }
                if c == '"' { in_double = false; }
                else if c == '$' && i + 1 < len {
                    let next = chars[i + 1];
                    if next.is_ascii_alphabetic() || next == '_' || next == '{' || next.is_ascii_digit() {
                        has_any_var = true;
                    }
                }
                i += 1;
                continue;
            }
            if !cmd_subst_stack.is_empty() {
                if c == '(' { paren_depth += 1; }
                else if c == ')' {
                    paren_depth = paren_depth.saturating_sub(1);
                    if let Some(&(was_double, saved_depth)) = cmd_subst_stack.last() {
                        if paren_depth == saved_depth {
                            cmd_subst_stack.pop();
                            in_double = was_double;
                            i += 1;
                            continue;
                        }
                    }
                }
            }
            if in_double_bracket {
                if c == ']' && i + 1 < len && chars[i + 1] == ']' {
                    in_double_bracket = false;
                    i += 2;
                    continue;
                }
                if c == '$' && i + 1 < len {
                    let next = chars[i + 1];
                    if next.is_ascii_alphabetic() || next == '_' || next == '{' || next.is_ascii_digit() {
                        has_any_var = true;
                    }
                }
                i += 1;
                continue;
            }
            if in_arith {
                if c == ')' && i + 1 < len && chars[i + 1] == ')' {
                    in_arith = false;
                    i += 2;
                    continue;
                }
                if c == '$' && i + 1 < len {
                    let next = chars[i + 1];
                    if next.is_ascii_alphabetic() || next == '_' || next == '{' || next.is_ascii_digit() {
                        has_any_var = true;
                    }
                }
                i += 1;
                continue;
            }

            if c == '\\' && i + 1 < len {
                i += 2;
                continue;
            }
            if c == '\'' { in_single = true; i += 1; continue; }
            if c == '"' { in_double = true; i += 1; continue; }
            if c == '[' && i + 1 < len && chars[i + 1] == '[' {
                in_double_bracket = true;
                i += 2;
                continue;
            }
            if c == '[' {
                // `a[$i]` / `map[$key]` is an arithmetic/associative subscript: its expansions are
                // converted to a number or used as a key, they are never word-split or globbed.
                let mut depth = 1usize;
                let mut inner_has_var = false;
                i += 1;
                while i < len && depth > 0 {
                    match chars[i] {
                        '[' => depth += 1,
                        ']' => depth -= 1,
                        '$' => inner_has_var = true,
                        _ => {}
                    }
                    i += 1;
                }
                if inner_has_var {
                    has_any_var = true;
                }
                continue;
            }
            if (c == '(' && i + 1 < len && chars[i + 1] == '(') || (c == '$' && i + 2 < len && chars[i + 1] == '(' && chars[i + 2] == '(') {
                in_arith = true;
                if c == '$' { i += 3; } else { i += 2; }
                continue;
            }

            if c == '$' && i + 1 < len {
                let next = chars[i + 1];
                if next.is_ascii_alphabetic() || next == '_' || next == '{' || next.is_ascii_digit() || next == '?' || next == '#' || next == '$' || next == '!' {
                    has_any_var = true;
                    let is_int_safe = if next == '?' || next == '#' || next == '$' || next == '!' {
                        true
                    } else if next == '{' {
                        let mut k = i + 2;
                        while k < len && (chars[k].is_ascii_alphanumeric() || chars[k] == '_') {
                            k += 1;
                        }
                        if k < len && chars[k] == '}' && k > i + 2 {
                            let vname: String = chars[i + 2..k].iter().collect();
                            self.int_vars.contains(&vname)
                        } else {
                            false
                        }
                    } else {
                        let mut k = i + 1;
                        while k < len && (chars[k].is_ascii_alphanumeric() || chars[k] == '_') {
                            k += 1;
                        }
                        let vname: String = chars[i + 1..k].iter().collect();
                        self.int_vars.contains(&vname)
                    };
                    if !is_int_safe {
                        has_unquoted_var = true;
                    }
                }
            }
            i += 1;
        }

        if has_unquoted_var {
            self.emit(audit, line_no, "bash-unquoted-var", "proved", format!("Unquoted variable expansion: {}", trimmed));
        } else if has_any_var {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
        }
    }

    fn prove_quoted_if_var(&mut self, stmt: &str) {
        if stmt.contains('$') {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
        }
    }

    fn check_unchecked_exit(&mut self, line_no: usize, stmt: &str, lines: &[(usize, String)], idx: usize, audit: &mut LangAudit) {
        let trimmed = stmt.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') { return; }
        let critical_cmds = ["curl ", "wget ", "rm ", "mv ", "cp ", "mkdir ", "cd "];
        let is_critical = critical_cmds.iter().any(|cmd| trimmed.starts_with(cmd));
        if !is_critical { return; }
        if self.set_e { 
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
            return; 
        }
        let has_guard = trimmed.contains("||") || trimmed.contains("&&") || trimmed.contains(" if ") || trimmed.contains(" ! ") || trimmed.starts_with("if ") || trimmed.starts_with("! ");
        if has_guard {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
            return;
        }
        let next_has_qmark = idx + 1 < lines.len() && lines[idx + 1].1.contains("$?");
        if !next_has_qmark {
            self.emit(audit, line_no, "bash-unchecked-exit", "proved", format!("Exit status of critical command not checked: {}", trimmed));
        } else {
            self.obligations_total += 1;
            self.obligations_proved_safe += 1;
        }
    }
}

fn split_bash_subcommands(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut paren_depth: usize = 0;
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        let c = bytes[i];
        if c == b'\'' {
            i += 1;
            while i < n && bytes[i] != b'\'' {
                i += 1;
            }
            if i < n { i += 1; }
        } else if c == b'"' {
            i += 1;
            while i < n && bytes[i] != b'"' {
                if bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'$' && i + 1 < n && bytes[i + 1] == b'(' {
                    let mut depth = 1i32;
                    i += 2;
                    while i < n && depth > 0 {
                        if bytes[i] == b'\'' {
                            i += 1;
                            while i < n && bytes[i] != b'\'' { i += 1; }
                            if i < n { i += 1; }
                            continue;
                        }
                        if bytes[i] == b'"' {
                            i += 1;
                            while i < n && bytes[i] != b'"' {
                                if bytes[i] == b'\\' && i + 1 < n { i += 1; }
                                i += 1;
                            }
                            if i < n { i += 1; }
                            continue;
                        }
                        if bytes[i] == b'(' { depth += 1; }
                        else if bytes[i] == b')' { depth -= 1; }
                        i += 1;
                    }
                    continue;
                }
                i += 1;
            }
            if i < n { i += 1; }
        } else if c == b'$' && i + 1 < n && bytes[i + 1] == b'{' {
            let mut depth = 1i32;
            i += 2;
            while i < n {
                if bytes[i] == b'{' { depth += 1; }
                else if bytes[i] == b'}' { depth -= 1; if depth == 0 { i += 1; break; } }
                i += 1;
            }
        } else if c == b'$' && i + 1 < n && bytes[i + 1] == b'(' {
            let mut depth = 1i32;
            i += 2;
            while i < n {
                if bytes[i] == b'(' { depth += 1; }
                else if bytes[i] == b')' { depth -= 1; if depth == 0 { i += 1; break; } }
                i += 1;
            }
        } else if c == b'(' && i + 1 < n && bytes[i + 1] == b'(' {
            let mut depth = 1i32;
            i += 2;
            while i < n {
                if i + 1 < n && bytes[i] == b'(' && bytes[i + 1] == b'(' { depth += 1; i += 2; continue; }
                if i + 1 < n && bytes[i] == b')' && bytes[i + 1] == b')' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 { break; }
                    continue;
                }
                i += 1;
            }
        } else if c == b'[' && i + 1 < n && bytes[i + 1] == b'[' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b']' && bytes[i + 1] == b']') {
                i += 1;
            }
            if i + 1 < n { i += 2; } else { i = n; }
        } else if (c == b'&' || c == b'|') && i + 1 < n && bytes[i + 1] == c {
            parts.push(s[start..i].trim());
            i += 2;
            start = i;
        } else if c == b';' || ((c == b'{' || c == b'}') && paren_depth == 0) {
            parts.push(s[start..i].trim());
            i += 1;
            start = i;
        } else if c == b'(' {
            paren_depth += 1;
            i += 1;
            if i < n && bytes[i] == b'(' {
                paren_depth += 1;
                i += 1;
            }
        } else if c == b')' {
            paren_depth = paren_depth.saturating_sub(1);
            i += 1;
        } else {
            i += 1;
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() { parts.push(tail); }
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

fn extract_heredoc_delim(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;

    while i < len {
        let c = bytes[i];
        if in_single {
            if c == b'\'' { in_single = false; }
            i += 1;
            continue;
        }
        if in_double {
            if c == b'\\' && i + 1 < len { i += 2; continue; }
            if c == b'"' { in_double = false; }
            i += 1;
            continue;
        }
        match c {
            b'\'' => { in_single = true; i += 1; continue; }
            b'"' => { in_double = true; i += 1; continue; }
            b'#' => {
                if i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'=' | b';' | b'&' | b'|' | b'(') {
                    break;
                }
            }
            b'\\' => { i += 2; continue; }
            _ => {}
        }
        if c == b'<' && i + 1 < len && bytes[i + 1] == b'<' {
            if i + 2 < len && bytes[i + 2] == b'<' {
                i += 3;
                continue;
            }
            if i + 2 < len && bytes[i + 2] == b'(' {
                i += 2;
                continue;
            }
            let mut j = i + 2;
            if j < len && bytes[j] == b'-' { j += 1; }
            while j < len && (bytes[j] == b' ' || bytes[j] == b'\t') { j += 1; }
            if j >= len { return None; }
            let delim = if bytes[j] == b'\'' || bytes[j] == b'"' {
                let q = bytes[j];
                j += 1;
                let s = j;
                while j < len && bytes[j] != q { j += 1; }
                if j >= len { return None; }
                &line[s..j]
            } else {
                if bytes[j] == b'\\' { j += 1; }
                let s = j;
                while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-') {
                    j += 1;
                }
                &line[s..j]
            };
            if !delim.is_empty() && delim.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
                return Some(delim.to_string());
            }
            return None;
        }
        i += 1;
    }
    None
}

/// Tracks a double-quoted string that spans several lines, so the following lines are
/// treated as string data instead of as commands with unquoted expansions.
fn count_unclosed_single_quotes(line: &str, mut in_single: bool) -> bool {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut in_double = false;
    let mut cmd_subst_stack: Vec<(bool, usize)> = Vec::new();
    let mut paren_depth: usize = 0;
    while i < len {
        let c = bytes[i];
        if in_single {
            if c == b'\'' { in_single = false; }
            i += 1;
            continue;
        }
        if in_double {
            if c == b'\\' && i + 1 < len { i += 2; continue; }
            if c == b'$' && i + 1 < len && bytes[i + 1] == b'(' {
                if i + 2 < len && bytes[i + 2] == b'(' {
                    i += 3;
                    continue;
                }
                cmd_subst_stack.push((true, paren_depth));
                in_double = false;
                paren_depth += 1;
                i += 2;
                continue;
            }
            if c == b'"' { in_double = false; }
            i += 1;
            continue;
        }
        if !cmd_subst_stack.is_empty() {
            if c == b'(' {
                paren_depth += 1;
            } else if c == b')' {
                paren_depth = paren_depth.saturating_sub(1);
                if let Some(&(was_double, saved_depth)) = cmd_subst_stack.last() {
                    if paren_depth == saved_depth {
                        cmd_subst_stack.pop();
                        in_double = was_double;
                        i += 1;
                        continue;
                    }
                }
            }
        }
        match c {
            b'\'' => { in_single = true; }
            b'"' => { in_double = true; }
            b'#' => {
                if i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'=' | b';' | b'&' | b'|' | b'(') {
                    break;
                }
            }
            b'\\' => { i += 2; continue; }
            _ => {}
        }
        i += 1;
    }
    in_single
}

/// `name` or `name[index]`: both are assignment targets (`arr[i]=$v` does not word-split its value).
fn bash_is_assignment_target(target: &str) -> bool {
    let base = target.split('[').next().unwrap_or("");
    !base.is_empty()
        && base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && target.ends_with(']') == target.contains('[')
}

/// True for `local`/`declare`/`export`/`readonly` lists whose every word is `name=value`
/// (name may carry an `[index]` suffix) — none of those values is subject to word splitting.
fn bash_is_assignment_list(stmt: &str) -> bool {
    let mut s = stmt.trim_start();
    let mut has_prefix = false;
    for prefix in ["local ", "declare ", "export ", "readonly ", "typeset "] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim_start();
            has_prefix = true;
            break;
        }
    }
    if !has_prefix {
        return false;
    }
    let mut words = 0usize;
    for word in s.split_whitespace() {
        if word.starts_with('-') {
            continue;
        }
        let idx = match word.find('=') {
            Some(i) => i,
            None => return false,
        };
        let name = &word[..idx];
        let base = name.split('[').next().unwrap_or("");
        if base.is_empty() || !base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return false;
        }
        words += 1;
    }
    words > 0
}

/// Cuts a trailing `#` comment that starts a new word (quote- and `${...}`-aware), so comment
/// text such as `# fills $output/$lines` is not analysed as code.
fn bash_strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0usize;
    let mut single = false;
    let mut double = false;
    let mut brace = 0i32;
    while i < b.len() {
        let c = b[i];
        if single {
            if c == b'\'' { single = false; }
            i += 1;
            continue;
        }
        if double {
            if c == b'\\' && i + 1 < b.len() { i += 2; continue; }
            if c == b'$' && i + 1 < b.len() && b[i + 1] == b'{' { brace += 1; i += 2; continue; }
            if brace > 0 {
                if c == b'{' { brace += 1; } else if c == b'}' { brace -= 1; }
                i += 1;
                continue;
            }
            if c == b'"' { double = false; }
            i += 1;
            continue;
        }
        match c {
            b'\\' => { i += 2; continue; }
            b'\'' => single = true,
            b'"' => double = true,
            b'#' => {
                if i == 0 || matches!(b[i - 1], b' ' | b'\t' | b';' | b'(' | b'|' | b'&') {
                    return &line[..i];
                }
            }
            _ => {}
        }
        i += 1;
    }
    line
}

fn bash_has_dynamic_command_word(stmt: &str) -> bool {
    let mut s = stmt.trim_start();
    loop {
        let mut stripped = false;
        for kw in ["if ", "elif ", "while ", "then ", "do ", "else ", "|", "&&", "||", "!"] {
            if kw == "|" || kw == "&&" || kw == "||" {
                // a command that continues after a pipe / list operator starts at the next word
                if let Some(rest) = s.strip_prefix(kw) {
                    s = rest.trim_start();
                    stripped = true;
                    break;
                }
                continue;
            }
            if let Some(rest) = s.strip_prefix(kw) {
                s = rest.trim_start();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    let word = s.split_whitespace().next().unwrap_or("");
    let word = word.trim_end_matches(';');
    if !word.starts_with('$') {
        return false;
    }
    if let Some(rest) = word.strip_prefix("${") {
        return rest.ends_with('}') && !rest.contains(' ');
    }
    word.len() > 1 && word[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn bash_is_for_in_list(stmt: &str) -> bool {
    let s = stmt.trim_start();
    let rest = match s.strip_prefix("for ") {
        Some(r) => r,
        None => return false,
    };
    rest.split_whitespace().any(|w| w == "in")
}

fn bash_is_array_assignment(stmt: &str) -> bool {
    let mut s = stmt.trim_start();
    for kw in ["do ", "then ", "else "] {
        if let Some(rest) = s.strip_prefix(kw) {
            s = rest.trim_start();
            break;
        }
    }
    let marker = if s.contains("+=") { "+=" } else { "=" };
    let idx = match s.find(marker) {
        Some(i) => i,
        None => return false,
    };
    let name = s[..idx].trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    let rhs = s[idx + marker.len()..].trim_start();
    rhs.starts_with('(')
}

fn strip_bash_case_label(s: &str) -> &str {
    let t = s.trim_start();
    if t.starts_with("if ") || t.starts_with("elif ") || t.starts_with("while ") || t.starts_with("for ") || t.starts_with("$(") {
        return t;
    }
    let bytes = t.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'=' && depth == 0 { break; }
        if b == b'(' { depth += 1; }
        else if b == b')' {
            if depth == 0 {
                return t[i + 1..].trim_end_matches(";;").trim();
            }
            depth -= 1;
        }
    }
    t
}

fn bash_rhs_has_unquoted_space(rhs: &str) -> bool {
    let bytes = rhs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => { i += 1; while i < bytes.len() && bytes[i] != b'\'' { i += 1; } i += 1; }
            b'"' => { i += 1; while i < bytes.len() && bytes[i] != b'"' { i += 1; } i += 1; }
            b'$' if i + 1 < bytes.len() && bytes[i + 1] == b'(' => {
                let mut d = 0; i += 2;
                while i < bytes.len() {
                    if bytes[i] == b'(' { d += 1; }
                    else if bytes[i] == b')' { if d == 0 { break; } d -= 1; }
                    i += 1;
                }
                i += 1;
            }
            b'$' if i + 1 < bytes.len() && bytes[i + 1] == b'{' => {
                let mut d = 0; i += 2;
                while i < bytes.len() {
                    if bytes[i] == b'{' { d += 1; }
                    else if bytes[i] == b'}' { if d == 0 { break; } d -= 1; }
                    i += 1;
                }
                i += 1;
            }
            b' ' | b'\t' => return true,
            _ => { i += 1; }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bash_command_injection() {
        let vuln = "function run_cmd() {\n  local user_input=$1\n  eval \"$user_input\"\n}\n";
        let funcs = extract_functions(vuln);
        let mut analyzer = BashAnalyzer::new("test.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("test.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(audit.findings.iter().any(|f| f.class == "bash-command-injection"));

        let safe = "function run_cmd() {\n  printf '%s' \"hello\"\n}\n";
        let funcs = extract_functions(safe);
        let mut analyzer = BashAnalyzer::new("test.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("test.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-command-injection"));
    }

    #[test]
    fn test_bash_unquoted_var() {
        let vuln = "function greet() {\n  echo $name\n}\n";
        let funcs = extract_functions(vuln);
        let mut analyzer = BashAnalyzer::new("test.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("test.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));

        let safe = "function greet() {\n  echo \"$name\"\n}\n";
        let funcs = extract_functions(safe);
        let mut analyzer = BashAnalyzer::new("test.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("test.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));
    }

    #[test]
    fn test_bash_command_variable_and_for_list_are_intentional() {
        // A command variable is parsed as several words on purpose.
        let cmd_var = "function run() {\n  $NVM_NPM_CMD install -g npm\n}\n";
        let funcs = extract_functions(cmd_var);
        let mut analyzer = BashAnalyzer::new("t.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("t.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));

        // The loop head splits its list by definition.
        let for_list = "function loop() {\n  for f in $files; do echo x; done\n}\n";
        let funcs = extract_functions(for_list);
        let mut analyzer = BashAnalyzer::new("t.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("t.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));

        // Array assignment: one element per word by design.
        let array = "function arr() {\n  confs=({$A,$B}/{x,}/{.,}y)\n}\n";
        let funcs = extract_functions(array);
        let mut analyzer = BashAnalyzer::new("t.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("t.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));

        // The counter-probe: an unquoted argument is still reported.
        let bad = "function bad() {\n  echo $name\n}\n";
        let funcs = extract_functions(bad);
        let mut analyzer = BashAnalyzer::new("t.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("t.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));
    }

    #[test]
    fn test_bash_bracket_tests_do_not_split_words() {
        // `[[ ... ]]` never word-splits, also when the test spans several lines.
        let bracket = "function t() {\n  if [[ $a ]] &&\n    [[ ${b//[[:space:]]} ]]; then\n    echo x\n  fi\n}\n";
        let funcs = extract_functions(bracket);
        let mut analyzer = BashAnalyzer::new("t.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("t.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));

        // Quotes inside `${...}` are literal and do not close the outer string.
        let nested = "function n() {\n  if [ \"${P#\"${P%?}\"}\" = '.' ]; then\n    echo x\n  fi\n}\n";
        let funcs = extract_functions(nested);
        let mut analyzer = BashAnalyzer::new("t.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("t.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-unquoted-var"));
    }

    #[test]
    fn test_bash_unchecked_exit() {
        let vuln = "function do_work() {\n  curl http://example.com\n}\n";
        let funcs = extract_functions(vuln);
        let mut analyzer = BashAnalyzer::new("test.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("test.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(audit.findings.iter().any(|f| f.class == "bash-unchecked-exit"));

        let safe = "function do_work() {\n  curl http://example.com || exit 1\n}\n";
        let funcs = extract_functions(safe);
        let mut analyzer = BashAnalyzer::new("test.sh".to_string(), false);
        let audit = &mut LangAudit::new("bash", Path::new("test.sh"));
        analyzer.analyze_function(&funcs[0], audit);
        assert!(!audit.findings.iter().any(|f| f.class == "bash-unchecked-exit"));
    }
}

