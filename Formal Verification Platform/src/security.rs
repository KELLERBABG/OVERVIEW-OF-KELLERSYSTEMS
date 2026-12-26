//! Rust MIR security, secret-leak, and unsafe-surface analysis.
//!
//! Runs intra-procedurally over each function's optimized MIR (`Body<'tcx>`)
//! after the core arithmetic/bounds pass. Designed for high signal-to-noise:
//!
//! 1. **Command injection (`command-injection`)**: untrusted/tainted or
//!    dynamically formatted inputs reaching `std::process::Command::new`, or
//!    reaching `Command::arg`/`args` on a shell invocation (`sh`, `bash`,
//!    `cmd.exe`, `powershell`, etc.).
//! 2. **SQL injection (`sql-injection`)**: dynamically formatted or tainted
//!    strings passed to SQL execution sinks (`sqlx`, `rusqlite`, `postgres`,
//!    `diesel`, `mysql`, `sqlite`, `duckdb`, `libsql`, `sea_orm`).
//! 3. **Path traversal (`path-traversal`)**: untrusted or dynamically joined
//!    paths reaching `std::fs::*` sinks without canonicalization or containment
//!    sanitization (`canonicalize`, `starts_with`, `strip_prefix`, `file_name`).
//! 4. **Secret leaks (`secret-leak`)**: hardcoded credential/token/private-key
//!    literals in MIR constants, or secret-named locals flowing into logging,
//!    formatting, or panic sinks.
//! 5. **Unsafe surface audit (`unsafe-surface`)**: `WARN` when a safe `fn`
//!    invokes high-risk unchecked operations (`get_unchecked`, `from_raw_parts`,
//!    `from_utf8_unchecked`, `ptr::read`/`write`/`copy_nonoverlapping`,
//!    `transmute`) without a dominating local null/bounds guard.

use rustc_hir::def_id::DefId;
use rustc_middle::mir::{
    BasicBlock, Body, Const, ConstValue, Operand, Rvalue, StatementKind, TerminatorKind,
    VarDebugInfoContents,
};
use rustc_middle::ty::{self, TyCtxt, TypingEnv, TypingMode};
use rustc_span::DUMMY_SP;
use std::collections::{HashMap, HashSet};

use crate::types::VerificationEvent;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct LocalState {
    taint_source: Option<String>,
    is_dynamic_format: bool,
    path_joined: bool,
    path_sanitized: bool,
    const_str: Option<String>,
    is_shell_command: bool,
    is_secret_var: bool,
    /// Locals whose values were formatted into this `fmt::Arguments` / `String`.
    formatted_secret: Option<String>,
    /// True if this local has been checked with a comparison / `is_null` / bounds guard.
    has_guard: bool,
    /// Underlying local this reference/deref temporary borrows from, so path
    /// sanitization (`starts_with`, `strip_prefix`) propagates back to the owned `PathBuf`.
    origin: Option<usize>,
}

impl LocalState {
    fn merge_from(&mut self, other: &LocalState) -> bool {
        let mut changed = false;
        if self.taint_source.is_none() && other.taint_source.is_some() {
            self.taint_source = other.taint_source.clone();
            changed = true;
        }
        if !self.is_dynamic_format && other.is_dynamic_format {
            self.is_dynamic_format = true;
            changed = true;
        }
        if !self.path_joined && other.path_joined {
            self.path_joined = true;
            changed = true;
        }
        if !self.path_sanitized && other.path_sanitized {
            self.path_sanitized = true;
            changed = true;
        }
        if !self.is_shell_command && other.is_shell_command {
            self.is_shell_command = true;
            changed = true;
        }
        if !self.is_secret_var && other.is_secret_var {
            self.is_secret_var = true;
            changed = true;
        }
        if self.formatted_secret.is_none() && other.formatted_secret.is_some() {
            self.formatted_secret = other.formatted_secret.clone();
            changed = true;
        }
        if !self.has_guard && other.has_guard {
            self.has_guard = true;
            changed = true;
        }
        changed
    }
}

/// Analyze a single Rust MIR body for security, secret-leak, and unsafe-surface findings.
pub fn analyze_function<'tcx>(
    tcx: TyCtxt<'tcx>,
    def_id: DefId,
    mir: &Body<'tcx>,
    reachable: &HashSet<BasicBlock>,
    crate_name: &str,
    function_name: &str,
    file: &str,
    line: Option<u32>,
) -> Vec<VerificationEvent> {
    let mut events = Vec::new();
    let num_locals = mir.local_decls.len();
    let mut locals = vec![LocalState::default(); num_locals];

    // 1. Seed secret-named locals from MIR var_debug_info (excluding scalars/bools).
    let mut local_names: HashMap<usize, String> = HashMap::new();
    for info in &mir.var_debug_info {
        if let VarDebugInfoContents::Place(place) = &info.value {
            if place.projection.is_empty() {
                let idx = place.local.index();
                let name = info.name.as_str().to_string();
                let ty = mir.local_decls[place.local].ty;
                if is_secret_var_name(&name) && is_secret_carrier_ty(ty) {
                    locals[idx].is_secret_var = true;
                }
                local_names.entry(idx).or_insert(name);
            }
        }
    }

    // 2. Mark public function string/path parameters as external-input candidates.
    let is_public_fn = tcx.visibility(def_id).is_public();
    let mut public_param_locals = HashSet::new();
    if is_public_fn {
        for arg_local in mir.args_iter() {
            let ty = mir.local_decls[arg_local].ty;
            if is_string_or_path_ty(ty) {
                public_param_locals.insert(arg_local.index());
            }
        }
    }

    // 3. Scan constants for hardcoded secret literals (once per body, deduplicated by secret prefix).
    let mut seen_secrets = HashSet::new();
    for (bb, block_data) in mir.basic_blocks.iter_enumerated() {
        if !reachable.contains(&bb) {
            continue;
        }
        for stmt in &block_data.statements {
            if let StatementKind::Assign(box (_, rvalue)) = &stmt.kind {
                for op in rvalue_operands(rvalue) {
                    if let Some(s) = extract_const_str(tcx, op) {
                        if let Some(kind) = detect_hardcoded_secret(&s) {
                            let key = (bb, kind);
                            if seen_secrets.insert(key) {
                                events.push(make_event(
                                    crate_name,
                                    function_name,
                                    bb,
                                    "FAIL",
                                    "secret-leak",
                                    "hardcoded-secret",
                                    file,
                                    line,
                                    format!(
                                        "Hardcoded {kind} literal embedded in `{function_name}` ({bb:?})"
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
        }
        if let Some(term) = &block_data.terminator {
            if let TerminatorKind::Call { args, .. } | TerminatorKind::TailCall { args, .. } =
                &term.kind
            {
                for arg in args {
                    if let Some(s) = extract_const_str(tcx, &arg.node) {
                        if let Some(kind) = detect_hardcoded_secret(&s) {
                            let key = (bb, kind);
                            if seen_secrets.insert(key) {
                                events.push(make_event(
                                    crate_name,
                                    function_name,
                                    bb,
                                    "FAIL",
                                    "secret-leak",
                                    "hardcoded-secret",
                                    file,
                                    line,
                                    format!(
                                        "Hardcoded {kind} literal passed to call in `{function_name}` ({bb:?})"
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. Bounded intra-procedural taint & guard propagation (up to 4 passes over reachable blocks).
    for _pass in 0..4 {
        let mut changed = false;
        for (bb, block_data) in mir.basic_blocks.iter_enumerated() {
            if !reachable.contains(&bb) {
                continue;
            }
            for stmt in &block_data.statements {
                if let StatementKind::Assign(box (dest, rvalue)) = &stmt.kind {
                    let dst = dest.local.index();
                    changed |= propagate_rvalue(tcx, rvalue, dst, &mut locals);
                }
            }
            let Some(term) = &block_data.terminator else {
                continue;
            };
            match &term.kind {
                TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    ..
                } => {
                    let Some((callee_def_id, _)) = func.const_fn_def() else {
                        continue;
                    };
                    let callee_path = tcx.def_path_str(callee_def_id);
                    let dst = destination.local.index();
                    changed |= propagate_call(
                        tcx,
                        &callee_path,
                        args.iter().map(|a| &a.node).collect::<Vec<_>>().as_slice(),
                        dst,
                        &mut locals,
                        &public_param_locals,
                    );
                }
                TerminatorKind::SwitchInt { discr, .. } => {
                    if let Some(src) = operand_local(discr) {
                        if !locals[src].has_guard {
                            locals[src].has_guard = true;
                            changed = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }

    // 5. Evaluate sinks on reachable Call terminators.
    let fn_is_safe = !tcx.is_closure_like(def_id)
        && tcx.fn_sig(def_id).skip_binder().safety() == rustc_hir::Safety::Safe;
    let mut emitted_sinks: HashSet<(BasicBlock, &'static str)> = HashSet::new();

    for (bb, block_data) in mir.basic_blocks.iter_enumerated() {
        if !reachable.contains(&bb) {
            continue;
        }
        let Some(term) = &block_data.terminator else {
            continue;
        };
        let (func, args) = match &term.kind {
            TerminatorKind::Call { func, args, .. }
            | TerminatorKind::TailCall { func, args, .. } => (func, args),
            _ => continue,
        };
        let Some((callee_def_id, _)) = func.const_fn_def() else {
            continue;
        };
        let callee_path = tcx.def_path_str(callee_def_id);
        let arg_ops: Vec<&Operand<'tcx>> = args.iter().map(|a| &a.node).collect();

        // 5a. Command Injection
        if is_command_new(&callee_path) {
            if let Some(arg0) = arg_ops.first() {
                if let Some(reason) = taint_or_public_reason(arg0, &locals, &public_param_locals) {
                    if emitted_sinks.insert((bb, "command-injection")) {
                        events.push(make_event(
                            crate_name,
                            function_name,
                            bb,
                            "FAIL",
                            "command-injection",
                            "taint-flow",
                            file,
                            line,
                            format!(
                                "Untrusted/dynamic program passed to `{callee_path}` ({reason}) in `{function_name}` ({bb:?})"
                            ),
                        ));
                    }
                }
            }
        } else if is_command_arg_method(&callee_path) && arg_ops.len() >= 2 {
            let recv_is_shell = operand_local(arg_ops[0])
                .map(|l| locals[l].is_shell_command)
                .unwrap_or(false);
            if recv_is_shell {
                if let Some(reason) =
                    taint_or_public_reason(arg_ops[1], &locals, &public_param_locals)
                {
                    if emitted_sinks.insert((bb, "command-injection")) {
                        events.push(make_event(
                            crate_name,
                            function_name,
                            bb,
                            "FAIL",
                            "command-injection",
                            "taint-flow",
                            file,
                            line,
                            format!(
                                "Untrusted/dynamic argument passed to shell `{callee_path}` ({reason}) in `{function_name}` ({bb:?})"
                            ),
                        ));
                    }
                }
            }
        }

        // 5b. SQL Injection
        if is_sql_sink(&callee_path) {
            for arg in &arg_ops {
                if let Some(reason) = sql_taint_reason(arg, &locals) {
                    if emitted_sinks.insert((bb, "sql-injection")) {
                        events.push(make_event(
                            crate_name,
                            function_name,
                            bb,
                            "FAIL",
                            "sql-injection",
                            "taint-flow",
                            file,
                            line,
                            format!(
                                "Dynamic or untrusted SQL query passed to `{callee_path}` ({reason}) in `{function_name}` ({bb:?})"
                            ),
                        ));
                    }
                    break;
                }
            }
        }

        // 5c. Path Traversal (skip Cargo build scripts reading/writing OUT_DIR)
        if crate_name != "build_script_build" && !file.ends_with("build.rs") {
            if let Some(path_arg_idx) = fs_path_arg_index(&callee_path) {
                if let Some(path_arg) = arg_ops.get(path_arg_idx) {
                    if let Some(reason) = path_traversal_reason(path_arg, &locals) {
                        if emitted_sinks.insert((bb, "path-traversal")) {
                            events.push(make_event(
                                crate_name,
                                function_name,
                                bb,
                                "FAIL",
                                "path-traversal",
                                "taint-flow",
                                file,
                                line,
                                format!(
                                    "Unsanitized path from {reason} reaches `{callee_path}` without canonicalize/containment check in `{function_name}` ({bb:?})"
                                ),
                            ));
                        }
                    }
                }
            }
        }

        // 5d. Secret exposure in logging / printing / panic
        if is_log_or_panic_sink(&callee_path) {
            for arg in &arg_ops {
                if let Some(secret_name) = secret_leak_reason(arg, &locals, &local_names) {
                    if emitted_sinks.insert((bb, "secret-leak")) {
                        events.push(make_event(
                            crate_name,
                            function_name,
                            bb,
                            "FAIL",
                            "secret-leak",
                            "secret-exposure",
                            file,
                            line,
                            format!(
                                "Secret-named value `{secret_name}` flows into `{callee_path}` in `{function_name}` ({bb:?})"
                            ),
                        ));
                    }
                    break;
                }
            }
        }

        // 5e. Explicit `unsafe` surface audit in safe `fn`
        if fn_is_safe && is_high_risk_unsafe_call(&callee_path) {
            let unguarded = arg_ops
                .iter()
                .any(|op| operand_local(op).is_some_and(|l| !locals[l].has_guard));
            if unguarded && emitted_sinks.insert((bb, "unsafe-surface")) {
                events.push(make_event(
                    crate_name,
                    function_name,
                    bb,
                    "WARN",
                    "unsafe-surface",
                    "unguarded-unsafe",
                    file,
                    line,
                    format!(
                        "Safe function `{function_name}` calls `{callee_path}` without a dominating local null/bounds guard ({bb:?})"
                    ),
                ));
            }
        }
    }

    events
}

fn make_event(
    crate_name: &str,
    function_name: &str,
    bb: BasicBlock,
    status: &str,
    kind: &str,
    defect_class: &str,
    file: &str,
    line: Option<u32>,
    details: String,
) -> VerificationEvent {
    VerificationEvent {
        crate_name: crate_name.to_string(),
        function: function_name.to_string(),
        block: format!("{bb:?}"),
        status: status.to_string(),
        kind: kind.to_string(),
        defect_class: defect_class.to_string(),
        file: file.to_string(),
        line,
        details,
        witness: Vec::new(),
        witness_kind: String::new(),
    }
}

fn operand_local(op: &Operand<'_>) -> Option<usize> {
    match op {
        Operand::Copy(p) | Operand::Move(p) => Some(p.local.index()),
        Operand::Constant(_) | Operand::RuntimeChecks(_) => None,
    }
}

fn rvalue_operands<'a, 'tcx>(rvalue: &'a Rvalue<'tcx>) -> Vec<&'a Operand<'tcx>> {
    match rvalue {
        Rvalue::Use(op, _)
        | Rvalue::Repeat(op, _)
        | Rvalue::Cast(_, op, _)
        | Rvalue::UnaryOp(_, op) => vec![op],
        Rvalue::BinaryOp(_, box (l, r)) => vec![l, r],
        Rvalue::Aggregate(_, ops) => ops.iter().collect(),
        _ => Vec::new(),
    }
}

fn propagate_rvalue<'tcx>(
    tcx: TyCtxt<'tcx>,
    rvalue: &Rvalue<'tcx>,
    dst: usize,
    locals: &mut [LocalState],
) -> bool {
    let mut changed = false;
    match rvalue {
        Rvalue::Use(op, _) | Rvalue::Cast(_, op, _) => {
            if let Some(s) = extract_const_str(tcx, op) {
                if locals[dst].const_str.as_deref() != Some(s.as_str()) {
                    locals[dst].const_str = Some(s);
                    changed = true;
                }
            }
            if let Some(src) = operand_local(op) {
                let src_state = locals[src].clone();
                changed |= locals[dst].merge_from(&src_state);
            }
        }
        Rvalue::Ref(_, _, place) | Rvalue::CopyForDeref(place) => {
            let src = place.local.index();
            let src_state = locals[src].clone();
            changed |= locals[dst].merge_from(&src_state);
            if locals[dst].origin.is_none() && dst != src {
                locals[dst].origin = Some(src);
                changed = true;
            }
        }
        Rvalue::BinaryOp(op, box (l, r)) => {
            use rustc_middle::mir::BinOp;
            if matches!(
                op,
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne
            ) {
                for side in [l, r] {
                    if let Some(src) = operand_local(side) {
                        if !locals[src].has_guard {
                            locals[src].has_guard = true;
                            changed = true;
                        }
                    }
                }
            } else {
                for side in [l, r] {
                    if let Some(src) = operand_local(side) {
                        let src_state = locals[src].clone();
                        changed |= locals[dst].merge_from(&src_state);
                    }
                }
            }
        }
        Rvalue::Aggregate(_, ops) => {
            for op in ops.iter() {
                if let Some(src) = operand_local(op) {
                    let src_state = locals[src].clone();
                    changed |= locals[dst].merge_from(&src_state);
                }
            }
        }
        _ => {}
    }
    changed
}

fn propagate_call<'tcx>(
    tcx: TyCtxt<'tcx>,
    callee_path: &str,
    args: &[&Operand<'tcx>],
    dst: usize,
    locals: &mut [LocalState],
    public_params: &HashSet<usize>,
) -> bool {
    let mut changed = false;

    // 1. Taint sources (ignore standard Cargo build-time env vars like OUT_DIR)
    if let Some(source_label) = untrusted_source_label(callee_path) {
        let is_cargo_build_env = source_label == "env::var"
            && args
                .first()
                .and_then(|a| extract_const_str(tcx, a))
                .is_some_and(|var_name| {
                    matches!(
                        var_name.as_str(),
                        "OUT_DIR" | "CARGO_MANIFEST_DIR" | "TARGET" | "HOST" | "PROFILE"
                    ) || var_name.starts_with("CARGO_PKG_")
                });
        if !is_cargo_build_env && locals[dst].taint_source.is_none() {
            locals[dst].taint_source = Some(source_label.to_string());
            changed = true;
        }
    }

    // 2. Dynamic formatting / string building
    if is_format_or_string_append(callee_path) {
        let mut any_non_const = false;
        for arg in args {
            if let Some(src) = operand_local(arg) {
                any_non_const = true;
                let src_state = locals[src].clone();
                changed |= locals[dst].merge_from(&src_state);
                if src_state.is_secret_var && locals[dst].formatted_secret.is_none() {
                    locals[dst].formatted_secret = Some(format!("_{src}"));
                    changed = true;
                }
                // Mutating `&mut String` via `push_str` / `write_str` propagates back to arg0.
                if (callee_path.ends_with("::push_str") || callee_path.ends_with("::write_str"))
                    && !args.is_empty()
                {
                    if let Some(recv) = operand_local(args[0]) {
                        changed |= locals[recv].merge_from(&src_state);
                        if !locals[recv].is_dynamic_format {
                            locals[recv].is_dynamic_format = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        if any_non_const && !locals[dst].is_dynamic_format {
            locals[dst].is_dynamic_format = true;
            changed = true;
        }
    }

    // 3. `core::fmt::rt::Argument::<'_>::new_*`: propagate secret_var into destination `Argument`
    if callee_path.contains("fmt::rt::Argument") && callee_path.contains("::new_") {
        for arg in args {
            if let Some(src) = operand_local(arg) {
                let src_state = locals[src].clone();
                changed |= locals[dst].merge_from(&src_state);
                if src_state.is_secret_var && locals[dst].formatted_secret.is_none() {
                    locals[dst].formatted_secret = Some(format!("_{src}"));
                    changed = true;
                }
            }
        }
    }

    // 4. `Command::new(prog)` -> mark shell command if prog is a shell literal;
    //    `Command::arg` / `args` / `env` -> preserve `is_shell_command` across fluent `&mut Command` chaining.
    if is_command_new(callee_path) {
        if let Some(arg0) = args.first() {
            let prog = extract_const_str(tcx, arg0).or_else(|| {
                operand_local(arg0).and_then(|l| locals[l].const_str.clone())
            });
            if let Some(p) = prog {
                if is_shell_binary(&p) && !locals[dst].is_shell_command {
                    locals[dst].is_shell_command = true;
                    changed = true;
                }
            }
        }
    } else if is_command_arg_method(callee_path) {
        if let Some(recv) = args.first().and_then(|a| operand_local(a)) {
            if locals[recv].is_shell_command && !locals[dst].is_shell_command {
                locals[dst].is_shell_command = true;
                changed = true;
            }
        }
    }

    // 5. `Path::join` / `PathBuf::push`
    if callee_path.ends_with("::Path::join") || callee_path.ends_with("::PathBuf::push") {
        let target = if callee_path.ends_with("::PathBuf::push") {
            operand_local(args.first().copied().unwrap_or(&Operand::Copy(rustc_middle::mir::Place::from(rustc_middle::mir::Local::from_usize(0))))).unwrap_or(dst)
        } else {
            dst
        };
        if !locals[target].path_joined {
            locals[target].path_joined = true;
            changed = true;
        }
        for arg in args {
            if let Some(src) = operand_local(arg) {
                let mut src_state = locals[src].clone();
                if public_params.contains(&src) && src_state.taint_source.is_none() {
                    src_state.taint_source = Some("public-param".to_string());
                }
                changed |= locals[target].merge_from(&src_state);
            }
        }
    }

    // 6. Path sanitizers
    if is_path_sanitizer(callee_path) {
        for target_opt in [Some(dst), args.first().and_then(|a| operand_local(a))] {
            let mut cur = target_opt;
            for _ in 0..4 {
                let Some(t) = cur else { break };
                if !locals[t].path_sanitized {
                    locals[t].path_sanitized = true;
                    changed = true;
                }
                cur = locals[t].origin;
            }
        }
    }

    // 7. Pointer / slice guard calls (`is_null`, `len`, `is_empty`, `checked_*`)
    if callee_path.ends_with("::is_null")
        || callee_path.ends_with("::len")
        || callee_path.ends_with("::is_empty")
    {
        if let Some(recv) = args.first().and_then(|a| operand_local(a)) {
            if !locals[recv].has_guard {
                locals[recv].has_guard = true;
                changed = true;
            }
        }
    }

    // 8. Generic wrapper/conversion propagation (`AsRef::as_ref`, `Deref::deref`, `ToOwned::to_owned`,
    //    `Into::into`, `From::from`, `Clone::clone`, `unwrap`, `expect`, `map_err`, `ok`)
    if is_passthrough_wrapper(callee_path) {
        if let Some(arg0) = args.first() {
            if let Some(src) = operand_local(arg0) {
                let src_state = locals[src].clone();
                changed |= locals[dst].merge_from(&src_state);
                if (callee_path.ends_with("::Deref::deref")
                    || callee_path.ends_with("::AsRef::as_ref"))
                    && locals[dst].origin.is_none()
                    && dst != src
                {
                    locals[dst].origin = Some(src);
                    changed = true;
                }
            }
        }
    }

    changed
}

fn taint_or_public_reason(
    op: &Operand<'_>,
    locals: &[LocalState],
    public_params: &HashSet<usize>,
) -> Option<String> {
    let l = operand_local(op)?;
    let st = &locals[l];
    if let Some(src) = &st.taint_source {
        return Some(src.clone());
    }
    if st.is_dynamic_format {
        return Some("dynamic-format".to_string());
    }
    if public_params.contains(&l) {
        return Some("public-param".to_string());
    }
    None
}

fn sql_taint_reason(op: &Operand<'_>, locals: &[LocalState]) -> Option<String> {
    let l = operand_local(op)?;
    let st = &locals[l];
    if st.is_dynamic_format {
        return Some("dynamic-format".to_string());
    }
    if let Some(src) = &st.taint_source {
        return Some(src.clone());
    }
    None
}

fn path_traversal_reason(op: &Operand<'_>, locals: &[LocalState]) -> Option<String> {
    let l = operand_local(op)?;
    let st = &locals[l];
    if st.path_sanitized {
        return None;
    }
    if let Some(src) = &st.taint_source {
        if st.path_joined || src != "public-param" {
            return Some(src.clone());
        }
    }
    if st.is_dynamic_format {
        return Some("dynamic-format".to_string());
    }
    None
}

fn secret_leak_reason(
    op: &Operand<'_>,
    locals: &[LocalState],
    local_names: &HashMap<usize, String>,
) -> Option<String> {
    let l = operand_local(op)?;
    let st = &locals[l];
    if let Some(name) = &st.formatted_secret {
        return Some(
            local_names
                .get(&l)
                .cloned()
                .unwrap_or_else(|| name.clone()),
        );
    }
    if st.is_secret_var {
        return Some(
            local_names
                .get(&l)
                .cloned()
                .unwrap_or_else(|| format!("_{l}")),
        );
    }
    None
}

fn extract_const_str<'tcx>(tcx: TyCtxt<'tcx>, op: &Operand<'tcx>) -> Option<String> {
    let Operand::Constant(c) = op else {
        return None;
    };
    let ty = c.const_.ty();
    let is_str_or_bytes = match ty.kind() {
        ty::Ref(_, inner, _) => {
            inner.is_str()
                || matches!(inner.kind(), ty::Slice(elem) if *elem == tcx.types.u8)
        }
        _ => false,
    };
    if !is_str_or_bytes {
        return None;
    }
    let env = TypingEnv::new(ty::ParamEnv::empty(), TypingMode::PostAnalysis);
    let val = match c.const_ {
        Const::Val(v, _) => v,
        _ => c.const_.eval(tcx, env, DUMMY_SP).ok()?,
    };
    if let ConstValue::Slice { alloc_id, meta } = val {
        let len = meta as usize;
        if len == 0 || len > 4096 {
            return None;
        }
        if let rustc_middle::mir::interpret::GlobalAlloc::Memory(alloc) =
            tcx.global_alloc(alloc_id)
        {
            let bytes = alloc
                .inner()
                .inspect_with_uninit_and_ptr_outside_interpreter(0..len);
            return std::str::from_utf8(bytes).ok().map(|s| s.to_string());
        }
    }
    None
}

fn is_string_or_path_ty(ty: ty::Ty<'_>) -> bool {
    let s = format!("{ty}");
    s == "&str"
        || s.ends_with("::String")
        || s == "String"
        || s.contains("std::path::Path")
        || s.contains("std::ffi::OsStr")
        || s.contains("std::ffi::OsString")
}

fn is_secret_carrier_ty(ty: ty::Ty<'_>) -> bool {
    !ty.is_bool() && !ty.is_integral() && !ty.is_floating_point() && !ty.is_char()
}

pub fn is_secret_var_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let excluded_suffixes = [
        "_len",
        "_size",
        "_count",
        "_idx",
        "_index",
        "_kind",
        "_type",
        "_id",
        "is_",
        "has_",
    ];
    if excluded_suffixes
        .iter()
        .any(|pat| lower.ends_with(pat) || lower.starts_with(pat))
    {
        return false;
    }
    matches!(
        lower.as_str(),
        "password"
            | "passwd"
            | "secret"
            | "api_key"
            | "apikey"
            | "private_key"
            | "auth_token"
            | "access_token"
            | "refresh_token"
            | "bearer_token"
            | "client_secret"
            | "db_password"
            | "signing_key"
            | "encryption_key"
    )
}

pub fn detect_hardcoded_secret(s: &str) -> Option<&'static str> {
    if s.len() < 12 {
        return None;
    }
    if s.starts_with("AKIA") && s.len() >= 20 && s[4..20].bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Some("AWS access key");
    }
    if (s.starts_with("ghp_") || s.starts_with("gho_") || s.starts_with("ghs_")) && s.len() >= 30 {
        return Some("GitHub token");
    }
    if s.starts_with("github_pat_") && s.len() >= 30 {
        return Some("GitHub PAT");
    }
    if (s.starts_with("sk_live_") || s.starts_with("rk_live_")) && s.len() >= 24 {
        return Some("Stripe live key");
    }
    if (s.starts_with("xoxb-") || s.starts_with("xoxp-") || s.starts_with("xoxa-")) && s.len() >= 20 {
        return Some("Slack token");
    }
    if s.starts_with("AIza") && s.len() >= 35 {
        return Some("Google API key");
    }
    if s.contains("-----BEGIN ") && s.contains("PRIVATE KEY-----") {
        return Some("private key PEM");
    }
    if let Some(rest) = s
        .strip_prefix("postgres://")
        .or_else(|| s.strip_prefix("mysql://"))
        .or_else(|| s.strip_prefix("mongodb://"))
    {
        if let Some((creds, host)) = rest.split_once('@') {
            if let Some((user, pass)) = creds.split_once(':') {
                let lower_pass = pass.to_ascii_lowercase();
                let lower_host = host.to_ascii_lowercase();
                if !user.is_empty()
                    && !pass.is_empty()
                    && !lower_host.starts_with("localhost")
                    && !lower_host.starts_with("127.0.0.1")
                    && !matches!(
                        lower_pass.as_str(),
                        "password" | "pass" | "secret" | "example" | "changeme" | "xxx" | "test"
                    )
                {
                    return Some("database credential URI");
                }
            }
        }
    }
    None
}

pub fn is_shell_binary(prog: &str) -> bool {
    let base = prog
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(prog)
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "sh" | "bash" | "zsh" | "dash" | "ash" | "cmd" | "cmd.exe" | "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe"
    )
}

fn is_command_new(path: &str) -> bool {
    path == "std::process::Command::new" || path.ends_with("::Command::new")
}

fn is_command_arg_method(path: &str) -> bool {
    path == "std::process::Command::arg"
        || path == "std::process::Command::args"
        || path.ends_with("::Command::arg")
        || path.ends_with("::Command::args")
}

fn is_sql_sink(path: &str) -> bool {
    let sql_crate = path.contains("sqlx")
        || path.contains("rusqlite")
        || path.contains("postgres")
        || path.contains("diesel")
        || path.contains("mysql")
        || path.contains("sqlite")
        || path.contains("duckdb")
        || path.contains("libsql")
        || path.contains("sea_orm");
    if !sql_crate {
        return false;
    }
    path.ends_with("::query")
        || path.ends_with("::query_as")
        || path.ends_with("::query_one")
        || path.ends_with("::query_opt")
        || path.ends_with("::query_raw")
        || path.ends_with("::execute")
        || path.ends_with("::execute_batch")
        || path.ends_with("::raw_sql")
        || path.ends_with("::sql_query")
        || path.ends_with("::prepare")
}

fn fs_path_arg_index(path: &str) -> Option<usize> {
    if matches!(
        path,
        "std::fs::File::open"
            | "std::fs::File::create"
            | "std::fs::read"
            | "std::fs::read_to_string"
            | "std::fs::write"
            | "std::fs::remove_file"
            | "std::fs::remove_dir_all"
            | "std::fs::copy"
            | "std::fs::rename"
    ) {
        return Some(0);
    }
    if path == "std::fs::OpenOptions::open" {
        return Some(1);
    }
    None
}

fn untrusted_source_label(path: &str) -> Option<&'static str> {
    if path.starts_with("std::env::var") {
        Some("env::var")
    } else if path.starts_with("std::env::args") {
        Some("env::args")
    } else if path.contains("std::io::Stdin") || path.ends_with("::read_line") {
        Some("stdin/read_line")
    } else if (path.contains("http::") || path.contains("hyper::") || path.contains("axum::") || path.contains("actix_web::") || path.contains("reqwest::"))
        && (path.ends_with("::text") || path.ends_with("::bytes") || path.ends_with("::body") || path.ends_with("::query") || path.ends_with("::uri"))
    {
        Some("http-input")
    } else {
        None
    }
}

fn is_format_or_string_append(path: &str) -> bool {
    path == "alloc::fmt::format"
        || path == "std::fmt::format"
        || path.ends_with("::String::push_str")
        || path.ends_with("::Fmt::write_str")
        || (path.contains("fmt::Arguments") && path.contains("::new"))
}

fn is_path_sanitizer(path: &str) -> bool {
    path.ends_with("::canonicalize")
        || path.ends_with("::Path::starts_with")
        || path.ends_with("::Path::strip_prefix")
        || path.ends_with("::Path::file_name")
}

fn is_log_or_panic_sink(path: &str) -> bool {
    path.ends_with("::_print")
        || path.ends_with("::_eprint")
        || path.starts_with("log::")
        || path.starts_with("tracing::")
        || path.contains("panicking::panic_fmt")
        || path.ends_with("::begin_panic")
}

fn is_high_risk_unsafe_call(path: &str) -> bool {
    (!path.contains("::pin::Pin")
        && (path.ends_with("::get_unchecked") || path.ends_with("::get_unchecked_mut")))
        || path == "core::slice::from_raw_parts"
        || path == "core::slice::from_raw_parts_mut"
        || path == "std::slice::from_raw_parts"
        || path == "std::slice::from_raw_parts_mut"
        || path == "core::ptr::read"
        || path == "core::ptr::write"
        || path == "core::ptr::copy_nonoverlapping"
        || path == "core::mem::transmute"
        || path == "std::mem::transmute"
}

fn is_passthrough_wrapper(path: &str) -> bool {
    path.ends_with("::as_ref")
        || path.ends_with("::deref")
        || path.ends_with("::to_owned")
        || path.ends_with("::to_string")
        || path.ends_with("::into")
        || path.ends_with("::from")
        || path.ends_with("::clone")
        || path.ends_with("::unwrap")
        || path.ends_with("::expect")
        || path.ends_with("::as_str")
        || path.ends_with("::as_os_str")
        || path.ends_with("::must_use")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_hardcoded_secrets_without_flagging_placeholders() {
        assert_eq!(
            detect_hardcoded_secret("AKIAIOSFODNN7EXAMPLE"),
            Some("AWS access key")
        );
        assert_eq!(
            detect_hardcoded_secret("ghp_1234567890abcdef1234567890abcdef1234"),
            Some("GitHub token")
        );
        assert_eq!(
            detect_hardcoded_secret("-----BEGIN OPENSSH PRIVATE KEY-----"),
            Some("private key PEM")
        );
        assert_eq!(
            detect_hardcoded_secret("postgres://prod_user:s3cr3t_P4ss@db.internal:5432/app"),
            Some("database credential URI")
        );
        assert_eq!(
            detect_hardcoded_secret("postgres://user:password@localhost:5432/app"),
            None
        );
        assert_eq!(detect_hardcoded_secret("hello world"), None);
    }

    #[test]
    fn identifies_shell_binaries_and_secret_var_names() {
        assert!(is_shell_binary("/bin/sh"));
        assert!(is_shell_binary("C:\\Windows\\System32\\cmd.exe"));
        assert!(!is_shell_binary("git"));

        assert!(is_secret_var_name("api_key"));
        assert!(is_secret_var_name("db_password"));
        assert!(!is_secret_var_name("token_len"));
        assert!(!is_secret_var_name("has_secret"));
    }
}
