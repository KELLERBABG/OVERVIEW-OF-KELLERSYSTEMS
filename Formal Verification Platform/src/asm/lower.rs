//! Lowering & Verification Engine for Assembly (x86_64 & AArch64).
//!
//! Evaluates safety obligations under C-RMM (Reduced Memory Model) without source mutation:
//! - `asm-stack-smash`: Stack buffer writes that can exceed frame boundaries or overwrite return address
//! - `asm-unaligned-simd`: SIMD instructions (movaps, movdqa) on unaligned stack offsets (must be 16-byte aligned)
//! - `asm-callee-saved-clobber`: Clobbering non-volatile registers without saving/restoring
//! - `asm-stack-imbalance`: Stack pointer rsp / sp modified without matching adjustment before ret
//! - `asm-div-by-zero`: idiv / div / sdiv / udiv with potentially zero divisor

use std::collections::{HashMap, HashSet};
use crate::asm::ast::{Arch, Function, Instruction, Operand, Reg, RegClass};
use crate::langaudit::Finding;
use crate::python::solver::{sanitize_ident, SolverVerdict};
use crate::vir::ast::{
    DiagnosticKind, VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirParam, VirStatement,
    VirTerminator, VirType,
};
use crate::vir::effect::EffectSet;
use crate::vir::obligations::discharge_vir_obligation;
use crate::vir::opt::optimize_function;

/// Kind of micro-op produced during lowering.
#[derive(Debug, Clone, PartialEq)]
pub enum OpKind {
    Compute,
    Load,
    Store,
    Push,
    Pop,
    Call,
    Ret,
    Branch,
    Prologue,
    Epilogue,
    Div,
}

/// A lowered micro-op representation for analysis.
#[derive(Debug, Clone)]
pub struct MicroOp {
    pub kind: OpKind,
    pub dst: Option<Operand>,
    pub srcs: Vec<Operand>,
    pub clobbers: Vec<Reg>,
    pub sp_delta: i64,
    pub src_offset: u64,
    pub line: usize,
}

/// Lowering error.
#[derive(Debug, Clone, PartialEq)]
pub enum LowerError {
    UnsupportedMnemonic(String),
    BadOperandCount { expected: usize, got: usize },
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LowerError::UnsupportedMnemonic(m) => write!(f, "unsupported mnemonic: {}", m),
            LowerError::BadOperandCount { expected, got } => {
                write!(f, "expected {} operands, got {}", expected, got)
            }
        }
    }
}

impl std::error::Error for LowerError {}

/// Verification result for a function or file.
#[derive(Debug, Clone, Default)]
pub struct LoweringResult {
    pub micro_ops: Vec<MicroOp>,
    pub functions_lowered: usize,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
}

const UNKNOWN_BOUND: i64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AsmInterval {
    min: i64,
    max: i64,
}

impl AsmInterval {
    fn point(val: i64) -> Self {
        Self { min: val, max: val }
    }

    fn new(min: i64, max: i64) -> Self {
        Self { min, max }
    }

    fn unknown() -> Self {
        Self {
            min: -UNKNOWN_BOUND,
            max: UNKNOWN_BOUND,
        }
    }

    fn has_lower(&self) -> bool {
        self.min > -UNKNOWN_BOUND
    }

    fn has_upper(&self) -> bool {
        self.max < UNKNOWN_BOUND
    }

    fn is_bounded(&self) -> bool {
        self.has_lower() || self.has_upper()
    }

    fn is_constant(&self) -> bool {
        self.min == self.max
    }

    fn is_strictly_positive(&self) -> bool {
        self.min > 0
    }

    fn is_strictly_negative(&self) -> bool {
        self.max < 0
    }

    fn contains_zero(&self) -> bool {
        self.min <= 0 && self.max >= 0
    }

    fn refine(&self, new_min: Option<i64>, new_max: Option<i64>) -> Self {
        let mut res = *self;
        if let Some(mn) = new_min {
            if mn > -UNKNOWN_BOUND {
                res.min = res.min.max(mn);
            }
        }
        if let Some(mx) = new_max {
            if mx < UNKNOWN_BOUND {
                res.max = res.max.min(mx);
            }
        }
        res
    }

    fn add(&self, other: &Self) -> Self {
        Self {
            min: if self.has_lower() && other.has_lower() {
                self.min.saturating_add(other.min)
            } else {
                -UNKNOWN_BOUND
            },
            max: if self.has_upper() && other.has_upper() {
                self.max.saturating_add(other.max)
            } else {
                UNKNOWN_BOUND
            },
        }
    }

    fn sub(&self, other: &Self) -> Self {
        Self {
            min: if self.has_lower() && other.has_upper() {
                self.min.saturating_sub(other.max)
            } else {
                -UNKNOWN_BOUND
            },
            max: if self.has_upper() && other.has_lower() {
                self.max.saturating_sub(other.min)
            } else {
                UNKNOWN_BOUND
            },
        }
    }

    fn mul(&self, other: &Self) -> Self {
        if !self.has_lower() || !self.has_upper() || !other.has_lower() || !other.has_upper() {
            return Self::unknown();
        }
        let p1 = self.min.saturating_mul(other.min);
        let p2 = self.min.saturating_mul(other.max);
        let p3 = self.max.saturating_mul(other.min);
        let p4 = self.max.saturating_mul(other.max);
        Self {
            min: p1.min(p2).min(p3).min(p4),
            max: p1.max(p2).max(p3).max(p4),
        }
    }
}

#[derive(Debug, Clone)]
enum CmpState {
    TestSelf(String),
    CmpRegImm { reg: String, imm: i64 },
    CmpRegReg { lhs: String, rhs: String },
}

/// The Assembly verifier engine.
pub struct Verifier {
    pub arch: Arch,
    /// Whether the return address of a call is pushed onto the stack (x86 family) and
    /// therefore sits at `[sp + 0]` at function entry. ABIs that keep it in a link
    /// register (x30, ra, lr, r15 on CSKY) have no return-address slot there.
    pub stack_return_slot: bool,
}

impl Verifier {
    pub fn new(arch: Arch) -> Self {
        Self {
            arch,
            stack_return_slot: arch == Arch::X86_64,
        }
    }

    /// Set from the per-file register vocabulary: only claim a return-address slot when
    /// the file really uses the x86 stack ABI.
    pub fn with_stack_return_slot(mut self, stack_return_slot: bool) -> Self {
        self.stack_return_slot = stack_return_slot;
        self
    }

    /// Strip instruction suffixes to get the base operation mnemonic.
    pub fn base_mnemonic(mnemonic: &str) -> &str {
        if mnemonic.eq_ignore_ascii_case("movaps") || mnemonic.eq_ignore_ascii_case("movaps64") || mnemonic.eq_ignore_ascii_case("vmovaps") {
            return "movaps";
        }
        if mnemonic.eq_ignore_ascii_case("movdqa") || mnemonic.eq_ignore_ascii_case("movdqa64") || mnemonic.eq_ignore_ascii_case("vmovdqa") {
            return "movdqa";
        }
        if mnemonic.eq_ignore_ascii_case("movups") || mnemonic.eq_ignore_ascii_case("movdqu") || mnemonic.eq_ignore_ascii_case("vmovups") || mnemonic.eq_ignore_ascii_case("vmovdqu") {
            return "movups";
        }
        if mnemonic.eq_ignore_ascii_case("ret") || mnemonic.eq_ignore_ascii_case("retq") {
            return "ret";
        }
        if mnemonic.eq_ignore_ascii_case("leave") || mnemonic.eq_ignore_ascii_case("leaveq") {
            return "leave";
        }
        if mnemonic.eq_ignore_ascii_case("call") || mnemonic.eq_ignore_ascii_case("callq") {
            return "call";
        }
        if mnemonic.eq_ignore_ascii_case("nop") {
            return "nop";
        }
        if mnemonic.eq_ignore_ascii_case("pxor") || mnemonic.eq_ignore_ascii_case("xorps") || mnemonic.eq_ignore_ascii_case("xorpd") || mnemonic.eq_ignore_ascii_case("vpxor") {
            return "xor";
        }

        for prefix in &["mov", "add", "sub", "xor", "and", "or", "cmp", "test", "push", "pop", "imul", "idiv", "div", "lea"] {
            if mnemonic.eq_ignore_ascii_case(prefix) {
                return prefix;
            }
            if mnemonic.len() == prefix.len() + 1 && mnemonic[..prefix.len()].eq_ignore_ascii_case(prefix) {
                let suffix = &mnemonic[prefix.len()..];
                if matches!(suffix, "b" | "B" | "w" | "W" | "l" | "L" | "q" | "Q" | "z" | "s") {
                    return prefix;
                }
            }
        }

        mnemonic
    }

    /// Check whether this assembly file/function appears to be in AT&T syntax.
    pub fn is_att_syntax(func: &Function) -> bool {
        for instr in &func.instructions {
            for op in &instr.operands {
                match op {
                    Operand::Reg(_) => {
                        if instr.raw.contains('%') {
                            return true;
                        }
                    }
                    Operand::Mem { .. } => {
                        if instr.raw.contains('(') && instr.raw.contains(')') {
                            return true;
                        }
                    }
                    Operand::Imm(_) => {
                        if instr.raw.contains('$') {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// Verify a single function and return its LoweringResult.
    pub fn verify_function(&self, func: &Function, file_path: &str) -> LoweringResult {
        let mut result = LoweringResult {
            micro_ops: self.lower_to_micro_ops(func),
            functions_lowered: 1,
            ..Default::default()
        };

        let is_att = self.arch == Arch::X86_64 && Self::is_att_syntax(func);

        // A leaf function issues no call, so the x86-64 SysV red zone (the 128 bytes
        // below %rsp) is guaranteed not to be clobbered by signals or interrupts and
        // may be used as scratch space by the function itself.
        let is_leaf_function = !func
            .instructions
            .iter()
            .any(|i| Self::base_mnemonic(&i.mnemonic) == "call");

        let mut sp_delta: i64 = 0;
        let mut allocated_frame_size: i64 = 0;
        let mut has_frame_pointer = false;
        let mut saved_regs: HashSet<String> = HashSet::new();
        let mut restored_regs: HashSet<String> = HashSet::new();
        let mut modified_callee_saved: HashMap<String, usize> = HashMap::new();
        let mut reg_intervals: HashMap<String, AsmInterval> = HashMap::new();
        let mut non_zero_regs: HashSet<String> = HashSet::new();
        let mut last_cmp: Option<CmpState> = None;

        for instr in &func.instructions {
            let base_m = Self::base_mnemonic(&instr.mnemonic);

            // 1. Check for stack frame setup / teardown instructions
            match (self.arch, base_m) {
                (Arch::X86_64, "push") => {
                    sp_delta -= 8;
                    if let Some(Operand::Reg(r)) = instr.operands.first() {
                        let cname = r.canonical_name().to_string();
                        saved_regs.insert(cname);
                    }
                }
                (Arch::X86_64, "pop") => {
                    sp_delta += 8;
                    if let Some(Operand::Reg(r)) = instr.operands.first() {
                        let cname = r.canonical_name().to_string();
                        restored_regs.insert(cname.clone());
                        reg_intervals.remove(&cname);
                        non_zero_regs.remove(&cname);
                    }
                }
                (Arch::X86_64, "leave") => {
                    // leave: mov rsp, rbp; pop rbp
                    sp_delta = 0;
                    restored_regs.insert("rbp".to_string());
                    has_frame_pointer = false;
                }
                (Arch::X86_64, "sub") => {
                    // sub rsp, imm  or  subq $imm, %rsp
                    if instr.operands.len() >= 2 {
                        let (dst, src) = if is_att {
                            (&instr.operands[1], &instr.operands[0])
                        } else {
                            (&instr.operands[0], &instr.operands[1])
                        };

                        if let (Operand::Reg(r), Operand::Imm(imm)) = (dst, src) {
                            if r.canonical_name() == "rsp" {
                                sp_delta -= *imm;
                                allocated_frame_size += *imm;
                            }
                        }
                    }
                }
                (Arch::X86_64, "add") => {
                    // add rsp, imm  or  addq $imm, %rsp
                    if instr.operands.len() >= 2 {
                        let (dst, src) = if is_att {
                            (&instr.operands[1], &instr.operands[0])
                        } else {
                            (&instr.operands[0], &instr.operands[1])
                        };

                        if let (Operand::Reg(r), Operand::Imm(imm)) = (dst, src) {
                            if r.canonical_name() == "rsp" {
                                sp_delta += *imm;
                            }
                        }
                    }
                }
                (Arch::AArch64, "sub") => {
                    // sub sp, sp, #imm
                    if instr.operands.len() >= 3 {
                        if let (Operand::Reg(dst), Operand::Reg(src), Operand::Imm(imm)) =
                            (&instr.operands[0], &instr.operands[1], &instr.operands[2])
                        {
                            if dst.canonical_name() == "sp" && src.canonical_name() == "sp" {
                                sp_delta -= *imm;
                                allocated_frame_size += *imm;
                            }
                        }
                    }
                }
                (Arch::AArch64, "add") => {
                    // add sp, sp, #imm
                    if instr.operands.len() >= 3 {
                        if let (Operand::Reg(dst), Operand::Reg(src), Operand::Imm(imm)) =
                            (&instr.operands[0], &instr.operands[1], &instr.operands[2])
                        {
                            if dst.canonical_name() == "sp" && src.canonical_name() == "sp" {
                                sp_delta += *imm;
                            }
                        }
                    }
                }
                (Arch::AArch64, "stp") => {
                    // stp x29, x30, [sp, -imm]!  or  stp x19, x20, [sp, -imm]!
                    if instr.operands.len() >= 3 {
                        if let (Operand::Reg(r1), Operand::Reg(r2), Operand::Mem { base, disp, .. }) =
                            (&instr.operands[0], &instr.operands[1], &instr.operands[2])
                        {
                            if base.canonical_name() == "sp" && *disp < 0 {
                                sp_delta += *disp;
                                allocated_frame_size += -*disp;
                            }
                            if r1.is_callee_saved() || r1.canonical_name() == "x29" {
                                saved_regs.insert(r1.canonical_name().to_string());
                            }
                            if r2.is_callee_saved() || r2.canonical_name() == "x30" {
                                saved_regs.insert(r2.canonical_name().to_string());
                            }
                        }
                    }
                }
                (Arch::AArch64, "ldp") => {
                    // ldp x29, x30, [sp], imm  or  ldp x19, x20, [sp, #16]
                    if instr.operands.len() >= 3 {
                        if let (Operand::Reg(r1), Operand::Reg(r2), Operand::Mem { base, disp, .. }) =
                            (&instr.operands[0], &instr.operands[1], &instr.operands[2])
                        {
                            if r1.is_callee_saved() || r1.canonical_name() == "x29" {
                                restored_regs.insert(r1.canonical_name().to_string());
                            }
                            if r2.is_callee_saved() || r2.canonical_name() == "x30" {
                                restored_regs.insert(r2.canonical_name().to_string());
                            }
                            let post_delta = if let Some(Operand::Imm(imm)) = instr.operands.get(3) {
                                *imm
                            } else if *disp > 0 && instr.raw.ends_with('!') {
                                *disp
                            } else {
                                0
                            };
                            if base.canonical_name() == "sp" {
                                sp_delta += post_delta;
                            }
                        }
                    }
                }
                _ => {}
            }

            // 2. Track Frame Pointer setup
            if base_m == "mov" {
                if is_att && instr.operands.len() >= 2 {
                    if let (Operand::Reg(src), Operand::Reg(dst)) = (&instr.operands[0], &instr.operands[1]) {
                        if src.canonical_name() == "rsp" && dst.canonical_name() == "rbp" {
                            has_frame_pointer = true;
                        }
                        if src.canonical_name() == "rbp" && dst.canonical_name() == "rsp" {
                            // mov rbp, rsp (restoring stack before pop rbp)
                            sp_delta = -8;
                        }
                    }
                } else if !is_att && instr.operands.len() >= 2 {
                    if let (Operand::Reg(dst), Operand::Reg(src)) = (&instr.operands[0], &instr.operands[1]) {
                        if src.canonical_name() == "rsp" && dst.canonical_name() == "rbp" {
                            has_frame_pointer = true;
                        }
                        if src.canonical_name() == "rbp" && dst.canonical_name() == "rsp" {
                            sp_delta = -8;
                        }
                        if self.arch == Arch::AArch64 && src.canonical_name() == "sp" && dst.canonical_name() == "x29" {
                            has_frame_pointer = true;
                        }
                    }
                }
            }

            // 3. Track Register Intervals, Comparisons & Branch Fallthrough Refinements
            let lower_m = base_m.to_ascii_lowercase();
            match lower_m.as_str() {
                "xor" => {
                    if instr.operands.len() >= 2 {
                        if let (Operand::Reg(r1), Operand::Reg(r2)) =
                            (&instr.operands[0], &instr.operands[1])
                        {
                            if r1.canonical_name() == r2.canonical_name() {
                                let cname = r1.canonical_name().to_string();
                                reg_intervals.insert(cname.clone(), AsmInterval::point(0));
                                non_zero_regs.remove(&cname);
                            } else {
                                let dst = if is_att { r2 } else { r1 };
                                let cname = dst.canonical_name();
                                reg_intervals.remove(cname);
                                non_zero_regs.remove(cname);
                            }
                        }
                    }
                    last_cmp = None;
                }
                "mov" | "movsx" | "movsxd" | "movzx" | "movzxd" | "movabs" => {
                    if instr.operands.len() >= 2 {
                        let (dst, src) = if is_att {
                            (&instr.operands[1], &instr.operands[0])
                        } else {
                            (&instr.operands[0], &instr.operands[1])
                        };
                        if let Operand::Reg(dreg) = dst {
                            let dc = dreg.canonical_name().to_string();
                            match src {
                                Operand::Imm(val) => {
                                    reg_intervals.insert(dc.clone(), AsmInterval::point(*val));
                                    if *val == 0 {
                                        non_zero_regs.remove(&dc);
                                    } else {
                                        non_zero_regs.insert(dc);
                                    }
                                }
                                Operand::Reg(sreg)
                                    if sreg.canonical_name() == "xzr"
                                        || sreg.canonical_name() == "wzr" =>
                                {
                                    reg_intervals.insert(dc.clone(), AsmInterval::point(0));
                                    non_zero_regs.remove(&dc);
                                }
                                Operand::Reg(sreg) => {
                                    let sc = sreg.canonical_name();
                                    if let Some(&iv) = reg_intervals.get(sc) {
                                        reg_intervals.insert(dc.clone(), iv);
                                    } else {
                                        reg_intervals.remove(&dc);
                                    }
                                    if non_zero_regs.contains(sc) {
                                        non_zero_regs.insert(dc);
                                    } else {
                                        non_zero_regs.remove(&dc);
                                    }
                                }
                                _ => {
                                    reg_intervals.remove(&dc);
                                    non_zero_regs.remove(&dc);
                                }
                            }
                        }
                    }
                }
                "and" => {
                    if instr.operands.len() >= 2 {
                        if self.arch == Arch::AArch64 && instr.operands.len() >= 3 {
                            if let Operand::Reg(dreg) = &instr.operands[0] {
                                let dc = dreg.canonical_name().to_string();
                                if let Operand::Imm(mask) = &instr.operands[2] {
                                    if *mask >= 0 {
                                        reg_intervals
                                            .insert(dc.clone(), AsmInterval::new(0, *mask));
                                    } else {
                                        reg_intervals.remove(&dc);
                                    }
                                } else {
                                    reg_intervals.remove(&dc);
                                }
                                non_zero_regs.remove(&dc);
                            }
                        } else {
                            let (dst, src) = if is_att {
                                (&instr.operands[1], &instr.operands[0])
                            } else {
                                (&instr.operands[0], &instr.operands[1])
                            };
                            if let Operand::Reg(dreg) = dst {
                                let dc = dreg.canonical_name().to_string();
                                if let Operand::Imm(mask) = src {
                                    if *mask >= 0 {
                                        reg_intervals
                                            .insert(dc.clone(), AsmInterval::new(0, *mask));
                                    } else {
                                        reg_intervals.remove(&dc);
                                    }
                                } else {
                                    reg_intervals.remove(&dc);
                                }
                                non_zero_regs.remove(&dc);
                            }
                        }
                    }
                    last_cmp = None;
                }
                "add" | "sub" | "imul" => {
                    if self.arch == Arch::AArch64 && instr.operands.len() >= 3 {
                        if let Operand::Reg(dreg) = &instr.operands[0] {
                            let dc = dreg.canonical_name().to_string();
                            if dc != "sp" {
                                let lhs_iv = match &instr.operands[1] {
                                    Operand::Reg(r) => reg_intervals
                                        .get(r.canonical_name())
                                        .copied()
                                        .unwrap_or_else(AsmInterval::unknown),
                                    Operand::Imm(v) => AsmInterval::point(*v),
                                    _ => AsmInterval::unknown(),
                                };
                                let rhs_iv = match &instr.operands[2] {
                                    Operand::Reg(r) => reg_intervals
                                        .get(r.canonical_name())
                                        .copied()
                                        .unwrap_or_else(AsmInterval::unknown),
                                    Operand::Imm(v) => AsmInterval::point(*v),
                                    _ => AsmInterval::unknown(),
                                };
                                let next_iv = match lower_m.as_str() {
                                    "add" => lhs_iv.add(&rhs_iv),
                                    "sub" => lhs_iv.sub(&rhs_iv),
                                    _ => lhs_iv.mul(&rhs_iv),
                                };
                                Self::set_reg_interval(
                                    &dc,
                                    next_iv,
                                    &mut reg_intervals,
                                    &mut non_zero_regs,
                                );
                            }
                        }
                    } else if instr.operands.len() >= 2 {
                        let (dst, src) = if is_att {
                            (&instr.operands[1], &instr.operands[0])
                        } else {
                            (&instr.operands[0], &instr.operands[1])
                        };
                        if let Operand::Reg(dreg) = dst {
                            let dc = dreg.canonical_name().to_string();
                            if dc != "rsp" {
                                let cur_iv = reg_intervals
                                    .get(&dc)
                                    .copied()
                                    .unwrap_or_else(AsmInterval::unknown);
                                let rhs_iv = match src {
                                    Operand::Reg(r) => reg_intervals
                                        .get(r.canonical_name())
                                        .copied()
                                        .unwrap_or_else(AsmInterval::unknown),
                                    Operand::Imm(v) => AsmInterval::point(*v),
                                    _ => AsmInterval::unknown(),
                                };
                                let next_iv = match lower_m.as_str() {
                                    "add" => cur_iv.add(&rhs_iv),
                                    "sub" => cur_iv.sub(&rhs_iv),
                                    _ => cur_iv.mul(&rhs_iv),
                                };
                                Self::set_reg_interval(
                                    &dc,
                                    next_iv,
                                    &mut reg_intervals,
                                    &mut non_zero_regs,
                                );
                            }
                        }
                    }
                    last_cmp = None;
                }
                "test" | "tst" => {
                    if instr.operands.len() >= 2 {
                        if let (Operand::Reg(r1), Operand::Reg(r2)) =
                            (&instr.operands[0], &instr.operands[1])
                        {
                            if r1.canonical_name() == r2.canonical_name() {
                                last_cmp = Some(CmpState::TestSelf(
                                    r1.canonical_name().to_string(),
                                ));
                            } else {
                                last_cmp = None;
                            }
                        }
                    }
                }
                "cmp" => {
                    if instr.operands.len() >= 2 {
                        let (lhs, rhs) = if is_att {
                            (&instr.operands[1], &instr.operands[0])
                        } else {
                            (&instr.operands[0], &instr.operands[1])
                        };
                        last_cmp = match (lhs, rhs) {
                            (Operand::Reg(r), Operand::Imm(imm)) => Some(CmpState::CmpRegImm {
                                reg: r.canonical_name().to_string(),
                                imm: *imm,
                            }),
                            (Operand::Imm(imm), Operand::Reg(r)) => Some(CmpState::CmpRegImm {
                                reg: r.canonical_name().to_string(),
                                imm: *imm,
                            }),
                            (Operand::Reg(r1), Operand::Reg(r2)) => Some(CmpState::CmpRegReg {
                                lhs: r1.canonical_name().to_string(),
                                rhs: r2.canonical_name().to_string(),
                            }),
                            _ => None,
                        };
                    }
                }
                "cbz" | "cbnz" => {
                    if let Some(Operand::Reg(r)) = instr.operands.first() {
                        let cname = r.canonical_name().to_string();
                        if lower_m == "cbz" {
                            non_zero_regs.insert(cname);
                        } else {
                            Self::set_reg_interval(
                                &cname,
                                AsmInterval::point(0),
                                &mut reg_intervals,
                                &mut non_zero_regs,
                            );
                        }
                    }
                }
                "je" | "jz" | "jne" | "jnz" | "jl" | "jnge" | "jle" | "jng" | "jg" | "jnle"
                | "jge" | "jnl" | "ja" | "jnbe" | "jae" | "jnb" | "jnc" | "jb" | "jnae"
                | "jc" | "jbe" | "jna" | "b.eq" | "b.ne" | "b.lt" | "b.le" | "b.gt"
                | "b.ge" | "b.hi" | "b.hs" | "b.cs" | "b.lo" | "b.cc" | "b.ls" => {
                    if let Some(cmp) = &last_cmp {
                        Self::apply_branch_fallthrough(
                            lower_m.as_str(),
                            cmp,
                            &mut reg_intervals,
                            &mut non_zero_regs,
                        );
                    }
                }
                "jmp" | "b" => {
                    reg_intervals.clear();
                    non_zero_regs.clear();
                    last_cmp = None;
                }
                "call" | "bl" | "blr" => {
                    let ret_reg = if self.arch == Arch::X86_64 { "rax" } else { "x0" };
                    reg_intervals.remove(ret_reg);
                    non_zero_regs.remove(ret_reg);
                    last_cmp = None;
                }
                _ => {}
            }

            // 4. Determine Destination and Memory Targets
            let (dst_op, _src_ops) = Self::get_destination_and_sources(instr, is_att, self.arch);

            // ==========================================
            // Check 1a: stack reads stay in mapped memory
            // ==========================================
            // x87 loads read memory without writing it, so they carry a read obligation
            // instead of the (previously wrongly inferred) store obligation: the access is
            // safe inside the allocated frame, in the leaf red zone, or in the caller's
            // outgoing-argument area above the entry stack pointer. Anything else (an
            // indexed read with an unknown index) stays unclaimed.
            if Self::is_x87_load(base_m) {
                for op in &instr.operands {
                    if let Operand::Mem { base, disp, index, .. } = op {
                        if index.is_some() || base.class != RegClass::StackPointer {
                            continue;
                        }
                        result.obligations_total += 1;
                        // Safe: the return-address slot at [sp + 0], the allocated frame and
                        // the caller's outgoing-argument area above the entry stack pointer
                        // are all mapped; a leaf may additionally read its red zone.
                        if *disp >= 0 || (is_leaf_function && *disp >= -128) {
                            result.obligations_proved_safe += 1;
                        }
                    }
                }
            }

            // ==========================================
            // Check 1: asm-stack-smash
            // ==========================================
            if let Some(Operand::Mem { base, disp, index, scale }) = &dst_op {
                if base.class == RegClass::StackPointer || base.class == RegClass::FramePointer {
                    result.obligations_total += 1;
                    let is_sp = base.class == RegClass::StackPointer;

                    if let Some(idx_reg) = index {
                        let cname = idx_reg.canonical_name();
                        let iv = reg_intervals
                            .get(cname)
                            .copied()
                            .unwrap_or_else(AsmInterval::unknown);
                        let clean_idx = sanitize_ident(cname);
                        let scaled_idx = if *scale == 1 {
                            VirExpr::Var(clean_idx)
                        } else {
                            VirExpr::Binary(
                                VirBinaryOp::Mul,
                                Box::new(VirExpr::Var(clean_idx)),
                                Box::new(VirExpr::ConstInt(*scale as i128, 64)),
                            )
                        };
                        let offset_vir = if *disp == 0 {
                            scaled_idx
                        } else {
                            VirExpr::Binary(
                                VirBinaryOp::Add,
                                Box::new(VirExpr::ConstInt(*disp as i128, 64)),
                                Box::new(scaled_idx),
                            )
                        };

                        if iv.is_bounded() {
                            let violation = if is_sp {
                                if allocated_frame_size > 0 {
                                    let lo_viol = VirExpr::Binary(
                                        VirBinaryOp::Lt,
                                        Box::new(offset_vir.clone()),
                                        Box::new(VirExpr::ConstInt(0, 64)),
                                    );
                                    let hi_viol = VirExpr::Binary(
                                        VirBinaryOp::Ge,
                                        Box::new(offset_vir),
                                        Box::new(VirExpr::ConstInt(allocated_frame_size as i128, 64)),
                                    );
                                    VirExpr::Binary(
                                        VirBinaryOp::Or,
                                        Box::new(lo_viol),
                                        Box::new(hi_viol),
                                    )
                                } else {
                                    VirExpr::Binary(
                                        VirBinaryOp::Le,
                                        Box::new(offset_vir),
                                        Box::new(VirExpr::ConstInt(0, 64)),
                                    )
                                }
                            } else if allocated_frame_size > 0 {
                                let lo_viol = VirExpr::Binary(
                                    VirBinaryOp::Lt,
                                    Box::new(offset_vir.clone()),
                                    Box::new(VirExpr::ConstInt(-allocated_frame_size as i128, 64)),
                                );
                                let hi_viol = VirExpr::Binary(
                                    VirBinaryOp::Ge,
                                    Box::new(offset_vir),
                                    Box::new(VirExpr::ConstInt(8, 64)),
                                );
                                VirExpr::Binary(
                                    VirBinaryOp::Or,
                                    Box::new(lo_viol),
                                    Box::new(hi_viol),
                                )
                            } else {
                                VirExpr::Binary(
                                    VirBinaryOp::Eq,
                                    Box::new(offset_vir),
                                    Box::new(VirExpr::ConstInt(8, 64)),
                                )
                            };

                            match Self::verify_reg_with_vir_smt(
                                cname,
                                iv,
                                non_zero_regs.contains(cname),
                                &violation,
                                1500,
                            ) {
                                SolverVerdict::Pass => {
                                    result.obligations_proved_safe += 1;
                                }
                                SolverVerdict::Fail { model } => {
                                    let witness = Self::format_z3_witness(&[cname.to_string()], &model);
                                    result.findings.push(Finding {
                                        file: file_path.to_string(),
                                        line: instr.line,
                                        class: "asm-stack-smash".into(),
                                        verdict: "proved-defect".into(),
                                        message: format!(
                                            "indexed stack write via [{} + {}*{} + {}] exceeds stack frame bounds [Z3 witness: {}]",
                                            base.display_name(),
                                            idx_reg.display_name(),
                                            scale,
                                            disp,
                                            witness
                                        ),
                                    });
                                }
                                SolverVerdict::Warn { .. } => {
                                    result.findings.push(Finding {
                                        file: file_path.to_string(),
                                        line: instr.line,
                                        class: "asm-stack-smash".into(),
                                        verdict: "possible-defect".into(),
                                        message: format!(
                                            "indexed stack write with index register '{}' relative to '{}'",
                                            idx_reg.display_name(),
                                            base.display_name()
                                        ),
                                    });
                                }
                            }
                        } else {
                            result.findings.push(Finding {
                                file: file_path.to_string(),
                                line: instr.line,
                                class: "asm-stack-smash".into(),
                                verdict: "possible-defect".into(),
                                message: format!(
                                    "indexed stack write with unconstrained index '{}' relative to '{}'",
                                    idx_reg.display_name(),
                                    base.display_name()
                                ),
                            });
                        }
                    } else if is_sp {
                        if (base_m == "stp" || base_m == "str") && instr.raw.ends_with('!') {
                            // Pre-indexed stack frame allocation write: allocates frame and writes within it
                            result.obligations_proved_safe += 1;
                        } else if matches!(base_m, "push" | "pushq" | "pushl" | "pushw") {
                            // x86 push decrements rsp before writing, allocating a fresh slot below the return address
                            result.obligations_proved_safe += 1;
                        } else if allocated_frame_size == 0 {
                            // `[sp + 0]` at entry is the return-address slot only on ABIs that
                            // push the return address; on link-register ABIs (x30/ra/lr) the
                            // word at [sp] belongs to nobody, so the claim would be false.
                            if *disp == 0 && !self.stack_return_slot {
                                // no return-address slot on this ABI: no claim
                            } else if *disp == 0 {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "write to [{}] at function entry overwrites return address slot",
                                        base.display_name()
                                    ),
                                });
                            } else if *disp < 0 {
                                if self.arch == Arch::X86_64 && is_leaf_function && *disp >= -128 {
                                    // SysV red zone: leaf functions may use [-128, -1](%rsp).
                                    result.obligations_proved_safe += 1;
                                } else {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "possible-defect".into(),
                                    message: format!(
                                        "stack write at negative offset {} below stack pointer",
                                        disp
                                    ),
                                });
                                }
                            } else {
                                result.obligations_proved_safe += 1;
                            }
                        } else {
                            // Stack frame allocated of size `allocated_frame_size`
                            if *disp == allocated_frame_size {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "stack buffer write at offset {} overwrites saved return address slot",
                                        disp
                                    ),
                                });
                            } else if *disp > allocated_frame_size {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "stack buffer write at offset {} exceeds frame size {} (caller stack corruption)",
                                        disp, allocated_frame_size
                                    ),
                                });
                            } else if *disp < 0 {
                                if self.arch == Arch::X86_64 && is_leaf_function && *disp >= -128 {
                                    // SysV red zone: leaf functions may use [-128, -1](%rsp).
                                    result.obligations_proved_safe += 1;
                                } else {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "possible-defect".into(),
                                    message: format!(
                                        "stack buffer write at negative offset {} below current stack pointer",
                                        disp
                                    ),
                                });
                                }
                            } else {
                                result.obligations_proved_safe += 1;
                            }
                        }
                    } else {
                        // Base is Frame Pointer (rbp in x86_64, x29 in AArch64)
                        if self.arch == Arch::X86_64 {
                            if *disp == 8 {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "proved-defect".into(),
                                    message: "write to 8(%rbp) overwrites saved return address".into(),
                                });
                            } else if allocated_frame_size > 0 && *disp < -allocated_frame_size {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "possible-defect".into(),
                                    message: format!(
                                        "stack write at offset {}(%rbp) exceeds allocated frame size {}",
                                        disp, allocated_frame_size
                                    ),
                                });
                            } else {
                                result.obligations_proved_safe += 1;
                            }
                        } else {
                            // AArch64 X29: [x29, #8] holds stored link register x30
                            if *disp == 8 {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-stack-smash".into(),
                                    verdict: "proved-defect".into(),
                                    message: "write to [x29, #8] overwrites stored link register (return address)".into(),
                                });
                            } else {
                                result.obligations_proved_safe += 1;
                            }
                        }
                    }
                }
            }

            // ==========================================
            // Check 2: asm-unaligned-simd
            // ==========================================
            if matches!(base_m, "movaps" | "movdqa") {
                for op in &instr.operands {
                    if let Operand::Mem { base, disp, .. } = op {
                        result.obligations_total += 1;
                        if base.class == RegClass::StackPointer || base.class == RegClass::FramePointer {
                            if *disp % 16 != 0 {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-unaligned-simd".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "SIMD instruction '{}' accesses unaligned stack offset {} (must be 16-byte aligned)",
                                        instr.mnemonic, disp
                                    ),
                                });
                            } else if base.class == RegClass::StackPointer {
                                // In System V ABI, RSP at function entry is 8 mod 16
                                let rsp_alignment = ((sp_delta + 8).rem_euclid(16)) as i64;
                                if (rsp_alignment + disp) % 16 != 0 {
                                    result.findings.push(Finding {
                                        file: file_path.to_string(),
                                        line: instr.line,
                                        class: "asm-unaligned-simd".into(),
                                        verdict: "proved-defect".into(),
                                        message: format!(
                                            "SIMD instruction '{}' executed when stack pointer is not 16-byte aligned",
                                            instr.mnemonic
                                        ),
                                    });
                                } else {
                                    result.obligations_proved_safe += 1;
                                }
                            } else {
                                result.obligations_proved_safe += 1;
                            }
                        } else {
                            if *disp % 16 != 0 {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-unaligned-simd".into(),
                                    verdict: "possible-defect".into(),
                                    message: format!(
                                        "SIMD instruction '{}' accesses unaligned memory offset {}",
                                        instr.mnemonic, disp
                                    ),
                                });
                            } else {
                                result.obligations_proved_safe += 1;
                            }
                        }
                    }
                }
            }

            // ==========================================
            // Check 3: asm-callee-saved-clobber (Track writes)
            // ==========================================
            if let Some(Operand::Reg(dst_reg)) = &dst_op {
                if dst_reg.is_callee_saved() {
                    // Frame pointer setup: mov rsp, rbp after push rbp is standard, not a clobber
                    let is_standard_fp_setup = dst_reg.canonical_name() == "rbp"
                        && base_m == "mov"
                        && has_frame_pointer;

                    if !is_standard_fp_setup {
                        modified_callee_saved
                            .entry(dst_reg.canonical_name().to_string())
                            .or_insert(instr.line);
                    }
                }
            }

            // ==========================================
            // Check 4: asm-div-by-zero
            // ==========================================
            if matches!(base_m, "idiv" | "div" | "sdiv" | "udiv") {
                result.obligations_total += 1;

                let divisor_op = if self.arch == Arch::X86_64 {
                    instr.operands.first()
                } else {
                    instr.operands.last()
                };

                match divisor_op {
                    Some(Operand::Imm(0)) => {
                        result.findings.push(Finding {
                            file: file_path.to_string(),
                            line: instr.line,
                            class: "asm-div-by-zero".into(),
                            verdict: "proved-defect".into(),
                            message: format!("division by constant zero in '{}'", instr.mnemonic),
                        });
                    }
                    Some(Operand::Reg(r)) if r.canonical_name() == "xzr" || r.canonical_name() == "wzr" => {
                        result.findings.push(Finding {
                            file: file_path.to_string(),
                            line: instr.line,
                            class: "asm-div-by-zero".into(),
                            verdict: "proved-defect".into(),
                            message: format!("division by zero register '{}' in '{}'", r.display_name(), instr.mnemonic),
                        });
                    }
                    Some(Operand::Reg(r)) => {
                        let cname = r.canonical_name();
                        let iv = reg_intervals
                            .get(cname)
                            .copied()
                            .unwrap_or_else(AsmInterval::unknown);

                        if iv.is_constant() {
                            if iv.min == 0 {
                                result.findings.push(Finding {
                                    file: file_path.to_string(),
                                    line: instr.line,
                                    class: "asm-div-by-zero".into(),
                                    verdict: "proved-defect".into(),
                                    message: format!(
                                        "division by register '{}' known to be zero in '{}'",
                                        r.display_name(), instr.mnemonic
                                    ),
                                });
                            } else {
                                result.obligations_proved_safe += 1;
                            }
                        } else if iv.is_bounded() {
                            let violation = VirExpr::Binary(
                                VirBinaryOp::Eq,
                                Box::new(VirExpr::Var(sanitize_ident(cname))),
                                Box::new(VirExpr::ConstInt(0, 64)),
                            );
                            match Self::verify_reg_with_vir_smt(
                                cname,
                                iv,
                                non_zero_regs.contains(cname),
                                &violation,
                                1500,
                            ) {
                                SolverVerdict::Pass => {
                                    result.obligations_proved_safe += 1;
                                }
                                SolverVerdict::Fail { model } => {
                                    let witness = Self::format_z3_witness(&[cname.to_string()], &model);
                                    result.findings.push(Finding {
                                        file: file_path.to_string(),
                                        line: instr.line,
                                        class: "asm-div-by-zero".into(),
                                        verdict: "proved-defect".into(),
                                        message: format!(
                                            "division by register '{}' may be zero in '{}' [Z3 witness: {}]",
                                            r.display_name(),
                                            instr.mnemonic,
                                            witness
                                        ),
                                    });
                                }
                                SolverVerdict::Warn { .. } => {
                                    if iv.is_strictly_positive()
                                        || iv.is_strictly_negative()
                                        || non_zero_regs.contains(cname)
                                    {
                                        result.obligations_proved_safe += 1;
                                    } else {
                                        result.findings.push(Finding {
                                            file: file_path.to_string(),
                                            line: instr.line,
                                            class: "asm-div-by-zero".into(),
                                            verdict: "possible-defect".into(),
                                            message: format!(
                                                "division by register '{}' with potentially zero divisor in '{}'",
                                                r.display_name(), instr.mnemonic
                                            ),
                                        });
                                    }
                                }
                            }
                        } else if non_zero_regs.contains(cname) {
                            result.obligations_proved_safe += 1;
                        } else {
                            result.findings.push(Finding {
                                file: file_path.to_string(),
                                line: instr.line,
                                class: "asm-div-by-zero".into(),
                                verdict: "possible-defect".into(),
                                message: format!(
                                    "division by register '{}' with potentially zero divisor (unguarded) in '{}'",
                                    r.display_name(), instr.mnemonic
                                ),
                            });
                        }
                    }
                    Some(Operand::Imm(_)) => {
                        result.obligations_proved_safe += 1;
                    }
                    _ => {
                        result.findings.push(Finding {
                            file: file_path.to_string(),
                            line: instr.line,
                            class: "asm-div-by-zero".into(),
                            verdict: "possible-defect".into(),
                            message: format!(
                                "division with unverified divisor in '{}'",
                                instr.mnemonic
                            ),
                        });
                    }
                }
            }

            // ==========================================
            // Check 5: asm-stack-imbalance
            // ==========================================
            if base_m == "ret" {
                result.obligations_total += 1;
                if sp_delta != 0 {
                    result.findings.push(Finding {
                        file: file_path.to_string(),
                        line: instr.line,
                        class: "asm-stack-imbalance".into(),
                        verdict: "proved-defect".into(),
                        message: format!(
                            "stack pointer modified with net delta {} before return in '{}'",
                            sp_delta, func.name
                        ),
                    });
                } else {
                    result.obligations_proved_safe += 1;
                }
                reg_intervals.clear();
                non_zero_regs.clear();
                last_cmp = None;
            }
        }

        // Post-function check for asm-callee-saved-clobber
        for (reg, line) in &modified_callee_saved {
            result.obligations_total += 1;
            let is_saved = saved_regs.contains(reg);
            let is_restored = restored_regs.contains(reg);

            if !is_saved || !is_restored {
                let reason = match (!is_saved, !is_restored) {
                    (true, true) => format!("callee-saved register '{}' modified without being saved or restored", reg),
                    (true, false) => format!("callee-saved register '{}' modified without being saved at entry", reg),
                    (false, true) => format!("callee-saved register '{}' was saved but not restored before return", reg),
                    _ => unreachable!(),
                };
                result.findings.push(Finding {
                    file: file_path.to_string(),
                    line: *line,
                    class: "asm-callee-saved-clobber".into(),
                    verdict: "proved-defect".into(),
                    message: format!("{} in function '{}'", reason, func.name),
                });
            } else {
                result.obligations_proved_safe += 1;
            }
        }

        result
    }

    /// Lower an assembly `Function` into a linear sequence of `MicroOp`s.
    pub fn lower_to_micro_ops(&self, func: &Function) -> Vec<MicroOp> {
        let is_att = self.arch == Arch::X86_64 && Self::is_att_syntax(func);
        let mut ops = Vec::with_capacity(func.instructions.len());

        for instr in &func.instructions {
            let base_m = Self::base_mnemonic(&instr.mnemonic).to_ascii_lowercase();
            let (dst, srcs) = Self::get_destination_and_sources(instr, is_att, self.arch);
            let mut clobbers = Vec::new();
            if let Some(Operand::Reg(r)) = &dst {
                clobbers.push(*r);
            }

            let sp_delta = match (self.arch, base_m.as_str()) {
                (Arch::X86_64, "push") => -8,
                (Arch::X86_64, "pop") => 8,
                (Arch::X86_64, "sub") => {
                    if let (Some(Operand::Reg(r)), Some(Operand::Imm(imm))) = (&dst, srcs.first()) {
                        if r.canonical_name() == "rsp" { -*imm } else { 0 }
                    } else {
                        0
                    }
                }
                (Arch::X86_64, "add") => {
                    if let (Some(Operand::Reg(r)), Some(Operand::Imm(imm))) = (&dst, srcs.first()) {
                        if r.canonical_name() == "rsp" { *imm } else { 0 }
                    } else {
                        0
                    }
                }
                (Arch::AArch64, "sub") => {
                    if let (Some(Operand::Reg(r)), Some(Operand::Imm(imm))) = (&dst, srcs.get(1)) {
                        if r.canonical_name() == "sp" { -*imm } else { 0 }
                    } else {
                        0
                    }
                }
                (Arch::AArch64, "add") => {
                    if let (Some(Operand::Reg(r)), Some(Operand::Imm(imm))) = (&dst, srcs.get(1)) {
                        if r.canonical_name() == "sp" { *imm } else { 0 }
                    } else {
                        0
                    }
                }
                _ => 0,
            };

            let kind = match base_m.as_str() {
                "push" => OpKind::Push,
                "pop" => OpKind::Pop,
                "call" | "bl" | "blr" => OpKind::Call,
                "ret" => OpKind::Ret,
                "idiv" | "div" | "sdiv" | "udiv" => OpKind::Div,
                m if m == "jmp"
                    || m == "b"
                    || m.starts_with("b.")
                    || m == "cbz"
                    || m == "cbnz"
                    || m == "tbz"
                    || m == "tbnz"
                    || matches!(
                        m,
                        "je" | "jz"
                            | "jne"
                            | "jnz"
                            | "jl"
                            | "jnge"
                            | "jle"
                            | "jng"
                            | "jg"
                            | "jnle"
                            | "jge"
                            | "jnl"
                            | "ja"
                            | "jnbe"
                            | "jae"
                            | "jnb"
                            | "jnc"
                            | "jb"
                            | "jnae"
                            | "jc"
                            | "jbe"
                            | "jna"
                    ) =>
                {
                    OpKind::Branch
                }
                _ if sp_delta < 0 => OpKind::Prologue,
                _ if sp_delta > 0 => OpKind::Epilogue,
                _ if matches!(&dst, Some(Operand::Mem { .. })) => OpKind::Store,
                _ if srcs.iter().any(|s| matches!(s, Operand::Mem { .. })) => OpKind::Load,
                _ => OpKind::Compute,
            };

            ops.push(MicroOp {
                kind,
                dst,
                srcs,
                clobbers,
                sp_delta,
                src_offset: instr.line as u64,
                line: instr.line,
            });
        }

        ops
    }

    /// Lower an assembly `Function` and its `MicroOp`s into an optimized Keller-VIR `VirFunction`.
    pub fn to_vir_function(&self, func: &Function) -> VirFunction {
        let micro_ops = self.lower_to_micro_ops(func);
        let is_att = self.arch == Arch::X86_64 && Self::is_att_syntax(func);

        let mut seen_params: Vec<String> = Vec::new();
        let mut defined_regs: HashSet<String> = HashSet::new();
        for op in &micro_ops {
            for s in &op.srcs {
                match s {
                    Operand::Reg(r) => {
                        let cname = r.canonical_name().to_string();
                        if cname != "xzr"
                            && cname != "wzr"
                            && !defined_regs.contains(&cname)
                            && !seen_params.contains(&cname)
                        {
                            seen_params.push(cname);
                        }
                    }
                    Operand::Mem { base, index, .. } => {
                        for r in std::iter::once(base).chain(index.iter()) {
                            let cname = r.canonical_name().to_string();
                            if cname != "xzr"
                                && cname != "wzr"
                                && !defined_regs.contains(&cname)
                                && !seen_params.contains(&cname)
                            {
                                seen_params.push(cname);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some(Operand::Reg(d)) = &op.dst {
                defined_regs.insert(d.canonical_name().to_string());
            }
        }

        let params: Vec<VirParam> = seen_params
            .into_iter()
            .map(|name| VirParam {
                name: sanitize_ident(&name),
                ty: VirType::Int(64),
            })
            .collect();

        let mut blocks: Vec<VirBasicBlock> = Vec::new();
        let mut cur_label = "entry".to_string();
        let mut cur_stmts: Vec<VirStatement> = Vec::new();
        let mut bb_counter: usize = 0;

        for (instr, op) in func.instructions.iter().zip(micro_ops.iter()) {
            let base_m = Self::base_mnemonic(&instr.mnemonic).to_ascii_lowercase();
            match op.kind {
                OpKind::Div => {
                    let div_op = if self.arch == Arch::X86_64 {
                        instr.operands.first()
                    } else {
                        instr.operands.last()
                    };
                    if let Some(d) = div_op {
                        let div_vir = Self::operand_to_vir(d);
                        cur_stmts.push(VirStatement::Assert(
                            VirExpr::Binary(
                                VirBinaryOp::Ne,
                                Box::new(div_vir),
                                Box::new(VirExpr::ConstInt(0, 64)),
                            ),
                            DiagnosticKind::DivisionByZero,
                        ));
                    }
                }
                OpKind::Store => {
                    if let Some(Operand::Mem { base, disp, index, scale }) = &op.dst {
                        let base_vir = VirExpr::Var(sanitize_ident(base.canonical_name()));
                        let disp_vir = VirExpr::ConstInt(*disp as i128, 64);
                        let mut addr = VirExpr::Binary(
                            VirBinaryOp::Add,
                            Box::new(base_vir),
                            Box::new(disp_vir),
                        );
                        if let Some(idx) = index {
                            let idx_term = VirExpr::Binary(
                                VirBinaryOp::Mul,
                                Box::new(VirExpr::Var(sanitize_ident(idx.canonical_name()))),
                                Box::new(VirExpr::ConstInt(*scale as i128, 64)),
                            );
                            addr = VirExpr::Binary(
                                VirBinaryOp::Add,
                                Box::new(addr),
                                Box::new(idx_term),
                            );
                        }
                        let val_vir = op
                            .srcs
                            .first()
                            .map(Self::operand_to_vir)
                            .unwrap_or(VirExpr::ConstInt(0, 64));
                        cur_stmts.push(VirStatement::Assign(
                            format!("mem_{}", sanitize_ident(base.canonical_name())),
                            VirExpr::Binary(VirBinaryOp::Add, Box::new(addr), Box::new(val_vir)),
                        ));
                    }
                }
                OpKind::Compute | OpKind::Load | OpKind::Prologue | OpKind::Epilogue => {
                    if let Some(Operand::Reg(dreg)) = &op.dst {
                        let rhs = if base_m == "xor" && instr.operands.len() >= 2 {
                            match (&instr.operands[0], &instr.operands[1]) {
                                (Operand::Reg(a), Operand::Reg(b))
                                    if a.canonical_name() == b.canonical_name() =>
                                {
                                    VirExpr::ConstInt(0, 64)
                                }
                                (a, b) => VirExpr::Call {
                                    target: "xor".into(),
                                    args: vec![Self::operand_to_vir(a), Self::operand_to_vir(b)],
                                },
                            }
                        } else if matches!(base_m.as_str(), "add" | "sub" | "imul") {
                            let (lhs_op, rhs_op) = if self.arch == Arch::AArch64
                                && instr.operands.len() >= 3
                            {
                                (&instr.operands[1], &instr.operands[2])
                            } else if is_att && instr.operands.len() >= 2 {
                                (&instr.operands[1], &instr.operands[0])
                            } else if instr.operands.len() >= 2 {
                                (&instr.operands[0], &instr.operands[1])
                            } else {
                                (op.dst.as_ref().unwrap(), op.srcs.first().unwrap_or(op.dst.as_ref().unwrap()))
                            };
                            let vop = match base_m.as_str() {
                                "add" => VirBinaryOp::Add,
                                "sub" => VirBinaryOp::Sub,
                                _ => VirBinaryOp::Mul,
                            };
                            VirExpr::Binary(
                                vop,
                                Box::new(Self::operand_to_vir(lhs_op)),
                                Box::new(Self::operand_to_vir(rhs_op)),
                            )
                        } else if let Some(s) = op.srcs.first() {
                            Self::operand_to_vir(s)
                        } else {
                            VirExpr::ConstInt(0, 64)
                        };
                        cur_stmts.push(VirStatement::Assign(
                            sanitize_ident(dreg.canonical_name()),
                            rhs,
                        ));
                    }
                }
                OpKind::Branch => {
                    bb_counter += 1;
                    let next_label = format!("bb_{}", bb_counter);
                    let terminator = if matches!(base_m.as_str(), "jmp" | "b") {
                        VirTerminator::Goto(next_label.clone())
                    } else {
                        VirTerminator::Branch {
                            guard: VirExpr::ConstBool(false),
                            then_block: next_label.clone(),
                            else_block: next_label.clone(),
                        }
                    };
                    blocks.push(VirBasicBlock {
                        label: std::mem::replace(&mut cur_label, next_label),
                        statements: std::mem::take(&mut cur_stmts),
                        terminator,
                    });
                }
                OpKind::Ret => {
                    bb_counter += 1;
                    let next_label = format!("bb_{}", bb_counter);
                    let ret_reg = if self.arch == Arch::X86_64 { "rax" } else { "x0" };
                    blocks.push(VirBasicBlock {
                        label: std::mem::replace(&mut cur_label, next_label),
                        statements: std::mem::take(&mut cur_stmts),
                        terminator: VirTerminator::Return(Some(VirExpr::Var(ret_reg.into()))),
                    });
                }
                OpKind::Push | OpKind::Pop | OpKind::Call => {}
            }
        }

        let ret_reg = if self.arch == Arch::X86_64 { "rax" } else { "x0" };
        blocks.push(VirBasicBlock {
            label: cur_label,
            statements: cur_stmts,
            terminator: VirTerminator::Return(Some(VirExpr::Var(ret_reg.into()))),
        });

        let vir_func = VirFunction {
            name: func.name.clone(),
            params,
            return_type: VirType::Int(64),
            effects: EffectSet::default(),
            blocks,
        };

        optimize_function(vir_func)
    }

    fn operand_to_vir(op: &Operand) -> VirExpr {
        match op {
            Operand::Imm(v) => VirExpr::ConstInt(*v as i128, 64),
            Operand::Reg(r) => {
                let cname = r.canonical_name();
                if cname == "xzr" || cname == "wzr" {
                    VirExpr::ConstInt(0, 64)
                } else {
                    VirExpr::Var(sanitize_ident(cname))
                }
            }
            Operand::Mem { base, disp, index, scale } => {
                let mut expr = VirExpr::Binary(
                    VirBinaryOp::Add,
                    Box::new(VirExpr::Var(sanitize_ident(base.canonical_name()))),
                    Box::new(VirExpr::ConstInt(*disp as i128, 64)),
                );
                if let Some(idx) = index {
                    let scaled = VirExpr::Binary(
                        VirBinaryOp::Mul,
                        Box::new(VirExpr::Var(sanitize_ident(idx.canonical_name()))),
                        Box::new(VirExpr::ConstInt(*scale as i128, 64)),
                    );
                    expr = VirExpr::Binary(VirBinaryOp::Add, Box::new(expr), Box::new(scaled));
                }
                expr
            }
            Operand::Label(lbl) => VirExpr::Var(sanitize_ident(lbl)),
        }
    }

    fn set_reg_interval(
        reg: &str,
        iv: AsmInterval,
        reg_intervals: &mut HashMap<String, AsmInterval>,
        non_zero_regs: &mut HashSet<String>,
    ) {
        if iv.is_strictly_positive() || iv.is_strictly_negative() {
            non_zero_regs.insert(reg.to_string());
        } else {
            non_zero_regs.remove(reg);
        }
        if iv == AsmInterval::unknown() {
            reg_intervals.remove(reg);
        } else {
            reg_intervals.insert(reg.to_string(), iv);
        }
    }

    fn refine_reg_interval(
        reg: &str,
        min: Option<i64>,
        max: Option<i64>,
        reg_intervals: &mut HashMap<String, AsmInterval>,
        non_zero_regs: &mut HashSet<String>,
    ) {
        let cur = reg_intervals
            .get(reg)
            .copied()
            .unwrap_or_else(AsmInterval::unknown);
        let refined = cur.refine(min, max);
        if refined.is_strictly_positive() || refined.is_strictly_negative() {
            non_zero_regs.insert(reg.to_string());
        } else if refined.is_constant() && refined.min == 0 {
            non_zero_regs.remove(reg);
        }
        if refined != AsmInterval::unknown() {
            reg_intervals.insert(reg.to_string(), refined);
        }
    }

    fn apply_branch_fallthrough(
        branch_m: &str,
        cmp: &CmpState,
        reg_intervals: &mut HashMap<String, AsmInterval>,
        non_zero_regs: &mut HashSet<String>,
    ) {
        match cmp {
            CmpState::TestSelf(reg) => match branch_m {
                "jz" | "je" | "b.eq" => {
                    non_zero_regs.insert(reg.clone());
                }
                "jnz" | "jne" | "b.ne" => {
                    Self::refine_reg_interval(
                        reg,
                        Some(0),
                        Some(0),
                        reg_intervals,
                        non_zero_regs,
                    );
                }
                "js" | "b.mi" => {
                    // fallthrough: non-negative
                    Self::refine_reg_interval(reg, Some(0), None, reg_intervals, non_zero_regs);
                }
                _ => {}
            },
            CmpState::CmpRegImm { reg, imm } => {
                Self::apply_cmp_interval_fallthrough(
                    branch_m,
                    reg,
                    AsmInterval::point(*imm),
                    reg_intervals,
                    non_zero_regs,
                );
            }
            CmpState::CmpRegReg { lhs, rhs } => {
                if let Some(&rhs_iv) = reg_intervals.get(rhs) {
                    if rhs_iv.is_bounded() {
                        Self::apply_cmp_interval_fallthrough(
                            branch_m,
                            lhs,
                            rhs_iv,
                            reg_intervals,
                            non_zero_regs,
                        );
                    }
                }
            }
        }
    }

    fn apply_cmp_interval_fallthrough(
        branch_m: &str,
        reg: &str,
        rhs_iv: AsmInterval,
        reg_intervals: &mut HashMap<String, AsmInterval>,
        non_zero_regs: &mut HashSet<String>,
    ) {
        match branch_m {
            "je" | "jz" | "b.eq" => {
                if rhs_iv.is_constant() && rhs_iv.min == 0 {
                    non_zero_regs.insert(reg.to_string());
                }
            }
            "jne" | "jnz" | "b.ne" => {
                Self::refine_reg_interval(
                    reg,
                    rhs_iv.has_lower().then_some(rhs_iv.min),
                    rhs_iv.has_upper().then_some(rhs_iv.max),
                    reg_intervals,
                    non_zero_regs,
                );
            }
            "jl" | "jnge" | "b.lt" => {
                // !(reg < rhs) => reg >= rhs.min
                if rhs_iv.has_lower() {
                    Self::refine_reg_interval(
                        reg,
                        Some(rhs_iv.min),
                        None,
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            "jle" | "jng" | "b.le" => {
                // !(reg <= rhs) => reg >= rhs.min + 1
                if rhs_iv.has_lower() {
                    Self::refine_reg_interval(
                        reg,
                        Some(rhs_iv.min.saturating_add(1)),
                        None,
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            "jg" | "jnle" | "b.gt" => {
                // !(reg > rhs) => reg <= rhs.max
                if rhs_iv.has_upper() {
                    Self::refine_reg_interval(
                        reg,
                        None,
                        Some(rhs_iv.max),
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            "jge" | "jnl" | "b.ge" => {
                // !(reg >= rhs) => reg <= rhs.max - 1
                if rhs_iv.has_upper() {
                    Self::refine_reg_interval(
                        reg,
                        None,
                        Some(rhs_iv.max.saturating_sub(1)),
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            "ja" | "jnbe" | "b.hi" => {
                // unsigned !(reg > rhs) => 0 <= reg <= rhs.max (when non-negative)
                if rhs_iv.has_upper() && rhs_iv.max >= 0 {
                    Self::refine_reg_interval(
                        reg,
                        Some(0),
                        Some(rhs_iv.max),
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            "jae" | "jnb" | "jnc" | "b.hs" | "b.cs" => {
                // unsigned !(reg >= rhs) => 0 <= reg <= rhs.max - 1 (when > 0)
                if rhs_iv.has_upper() && rhs_iv.max > 0 {
                    Self::refine_reg_interval(
                        reg,
                        Some(0),
                        Some(rhs_iv.max.saturating_sub(1)),
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            "jb" | "jnae" | "jc" | "b.lo" | "b.cc" => {
                // unsigned !(reg < rhs) => reg >= rhs.min (when >= 0)
                if rhs_iv.has_lower() && rhs_iv.min >= 0 {
                    Self::refine_reg_interval(
                        reg,
                        Some(rhs_iv.min),
                        None,
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            "jbe" | "jna" | "b.ls" => {
                // unsigned !(reg <= rhs) => reg >= rhs.min + 1 (when >= 0)
                if rhs_iv.has_lower() && rhs_iv.min >= 0 {
                    Self::refine_reg_interval(
                        reg,
                        Some(rhs_iv.min.saturating_add(1)),
                        None,
                        reg_intervals,
                        non_zero_regs,
                    );
                }
            }
            _ => {}
        }
    }

    fn verify_reg_with_vir_smt(
        reg_name: &str,
        iv: AsmInterval,
        is_non_zero: bool,
        violation: &VirExpr,
        timeout_ms: u64,
    ) -> SolverVerdict {
        let clean = sanitize_ident(reg_name);
        let mut assumptions = Vec::new();
        if iv.has_lower() {
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(VirExpr::Var(clean.clone())),
                Box::new(VirExpr::ConstInt(iv.min as i128, 64)),
            ));
        }
        if iv.has_upper() {
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Le,
                Box::new(VirExpr::Var(clean.clone())),
                Box::new(VirExpr::ConstInt(iv.max as i128, 64)),
            ));
        }
        if is_non_zero && iv.contains_zero() {
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ne,
                Box::new(VirExpr::Var(clean)),
                Box::new(VirExpr::ConstInt(0, 64)),
            ));
        }
        discharge_vir_obligation(&assumptions, violation, &[reg_name.to_string()], timeout_ms)
    }

    fn format_z3_witness(vars: &[String], model: &HashMap<String, String>) -> String {
        let mut parts = Vec::new();
        for v in vars {
            let clean = sanitize_ident(v);
            if let Some(val) = model.get(&clean).or_else(|| model.get(v)) {
                parts.push(format!("{}={}", v, val));
            }
        }
        if parts.is_empty() {
            let mut keys: Vec<&String> = model.keys().collect();
            keys.sort();
            for k in keys {
                if let Some(val) = model.get(k) {
                    parts.push(format!("{}={}", k, val));
                }
            }
        }
        if parts.is_empty() {
            "sat".to_string()
        } else {
            parts.join(", ")
        }
    }

    /// x87 loads: memory (or st(i)) is a source, the FPU stack is the destination.
    fn is_x87_load(m: &str) -> bool {
        let l = m.to_ascii_lowercase();
        l.starts_with("fld") || l.starts_with("fild") || l.starts_with("fbld")
    }

    /// x87 stores: the memory operand is written.
    fn is_x87_store(m: &str) -> bool {
        let l = m.to_ascii_lowercase();
        l.starts_with("fst") || l.starts_with("fist") || l.starts_with("fbstp")
    }

    /// Helper to identify destination operand and source operands for an instruction.
    fn get_destination_and_sources(
        instr: &Instruction,
        is_att: bool,
        arch: Arch,
    ) -> (Option<Operand>, Vec<Operand>) {
        let base_m = Self::base_mnemonic(&instr.mnemonic);

        // AArch64 store instructions
        if arch == Arch::AArch64 {
            match base_m {
                "str" | "stur" | "strb" | "strh" => {
                    if instr.operands.len() >= 2 {
                        return (Some(instr.operands[1].clone()), vec![instr.operands[0].clone()]);
                    }
                }
                "stp" => {
                    if instr.operands.len() >= 3 {
                        return (
                            Some(instr.operands[2].clone()),
                            vec![instr.operands[0].clone(), instr.operands[1].clone()],
                        );
                    }
                }
                "cmp" | "cmn" | "tst" | "b" | "bl" | "ret" => {
                    return (None, instr.operands.clone());
                }
                _ => {
                    // Normal AArch64: destination is first operand
                    if !instr.operands.is_empty() {
                        return (Some(instr.operands[0].clone()), instr.operands[1..].to_vec());
                    }
                }
            }
        }

        // x86_64
        match base_m {
            "push" => {
                let sp = Reg::RSP;
                (Some(Operand::Mem { base: sp, disp: 0, index: None, scale: 1 }), instr.operands.clone())
            }
            "pop" => {
                if let Some(first) = instr.operands.first() {
                    (Some(first.clone()), vec![])
                } else {
                    (None, vec![])
                }
            }
            "cmp" | "test" | "ret" | "call" | "nop" => {
                (None, instr.operands.clone())
            }
            // x87: `fld*`/`fild*`/`fbld` read memory into the FPU stack, only
            // `fst*`/`fist*`/`fbstp` write memory. Without this, `fldl 8(%rsp)` was read
            // as a store into the return-address slot.
            m if Self::is_x87_load(m) => (None, instr.operands.clone()),
            m if Self::is_x87_store(m) => {
                let dst = instr
                    .operands
                    .iter()
                    .rev()
                    .find(|o| matches!(o, Operand::Mem { .. }))
                    .cloned();
                (dst, instr.operands.clone())
            }
            // Address computation and loads write a register, never memory: `leaq
            // 8(%rsp), %rax` (x86), `lda sp, -FRAME(sp)` (Alpha), `adr`/`adrp` (AArch64),
            // `la` (MIPS), `ldw a0, (sp, 20)` / `ld.w a3, (sp, 32)` / `ldr x0, [sp, 8]`.
            // Without this the file-level AT&T heuristic made the memory operand the
            // destination and reported loads as return-address overwrites.
            "lea" | "lda" | "ldah" | "adr" | "adrp" | "la" | "ld" | "ldw" | "ldh" | "ldb"
            | "ldl" | "ldq" | "ldr" | "ldrb" | "ldrh" | "ldrsb" | "ldrsh" | "ldrsw" | "ldub"
            | "ldsb" | "ldsh" | "ld.w" | "ld.h" | "ld.b" | "ld.d" | "ldu" | "lduw" => {
                let dst = if is_att {
                    instr
                        .operands
                        .iter()
                        .rev()
                        .find(|o| matches!(o, Operand::Reg(_)))
                        .cloned()
                } else {
                    instr
                        .operands
                        .iter()
                        .find(|o| matches!(o, Operand::Reg(_)))
                        .cloned()
                };
                (dst, instr.operands.clone())
            }
            _ => {
                if is_att {
                    // AT&T syntax: 2-operand is (src, dst)
                    if instr.operands.len() >= 2 {
                        let dst = instr.operands.last().cloned();
                        let srcs = instr.operands[..instr.operands.len() - 1].to_vec();
                        (dst, srcs)
                    } else if instr.operands.len() == 1 {
                        (Some(instr.operands[0].clone()), instr.operands.clone())
                    } else {
                        (None, vec![])
                    }
                } else {
                    // Intel syntax: 2-operand is (dst, src)
                    if !instr.operands.is_empty() {
                        (Some(instr.operands[0].clone()), instr.operands[1..].to_vec())
                    } else {
                        (None, vec![])
                    }
                }
            }
        }
    }
}

impl Default for Verifier {
    fn default() -> Self {
        Self::new(Arch::X86_64)
    }
}
