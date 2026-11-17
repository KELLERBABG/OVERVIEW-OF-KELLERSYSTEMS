//! C-RMM (C Reduced Memory Model) Lowering & Representation.
//!
//! Bridges C AST functions into C-RMM memory models and tracks pointer lifecycles.

#![allow(dead_code)]

use crate::c::ast::*;
use crate::vir::ast::{
    DiagnosticKind, VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirParam, VirStatement,
    VirTerminator, VirType, VirUnaryOp,
};
use crate::vir::crmm::{CrmmOp, CrmmProgram, CrmmVarKind};
use crate::vir::effect::EffectSet;
use std::collections::HashMap;

pub struct CrmmLowering {
    pub program: CrmmProgram,
}

impl CrmmLowering {
    pub fn new() -> Self {
        Self {
            program: CrmmProgram::new(),
        }
    }

    pub fn lower_translation_unit(&mut self, tu: &TranslationUnit) {
        for g in &tu.globals {
            let kind = if g.ty.is_pointer() || g.ty.is_array() {
                CrmmVarKind::Pointer
            } else {
                CrmmVarKind::Scalar
            };
            self.program.add_global(&g.name, kind);
        }

        for func in &tu.functions {
            self.lower_function(func);
        }
    }

    pub fn lower_function(&mut self, func: &Function) -> usize {
        let fid = self.program.add_function(&func.name);

        for p in &func.params {
            let kind = if p.ty.is_pointer() || p.ty.is_array() {
                CrmmVarKind::Pointer
            } else {
                CrmmVarKind::Scalar
            };
            self.program.add_param(fid, &p.name, kind);
        }

        if let Some(body) = &func.body {
            for stmt in body {
                self.lower_stmt(fid, stmt);
            }
        }

        fid
    }

    fn lower_stmt(&mut self, fid: usize, stmt: &Stmt) {
        match stmt {
            Stmt::Decl(decls, _) => {
                for d in decls {
                    let kind = if d.ty.is_pointer() || d.ty.is_array() {
                        CrmmVarKind::Pointer
                    } else {
                        CrmmVarKind::Scalar
                    };
                    self.program.add_local(fid, &d.name, kind);

                    if let Some(init) = &d.init {
                        self.lower_assignment(fid, &d.name, init);
                    }
                }
            }
            Stmt::Expr(expr, _) => {
                self.lower_expr(fid, expr);
            }
            Stmt::Block(stmts, _) => {
                for s in stmts {
                    self.lower_stmt(fid, s);
                }
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                self.lower_stmt(fid, then_branch);
                if let Some(eb) = else_branch {
                    self.lower_stmt(fid, eb);
                }
            }
            Stmt::While { body, .. }
            | Stmt::DoWhile { body, .. }
            | Stmt::For { body, .. }
            | Stmt::Switch { body, .. } => {
                self.lower_stmt(fid, body);
            }
            Stmt::Return(Some(expr), _) => {
                self.lower_expr(fid, expr);
            }
            _ => {}
        }
    }

    fn lower_assignment(&mut self, fid: usize, target: &str, rhs: &Expr) {
        match rhs {
            Expr::Call { callee, args, .. } => {
                if let Expr::Ident(name, _) = callee.as_ref() {
                    if name == "malloc" || name == "calloc" || name == "realloc" {
                        let size = if let Some(arg0) = args.first() {
                            match arg0 {
                                Expr::IntLit(n, _) => *n as usize,
                                _ => 64, // symbolic / default
                            }
                        } else {
                            64
                        };
                        self.program.emit(
                            fid,
                            CrmmOp::Alloc {
                                target: target.to_string(),
                                size,
                            },
                        );
                        return;
                    }
                }
                self.program.emit(
                    fid,
                    CrmmOp::Assign {
                        target: target.to_string(),
                        source: format!("{:?}", rhs),
                    },
                );
            }
            Expr::Cast { expr, .. } => {
                self.lower_assignment(fid, target, expr);
            }
            Expr::Ident(src, _) => {
                self.program.emit(
                    fid,
                    CrmmOp::Assign {
                        target: target.to_string(),
                        source: src.clone(),
                    },
                );
            }
            _ => {
                self.program.emit(
                    fid,
                    CrmmOp::Assign {
                        target: target.to_string(),
                        source: format!("{:?}", rhs),
                    },
                );
            }
        }
    }

    fn lower_expr(&mut self, fid: usize, expr: &Expr) {
        match expr {
            Expr::Assign {
                op: AssignOp::Assign,
                lhs,
                rhs,
                ..
            } => {
                if let Expr::Ident(target, _) = lhs.as_ref() {
                    self.lower_assignment(fid, target, rhs);
                }
            }
            Expr::Assign {
                op: AssignOp::AddAssign,
                lhs,
                rhs,
                ..
            } => {
                if let Expr::Ident(target, _) = lhs.as_ref() {
                    if let Expr::IntLit(delta, _) = rhs.as_ref() {
                        self.program.emit(
                            fid,
                            CrmmOp::PtrArith {
                                target: target.clone(),
                                delta: *delta,
                            },
                        );
                    }
                }
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Ident(name, _) = callee.as_ref() {
                    if name == "free" {
                        if let Some(Expr::Ident(p, _)) = args.first() {
                            self.program.emit(
                                fid,
                                CrmmOp::Free {
                                    target: p.clone(),
                                },
                            );
                        }
                    }
                }
            }
            Expr::Unary {
                op: UnaryOp::Deref,
                expr,
                ..
            } => {
                if let Expr::Ident(target, _) = expr.as_ref() {
                    self.program.emit(
                        fid,
                        CrmmOp::Deref {
                            target: target.clone(),
                        },
                    );
                }
            }
            Expr::Index { base, index, .. } => {
                if let Expr::Ident(target, _) = base.as_ref() {
                    let idx = if let Expr::IntLit(n, _) = index.as_ref() {
                        *n as usize
                    } else {
                        0
                    };
                    self.program.emit(
                        fid,
                        CrmmOp::ArrayAccess {
                            target: target.clone(),
                            index: idx,
                        },
                    );
                }
            }
            _ => {}
        }
    }

    /// Lower a C function AST into an optimized Keller-VIR `VirFunction`.
    pub fn to_vir_function(&self, func: &Function) -> VirFunction {
        let params: Vec<VirParam> = func
            .params
            .iter()
            .map(|p| VirParam {
                name: p.name.clone(),
                ty: c_type_to_vir(&p.ty),
            })
            .collect();

        let mut array_bounds: HashMap<String, usize> = HashMap::new();
        for p in &func.params {
            if let Type::Array(_, Some(n)) = &p.ty {
                array_bounds.insert(p.name.clone(), *n);
            }
        }

        let mut blocks: Vec<VirBasicBlock> = Vec::new();
        let mut cur_label = "entry".to_string();
        let mut cur_stmts: Vec<VirStatement> = Vec::new();
        let mut counter: usize = 0;

        if let Some(body) = &func.body {
            for stmt in body {
                lower_stmt_to_vir(
                    stmt,
                    &mut array_bounds,
                    &mut blocks,
                    &mut cur_label,
                    &mut cur_stmts,
                    &mut counter,
                );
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
            return_type: c_type_to_vir(&func.ret_ty),
            effects: EffectSet::default(),
            blocks,
        };

        crate::vir::opt::optimize_function(vir_func)
    }
}

fn c_type_to_vir(ty: &Type) -> VirType {
    match ty {
        Type::Base(BaseType::Bool, _) => VirType::Bool,
        Type::Base(BaseType::Void, _) => VirType::Custom("void".into()),
        Type::Base(BaseType::Float, _) => VirType::Float(32),
        Type::Base(BaseType::Double, _) => VirType::Float(64),
        Type::Base(BaseType::Char, unsigned) => {
            if *unsigned {
                VirType::Uint(8)
            } else {
                VirType::Int(8)
            }
        }
        Type::Base(BaseType::Short, unsigned) => {
            if *unsigned {
                VirType::Uint(16)
            } else {
                VirType::Int(16)
            }
        }
        Type::Base(BaseType::Int, unsigned) => {
            if *unsigned {
                VirType::Uint(32)
            } else {
                VirType::Int(32)
            }
        }
        Type::Base(BaseType::Long | BaseType::LongLong, unsigned) => {
            if *unsigned {
                VirType::Uint(64)
            } else {
                VirType::Int(64)
            }
        }
        Type::Pointer(inner) | Type::Array(inner, None) => {
            VirType::Pointer(Box::new(c_type_to_vir(inner)))
        }
        Type::Array(inner, Some(len)) => VirType::Array(Box::new(c_type_to_vir(inner)), *len),
        Type::Struct(n) | Type::Union(n) | Type::Enum(n) | Type::Typedef(n) => {
            VirType::Custom(n.clone())
        }
        _ => VirType::Int(64),
    }
}

fn c_expr_to_vir(expr: &Expr) -> VirExpr {
    match expr {
        Expr::Ident(name, _) => VirExpr::Var(name.clone()),
        Expr::IntLit(v, _) => VirExpr::ConstInt(*v as i128, 64),
        Expr::FloatLit(v, _) => VirExpr::ConstFloat(v.to_string()),
        Expr::CharLit(c, _) => VirExpr::ConstInt(*c as i128, 8),
        Expr::BoolLit(b, _) => VirExpr::ConstBool(*b),
        Expr::NullLit(_) => VirExpr::ConstInt(0, 64),
        Expr::Unary { op, expr, .. } => match op {
            UnaryOp::Minus => VirExpr::Unary(VirUnaryOp::Neg, Box::new(c_expr_to_vir(expr))),
            UnaryOp::Not => VirExpr::Unary(VirUnaryOp::Not, Box::new(c_expr_to_vir(expr))),
            UnaryOp::Plus => c_expr_to_vir(expr),
            UnaryOp::Deref => VirExpr::Load {
                mem_token: "c_heap".into(),
                address: Box::new(c_expr_to_vir(expr)),
                ty: VirType::Int(64),
            },
            _ => VirExpr::ConstInt(0, 64),
        },
        Expr::Binary { op, lhs, rhs, .. } => {
            let vop = match op {
                BinaryOp::Add => VirBinaryOp::Add,
                BinaryOp::Sub => VirBinaryOp::Sub,
                BinaryOp::Mul => VirBinaryOp::Mul,
                BinaryOp::Div => VirBinaryOp::Div,
                BinaryOp::Rem => VirBinaryOp::Rem,
                BinaryOp::BitAnd => VirBinaryOp::BitAnd,
                BinaryOp::BitOr => VirBinaryOp::BitOr,
                BinaryOp::BitXor => VirBinaryOp::BitXor,
                BinaryOp::Shl => VirBinaryOp::Shl,
                BinaryOp::Shr => VirBinaryOp::Shr,
                BinaryOp::Eq => VirBinaryOp::Eq,
                BinaryOp::Ne => VirBinaryOp::Ne,
                BinaryOp::Lt => VirBinaryOp::Lt,
                BinaryOp::Le => VirBinaryOp::Le,
                BinaryOp::Gt => VirBinaryOp::Gt,
                BinaryOp::Ge => VirBinaryOp::Ge,
                BinaryOp::And => VirBinaryOp::And,
                BinaryOp::Or => VirBinaryOp::Or,
            };
            VirExpr::Binary(vop, Box::new(c_expr_to_vir(lhs)), Box::new(c_expr_to_vir(rhs)))
        }
        Expr::Ternary {
            cond,
            then_expr,
            else_expr,
            ..
        } => VirExpr::Ite(
            Box::new(c_expr_to_vir(cond)),
            Box::new(c_expr_to_vir(then_expr)),
            Box::new(c_expr_to_vir(else_expr)),
        ),
        Expr::Call { callee, args, .. } => {
            let target = match callee.as_ref() {
                Expr::Ident(n, _) => n.clone(),
                _ => "indirect_call".into(),
            };
            VirExpr::Call {
                target,
                args: args.iter().map(c_expr_to_vir).collect(),
            }
        }
        Expr::Cast { expr, .. } => c_expr_to_vir(expr),
        Expr::Index { base, index, .. } => VirExpr::Load {
            mem_token: "c_heap".into(),
            address: Box::new(VirExpr::Binary(
                VirBinaryOp::Add,
                Box::new(c_expr_to_vir(base)),
                Box::new(c_expr_to_vir(index)),
            )),
            ty: VirType::Int(64),
        },
        _ => VirExpr::ConstInt(0, 64),
    }
}

fn collect_expr_obligations(
    expr: &Expr,
    array_bounds: &HashMap<String, usize>,
    cur_stmts: &mut Vec<VirStatement>,
) {
    match expr {
        Expr::Index { base, index, .. } => {
            collect_expr_obligations(base, array_bounds, cur_stmts);
            collect_expr_obligations(index, array_bounds, cur_stmts);
            if let Expr::Ident(arr_name, _) = base.as_ref() {
                if let Some(&ext) = array_bounds.get(arr_name) {
                    let idx_vir = c_expr_to_vir(index);
                    let ge_zero = VirExpr::Binary(
                        VirBinaryOp::Ge,
                        Box::new(idx_vir.clone()),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    );
                    let lt_ext = VirExpr::Binary(
                        VirBinaryOp::Lt,
                        Box::new(idx_vir),
                        Box::new(VirExpr::ConstInt(ext as i128, 64)),
                    );
                    cur_stmts.push(VirStatement::Assert(
                        VirExpr::Binary(VirBinaryOp::And, Box::new(ge_zero), Box::new(lt_ext)),
                        DiagnosticKind::OutOfBounds,
                    ));
                }
            }
        }
        Expr::Binary { op, lhs, rhs, .. } => {
            collect_expr_obligations(lhs, array_bounds, cur_stmts);
            collect_expr_obligations(rhs, array_bounds, cur_stmts);
            if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                cur_stmts.push(VirStatement::Assert(
                    VirExpr::Binary(
                        VirBinaryOp::Ne,
                        Box::new(c_expr_to_vir(rhs)),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    ),
                    DiagnosticKind::DivisionByZero,
                ));
            }
        }
        Expr::Assign { lhs, rhs, .. } => {
            collect_expr_obligations(lhs, array_bounds, cur_stmts);
            collect_expr_obligations(rhs, array_bounds, cur_stmts);
        }
        Expr::Unary { expr, .. } | Expr::Cast { expr, .. } => {
            collect_expr_obligations(expr, array_bounds, cur_stmts);
        }
        Expr::Call { callee, args, .. } => {
            collect_expr_obligations(callee, array_bounds, cur_stmts);
            for arg in args {
                collect_expr_obligations(arg, array_bounds, cur_stmts);
            }
        }
        Expr::Ternary {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_obligations(cond, array_bounds, cur_stmts);
            collect_expr_obligations(then_expr, array_bounds, cur_stmts);
            collect_expr_obligations(else_expr, array_bounds, cur_stmts);
        }
        Expr::Comma(es, _) | Expr::InitList(es, _) => {
            for e in es {
                collect_expr_obligations(e, array_bounds, cur_stmts);
            }
        }
        _ => {}
    }
}

fn lower_expr_effects(
    expr: &Expr,
    array_bounds: &HashMap<String, usize>,
    cur_stmts: &mut Vec<VirStatement>,
) {
    collect_expr_obligations(expr, array_bounds, cur_stmts);
    match expr {
        Expr::Assign { op, lhs, rhs, .. } => {
            let rhs_vir = c_expr_to_vir(rhs);
            match lhs.as_ref() {
                Expr::Ident(var, _) => {
                    let val = match op {
                        AssignOp::Assign => rhs_vir,
                        AssignOp::AddAssign => VirExpr::Binary(
                            VirBinaryOp::Add,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::SubAssign => VirExpr::Binary(
                            VirBinaryOp::Sub,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::MulAssign => VirExpr::Binary(
                            VirBinaryOp::Mul,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::DivAssign => VirExpr::Binary(
                            VirBinaryOp::Div,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::RemAssign => VirExpr::Binary(
                            VirBinaryOp::Rem,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::ShlAssign => VirExpr::Binary(
                            VirBinaryOp::Shl,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::ShrAssign => VirExpr::Binary(
                            VirBinaryOp::Shr,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::BitAndAssign => VirExpr::Binary(
                            VirBinaryOp::BitAnd,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::BitXorAssign => VirExpr::Binary(
                            VirBinaryOp::BitXor,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                        AssignOp::BitOrAssign => VirExpr::Binary(
                            VirBinaryOp::BitOr,
                            Box::new(VirExpr::Var(var.clone())),
                            Box::new(rhs_vir),
                        ),
                    };
                    cur_stmts.push(VirStatement::Assign(var.clone(), val));
                }
                Expr::Index { base, index, .. } => {
                    let addr = VirExpr::Binary(
                        VirBinaryOp::Add,
                        Box::new(c_expr_to_vir(base)),
                        Box::new(c_expr_to_vir(index)),
                    );
                    cur_stmts.push(VirStatement::Store {
                        mem_token: "c_heap".into(),
                        address: addr,
                        value: rhs_vir,
                    });
                }
                Expr::Unary {
                    op: UnaryOp::Deref,
                    expr,
                    ..
                } => {
                    cur_stmts.push(VirStatement::Store {
                        mem_token: "c_heap".into(),
                        address: c_expr_to_vir(expr),
                        value: rhs_vir,
                    });
                }
                _ => {}
            }
        }
        Expr::Call { callee, args, .. } => {
            if let Expr::Ident(name, _) = callee.as_ref() {
                if name == "assert" && args.len() == 1 {
                    cur_stmts.push(VirStatement::Assert(
                        c_expr_to_vir(&args[0]),
                        DiagnosticKind::UserAssertion,
                    ));
                } else if matches!(name.as_str(), "malloc" | "calloc" | "realloc") {
                    cur_stmts.push(VirStatement::Acquire("c_heap".into()));
                } else if name == "free" && !args.is_empty() {
                    cur_stmts.push(VirStatement::Release("c_heap".into()));
                }
            }
        }
        _ => {}
    }
}

fn lower_stmt_to_vir(
    stmt: &Stmt,
    array_bounds: &mut HashMap<String, usize>,
    blocks: &mut Vec<VirBasicBlock>,
    cur_label: &mut String,
    cur_stmts: &mut Vec<VirStatement>,
    counter: &mut usize,
) {
    match stmt {
        Stmt::Decl(decls, _) => {
            for d in decls {
                if let Type::Array(_, Some(len)) = &d.ty {
                    array_bounds.insert(d.name.clone(), *len);
                }
                if let Some(init) = &d.init {
                    collect_expr_obligations(init, array_bounds, cur_stmts);
                    cur_stmts.push(VirStatement::Assign(d.name.clone(), c_expr_to_vir(init)));
                }
            }
        }
        Stmt::Expr(expr, _) => {
            lower_expr_effects(expr, array_bounds, cur_stmts);
        }
        Stmt::Block(stmts, _) => {
            for s in stmts {
                lower_stmt_to_vir(s, array_bounds, blocks, cur_label, cur_stmts, counter);
            }
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_expr_obligations(cond, array_bounds, cur_stmts);
            let id = *counter;
            *counter += 1;
            let then_label = format!("if_then_{}", id);
            let else_label = format!("if_else_{}", id);
            let merge_label = format!("if_merge_{}", id);

            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, then_label.clone()),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Branch {
                    guard: c_expr_to_vir(cond),
                    then_block: then_label,
                    else_block: else_label.clone(),
                },
            });

            lower_stmt_to_vir(
                then_branch,
                array_bounds,
                blocks,
                cur_label,
                cur_stmts,
                counter,
            );
            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, else_label),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Goto(merge_label.clone()),
            });

            if let Some(eb) = else_branch {
                lower_stmt_to_vir(eb, array_bounds, blocks, cur_label, cur_stmts, counter);
            }
            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, merge_label),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Goto(format!("if_merge_{}", id)),
            });
        }
        Stmt::While { cond, body, .. } => {
            let id = *counter;
            *counter += 1;
            let head_label = format!("while_head_{}", id);
            let body_label = format!("while_body_{}", id);
            let exit_label = format!("while_exit_{}", id);

            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, head_label.clone()),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Goto(head_label.clone()),
            });

            collect_expr_obligations(cond, array_bounds, cur_stmts);
            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, body_label.clone()),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Branch {
                    guard: c_expr_to_vir(cond),
                    then_block: body_label,
                    else_block: exit_label.clone(),
                },
            });

            lower_stmt_to_vir(body, array_bounds, blocks, cur_label, cur_stmts, counter);
            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, exit_label),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Goto(head_label),
            });
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            ..
        } => {
            if let Some(i_stmt) = init {
                lower_stmt_to_vir(i_stmt, array_bounds, blocks, cur_label, cur_stmts, counter);
            }
            let id = *counter;
            *counter += 1;
            let head_label = format!("for_head_{}", id);
            let body_label = format!("for_body_{}", id);
            let exit_label = format!("for_exit_{}", id);

            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, head_label.clone()),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Goto(head_label.clone()),
            });

            if let Some(c_expr) = cond {
                collect_expr_obligations(c_expr, array_bounds, cur_stmts);
            }
            let guard = cond
                .as_ref()
                .map(c_expr_to_vir)
                .unwrap_or(VirExpr::ConstBool(true));
            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, body_label.clone()),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Branch {
                    guard,
                    then_block: body_label,
                    else_block: exit_label.clone(),
                },
            });

            lower_stmt_to_vir(body, array_bounds, blocks, cur_label, cur_stmts, counter);
            if let Some(s_expr) = step {
                lower_expr_effects(s_expr, array_bounds, cur_stmts);
            }
            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, exit_label),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Goto(head_label),
            });
        }
        Stmt::Return(expr_opt, _) => {
            if let Some(e) = expr_opt {
                collect_expr_obligations(e, array_bounds, cur_stmts);
            }
            let id = *counter;
            *counter += 1;
            let cont_label = format!("post_ret_{}", id);
            blocks.push(VirBasicBlock {
                label: std::mem::replace(cur_label, cont_label),
                statements: std::mem::take(cur_stmts),
                terminator: VirTerminator::Return(expr_opt.as_ref().map(c_expr_to_vir)),
            });
        }
        _ => {}
    }
}
