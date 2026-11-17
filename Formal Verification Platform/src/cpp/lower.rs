//! Lowering from C++ AST to Keller-VIR SSA hypergraphs.
//!
//! Produces verification conditions for:
//! 1. Iterator invalidation freedom (`cpp-iterator-invalidation`)
//! 2. Absence of pure virtual calls (`cpp-pure-virtual-call`)
//! 3. Use after delete freedom (`cpp-use-after-delete`)
//! 4. Absence of double delete (`cpp-double-delete`)
//! 5. Null pointer dereference freedom (`cpp-null-deref`)
//! 6. Vector index in-bounds (`cpp-vector-oob`)
//! 7. Division by zero freedom (`cpp-div-by-zero`)

#![allow(dead_code)]

use crate::cpp::ast::*;
use crate::cpp::analyzer::Analyzer;
use crate::python::solver::sanitize_ident;
use crate::vir::ast::{
    DiagnosticKind, VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirParam, VirStatement,
    VirTerminator, VirType, VirUnaryOp,
};
use crate::vir::effect::EffectSet;
use std::collections::HashMap;

/// Result of lowering a C++ translation unit into Keller-VIR.
pub struct LowerResult {
    /// Hypergraph nodes: SSA values.
    pub nodes: Vec<Node>,
    /// Hyperedges: multi-argument operations linking nodes.
    pub edges: Vec<HyperEdge>,
    /// Verification conditions generated.
    pub vc: Vec<VerificationCondition>,
}

/// A node in the SSA hypergraph.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: usize,
    pub kind: NodeKind,
    pub label: String,
}

#[derive(Debug, Clone)]
pub enum NodeKind {
    /// A container object (vector, string).
    Container(String),
    /// An iterator derived from a container.
    IteratorOf(usize),
    /// A class instance.
    Instance(String),
    /// A vtable pointer.
    VTablePtr(String),
    /// A method call result.
    CallResult,
    /// A pointer reference.
    Pointer(String),
    /// An integer or scalar value.
    Scalar(String),
}

/// A hyperedge connecting multiple nodes via an operation.
#[derive(Debug, Clone)]
pub struct HyperEdge {
    pub op: String,
    pub inputs: Vec<usize>,
    pub output: Option<usize>,
    pub line: usize,
}

/// A verification condition to be discharged by the solver portfolio.
#[derive(Debug, Clone)]
pub struct VerificationCondition {
    pub name: String,
    pub kind: VcKind,
    pub description: String,
}

#[derive(Debug, Clone)]
pub enum VcKind {
    /// Assert that no iterator is used after an invalidating operation.
    IteratorValid { container: usize, op_index: usize },
    /// Assert that a virtual call target is not pure virtual.
    NoPureVirtualCall { call_site: usize, class_name: String },
    /// Assert no access after delete.
    UseAfterDelete { ptr_name: String, call_site: usize },
    /// Assert no double delete.
    NoDoubleDelete { ptr_name: String, call_site: usize },
    /// Assert no null dereference.
    NoNullDeref { ptr_name: String, call_site: usize },
    /// Assert vector access within bounds.
    VectorInBounds { vec_name: String, call_site: usize },
    /// Assert divisor is non-zero.
    NoDivByZero { divisor: String, call_site: usize },
}

/// Audit report produced in audit-only mode.
pub struct AuditReport {
    pub file_path: String,
    pub total_classes: usize,
    pub total_functions: usize,
    pub total_containers: usize,
    pub iterator_violations: Vec<String>,
    pub pure_virtual_call_sites: Vec<String>,
    pub memory_violations: Vec<String>,
    pub bounds_violations: Vec<String>,
    pub div_by_zero_violations: Vec<String>,
    pub vtable_integrity_ok: bool,
    pub passed: bool,
}

/// Lower a parsed translation unit into Keller-VIR hypergraph form.
pub fn lower_cpp(tu: &TranslationUnit) -> LowerResult {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut vc = Vec::new();

    // --- Lower classes and vtables ---
    for class in &tu.classes {
        let instance_id = nodes.len();
        nodes.push(Node {
            id: instance_id,
            kind: NodeKind::Instance(class.name.clone()),
            label: format!("inst.{}", class.name),
        });

        let vtable_id = nodes.len();
        nodes.push(Node {
            id: vtable_id,
            kind: NodeKind::VTablePtr(class.name.clone()),
            label: format!("vtable.{}", class.name),
        });

        edges.push(HyperEdge {
            op: "has_vtable".into(),
            inputs: vec![instance_id],
            output: Some(vtable_id),
            line: class.line,
        });

        for pv in class.pure_virtual_methods() {
            let relevant_calls: Vec<&VirtualCall> = tu
                .virtual_calls
                .iter()
                .filter(|c| c.method_name == pv.name && c.receiver_is_abstract)
                .collect();
            for call in relevant_calls {
                vc.push(VerificationCondition {
                    name: format!("no_pure_virtual_{}_{}", class.name, call.line),
                    kind: VcKind::NoPureVirtualCall {
                        call_site: call.line,
                        class_name: class.name.clone(),
                    },
                    description: format!(
                        "Line {}: call to '{}' through potentially abstract receiver '{}'",
                        call.line, pv.name, call.receiver
                    ),
                });
            }
        }
    }

    // --- Lower containers and iterator invariants ---
    for container in &tu.containers {
        let cont_id = nodes.len();
        nodes.push(Node {
            id: cont_id,
            kind: NodeKind::Container(container.element_type.clone()),
            label: format!("container.{}", container.var_name),
        });

        let mut active_iterators: Vec<usize> = Vec::new();

        for (op_idx, op) in container.operations.iter().enumerate() {
            if op.op_kind == OpKind::Iterate || op.op_kind == OpKind::Index {
                let iter_id = nodes.len();
                nodes.push(Node {
                    id: iter_id,
                    kind: NodeKind::IteratorOf(cont_id),
                    label: format!("iter.{}_{}", container.var_name, op_idx),
                });

                edges.push(HyperEdge {
                    op: "derive_iterator".into(),
                    inputs: vec![cont_id],
                    output: Some(iter_id),
                    line: op.line,
                });

                active_iterators.push(iter_id);
            } else if op.op_kind.invalidates_iterators() {
                for iter_id in &active_iterators {
                    vc.push(VerificationCondition {
                        name: format!("iter_valid_{}_op{}", container.var_name, op_idx),
                        kind: VcKind::IteratorValid {
                            container: cont_id,
                            op_index: op_idx,
                        },
                        description: format!(
                            "Iterator {} (node {}) on '{}' invalidated by {} at op {}",
                            iter_id, iter_id, container.var_name, op.op_kind, op_idx
                        ),
                    });
                }
                active_iterators.clear();

                edges.push(HyperEdge {
                    op: format!("mutate_{}", op.op_kind),
                    inputs: vec![cont_id],
                    output: None,
                    line: op.line,
                });
            }
        }
    }

    LowerResult { nodes, edges, vc }
}

/// Run audit-only verification: produce a report without mutating source.
pub fn audit(tu: &TranslationUnit, file_path: &str) -> AuditReport {
    let mut analyzer = Analyzer::new(file_path);
    analyzer.analyze_tu(tu);

    let mut iterator_violations = Vec::new();
    let mut pure_virtual_sites = Vec::new();
    let mut memory_violations = Vec::new();
    let mut bounds_violations = Vec::new();
    let mut div_by_zero_violations = Vec::new();

    for f in &analyzer.findings {
        match f.class.as_str() {
            "cpp-iterator-invalidation" => iterator_violations.push(f.message.clone()),
            "cpp-pure-virtual-call" => pure_virtual_sites.push(f.message.clone()),
            "cpp-use-after-delete" | "cpp-double-delete" | "cpp-null-deref" => {
                memory_violations.push(f.message.clone());
            }
            "cpp-vector-oob" => bounds_violations.push(f.message.clone()),
            "cpp-div-by-zero" => div_by_zero_violations.push(f.message.clone()),
            _ => {}
        }
    }

    let vtable_integrity_ok = tu.classes.iter().all(|c| {
        if c.pure_virtual_methods().is_empty() {
            let has_virtuals = !c.virtual_methods().is_empty();
            let vtable = tu.vtables.get(&c.name);
            match vtable {
                Some(vt) => !has_virtuals || !vt.is_empty(),
                None => true,
            }
        } else {
            true
        }
    });

    let passed = iterator_violations.is_empty()
        && pure_virtual_sites.is_empty()
        && memory_violations.is_empty()
        && bounds_violations.is_empty()
        && div_by_zero_violations.is_empty()
        && vtable_integrity_ok;

    AuditReport {
        file_path: file_path.to_string(),
        total_classes: tu.classes.len(),
        total_functions: tu.functions.len(),
        total_containers: tu.containers.len(),
        iterator_violations,
        pure_virtual_call_sites: pure_virtual_sites,
        memory_violations,
        bounds_violations,
        div_by_zero_violations,
        vtable_integrity_ok,
        passed,
    }
}

impl std::fmt::Display for AuditReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "=== C++ Formal Verification Audit Report ===")?;
        writeln!(f, "File: {}", self.file_path)?;
        writeln!(f, "Classes analyzed: {}", self.total_classes)?;
        writeln!(f, "Functions analyzed: {}", self.total_functions)?;
        writeln!(f, "Containers analyzed: {}", self.total_containers)?;
        writeln!(
            f,
            "Vtable integrity: {}",
            if self.vtable_integrity_ok { "OK" } else { "FAILED" }
        )?;
        writeln!(f)?;

        if !self.iterator_violations.is_empty() {
            writeln!(f, "[ITERATOR INVALIDATION RISKS]")?;
            for v in &self.iterator_violations {
                writeln!(f, "  - {}", v)?;
            }
            writeln!(f)?;
        }

        if !self.pure_virtual_call_sites.is_empty() {
            writeln!(f, "[PURE VIRTUAL CALL SITES]")?;
            for v in &self.pure_virtual_call_sites {
                writeln!(f, "  - {}", v)?;
            }
            writeln!(f)?;
        }

        if !self.memory_violations.is_empty() {
            writeln!(f, "[MEMORY SAFETY RISKS]")?;
            for v in &self.memory_violations {
                writeln!(f, "  - {}", v)?;
            }
            writeln!(f)?;
        }

        if !self.bounds_violations.is_empty() {
            writeln!(f, "[BOUNDS VIOLATIONS]")?;
            for v in &self.bounds_violations {
                writeln!(f, "  - {}", v)?;
            }
            writeln!(f)?;
        }

        if !self.div_by_zero_violations.is_empty() {
            writeln!(f, "[DIVISION BY ZERO RISKS]")?;
            for v in &self.div_by_zero_violations {
                writeln!(f, "  - {}", v)?;
            }
            writeln!(f)?;
        }

        writeln!(
            f,
            "RESULT: [{}]",
            if self.passed { "PASS" } else { "FAIL" }
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Shared C++ Expression / Interval Helpers & Keller-VIR (`VirFunction`) Lowering
// ---------------------------------------------------------------------------

pub(crate) const UNKNOWN_BOUND: i64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Interval {
    pub min: i64,
    pub max: i64,
}

impl Interval {
    pub fn point(val: i64) -> Self {
        Self { min: val, max: val }
    }

    pub fn new(min: i64, max: i64) -> Self {
        Self { min, max }
    }

    pub fn unknown() -> Self {
        Self {
            min: -UNKNOWN_BOUND,
            max: UNKNOWN_BOUND,
        }
    }

    pub fn is_constant(&self) -> bool {
        self.min == self.max
    }

    pub fn has_lower(&self) -> bool {
        self.min > -UNKNOWN_BOUND
    }

    pub fn has_upper(&self) -> bool {
        self.max < UNKNOWN_BOUND
    }

    pub fn is_bounded(&self) -> bool {
        self.has_lower() || self.has_upper()
    }

    pub fn add(&self, other: &Self) -> Self {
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

    pub fn sub(&self, other: &Self) -> Self {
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

    pub fn mul(&self, other: &Self) -> Self {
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

    pub fn contains_zero(&self) -> bool {
        self.min <= 0 && self.max >= 0
    }

    pub fn is_strictly_positive(&self) -> bool {
        self.min > 0
    }

    pub fn is_strictly_negative(&self) -> bool {
        self.max < 0
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CppUnaryOp {
    Neg,
    Plus,
    Not,
    BitNot,
    AddrOf,
    Deref,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CppBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CppExpr {
    IntLit(i64),
    BoolLit(bool),
    NullLit,
    Var(String),
    SizeCall(String),
    Member {
        base: Box<CppExpr>,
        field: String,
        is_arrow: bool,
    },
    Call {
        callee: String,
        args: Vec<CppExpr>,
    },
    MethodCall {
        receiver: Box<CppExpr>,
        method: String,
        is_arrow: bool,
        args: Vec<CppExpr>,
    },
    Unary(CppUnaryOp, Box<CppExpr>),
    Binary(CppBinaryOp, Box<CppExpr>, Box<CppExpr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Int(i64),
    Ident(String),
    LParen,
    RParen,
    Comma,
    Dot,
    Arrow,
    Scope,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    Tilde,
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
}

fn tokenize_cpp_expr(input: &str) -> Option<Vec<Tok>> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut toks = Vec::new();

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'(' {
            toks.push(Tok::LParen);
            i += 1;
            continue;
        }
        if b == b')' {
            toks.push(Tok::RParen);
            i += 1;
            continue;
        }
        if b == b',' {
            toks.push(Tok::Comma);
            i += 1;
            continue;
        }
        if b == b'.' {
            toks.push(Tok::Dot);
            i += 1;
            continue;
        }
        if b == b':' && i + 1 < len && bytes[i + 1] == b':' {
            toks.push(Tok::Scope);
            i += 2;
            continue;
        }
        if b == b'-' && i + 1 < len && bytes[i + 1] == b'>' {
            toks.push(Tok::Arrow);
            i += 2;
            continue;
        }
        if b == b'&' && i + 1 < len && bytes[i + 1] == b'&' {
            toks.push(Tok::AndAnd);
            i += 2;
            continue;
        }
        if b == b'|' && i + 1 < len && bytes[i + 1] == b'|' {
            toks.push(Tok::OrOr);
            i += 2;
            continue;
        }
        if b == b'=' && i + 1 < len && bytes[i + 1] == b'=' {
            toks.push(Tok::EqEq);
            i += 2;
            continue;
        }
        if b == b'!' && i + 1 < len && bytes[i + 1] == b'=' {
            toks.push(Tok::NotEq);
            i += 2;
            continue;
        }
        if b == b'<' && i + 1 < len && bytes[i + 1] == b'=' {
            toks.push(Tok::Le);
            i += 2;
            continue;
        }
        if b == b'<' && i + 1 < len && bytes[i + 1] == b'<' {
            toks.push(Tok::Shl);
            i += 2;
            continue;
        }
        if b == b'>' && i + 1 < len && bytes[i + 1] == b'=' {
            toks.push(Tok::Ge);
            i += 2;
            continue;
        }
        if b == b'>' && i + 1 < len && bytes[i + 1] == b'>' {
            toks.push(Tok::Shr);
            i += 2;
            continue;
        }
        match b {
            b'+' => {
                toks.push(Tok::Plus);
                i += 1;
            }
            b'-' => {
                toks.push(Tok::Minus);
                i += 1;
            }
            b'*' => {
                toks.push(Tok::Star);
                i += 1;
            }
            b'/' => {
                toks.push(Tok::Slash);
                i += 1;
            }
            b'%' => {
                toks.push(Tok::Percent);
                i += 1;
            }
            b'!' => {
                toks.push(Tok::Bang);
                i += 1;
            }
            b'~' => {
                toks.push(Tok::Tilde);
                i += 1;
            }
            b'&' => {
                toks.push(Tok::Amp);
                i += 1;
            }
            b'|' => {
                toks.push(Tok::Pipe);
                i += 1;
            }
            b'^' => {
                toks.push(Tok::Caret);
                i += 1;
            }
            b'<' => {
                toks.push(Tok::Lt);
                i += 1;
            }
            b'>' => {
                toks.push(Tok::Gt);
                i += 1;
            }
            b'0'..=b'9' => {
                let start = i;
                if b == b'0' && i + 1 < len && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
                    i += 2;
                    while i < len && bytes[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    let hex_str = std::str::from_utf8(&bytes[start + 2..i]).ok()?;
                    let val = i64::from_str_radix(hex_str, 16).ok()?;
                    while i < len && matches!(bytes[i], b'u' | b'U' | b'l' | b'L') {
                        i += 1;
                    }
                    toks.push(Tok::Int(val));
                } else {
                    while i < len && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    let num_str = std::str::from_utf8(&bytes[start..i]).ok()?;
                    let val = num_str.parse::<i64>().ok()?;
                    while i < len && matches!(bytes[i], b'u' | b'U' | b'l' | b'L') {
                        i += 1;
                    }
                    toks.push(Tok::Int(val));
                }
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ident = std::str::from_utf8(&bytes[start..i]).ok()?;
                if matches!(
                    ident,
                    "static_cast" | "reinterpret_cast" | "const_cast" | "dynamic_cast"
                ) {
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < len && bytes[i] == b'<' {
                        let mut depth = 0usize;
                        while i < len {
                            if bytes[i] == b'<' {
                                depth += 1;
                            } else if bytes[i] == b'>' {
                                depth -= 1;
                                if depth == 0 {
                                    i += 1;
                                    break;
                                }
                            }
                            i += 1;
                        }
                        continue;
                    }
                }
                toks.push(Tok::Ident(ident.to_string()));
            }
            _ => return None,
        }
    }

    Some(toks)
}

struct ExprParser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> ExprParser<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<&Tok> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_or(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), Some(Tok::OrOr)) {
            self.next();
            let rhs = self.parse_and()?;
            lhs = CppExpr::Binary(CppBinaryOp::Or, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_and(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_bit_or()?;
        while matches!(self.peek(), Some(Tok::AndAnd)) {
            self.next();
            let rhs = self.parse_bit_or()?;
            lhs = CppExpr::Binary(CppBinaryOp::And, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_bit_or(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_bit_xor()?;
        while matches!(self.peek(), Some(Tok::Pipe)) {
            self.next();
            let rhs = self.parse_bit_xor()?;
            lhs = CppExpr::Binary(CppBinaryOp::BitOr, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_bit_xor(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_bit_and()?;
        while matches!(self.peek(), Some(Tok::Caret)) {
            self.next();
            let rhs = self.parse_bit_and()?;
            lhs = CppExpr::Binary(CppBinaryOp::BitXor, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_bit_and(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_eq()?;
        while matches!(self.peek(), Some(Tok::Amp)) {
            self.next();
            let rhs = self.parse_eq()?;
            lhs = CppExpr::Binary(CppBinaryOp::BitAnd, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_eq(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_rel()?;
        loop {
            let op = match self.peek() {
                Some(Tok::EqEq) => CppBinaryOp::Eq,
                Some(Tok::NotEq) => CppBinaryOp::Ne,
                _ => break,
            };
            self.next();
            let rhs = self.parse_rel()?;
            lhs = CppExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_rel(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_shift()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Lt) => CppBinaryOp::Lt,
                Some(Tok::Le) => CppBinaryOp::Le,
                Some(Tok::Gt) => CppBinaryOp::Gt,
                Some(Tok::Ge) => CppBinaryOp::Ge,
                _ => break,
            };
            self.next();
            let rhs = self.parse_shift()?;
            lhs = CppExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_shift(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_add()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Shl) => CppBinaryOp::Shl,
                Some(Tok::Shr) => CppBinaryOp::Shr,
                _ => break,
            };
            self.next();
            let rhs = self.parse_add()?;
            lhs = CppExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_add(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Plus) => CppBinaryOp::Add,
                Some(Tok::Minus) => CppBinaryOp::Sub,
                _ => break,
            };
            self.next();
            let rhs = self.parse_mul()?;
            lhs = CppExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_mul(&mut self) -> Option<CppExpr> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Star) => CppBinaryOp::Mul,
                Some(Tok::Slash) => CppBinaryOp::Div,
                Some(Tok::Percent) => CppBinaryOp::Rem,
                _ => break,
            };
            self.next();
            let rhs = self.parse_unary()?;
            lhs = CppExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<CppExpr> {
        match self.peek() {
            Some(Tok::Minus) => {
                self.next();
                let inner = self.parse_unary()?;
                if let CppExpr::IntLit(v) = inner {
                    Some(CppExpr::IntLit(v.saturating_neg()))
                } else {
                    Some(CppExpr::Unary(CppUnaryOp::Neg, Box::new(inner)))
                }
            }
            Some(Tok::Plus) => {
                self.next();
                self.parse_unary()
            }
            Some(Tok::Bang) => {
                self.next();
                let inner = self.parse_unary()?;
                Some(CppExpr::Unary(CppUnaryOp::Not, Box::new(inner)))
            }
            Some(Tok::Tilde) => {
                self.next();
                let inner = self.parse_unary()?;
                Some(CppExpr::Unary(CppUnaryOp::BitNot, Box::new(inner)))
            }
            Some(Tok::Amp) => {
                self.next();
                let inner = self.parse_unary()?;
                Some(CppExpr::Unary(CppUnaryOp::AddrOf, Box::new(inner)))
            }
            Some(Tok::Star) => {
                self.next();
                let inner = self.parse_unary()?;
                Some(CppExpr::Unary(CppUnaryOp::Deref, Box::new(inner)))
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Option<CppExpr> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Tok::Dot | Tok::Arrow) => {
                    let is_arrow = matches!(self.next(), Some(Tok::Arrow));
                    let Some(Tok::Ident(member)) = self.next().cloned() else {
                        return None;
                    };
                    if matches!(self.peek(), Some(Tok::LParen)) {
                        let args = self.parse_arg_list()?;
                        if args.is_empty() && (member == "size" || member == "length") {
                            if let CppExpr::Var(ref name) = expr {
                                expr = CppExpr::SizeCall(name.clone());
                                continue;
                            }
                        }
                        expr = CppExpr::MethodCall {
                            receiver: Box::new(expr),
                            method: member,
                            is_arrow,
                            args,
                        };
                    } else {
                        expr = CppExpr::Member {
                            base: Box::new(expr),
                            field: member,
                            is_arrow,
                        };
                    }
                }
                _ => break,
            }
        }
        Some(expr)
    }

    fn parse_arg_list(&mut self) -> Option<Vec<CppExpr>> {
        if !matches!(self.next(), Some(Tok::LParen)) {
            return None;
        }
        let mut args = Vec::new();
        if matches!(self.peek(), Some(Tok::RParen)) {
            self.next();
            return Some(args);
        }
        loop {
            args.push(self.parse_or()?);
            match self.peek() {
                Some(Tok::Comma) => {
                    self.next();
                }
                Some(Tok::RParen) => {
                    self.next();
                    return Some(args);
                }
                _ => return None,
            }
        }
    }

    fn try_skip_c_cast(&mut self) -> bool {
        if !matches!(self.peek(), Some(Tok::LParen)) {
            return false;
        }
        let mut idx = self.pos + 1;
        let mut saw_type = false;
        while let Some(tok) = self.toks.get(idx) {
            match tok {
                Tok::Ident(s)
                    if matches!(
                        s.as_str(),
                        "int"
                            | "long"
                            | "short"
                            | "char"
                            | "unsigned"
                            | "signed"
                            | "size_t"
                            | "ssize_t"
                            | "int32_t"
                            | "int64_t"
                            | "uint32_t"
                            | "uint64_t"
                            | "const"
                            | "void"
                    ) =>
                {
                    saw_type = true;
                    idx += 1;
                }
                Tok::Star if saw_type => {
                    idx += 1;
                }
                Tok::RParen if saw_type => {
                    if self.toks.get(idx + 1).is_some() {
                        self.pos = idx + 1;
                        return true;
                    }
                    return false;
                }
                _ => return false,
            }
        }
        false
    }

    fn parse_primary(&mut self) -> Option<CppExpr> {
        if self.try_skip_c_cast() {
            return self.parse_unary();
        }
        match self.next()?.clone() {
            Tok::Int(v) => Some(CppExpr::IntLit(v)),
            Tok::Ident(mut name) => {
                while matches!(self.peek(), Some(Tok::Scope)) {
                    self.next();
                    match self.next().cloned() {
                        Some(Tok::Ident(part)) => {
                            name.push_str("::");
                            name.push_str(&part);
                        }
                        _ => return None,
                    }
                }
                if name == "true" {
                    return Some(CppExpr::BoolLit(true));
                }
                if name == "false" {
                    return Some(CppExpr::BoolLit(false));
                }
                if name == "nullptr" || name == "NULL" {
                    return Some(CppExpr::NullLit);
                }
                if matches!(self.peek(), Some(Tok::LParen)) {
                    let args = self.parse_arg_list()?;
                    if matches!(
                        name.as_str(),
                        "static_cast" | "reinterpret_cast" | "const_cast" | "dynamic_cast"
                    ) && args.len() == 1
                    {
                        return args.into_iter().next();
                    }
                    return Some(CppExpr::Call { callee: name, args });
                }
                Some(CppExpr::Var(name))
            }
            Tok::LParen => {
                let inner = self.parse_or()?;
                if !matches!(self.next(), Some(Tok::RParen)) {
                    return None;
                }
                Some(inner)
            }
            _ => None,
        }
    }
}

pub(crate) fn sanitize_cpp_ident(name: &str) -> String {
    let normalized = name.replace("->", ".").replace("::", "_");
    sanitize_ident(&normalized)
}

pub(crate) fn cpp_expr_canonical_name(expr: &CppExpr) -> Option<String> {
    match expr {
        CppExpr::Var(name) => Some(name.clone()),
        CppExpr::Unary(CppUnaryOp::Deref, inner) => {
            if let CppExpr::Var(name) = inner.as_ref() {
                if name == "this" {
                    return Some("this".to_string());
                }
            }
            None
        }
        CppExpr::Member { base, field, .. } => {
            let base_name = cpp_expr_canonical_name(base)?;
            Some(format!("{}.{}", base_name, field))
        }
        _ => None,
    }
}

pub(crate) fn parse_cpp_expr(input: &str) -> Option<CppExpr> {
    let toks = tokenize_cpp_expr(input)?;
    if toks.is_empty() {
        return None;
    }
    let mut parser = ExprParser { toks: &toks, pos: 0 };
    let expr = parser.parse_or()?;
    if parser.pos != toks.len() {
        return None;
    }
    Some(expr)
}

pub(crate) fn cpp_expr_to_vir_and_vars(
    expr: &CppExpr,
    container_sizes: &HashMap<String, usize>,
) -> Option<(VirExpr, Vec<String>)> {
    let mut vars = Vec::new();
    let vir = cpp_expr_to_vir_inner(expr, container_sizes, &mut vars)?;
    if vars.is_empty() {
        return None;
    }
    Some((vir, vars))
}

fn cpp_expr_to_vir_inner(
    expr: &CppExpr,
    container_sizes: &HashMap<String, usize>,
    vars: &mut Vec<String>,
) -> Option<VirExpr> {
    match expr {
        CppExpr::Var(name) => {
            if !vars.contains(name) {
                vars.push(name.clone());
            }
            Some(VirExpr::Var(sanitize_cpp_ident(name)))
        }
        CppExpr::Member { .. } => {
            let path = cpp_expr_canonical_name(expr)?;
            if !vars.contains(&path) {
                vars.push(path.clone());
            }
            Some(VirExpr::Var(sanitize_cpp_ident(&path)))
        }
        CppExpr::IntLit(v) => Some(VirExpr::ConstInt(*v as i128, 64)),
        CppExpr::BoolLit(b) => Some(VirExpr::ConstBool(*b)),
        CppExpr::NullLit => Some(VirExpr::ConstInt(0, 64)),
        CppExpr::SizeCall(vname) => container_sizes
            .get(vname)
            .map(|&sz| VirExpr::ConstInt(sz as i128, 64)),
        CppExpr::Call { .. } | CppExpr::MethodCall { .. } => None,
        CppExpr::Unary(CppUnaryOp::Neg, inner) => Some(VirExpr::Unary(
            VirUnaryOp::Neg,
            Box::new(cpp_expr_to_vir_inner(inner, container_sizes, vars)?),
        )),
        CppExpr::Unary(CppUnaryOp::Plus, inner) => {
            cpp_expr_to_vir_inner(inner, container_sizes, vars)
        }
        CppExpr::Unary(CppUnaryOp::BitNot, inner) => Some(VirExpr::Binary(
            VirBinaryOp::BitXor,
            Box::new(cpp_expr_to_vir_inner(inner, container_sizes, vars)?),
            Box::new(VirExpr::ConstInt(-1, 64)),
        )),
        CppExpr::Unary(CppUnaryOp::Not | CppUnaryOp::AddrOf | CppUnaryOp::Deref, _) => None,
        CppExpr::Binary(op, lhs, rhs) => {
            let vop = match op {
                CppBinaryOp::Add => VirBinaryOp::Add,
                CppBinaryOp::Sub => VirBinaryOp::Sub,
                CppBinaryOp::Mul => VirBinaryOp::Mul,
                CppBinaryOp::BitAnd => VirBinaryOp::BitAnd,
                CppBinaryOp::BitOr => VirBinaryOp::BitOr,
                CppBinaryOp::BitXor => VirBinaryOp::BitXor,
                CppBinaryOp::Shl => VirBinaryOp::Shl,
                CppBinaryOp::Shr => VirBinaryOp::Shr,
                _ => return None,
            };
            Some(VirExpr::Binary(
                vop,
                Box::new(cpp_expr_to_vir_inner(lhs, container_sizes, vars)?),
                Box::new(cpp_expr_to_vir_inner(rhs, container_sizes, vars)?),
            ))
        }
    }
}

pub(crate) fn cpp_expr_to_vir(
    expr: &CppExpr,
    container_sizes: &HashMap<String, usize>,
) -> VirExpr {
    match expr {
        CppExpr::IntLit(v) => VirExpr::ConstInt(*v as i128, 64),
        CppExpr::BoolLit(b) => VirExpr::ConstBool(*b),
        CppExpr::NullLit => VirExpr::ConstInt(0, 64),
        CppExpr::Var(name) => VirExpr::Var(sanitize_cpp_ident(name)),
        CppExpr::Member { .. } => {
            if let Some(path) = cpp_expr_canonical_name(expr) {
                VirExpr::Var(sanitize_cpp_ident(&path))
            } else {
                VirExpr::ConstInt(0, 64)
            }
        }
        CppExpr::SizeCall(vname) => {
            if let Some(&sz) = container_sizes.get(vname) {
                VirExpr::ConstInt(sz as i128, 64)
            } else {
                VirExpr::Call {
                    target: "size".into(),
                    args: vec![VirExpr::Var(sanitize_cpp_ident(vname))],
                }
            }
        }
        CppExpr::Call { callee, args } => VirExpr::Call {
            target: callee.clone(),
            args: args
                .iter()
                .map(|a| cpp_expr_to_vir(a, container_sizes))
                .collect(),
        },
        CppExpr::MethodCall { method, args, .. } => VirExpr::Call {
            target: method.clone(),
            args: args
                .iter()
                .map(|a| cpp_expr_to_vir(a, container_sizes))
                .collect(),
        },
        CppExpr::Unary(CppUnaryOp::Neg, inner) => VirExpr::Unary(
            VirUnaryOp::Neg,
            Box::new(cpp_expr_to_vir(inner, container_sizes)),
        ),
        CppExpr::Unary(CppUnaryOp::Plus, inner) => cpp_expr_to_vir(inner, container_sizes),
        CppExpr::Unary(CppUnaryOp::Not, inner) => VirExpr::Unary(
            VirUnaryOp::Not,
            Box::new(cpp_expr_to_vir(inner, container_sizes)),
        ),
        CppExpr::Unary(CppUnaryOp::BitNot, inner) => VirExpr::Binary(
            VirBinaryOp::BitXor,
            Box::new(cpp_expr_to_vir(inner, container_sizes)),
            Box::new(VirExpr::ConstInt(-1, 64)),
        ),
        CppExpr::Unary(CppUnaryOp::AddrOf | CppUnaryOp::Deref, inner) => {
            cpp_expr_to_vir(inner, container_sizes)
        }
        CppExpr::Binary(op, lhs, rhs) => {
            let vop = match op {
                CppBinaryOp::Add => VirBinaryOp::Add,
                CppBinaryOp::Sub => VirBinaryOp::Sub,
                CppBinaryOp::Mul => VirBinaryOp::Mul,
                CppBinaryOp::Div => VirBinaryOp::Div,
                CppBinaryOp::Rem => VirBinaryOp::Rem,
                CppBinaryOp::BitAnd => VirBinaryOp::BitAnd,
                CppBinaryOp::BitOr => VirBinaryOp::BitOr,
                CppBinaryOp::BitXor => VirBinaryOp::BitXor,
                CppBinaryOp::Shl => VirBinaryOp::Shl,
                CppBinaryOp::Shr => VirBinaryOp::Shr,
                CppBinaryOp::Eq => VirBinaryOp::Eq,
                CppBinaryOp::Ne => VirBinaryOp::Ne,
                CppBinaryOp::Lt => VirBinaryOp::Lt,
                CppBinaryOp::Le => VirBinaryOp::Le,
                CppBinaryOp::Gt => VirBinaryOp::Gt,
                CppBinaryOp::Ge => VirBinaryOp::Ge,
                CppBinaryOp::And => VirBinaryOp::And,
                CppBinaryOp::Or => VirBinaryOp::Or,
            };
            VirExpr::Binary(
                vop,
                Box::new(cpp_expr_to_vir(lhs, container_sizes)),
                Box::new(cpp_expr_to_vir(rhs, container_sizes)),
            )
        }
    }
}

pub(crate) fn format_z3_witness(vars: &[String], model: &HashMap<String, String>) -> String {
    let mut parts = Vec::new();
    for v in vars {
        let clean = sanitize_cpp_ident(v);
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

pub(crate) fn extract_paren_expr(s: &str) -> Option<(&str, &str)> {
    let open = s.find('(')?;
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut in_chr = false;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
        } else if in_chr {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_chr = false;
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'\'' => in_chr = true,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((&s[open + 1..i], &s[i + 1..]));
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

pub(crate) fn count_braces(line: &str) -> (i32, i32) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut opens = 0i32;
    let mut closes = 0i32;
    let mut in_str = false;
    let mut in_chr = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
        } else if in_chr {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_chr = false;
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'\'' => in_chr = true,
                b'{' => opens += 1,
                b'}' => closes += 1,
                _ => {}
            }
        }
        i += 1;
    }
    (opens, closes)
}

pub(crate) fn parse_vector_decl_size(line: &str) -> Option<(String, usize)> {
    if !line.contains("vector<") && !line.contains("std::vector<") {
        return None;
    }
    let gt = line.find('>')?;
    let after = line[gt + 1..].trim();
    let name: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() {
        return None;
    }
    let rest = after[name.len()..].trim();
    if rest.starts_with('(') {
        if let Some(close) = rest.find(')') {
            if let Ok(sz) = rest[1..close].trim().parse::<usize>() {
                return Some((name, sz));
            }
        }
    } else if rest.starts_with('{') {
        if let Some(close) = rest.find('}') {
            let count = rest[1..close]
                .split(',')
                .filter(|s| !s.trim().is_empty())
                .count();
            return Some((name, count));
        }
    } else if rest.starts_with('=') && rest.contains('{') {
        if let Some(open) = rest.find('{') {
            if let Some(close) = rest.find('}') {
                let count = rest[open + 1..close]
                    .split(',')
                    .filter(|s| !s.trim().is_empty())
                    .count();
                return Some((name, count));
            }
        }
    } else if rest.starts_with(';') {
        return Some((name, 0));
    }
    None
}

pub fn cpp_type_to_vir(type_name: &str) -> VirType {
    let t = type_name.trim();
    if t.contains('*') {
        return VirType::Pointer(Box::new(VirType::Int(64)));
    }
    if t.contains("bool") {
        return VirType::Bool;
    }
    if t.contains("void") {
        return VirType::Custom("void".into());
    }
    if t.contains("double") {
        return VirType::Float(64);
    }
    if t.contains("float") {
        return VirType::Float(32);
    }
    let unsigned = t.contains("unsigned") || t.contains("size_t") || t.contains("uint");
    if t.contains("char") || t.contains("int8") {
        return if unsigned { VirType::Uint(8) } else { VirType::Int(8) };
    }
    if t.contains("short") || t.contains("int16") {
        return if unsigned { VirType::Uint(16) } else { VirType::Int(16) };
    }
    if t.contains("long") || t.contains("size_t") || t.contains("int64") {
        return if unsigned { VirType::Uint(64) } else { VirType::Int(64) };
    }
    if t.contains("int") {
        return if unsigned { VirType::Uint(32) } else { VirType::Int(32) };
    }
    if !t.is_empty() && (t.contains("vector") || t.contains("string")) {
        return VirType::Custom(t.to_string());
    }
    VirType::Int(64)
}

enum VirCfFrame {
    If {
        else_label: String,
        merge_label: String,
        in_else: bool,
        depth: i32,
    },
    Loop {
        head_label: String,
        exit_label: String,
        depth: i32,
    },
}

/// Lower a C++ function AST into an optimized Keller-VIR `VirFunction`.
pub fn to_vir_function(func: &FunctionDecl) -> VirFunction {
    lower_function_to_vir(func, &HashMap::new())
}

/// Lower a C++ function AST into an optimized Keller-VIR `VirFunction`,
/// propagating any known container bounds from the translation unit.
pub fn lower_function_to_vir(
    func: &FunctionDecl,
    global_container_sizes: &HashMap<String, usize>,
) -> VirFunction {
    let params: Vec<VirParam> = func
        .params
        .iter()
        .map(|p| VirParam {
            name: p.name.clone(),
            ty: cpp_type_to_vir(&p.type_name),
        })
        .collect();

    let mut container_sizes = global_container_sizes.clone();
    let mut blocks: Vec<VirBasicBlock> = Vec::new();
    let mut cur_label = "entry".to_string();
    let mut cur_stmts: Vec<VirStatement> = Vec::new();
    let mut cf_stack: Vec<VirCfFrame> = Vec::new();
    let mut counter: usize = 0;
    let mut brace_depth: i32 = 0;

    for (idx, (_, raw_line)) in func.body_lines.iter().enumerate() {
        let mut line = raw_line.trim();
        if idx == 0 {
            if let Some(open) = line.find('{') {
                brace_depth += 1;
                line = line[open + 1..].trim();
                if line.ends_with('}') {
                    line = line.trim_end_matches('}').trim();
                    brace_depth = brace_depth.saturating_sub(1);
                }
            }
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }

        let (opens, closes) = count_braces(line);

        if line.starts_with('}') {
            brace_depth -= closes;
            let rest = line.trim_start_matches('}').trim();
            if rest.starts_with("else if") {
                if let Some(VirCfFrame::If {
                    else_label,
                    merge_label,
                    in_else,
                    depth,
                }) = cf_stack.pop()
                {
                    if !in_else {
                        blocks.push(VirBasicBlock {
                            label: std::mem::replace(&mut cur_label, else_label),
                            statements: std::mem::take(&mut cur_stmts),
                            terminator: VirTerminator::Goto(merge_label.clone()),
                        });
                    }
                    let id = counter;
                    counter += 1;
                    let then_label = format!("elseif_then_{}", id);
                    let next_else = format!("elseif_else_{}", id);
                    let guard = extract_paren_expr(rest)
                        .and_then(|(c, _)| parse_cpp_expr(c))
                        .map(|e| cpp_expr_to_vir(&e, &container_sizes))
                        .unwrap_or(VirExpr::ConstBool(true));
                    blocks.push(VirBasicBlock {
                        label: std::mem::replace(&mut cur_label, then_label.clone()),
                        statements: std::mem::take(&mut cur_stmts),
                        terminator: VirTerminator::Branch {
                            guard,
                            then_block: then_label,
                            else_block: next_else.clone(),
                        },
                    });
                    brace_depth += opens;
                    cf_stack.push(VirCfFrame::If {
                        else_label: next_else,
                        merge_label,
                        in_else: false,
                        depth,
                    });
                    continue;
                }
            } else if rest.starts_with("else") {
                if let Some(VirCfFrame::If {
                    else_label,
                    merge_label,
                    in_else: _,
                    depth,
                }) = cf_stack.pop()
                {
                    blocks.push(VirBasicBlock {
                        label: std::mem::replace(&mut cur_label, else_label),
                        statements: std::mem::take(&mut cur_stmts),
                        terminator: VirTerminator::Goto(merge_label.clone()),
                    });
                    brace_depth += opens;
                    cf_stack.push(VirCfFrame::If {
                        else_label: merge_label.clone(),
                        merge_label,
                        in_else: true,
                        depth,
                    });
                    continue;
                }
            } else if let Some(top) = cf_stack.last() {
                let top_depth = match top {
                    VirCfFrame::If { depth, .. } => *depth,
                    VirCfFrame::Loop { depth, .. } => *depth,
                };
                if brace_depth <= top_depth {
                    match cf_stack.pop().unwrap() {
                        VirCfFrame::If {
                            else_label,
                            merge_label,
                            in_else,
                            ..
                        } => {
                            blocks.push(VirBasicBlock {
                                label: std::mem::replace(&mut cur_label, else_label.clone()),
                                statements: std::mem::take(&mut cur_stmts),
                                terminator: VirTerminator::Goto(merge_label.clone()),
                            });
                            if !in_else {
                                blocks.push(VirBasicBlock {
                                    label: else_label,
                                    statements: Vec::new(),
                                    terminator: VirTerminator::Goto(merge_label.clone()),
                                });
                            }
                            cur_label = merge_label;
                        }
                        VirCfFrame::Loop {
                            head_label,
                            exit_label,
                            ..
                        } => {
                            blocks.push(VirBasicBlock {
                                label: std::mem::replace(&mut cur_label, exit_label),
                                statements: std::mem::take(&mut cur_stmts),
                                terminator: VirTerminator::Goto(head_label),
                            });
                        }
                    }
                    brace_depth += opens;
                    continue;
                }
            }
            brace_depth += opens;
            continue;
        }

        if let Some((vname, sz)) = parse_vector_decl_size(line) {
            container_sizes.insert(vname, sz);
            cur_stmts.push(VirStatement::Acquire("cpp_heap".into()));
        }
        if line.contains(" new ") || line.contains("= new ") {
            cur_stmts.push(VirStatement::Acquire("cpp_heap".into()));
        }
        if line.starts_with("delete ") || line.starts_with("delete[] ") {
            cur_stmts.push(VirStatement::Release("cpp_heap".into()));
        }

        if line.starts_with("if ") || line.starts_with("if(") {
            if let Some((cond_str, after)) = extract_paren_expr(line) {
                let guard = parse_cpp_expr(cond_str)
                    .map(|e| cpp_expr_to_vir(&e, &container_sizes))
                    .unwrap_or(VirExpr::ConstBool(true));
                let id = counter;
                counter += 1;
                let then_label = format!("if_then_{}", id);
                let else_label = format!("if_else_{}", id);
                let merge_label = format!("if_merge_{}", id);
                blocks.push(VirBasicBlock {
                    label: std::mem::replace(&mut cur_label, then_label.clone()),
                    statements: std::mem::take(&mut cur_stmts),
                    terminator: VirTerminator::Branch {
                        guard,
                        then_block: then_label,
                        else_block: else_label.clone(),
                    },
                });
                let after_trim = after.trim();
                if opens > closes {
                    cf_stack.push(VirCfFrame::If {
                        else_label,
                        merge_label,
                        in_else: false,
                        depth: brace_depth,
                    });
                    brace_depth += opens - closes;
                } else {
                    let body_snippet = after_trim
                        .trim_start_matches('{')
                        .trim_end_matches('}')
                        .trim();
                    collect_cpp_line_stmts(body_snippet, &container_sizes, &mut cur_stmts);
                    if body_snippet.starts_with("return") {
                        let ret_expr = extract_return_vir(body_snippet, &container_sizes);
                        blocks.push(VirBasicBlock {
                            label: std::mem::replace(&mut cur_label, else_label.clone()),
                            statements: std::mem::take(&mut cur_stmts),
                            terminator: VirTerminator::Return(ret_expr),
                        });
                    } else {
                        blocks.push(VirBasicBlock {
                            label: std::mem::replace(&mut cur_label, else_label.clone()),
                            statements: std::mem::take(&mut cur_stmts),
                            terminator: VirTerminator::Goto(merge_label.clone()),
                        });
                    }
                    blocks.push(VirBasicBlock {
                        label: else_label,
                        statements: Vec::new(),
                        terminator: VirTerminator::Goto(merge_label.clone()),
                    });
                    cur_label = merge_label;
                }
                continue;
            }
        }

        if line.starts_with("for ") || line.starts_with("for(") {
            if let Some((header, _)) = extract_paren_expr(line) {
                let parts: Vec<&str> = header.split(';').collect();
                if parts.len() == 3 {
                    collect_cpp_line_stmts(parts[0].trim(), &container_sizes, &mut cur_stmts);
                }
                let guard = if parts.len() == 3 {
                    parse_cpp_expr(parts[1].trim())
                        .map(|e| cpp_expr_to_vir(&e, &container_sizes))
                        .unwrap_or(VirExpr::ConstBool(true))
                } else {
                    VirExpr::ConstBool(true)
                };
                let id = counter;
                counter += 1;
                let head_label = format!("for_head_{}", id);
                let body_label = format!("for_body_{}", id);
                let exit_label = format!("for_exit_{}", id);
                blocks.push(VirBasicBlock {
                    label: std::mem::replace(&mut cur_label, head_label.clone()),
                    statements: std::mem::take(&mut cur_stmts),
                    terminator: VirTerminator::Goto(head_label.clone()),
                });
                blocks.push(VirBasicBlock {
                    label: std::mem::replace(&mut cur_label, body_label.clone()),
                    statements: Vec::new(),
                    terminator: VirTerminator::Branch {
                        guard,
                        then_block: body_label,
                        else_block: exit_label.clone(),
                    },
                });
                if opens > closes {
                    cf_stack.push(VirCfFrame::Loop {
                        head_label,
                        exit_label,
                        depth: brace_depth,
                    });
                    brace_depth += opens - closes;
                } else {
                    blocks.push(VirBasicBlock {
                        label: std::mem::replace(&mut cur_label, exit_label),
                        statements: std::mem::take(&mut cur_stmts),
                        terminator: VirTerminator::Goto(head_label),
                    });
                }
                continue;
            }
        }

        if line.starts_with("while ") || line.starts_with("while(") {
            if let Some((cond_str, _)) = extract_paren_expr(line) {
                let guard = parse_cpp_expr(cond_str)
                    .map(|e| cpp_expr_to_vir(&e, &container_sizes))
                    .unwrap_or(VirExpr::ConstBool(true));
                let id = counter;
                counter += 1;
                let head_label = format!("while_head_{}", id);
                let body_label = format!("while_body_{}", id);
                let exit_label = format!("while_exit_{}", id);
                blocks.push(VirBasicBlock {
                    label: std::mem::replace(&mut cur_label, head_label.clone()),
                    statements: std::mem::take(&mut cur_stmts),
                    terminator: VirTerminator::Goto(head_label.clone()),
                });
                blocks.push(VirBasicBlock {
                    label: std::mem::replace(&mut cur_label, body_label.clone()),
                    statements: Vec::new(),
                    terminator: VirTerminator::Branch {
                        guard,
                        then_block: body_label,
                        else_block: exit_label.clone(),
                    },
                });
                if opens > closes {
                    cf_stack.push(VirCfFrame::Loop {
                        head_label,
                        exit_label,
                        depth: brace_depth,
                    });
                    brace_depth += opens - closes;
                } else {
                    blocks.push(VirBasicBlock {
                        label: std::mem::replace(&mut cur_label, exit_label),
                        statements: std::mem::take(&mut cur_stmts),
                        terminator: VirTerminator::Goto(head_label),
                    });
                }
                continue;
            }
        }

        brace_depth += opens - closes;
        collect_cpp_line_stmts(line, &container_sizes, &mut cur_stmts);

        if line.starts_with("return") {
            let ret_expr = extract_return_vir(line, &container_sizes);
            let id = counter;
            counter += 1;
            let cont_label = format!("post_ret_{}", id);
            blocks.push(VirBasicBlock {
                label: std::mem::replace(&mut cur_label, cont_label),
                statements: std::mem::take(&mut cur_stmts),
                terminator: VirTerminator::Return(ret_expr),
            });
        }
    }

    while let Some(frame) = cf_stack.pop() {
        match frame {
            VirCfFrame::If {
                else_label,
                merge_label,
                in_else,
                ..
            } => {
                blocks.push(VirBasicBlock {
                    label: std::mem::replace(&mut cur_label, else_label.clone()),
                    statements: std::mem::take(&mut cur_stmts),
                    terminator: VirTerminator::Goto(merge_label.clone()),
                });
                if !in_else {
                    blocks.push(VirBasicBlock {
                        label: else_label,
                        statements: Vec::new(),
                        terminator: VirTerminator::Goto(merge_label.clone()),
                    });
                }
                cur_label = merge_label;
            }
            VirCfFrame::Loop {
                head_label,
                exit_label,
                ..
            } => {
                blocks.push(VirBasicBlock {
                    label: std::mem::replace(&mut cur_label, exit_label),
                    statements: std::mem::take(&mut cur_stmts),
                    terminator: VirTerminator::Goto(head_label),
                });
            }
        }
    }

    blocks.push(VirBasicBlock {
        label: cur_label,
        statements: cur_stmts,
        terminator: VirTerminator::Return(None),
    });

    let vir_func = VirFunction {
        name: func.name.clone(),
        params,
        return_type: cpp_type_to_vir(&func.return_type),
        effects: EffectSet::default(),
        blocks,
    };

    crate::vir::opt::optimize_function(vir_func)
}

fn extract_return_vir(line: &str, container_sizes: &HashMap<String, usize>) -> Option<VirExpr> {
    let rest = line.trim().strip_prefix("return")?.trim().trim_end_matches(';').trim();
    if rest.is_empty() {
        None
    } else {
        parse_cpp_expr(rest).map(|e| match cpp_expr_to_vir(&e, container_sizes) {
            VirExpr::ConstBool(true) => VirExpr::ConstInt(1, 64),
            VirExpr::ConstBool(false) => VirExpr::ConstInt(0, 64),
            other => other,
        })
    }
}

pub(crate) fn extract_balanced_delim(s: &str, open: u8, close: u8) -> Option<&str> {
    let bytes = s.as_bytes();
    let mut depth = 1usize;
    let mut i = 0usize;
    let mut in_str = false;
    let mut in_chr = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
        } else if in_chr {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_chr = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'\'' {
            in_chr = true;
        } else if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(&s[..i]);
            }
        }
        i += 1;
    }
    None
}

fn collect_cpp_line_stmts(
    line: &str,
    container_sizes: &HashMap<String, usize>,
    cur_stmts: &mut Vec<VirStatement>,
) {
    // Bounds assertions for known-size containers
    for (vname, &size) in container_sizes {
        let pat_bracket = format!("{}[", vname);
        let pat_at = format!("{}.at(", vname);
        if let Some(pos) = line.find(&pat_bracket) {
            let after = &line[pos + pat_bracket.len()..];
            if let Some(idx_raw) = extract_balanced_delim(after, b'[', b']') {
                let idx_str = idx_raw.trim();
                if let Some(idx_expr) = parse_cpp_expr(idx_str) {
                    let idx_vir = cpp_expr_to_vir(&idx_expr, container_sizes);
                    let ge_zero = VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_vir.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    );
                    let lt_size = VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(idx_vir),
                        Box::new(VirExpr::ConstInt(size as i128, 64)),
                    );
                    cur_stmts.push(VirStatement::Assert(
                        VirExpr::Binary(VirBinaryOp::And, Box::new(ge_zero), Box::new(lt_size)),
                        DiagnosticKind::OutOfBounds,
                    ));
                }
            }
        } else if let Some(pos) = line.find(&pat_at) {
            let after = &line[pos + pat_at.len()..];
            if let Some(idx_raw) = extract_balanced_delim(after, b'(', b')') {
                let idx_str = idx_raw.trim();
                if let Some(idx_expr) = parse_cpp_expr(idx_str) {
                    let idx_vir = cpp_expr_to_vir(&idx_expr, container_sizes);
                    let ge_zero = VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_vir.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    );
                    let lt_size = VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(idx_vir),
                        Box::new(VirExpr::ConstInt(size as i128, 64)),
                    );
                    cur_stmts.push(VirStatement::Assert(
                        VirExpr::Binary(VirBinaryOp::And, Box::new(ge_zero), Box::new(lt_size)),
                        DiagnosticKind::OutOfBounds,
                    ));
                }
            }
        }
    }

    // Division-by-zero assertions
    for div_str in extract_divisors_from_line(line) {
        if let Some(div_expr) = parse_cpp_expr(&div_str) {
            let div_vir = cpp_expr_to_vir(&div_expr, container_sizes);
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

    // Scalar assignment lowering
    let stmt = line.trim().trim_end_matches(';').trim();
    if stmt.contains('=')
        && !stmt.contains("==")
        && !stmt.contains("!=")
        && !stmt.contains("<=")
        && !stmt.contains(">=")
        && !stmt.starts_with("return ")
    {
        if let Some((lhs, rhs)) = stmt.split_once('=') {
            let lhs = lhs.trim();
            if !lhs.ends_with('+')
                && !lhs.ends_with('-')
                && !lhs.ends_with('*')
                && !lhs.ends_with('/')
                && !lhs.ends_with('%')
                && !lhs.ends_with('&')
                && !lhs.ends_with('|')
                && !lhs.ends_with('^')
                && !lhs.ends_with('<')
                && !lhs.ends_with('>')
            {
                let var_name = lhs
                    .split_whitespace()
                    .next_back()
                    .unwrap_or("")
                    .trim_start_matches('*')
                    .trim_start_matches('&');
                if !var_name.is_empty()
                    && var_name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    if let Some(rhs_expr) = parse_cpp_expr(rhs.trim()) {
                        cur_stmts.push(VirStatement::Assign(
                            sanitize_cpp_ident(var_name),
                            cpp_expr_to_vir(&rhs_expr, container_sizes),
                        ));
                    }
                }
            }
        }
    }
}

fn read_cpp_postfix_divisor(s: &str) -> String {
    let bytes = s.as_bytes();
    let take_ident = |start: usize| -> usize {
        let mut p = start;
        if p < bytes.len() && (bytes[p].is_ascii_alphabetic() || bytes[p] == b'_') {
            p += 1;
            while p < bytes.len() && (bytes[p].is_ascii_alphanumeric() || bytes[p] == b'_') {
                p += 1;
            }
        } else if p < bytes.len() && bytes[p].is_ascii_digit() {
            while p < bytes.len() && (bytes[p].is_ascii_alphanumeric() || bytes[p] == b'_') {
                p += 1;
            }
        }
        p
    };
    let mut i = take_ident(0);
    if i == 0 {
        return String::new();
    }
    loop {
        if i + 1 < bytes.len() && bytes[i] == b':' && bytes[i + 1] == b':' {
            let next = take_ident(i + 2);
            if next > i + 2 {
                i = next;
                continue;
            }
        }
        if i < bytes.len() && bytes[i] == b'.' {
            let next = take_ident(i + 1);
            if next > i + 1 {
                i = next;
                continue;
            }
        }
        if i + 1 < bytes.len() && bytes[i] == b'-' && bytes[i + 1] == b'>' {
            let next = take_ident(i + 2);
            if next > i + 2 {
                i = next;
                continue;
            }
        }
        if i < bytes.len() && bytes[i] == b'(' {
            if let Some(inner) = extract_balanced_delim(&s[i + 1..], b'(', b')') {
                i += 1 + inner.len() + 1;
                continue;
            }
        }
        break;
    }
    s[..i].to_string()
}

pub(crate) fn extract_divisors_from_line(line: &str) -> Vec<String> {
    let mut result = Vec::new();
    let trimmed = line.trim();
    if trimmed.starts_with('#') || trimmed.starts_with("//") {
        return result;
    }

    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut in_str = false;
    let mut in_chr = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_chr {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_chr = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        if b == b'\'' {
            in_chr = true;
            i += 1;
            continue;
        }

        if (b == b'/' || b == b'%')
            && !preceded_by_operator_keyword(line, i)
            && i + 1 < bytes.len()
            && bytes[i + 1] != b'/'
            && bytes[i + 1] != b'*'
            && bytes[i + 1] != b'='
            && (i == 0 || bytes[i - 1] != b'/')
            && (i == 0 || bytes[i - 1] != b'<')
        {
            let after = line[i + 1..].trim_start();
            if after.starts_with('(') {
                if let Some((inner, rest)) = extract_paren_expr(after) {
                    let clean = inner.trim();
                    // A C-style cast `(unsigned long)y` divides by `y`, not by
                    // the parenthesised type name.
                    let cast_operand = rest.trim_start();
                    if is_cpp_float_cast_type(clean)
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
                }
            } else if let Some(rest) = after.strip_prefix('-') {
                let digits: String = rest
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if !digits.is_empty() {
                    result.push(format!("-{}", digits));
                }
            } else {
                let divisor = read_cpp_postfix_divisor(after);
                if !divisor.is_empty() {
                    // `static_cast<T>(x)` and friends name a cast, not a
                    // variable; the postfix reader stops at the `<`.
                    let float_cast = matches!(
                        divisor.as_str(),
                        "static_cast" | "const_cast" | "reinterpret_cast" | "dynamic_cast"
                    ) && after[divisor.len()..]
                        .find('>')
                        .map(|gt| is_cpp_float_cast_type(&after[divisor.len() + 1..divisor.len() + gt]))
                        .unwrap_or(false);
                    if float_cast {
                        if let Some(operand) = cpp_template_cast_operand(after, divisor.len()) {
                            result.push(operand);
                        }
                    } else {
                        result.push(divisor);
                    }
                }
            }
        }
        i += 1;
    }

    result
}

/// Operand of a `static_cast<T>(x)`-style cast: skips the balanced template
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
        let tail = rest_after.trim_start();
        // The cast group may be followed by `;`, `)` or `,` in the same
        // statement; anything else means the operand is part of a larger
        // expression we do not model here.
        let closed = tail.is_empty()
            || matches!(tail.chars().next(), Some(';') | Some(')') | Some(','));
        if clean.is_empty() || !closed {
            None
        } else {
            Some(clean.to_string())
        }
    })
}

/// `operator/` and `operator%` declare overloaded operators: the slash is part of the
/// operator's name, not a division of the declared parameter list.
fn preceded_by_operator_keyword(line: &str, i: usize) -> bool {
    let before = line[..i].trim_end();
    match before.strip_suffix("operator") {
        Some(head) => head
            .chars()
            .next_back()
            .map_or(true, |c| !(c.is_ascii_alphanumeric() || c == '_')),
        None => false,
    }
}

/// Value shape of a C++ numeric literal: `Some(true)`/`Some(false)` for its non-zeroness,
/// `None` when the text is not a plain literal (digit separators are allowed).
fn cpp_literal_nonzero(text: &str) -> Option<bool> {
    let cleaned: String = text.chars().filter(|c| *c != '\'').collect();
    let lower = cleaned.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    let (digits, radix) = if let Some(rest) = lower.strip_prefix("0x") {
        (rest, 16u32)
    } else if let Some(rest) = lower.strip_prefix("0b") {
        (rest, 2u32)
    } else {
        (lower.as_str(), 10u32)
    };
    let int_body = digits.trim_end_matches(|c: char| matches!(c, 'u' | 'l'));
    if !int_body.is_empty() && int_body.chars().all(|c| c.is_digit(radix)) {
        let value = u128::from_str_radix(int_body, radix).ok()?;
        return Some(value != 0);
    }

    // floating point: needs a '.' or an exponent, optional f/F/l/L suffix
    let float_body = lower.trim_end_matches('f').trim_end_matches('l');
    if (float_body.contains('.') || float_body.contains('e'))
        && float_body
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | '+' | '-'))
    {
        if let Ok(value) = float_body.parse::<f64>() {
            return Some(value != 0.0);
        }
    }
    None
}

/// Split a top-level product (`a * b`), ignoring `*` inside parentheses or brackets.
fn split_top_level_product(expr: &str) -> Option<Vec<&str>> {
    let mut depth = 0i32;
    let mut parts = Vec::new();
    let mut start = 0usize;
    for (i, c) in expr.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '*' if depth == 0 => {
                parts.push(expr[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if parts.is_empty() {
        return None;
    }
    parts.push(expr[start..].trim());
    Some(parts)
}

/// Prove that a divisor expression can never be zero: `sizeof` of any complete type is at
/// least 1, a product of provably non-zero factors is non-zero, and a non-zero numeric
/// literal is non-zero. Everything else stays unproven (no guessing).
/// Scalar types whose `T(x)` is a plain value conversion.
pub(crate) fn is_cpp_scalar_cast_type(name: &str) -> bool {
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

/// Casts whose value conversion is exact for the non-zeroness question:
/// `double`/`float`/`long double` map a non-zero integer or float to a
/// non-zero floating value. Integer casts are *not* in this set -
/// `static_cast<uint8_t>(256)` is zero although the operand is not - so they
/// are never unwrapped.
pub(crate) fn is_cpp_float_cast_type(name: &str) -> bool {
    let t = name
        .trim()
        .trim_start_matches("std::")
        .trim_start_matches("const ")
        .trim();
    matches!(t, "double" | "float" | "long double" | "longdouble")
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
            // Only a floating-point target preserves non-zeroness; a narrowing
            // integer cast can turn a non-zero operand into zero.
            if let Some(open) = head.find('<') {
                let target = head[open + 1..head.len() - 1].trim();
                stripped = is_cpp_float_cast_type(target);
            }
        } else {
            let base = head.split_whitespace().last().unwrap_or(head);
            if is_cpp_float_cast_type(base) {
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

pub(crate) fn cpp_divisor_never_zero(expr: &str) -> bool {
    let mut e = expr.trim();
    while e.starts_with('(') {
        match extract_balanced_delim(&e[1..], b'(', b')') {
            Some(inner) if e[1 + inner.len() + 1..].trim().is_empty() => e = inner.trim(),
            _ => break,
        }
    }
    if e.is_empty() {
        return false;
    }
    if let Some(factors) = split_top_level_product(e) {
        return factors.iter().all(|f| cpp_divisor_never_zero(f));
    }
    if let Some(non_zero) = cpp_literal_nonzero(e) {
        return non_zero;
    }
    if let Some(rest) = e.strip_prefix("sizeof") {
        // `sizeof...` (size of a parameter pack) may be 0, `sizeof_x` is another name.
        if matches!(rest.chars().next(), Some('(') | Some(':') | Some(' ') | Some('\t')) {
            return true;
        }
    }
    false
}
