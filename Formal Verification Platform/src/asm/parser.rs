//! Parser: converts assembly text into AST nodes and functions.
//!
//! Supports x86_64 (AT&T syntax and Intel syntax) and AArch64 syntax,
//! robustly handling GNU as / glibc assembly constructs:
//! - Block and line comments (/* ... */, //, #)
//! - Preprocessor directives (#include, #define, #ifdef, #endif)
//! - Register aliases (#define src x1)
//! - Assembler directives (.globl, .section, .cfi_*, .type, .align, etc.)
//! - Function demarcation (ENTRY(name), .type name, @function, labels, END(name))
//! - Complex operands (registers, immediates, memory [reg + disp], disp(base, index, scale))

use std::collections::HashMap;
use crate::asm::ast::{Arch, Function, Instruction, Operand, Reg};

/// Errors that can occur during parsing.
#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    UnknownMnemonic(String),
    BadOperand(String),
    BadRegister(String),
    BadImmediate(String),
    EmptyLine,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::UnknownMnemonic(m) => write!(f, "unknown mnemonic: {}", m),
            ParseError::BadOperand(o) => write!(f, "bad operand: {}", o),
            ParseError::BadRegister(r) => write!(f, "bad register: {}", r),
            ParseError::BadImmediate(i) => write!(f, "bad immediate: {}", i),
            ParseError::EmptyLine => write!(f, "empty line"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parser for assembly source text.
/// Register spellings that are valid in a GNU assembler for some other architecture and
/// impossible in x86_64/AArch64 AT&T or Intel syntax. 16-bit x86 names (`%sp`, `%bp`,
/// `%ip`, `%cs`, ...) are deliberately absent, so real x86 code is never rejected.
fn is_foreign_register(reg: &str) -> bool {
    let Some(rest) = reg.strip_prefix('%') else {
        return false;
    };
    if matches!(
        rest,
        "rp" | "dp" | "ret0" | "ret1" | "sar" | "psw" | "htab" | "fp" | "pc" | "ctr" | "lr"
            | "xer" | "v0" | "v1" | "ra" | "gp" | "at"
    ) {
        return true;
    }
    let mut chars = rest.chars();
    let (Some(head), Some(digit), None) = (chars.next(), chars.next(), chars.next()) else {
        return false;
    };
    if !digit.is_ascii_digit() {
        return false;
    }
    match head {
        'g' | 'o' | 'l' | 'i' | 'a' | 't' | 's' | 'd' | 'v' => true,
        // PowerPC/PA-RISC numbered registers; x86_64 only has %r8 and above.
        'r' => matches!(digit, '0'..='7'),
        _ => false,
    }
}

pub struct Parser {
    pub arch: Arch,
    aliases: HashMap<String, String>,
    next_offset: u64,
}

impl Parser {
    pub fn new(arch: Arch) -> Self {
        Self {
            arch,
            aliases: HashMap::new(),
            next_offset: 0,
        }
    }

    /// Evidence that the file uses the x86 stack ABI (return address pushed onto the
    /// stack). AT&T sources spell the stack-pointer registers `%rsp`/`%esp`, Intel ones
    /// `rsp`/`esp`; link-register ABIs (AArch64 `sp`/`x30`, MIPS `sp`/`ra`, Alpha/CSKY/
    /// RISC-V/m68k `sp`) never name them, so the vocabulary decides without guessing.
    pub fn stack_return_address_on_stack(content: &str) -> bool {
        for tok in content.split(|c: char| !(c.is_ascii_alphanumeric() || c == '%' || c == '_')) {
            if let Some(name) = tok.strip_prefix('%') {
                if matches!(
                    name,
                    "rsp" | "esp" | "rbp" | "ebp" | "rax" | "eax" | "rdi" | "edi" | "rsi" | "esi"
                ) {
                    return true;
                }
            } else if matches!(tok, "rsp" | "esp") {
                return true;
            }
        }
        false
    }

    /// Detect architecture from file path and content.
    pub fn detect_arch(path_str: &str, content: &str) -> Arch {
        let path_lower = path_str.to_ascii_lowercase();
        if path_lower.contains("aarch64") || path_lower.contains("arm64") {
            return Arch::AArch64;
        }
        if path_lower.contains("x86_64") || path_lower.contains("amd64") || path_lower.contains("x86") || path_lower.contains("i386") {
            return Arch::X86_64;
        }

        // Heuristic from content
        let mut aarch64_hints = 0;
        let mut x86_hints = 0;
        for line in content.lines().take(200) {
            let trimmed = line.trim();
            if trimmed.contains("%rax") || trimmed.contains("%rsp") || trimmed.contains("%rdi")
                || trimmed.contains("movq") || trimmed.contains("pushq") || trimmed.contains("popq") {
                x86_hints += 3;
            }
            if trimmed.contains("x0") || trimmed.contains("x1") || trimmed.contains("x29")
                || trimmed.contains("x30") || trimmed.contains("stp") || trimmed.contains("ldp")
                || trimmed.contains("w0") || trimmed.contains("cbnz") || trimmed.contains("cbz") {
                aarch64_hints += 3;
            }
        }

        if aarch64_hints > x86_hints {
            Arch::AArch64
        } else {
            Arch::X86_64
        }
    }

    /// Detect a source whose register vocabulary belongs to an instruction set this
    /// verifier does not model (PA-RISC, SPARC, MIPS, PowerPC, s390, m68k, ...). Such a
    /// file can be tokenised as x86_64 or AArch64, but every obligation derived from it
    /// would be an artefact of the mis-mapping, so it must not be audited.
    pub fn unsupported_isa(content: &str) -> Option<&'static str> {
        let mut hits = 0usize;
        for line in content.lines() {
            let code = match line.find(['#', ';']) {
                Some(p) => &line[..p],
                None => line,
            };
            let code = match code.find("//") {
                Some(p) => &code[..p],
                None => code,
            };
            for tok in code.split(|c: char| {
                c.is_whitespace() || c == ',' || c == '(' || c == ')' || c == ':' || c == '=' || c == '[' || c == ']'
            }) {
                if !tok.starts_with('%') || tok.len() < 3 {
                    continue;
                }
                let r = tok.to_ascii_lowercase();
                if is_foreign_register(&r) {
                    hits += 1;
                    if hits >= 3 {
                        return Some("non-x86_64/AArch64 instruction set");
                    }
                }
            }
        }
        None
    }

    /// Parse a complete assembly source file into a list of Functions.
    pub fn parse_file(arch: Arch, content: &str) -> (Vec<Function>, usize) {
        let mut parser = Self::new(arch);
        parser.parse_source(content)
    }

    /// Parse an assembly string into functions and return (functions, unparsed_lines_count).
    pub fn parse_source(&mut self, content: &str) -> (Vec<Function>, usize) {
        let cleaned_lines = Self::strip_comments_and_preprocess(content, &mut self.aliases);

        let mut functions: Vec<Function> = Vec::new();
        let mut current_func_name: Option<String> = None;
        let mut current_instructions: Vec<Instruction> = Vec::new();
        let mut current_start_line = 1;
        let mut unparsed_lines = 0;
        let mut macro_depth: usize = 0;

        for (line_no, line_text) in cleaned_lines {
            let line = line_text.trim();
            if line.is_empty() {
                continue;
            }

            // Track GNU as .macro ... .endm definitions and skip their unexpanded bodies
            let first_tok = line
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .next()
                .unwrap_or("");
            if first_tok.eq_ignore_ascii_case(".macro") {
                macro_depth += 1;
                continue;
            }
            if first_tok.eq_ignore_ascii_case(".endm") {
                macro_depth = macro_depth.saturating_sub(1);
                continue;
            }
            if macro_depth > 0 {
                continue;
            }

            // Check for function entry macros: ENTRY(name), ENTRY_PKEY(name), GLOBAL(name), EALIGN(name, ...), etc.
            if let Some(raw_name) = Self::extract_entry_macro(line) {
                let name = self
                    .aliases
                    .get(&raw_name)
                    .cloned()
                    .unwrap_or(raw_name);
                // Finalize previous function if non-empty
                if !current_instructions.is_empty() {
                    let prev_name = current_func_name.take().unwrap_or_else(|| "<toplevel>".into());
                    functions.push(Function {
                        name: prev_name,
                        instructions: std::mem::take(&mut current_instructions),
                        start_line: current_start_line,
                    });
                }
                current_func_name = Some(name);
                current_start_line = line_no;
                continue;
            }

            // Check for function end macros: END(name), ENDPROC(name), SYM_FUNC_END(name), PSEUDO_END(name), etc.
            if Self::is_end_macro(line) {
                if !current_instructions.is_empty() {
                    let name = current_func_name.take().unwrap_or_else(|| "<toplevel>".into());
                    functions.push(Function {
                        name,
                        instructions: std::mem::take(&mut current_instructions),
                        start_line: current_start_line,
                    });
                }
                continue;
            }

            // Check for assembler directive: .type name, @function
            if line.starts_with(".type") {
                if let Some((name, kind)) = line.strip_prefix(".type").and_then(|s| s.split_once(',')) {
                    let name = name.trim().trim_start_matches('@').trim();
                    if !name.is_empty()
                        && !kind.to_ascii_lowercase().contains("object")
                        && current_func_name.is_none()
                    {
                        current_func_name = Some(name.to_string());
                        current_start_line = line_no;
                    }
                }
                continue;
            }

            // Check for other directives starting with '.'
            if line.starts_with('.') {
                // e.g. .globl, .section, .align, .cfi_*, .size, .byte, etc.
                continue;
            }

            // Check for label: `label_name:`
            let mut remaining_code = line;
            if let Some((label_candidate, rest)) = line.split_once(':') {
                let lbl = label_candidate.trim();
                let is_macro_local = lbl.starts_with("L(") || lbl.starts_with("L (");
                // Check if label is a valid identifier or L(name) local label macro
                if !lbl.is_empty()
                    && (is_macro_local || !lbl.contains(' '))
                    && !lbl.contains('"')
                    && !lbl.contains('\'')
                {
                    // Check if it's a global / function label vs a local branch label
                    let is_local = lbl.starts_with(".L")
                        || is_macro_local
                        || lbl.chars().all(|c| c.is_ascii_digit());
                    if !is_local && !lbl.starts_with('.') {
                        // Start a new function if we didn't already have one, or if previous has instructions
                        if !current_instructions.is_empty() {
                            let name = current_func_name.take().unwrap_or_else(|| "<toplevel>".into());
                            functions.push(Function {
                                name,
                                instructions: std::mem::take(&mut current_instructions),
                                start_line: current_start_line,
                            });
                        }
                        current_func_name = Some(lbl.to_string());
                        current_start_line = line_no;
                    }
                    remaining_code = rest.trim();
                }
            }

            if remaining_code.is_empty() {
                continue;
            }

            // Parse one or more statements on this line (separated by ';')
            for stmt in Self::split_statements(remaining_code) {
                let s = stmt.trim();
                if s.is_empty() || s.starts_with('.') || Self::is_ignored_macro_or_directive(s) {
                    continue;
                }

                match self.parse_instruction(s, line_no) {
                    Ok(instr) => {
                        current_instructions.push(instr);
                    }
                    Err(_) => {
                        unparsed_lines += 1;
                    }
                }
            }
        }

        // Finalize last function
        if !current_instructions.is_empty() {
            let name = current_func_name.unwrap_or_else(|| "<toplevel>".into());
            functions.push(Function {
                name,
                instructions: current_instructions,
                start_line: current_start_line,
            });
        }

        (functions, unparsed_lines)
    }

    /// Split statements separated by ';', respecting quotes and brackets.
    fn split_statements(s: &str) -> Vec<&str> {
        let mut stmts = Vec::new();
        let mut start = 0;
        let mut in_quote = false;
        let mut bracket_depth = 0;
        let mut paren_depth = 0;

        for (i, c) in s.char_indices() {
            match c {
                '"' => in_quote = !in_quote,
                '[' if !in_quote => bracket_depth += 1,
                ']' if !in_quote && bracket_depth > 0 => bracket_depth -= 1,
                '(' if !in_quote => paren_depth += 1,
                ')' if !in_quote && paren_depth > 0 => paren_depth -= 1,
                ';' if !in_quote && bracket_depth == 0 && paren_depth == 0 => {
                    stmts.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        if start < s.len() {
            stmts.push(&s[start..]);
        }
        stmts
    }

    /// Extract macro call parameter, e.g. `ENTRY (foo)` -> `foo`, `EALIGN(strcmp, 5, 0)` -> `strcmp`.
    fn extract_macro_call(line: &str, macro_name: &str) -> Option<String> {
        let trimmed = line.trim().trim_end_matches(';').trim_end_matches(':').trim();
        let rest = trimmed.strip_prefix(macro_name)?;
        if !rest.starts_with('(') && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let after = rest.trim();
        let inner = after.strip_prefix('(')?.strip_suffix(')')?.trim();
        if inner.is_empty() {
            return None;
        }
        if let Some((outer_fn, rest_inner)) = inner.split_once('(') {
            if let Some(args_str) = rest_inner.strip_suffix(')') {
                let joined: String = args_str
                    .split(',')
                    .map(|p| p.trim().trim_matches('"'))
                    .collect::<Vec<_>>()
                    .join("");
                if !joined.is_empty() {
                    return Some(joined);
                }
            }
            let outer = outer_fn.trim();
            if !outer.is_empty() {
                return Some(outer.to_string());
            }
        }
        let first_arg = inner
            .split(',')
            .next()
            .unwrap_or(inner)
            .trim()
            .trim_matches('"');
        if !first_arg.is_empty() {
            Some(first_arg.to_string())
        } else {
            None
        }
    }

    fn extract_entry_macro(line: &str) -> Option<String> {
        for m in &[
            "ENTRY_TOCLESS",
            "ENTRY_PKEY",
            "ENTRY",
            "EALIGN",
            "GLOBAL",
            "LEAF",
            "LENTRY",
            "SYM_FUNC_START_LOCAL",
            "SYM_FUNC_START_WEAK",
            "SYM_FUNC_START",
            "WEAK",
            "DEF_FN",
        ] {
            if let Some(name) = Self::extract_macro_call(line, m) {
                return Some(name);
            }
        }
        None
    }

    fn is_end_macro(line: &str) -> bool {
        for m in &[
            "ENDPROC",
            "END_GEN_TB",
            "ENTRY_END",
            "PSEUDO_END_NOERRNO",
            "PSEUDO_END_ERRVAL",
            "PSEUDO_END",
            "SYSCALL_END_LABEL",
            "SYM_FUNC_END",
            "END",
        ] {
            if Self::extract_macro_call(line, m).is_some() {
                return true;
            }
        }
        false
    }

    fn is_ignored_macro_or_directive(stmt: &str) -> bool {
        let s = stmt.trim();
        let first = s
            .split(|c: char| c.is_whitespace() || c == '(' || c == ',')
            .next()
            .unwrap_or("");
        if first.is_empty() {
            return true;
        }
        let lower = first.to_ascii_lowercase();
        if lower.starts_with("cfi_")
            || lower.ends_with("_hidden_def")
            || lower.ends_with("_hidden_builtin_def")
            || lower.ends_with("_hidden_weak")
            || lower.ends_with("_hidden_ver")
            || lower.ends_with("_hidden_data_def")
            || lower.ends_with("_hidden_proto")
        {
            return true;
        }
        matches!(
            lower.as_str(),
            "weak_alias"
                | "strong_alias"
                | "weak_extern"
                | "hidden_def"
                | "hidden_weak"
                | "hidden_ver"
                | "versioned_symbol"
                | "compat_symbol"
                | "symbol_version"
                | "default_symbol_version"
                | "asm_size_directive"
                | "asm_type_directive"
                | "c_symbol_name"
                | "align"
                | "p2align"
                | "call_mcount"
                | "setup_pic_reg"
                | "load_pic_reg"
                | "end_init"
                | "end_fini"
                | "object_alias"
        )
    }

    /// Check whether a file that produced 0 parsed functions actually contains unparsed
    /// executable assembly instructions (ignoring preprocessor directives, comments,
    /// `.macro`..`.endm` definitions, and metadata/header-only files).
    pub fn has_unparsed_executable_code(_arch: Arch, content: &str, unparsed_lines: usize) -> bool {
        if unparsed_lines == 0 {
            return false;
        }
        let mut dummy_aliases = HashMap::new();
        let cleaned = Self::strip_comments_and_preprocess(content, &mut dummy_aliases);
        let mut macro_depth: usize = 0;
        let mut mnemonic_lines = 0usize;

        for (_line_no, line_text) in cleaned {
            let line = line_text.trim();
            if line.is_empty() {
                continue;
            }
            let first_tok = line
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .next()
                .unwrap_or("");
            if first_tok.eq_ignore_ascii_case(".macro") {
                macro_depth += 1;
                continue;
            }
            if first_tok.eq_ignore_ascii_case(".endm") {
                macro_depth = macro_depth.saturating_sub(1);
                continue;
            }
            if macro_depth > 0
                || line.starts_with('.')
                || Self::extract_entry_macro(line).is_some()
                || Self::is_end_macro(line)
                || Self::is_ignored_macro_or_directive(line)
            {
                continue;
            }
            let code = match line.split_once(':') {
                Some((_, rest)) => rest.trim(),
                None => line,
            };
            if code.is_empty() {
                continue;
            }
            let mnem = code
                .split(|c: char| c.is_whitespace() || c == ',')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(
                mnem.as_str(),
                "mov"
                    | "movq"
                    | "movl"
                    | "ret"
                    | "push"
                    | "pushq"
                    | "pop"
                    | "popq"
                    | "add"
                    | "addq"
                    | "sub"
                    | "subq"
                    | "call"
                    | "jmp"
                    | "stp"
                    | "ldp"
                    | "bl"
            ) {
                mnemonic_lines += 1;
            }
        }

        mnemonic_lines > 0
    }

    /// Preprocess content: strips /* ... */ comments across lines, handles // and # comments,
    /// and extracts simple #define register aliases.
    fn strip_comments_and_preprocess(content: &str, aliases: &mut HashMap<String, String>) -> Vec<(usize, String)> {
        let mut result = Vec::new();
        let mut in_block_comment = false;
        let mut in_continuation = false;

        for (idx, raw_line) in content.lines().enumerate() {
            let line_no = idx + 1;
            let raw_continues = raw_line.trim_end().ends_with('\\');
            let mut line = raw_line.to_string();

            // Handle block comments across lines
            if in_block_comment {
                if let Some(end_idx) = line.find("*/") {
                    line = line[end_idx + 2..].to_string();
                    in_block_comment = false;
                } else {
                    if in_continuation && !raw_continues {
                        // Still inside a block comment opened during a macro continuation
                    }
                    continue;
                }
            }

            while let Some(start_idx) = line.find("/*") {
                if let Some(end_idx) = line[start_idx + 2..].find("*/") {
                    let actual_end = start_idx + 2 + end_idx + 2;
                    line.replace_range(start_idx..actual_end, " ");
                } else {
                    line.truncate(start_idx);
                    in_block_comment = true;
                    break;
                }
            }

            // Strip // comments
            if let Some(idx) = line.find("//") {
                line.truncate(idx);
            }

            let trimmed = line.trim();
            let line_continues =
                raw_continues || trimmed.ends_with('\\') || (in_continuation && in_block_comment);

            // Handle multi-line macro continuation
            if in_continuation {
                if !line_continues {
                    in_continuation = false;
                }
                continue;
            }

            // Check for preprocessor line starting with '#'
            if trimmed.starts_with('#') {
                if raw_continues || trimmed.ends_with('\\') {
                    in_continuation = true;
                }

                // Check for `#define NAME VALUE` or `#undef NAME`
                let after_hash = trimmed.strip_prefix('#').unwrap().trim();
                if let Some(rest) = after_hash.strip_prefix("undef") {
                    if rest.starts_with(char::is_whitespace) {
                        let name = rest.trim();
                        aliases.remove(name);
                    }
                } else if let Some(rest) = after_hash.strip_prefix("define") {
                    if rest.starts_with(char::is_whitespace) {
                        let clean_rest = rest.trim().trim_end_matches('\\').trim();
                        let parts: Vec<&str> = clean_rest.split_whitespace().collect();
                        if parts.len() == 2 && !parts[0].contains('(') {
                            let name = parts[0].trim();
                            let val = parts[1].trim();
                            // Record if val looks like a register (e.g. x0, %rax, rdi, sp)
                            if val.starts_with('%')
                                || val.starts_with('x')
                                || val.starts_with('w')
                                || val.starts_with('r')
                                || Reg::parse(Arch::X86_64, val).is_some()
                                || Reg::parse(Arch::AArch64, val).is_some()
                            {
                                aliases.insert(name.to_string(), val.to_string());
                            }
                        }
                    }
                }
                continue;
            }

            // In x86 assembly, '#' can also be an inline comment delimiter if preceded by space
            // In AArch64, '#' introduces immediates (e.g. #16), so only strip '#' if not followed by a number/sign
            if let Some(hash_pos) = line.find('#') {
                let rest_after_hash = &line[hash_pos + 1..].trim_start();
                let is_imm = !rest_after_hash.is_empty()
                    && (rest_after_hash.starts_with(|c: char| c.is_ascii_digit())
                        || rest_after_hash.starts_with('-')
                        || rest_after_hash.starts_with('+'));
                if !is_imm {
                    line.truncate(hash_pos);
                }
            }

            let trimmed_final = line.trim().to_string();
            result.push((line_no, trimmed_final));
        }

        result
    }

    /// Parse a single instruction string into an AST node.
    pub fn parse_instruction(&mut self, text: &str, line_no: usize) -> Result<Instruction, ParseError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(ParseError::EmptyLine);
        }

        // Split mnemonic from operands at first whitespace
        let (mnemonic, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((m, r)) => (m.to_ascii_lowercase(), r.trim()),
            None => (trimmed.to_ascii_lowercase(), ""),
        };

        let operands = if rest.is_empty() {
            Vec::new()
        } else {
            self.parse_operands_str(rest)?
        };

        let instr = Instruction {
            arch: self.arch,
            mnemonic,
            operands,
            offset: self.next_offset,
            line: line_no,
            raw: trimmed.to_string(),
        };
        self.next_offset += 4;
        Ok(instr)
    }

    /// Parse operands string separated by commas, respecting brackets and parentheses.
    fn parse_operands_str(&self, rest: &str) -> Result<Vec<Operand>, ParseError> {
        let mut ops = Vec::new();
        let mut start = 0;
        let mut bracket_depth = 0;
        let mut paren_depth = 0;
        let mut brace_depth = 0;

        for (i, c) in rest.char_indices() {
            match c {
                '[' => bracket_depth += 1,
                ']' if bracket_depth > 0 => bracket_depth -= 1,
                '(' => paren_depth += 1,
                ')' if paren_depth > 0 => paren_depth -= 1,
                '{' => brace_depth += 1,
                '}' if brace_depth > 0 => brace_depth -= 1,
                ',' if bracket_depth == 0 && paren_depth == 0 && brace_depth == 0 => {
                    let part = rest[start..i].trim();
                    if !part.is_empty() {
                        ops.push(self.parse_single_operand(part)?);
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        if start < rest.len() {
            let part = rest[start..].trim();
            if !part.is_empty() {
                ops.push(self.parse_single_operand(part)?);
            }
        }
        Ok(ops)
    }

    /// Parse a single operand token.
    pub fn parse_single_operand(&self, raw: &str) -> Result<Operand, ParseError> {
        let mut s = raw.trim();

        // Strip AArch64 curly braces e.g. {vdata.16b}
        if let Some(inner) = s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            s = inner.trim();
        }

        // Apply preprocessor aliases (including %ALIAS in AT&T syntax)
        let resolved: String;
        let s = if let Some(alias) = self.aliases.get(s) {
            resolved = alias.clone();
            resolved.as_str()
        } else if let Some(alias) = s.strip_prefix('%').and_then(|bare| self.aliases.get(bare)) {
            resolved = if alias.starts_with('%') {
                alias.clone()
            } else {
                format!("%{alias}")
            };
            resolved.as_str()
        } else {
            s
        };

        // Strip size prefixes in Intel syntax: "qword ptr", "dword ptr", "byte ptr", etc.
        let mut s_mem = s;
        for prefix in &["qword ptr", "dword ptr", "word ptr", "byte ptr", "xmmword ptr", "ymmword ptr", "ptr"] {
            if let Some(rest) = s_mem.strip_prefix(prefix) {
                s_mem = rest.trim();
                break;
            }
        }

        // 1. Bracketed memory operand: `[reg + disp]` or `[reg, #disp]`
        if let Some(inner) = s_mem.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            return self.parse_bracketed_mem(inner);
        }

        // Also handle AArch64 pre-indexed: `[sp, #-16]!`
        if s_mem.ends_with('!') && s_mem.contains('[') && s_mem.contains(']') {
            let trimmed_bang = s_mem.trim_end_matches('!');
            if let Some(inner) = trimmed_bang.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                return self.parse_bracketed_mem(inner);
            }
        }

        // 2. Parenthesized memory operand: AT&T syntax `disp(base, index, scale)` or `(base)`
        if s.contains('(') && s.ends_with(')') {
            return self.parse_att_mem(s);
        }

        // 3. Immediates
        // AT&T immediate: starts with '$'
        if let Some(imm_str) = s.strip_prefix('$') {
            return Self::parse_imm(imm_str).map(Operand::Imm);
        }
        // AArch64 immediate: starts with '#'
        if let Some(imm_str) = s.strip_prefix('#') {
            return Self::parse_imm(imm_str).map(Operand::Imm);
        }
        // Bare integer / hex immediate
        if let Ok(val) = Self::try_parse_int(s) {
            return Ok(Operand::Imm(val));
        }

        // 4. Register
        if let Some(reg) = Reg::parse(self.arch, s) {
            return Ok(Operand::Reg(reg));
        }

        // 5. Label / Symbol fallback
        Ok(Operand::Label(s.to_string()))
    }

    /// Parse AT&T memory operand: `disp(base, index, scale)` or `(base)`.
    fn parse_att_mem(&self, s: &str) -> Result<Operand, ParseError> {
        let (disp_str, rest) = s.split_once('(').ok_or_else(|| ParseError::BadOperand(s.to_string()))?;
        let inner = rest.strip_suffix(')').ok_or_else(|| ParseError::BadOperand(s.to_string()))?;

        let disp = if disp_str.is_empty() {
            0
        } else {
            Self::try_parse_int(disp_str).unwrap_or(0)
        };

        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        let resolve_reg = |token: &str| -> Option<Reg> {
            Reg::parse(self.arch, token).or_else(|| {
                let key = token.strip_prefix('%').unwrap_or(token);
                self.aliases
                    .get(key)
                    .and_then(|mapped| Reg::parse(self.arch, mapped))
            })
        };
        let base_reg = match parts.first() {
            Some(&b) if !b.is_empty() => {
                resolve_reg(b).ok_or_else(|| ParseError::BadRegister(b.to_string()))?
            }
            _ => Reg::RSP,
        };

        let index_reg = parts.get(1).and_then(|&idx| {
            if idx.is_empty() { None } else { resolve_reg(idx) }
        });

        let scale = parts.get(2).and_then(|&sc| {
            if sc.is_empty() { None } else { Self::try_parse_int(sc).ok() }
        }).unwrap_or(1);

        Ok(Operand::Mem {
            base: base_reg,
            disp,
            index: index_reg,
            scale,
        })
    }

    /// Parse bracketed memory operand: `[reg + disp]`, `[base + index*scale + disp]`,
    /// or `[reg, #disp]` / `[reg, idx, lsl #shift]`.
    fn parse_bracketed_mem(&self, inner: &str) -> Result<Operand, ParseError> {
        let inner = inner.trim();

        // AArch64 comma-separated format: `sp, #16`, `sp, x1`, or `sp, x1, lsl #3`
        if inner.contains(',') {
            let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
            let base_str = parts[0];
            let base = Reg::parse(self.arch, base_str)
                .ok_or_else(|| ParseError::BadRegister(base_str.to_string()))?;

            let mut disp: i64 = 0;
            let mut index: Option<Reg> = None;
            let mut scale: i64 = 1;

            if parts.len() > 1 {
                let p1 = parts[1];
                if let Some(d_str) = p1.strip_prefix('#') {
                    disp = Self::try_parse_int(d_str).unwrap_or(0);
                } else if let Ok(v) = Self::try_parse_int(p1) {
                    disp = v;
                } else if let Some(idx_reg) = Reg::parse(self.arch, p1) {
                    index = Some(idx_reg);
                }
            }

            if parts.len() > 2 {
                let p2 = parts[2].trim();
                let lower = p2.to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("lsl") {
                    let sh_str = rest.trim().trim_start_matches('#');
                    if let Ok(sh) = Self::try_parse_int(sh_str) {
                        if (0..=4).contains(&sh) {
                            scale = 1i64 << sh;
                        }
                    }
                }
            }

            return Ok(Operand::Mem {
                base,
                disp,
                index,
                scale,
            });
        }

        // Intel format: `[rsp]`, `[rsp + 16]`, `[rsp - 8]`, `[rsp + rcx*8 + 8]`, `[rax + rdx*4 - 4]`
        let normalized = inner.replace('-', "+-");
        let terms: Vec<&str> = normalized
            .split('+')
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect();

        if terms.len() > 1 || normalized.contains('*') {
            let mut base: Option<Reg> = None;
            let mut index: Option<Reg> = None;
            let mut scale: i64 = 1;
            let mut disp: i64 = 0;

            for term in terms {
                if let Some((a, b)) = term.split_once('*') {
                    let ta = a.trim();
                    let tb = b.trim();
                    if let Some(r) = Reg::parse(self.arch, ta) {
                        index = Some(r);
                        scale = Self::try_parse_int(tb).unwrap_or(1);
                    } else if let Some(r) = Reg::parse(self.arch, tb) {
                        index = Some(r);
                        scale = Self::try_parse_int(ta).unwrap_or(1);
                    }
                } else if let Ok(v) = Self::try_parse_int(term) {
                    disp = disp.saturating_add(v);
                } else if let Some(r) = Reg::parse(self.arch, term) {
                    if base.is_none() {
                        base = Some(r);
                    } else if index.is_none() {
                        index = Some(r);
                        scale = 1;
                    }
                } else {
                    return Err(ParseError::BadRegister(term.to_string()));
                }
            }

            if let Some(b) = base {
                return Ok(Operand::Mem {
                    base: b,
                    disp,
                    index,
                    scale,
                });
            }
        }

        // Just [reg]
        let base = Reg::parse(self.arch, inner)
            .ok_or_else(|| ParseError::BadRegister(inner.to_string()))?;
        Ok(Operand::Mem {
            base,
            disp: 0,
            index: None,
            scale: 1,
        })
    }

    /// Parse immediate value string.
    pub fn parse_imm(s: &str) -> Result<i64, ParseError> {
        Self::try_parse_int(s).map_err(|_| ParseError::BadImmediate(s.to_string()))
    }

    /// Try parsing an integer literal (decimal, hex `0x...`, negative `-...`).
    pub fn try_parse_int(s: &str) -> Result<i64, ()> {
        let s = s.trim();
        if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            i64::from_str_radix(hex, 16).map_err(|_| ())
        } else if let Some(hex) = s.strip_prefix("-0x").or_else(|| s.strip_prefix("-0X")) {
            i64::from_str_radix(hex, 16).map(|v| -v).map_err(|_| ())
        } else if let Some(neg) = s.strip_prefix('-') {
            i64::from_str_radix(neg.trim(), 10).map(|v| -v).map_err(|_| ())
        } else if let Some(pos) = s.strip_prefix('+') {
            i64::from_str_radix(pos.trim(), 10).map_err(|_| ())
        } else {
            i64::from_str_radix(s, 10).map_err(|_| ())
        }
    }

    /// Parse a block of lines using a fresh Parser.
    pub fn parse_block(arch: Arch, text: &str) -> Result<Vec<Instruction>, ParseError> {
        let mut p = Self::new(arch);
        let mut instrs = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.starts_with("//") {
                continue;
            }
            instrs.push(p.parse_instruction(trimmed, i + 1)?);
        }
        Ok(instrs)
    }
}

impl Default for Parser {
    fn default() -> Self {
        Self::new(Arch::X86_64)
    }
}
