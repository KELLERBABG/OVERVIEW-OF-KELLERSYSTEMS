//! Formal verification and defect checks for SQL.
//!
//! Provides static verification of 5 critical SQL defect classes:
//! 1. `sql-division-by-zero`: Division `/` in select/expressions where divisor can evaluate to 0 without NULLIF or CASE guard.
//! 2. `sql-not-null-violation`: `INSERT` statements supplying `NULL` (or omitting columns) for columns declared `NOT NULL` without `DEFAULT`.
//! 3. `sql-recursive-cte-unbounded`: Recursive CTEs without termination condition or depth limit in the recursive leg.
//! 4. `sql-null-comparison`: Using `= NULL` or `<> NULL` instead of `IS NULL` / `IS NOT NULL`.
//! 5. `sql-unguarded-update-delete`: `UPDATE` or `DELETE` statements without a `WHERE` clause.

use crate::langaudit::Finding;
use crate::python::solver::{sanitize_ident, SolverVerdict};
use crate::sql::ast::*;
use crate::vir::ast::{
    DiagnosticKind, VirBasicBlock, VirBinaryOp, VirExpr, VirFunction, VirParam, VirStatement,
    VirTerminator, VirType, VirUnaryOp,
};
use crate::vir::effect::{Effect, EffectSet};
use std::collections::{HashMap, HashSet};

const SQL_INTERVAL_MIN: i64 = -1_000_000_000;
const SQL_INTERVAL_MAX: i64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SqlInterval {
    pub min: i64,
    pub max: i64,
}

impl Default for SqlInterval {
    fn default() -> Self {
        Self::unknown()
    }
}

impl SqlInterval {
    pub fn unknown() -> Self {
        Self {
            min: SQL_INTERVAL_MIN,
            max: SQL_INTERVAL_MAX,
        }
    }

    pub fn point(v: i64) -> Self {
        let clamped = v.clamp(SQL_INTERVAL_MIN, SQL_INTERVAL_MAX);
        Self {
            min: clamped,
            max: clamped,
        }
    }

    pub fn new(min: i64, max: i64) -> Self {
        Self {
            min: min.max(SQL_INTERVAL_MIN),
            max: max.min(SQL_INTERVAL_MAX),
        }
    }

    pub fn has_non_trivial_bounds(&self) -> bool {
        self.min > SQL_INTERVAL_MIN || self.max < SQL_INTERVAL_MAX
    }

    pub fn is_constant(&self) -> bool {
        self.min == self.max && self.min > SQL_INTERVAL_MIN && self.max < SQL_INTERVAL_MAX
    }

    pub fn add(&self, other: &Self) -> Self {
        let min = if self.min <= SQL_INTERVAL_MIN || other.min <= SQL_INTERVAL_MIN {
            SQL_INTERVAL_MIN
        } else {
            self.min.saturating_add(other.min).max(SQL_INTERVAL_MIN)
        };
        let max = if self.max >= SQL_INTERVAL_MAX || other.max >= SQL_INTERVAL_MAX {
            SQL_INTERVAL_MAX
        } else {
            self.max.saturating_add(other.max).min(SQL_INTERVAL_MAX)
        };
        Self::new(min, max)
    }

    pub fn sub(&self, other: &Self) -> Self {
        let min = if self.min <= SQL_INTERVAL_MIN || other.max >= SQL_INTERVAL_MAX {
            SQL_INTERVAL_MIN
        } else {
            self.min.saturating_sub(other.max).max(SQL_INTERVAL_MIN)
        };
        let max = if self.max >= SQL_INTERVAL_MAX || other.min <= SQL_INTERVAL_MIN {
            SQL_INTERVAL_MAX
        } else {
            self.max.saturating_sub(other.min).min(SQL_INTERVAL_MAX)
        };
        Self::new(min, max)
    }

    pub fn mul(&self, other: &Self) -> Self {
        if !self.has_non_trivial_bounds() || !other.has_non_trivial_bounds() {
            return Self::unknown();
        }
        let products = [
            (self.min as i128) * (other.min as i128),
            (self.min as i128) * (other.max as i128),
            (self.max as i128) * (other.min as i128),
            (self.max as i128) * (other.max as i128),
        ];
        let min = products
            .iter()
            .copied()
            .min()
            .unwrap_or(SQL_INTERVAL_MIN as i128);
        let max = products
            .iter()
            .copied()
            .max()
            .unwrap_or(SQL_INTERVAL_MAX as i128);
        Self::new(
            min.clamp(SQL_INTERVAL_MIN as i128, SQL_INTERVAL_MAX as i128) as i64,
            max.clamp(SQL_INTERVAL_MIN as i128, SQL_INTERVAL_MAX as i128) as i64,
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct SchemaContext {
    pub file_tables: HashMap<String, HashMap<String, TableDef>>,
    pub dir_tables: HashMap<String, HashMap<String, TableDef>>,
    pub global_tables: HashMap<String, TableDef>,
}

#[derive(Debug, Clone)]
pub struct TableDef {
    pub name: String,
    pub columns: Vec<ColumnDef>,
    pub constraints: Vec<TableConstraint>,
}

impl SchemaContext {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_table(&mut self, file_str: &str, table: CreateTableStmt) {
        let key = normalize_name(&table.name);
        let table_def = TableDef {
            name: table.name,
            columns: table.columns,
            constraints: table.constraints,
        };

        self.file_tables
            .entry(file_str.to_string())
            .or_default()
            .insert(key.clone(), table_def.clone());

        let parent = std::path::Path::new(file_str)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.dir_tables
            .entry(parent)
            .or_default()
            .insert(key.clone(), table_def.clone());

        self.global_tables.insert(key, table_def);
    }

    pub fn alter_table(&mut self, file_str: &str, alter: &AlterTableStmt) {
        let key = normalize_name(&alter.table_name);
        let parent = std::path::Path::new(file_str)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        if let Some(tables) = self.file_tables.get_mut(file_str) {
            if let Some(t) = tables.get_mut(&key) {
                apply_alter_actions(t, &alter.actions);
            }
        }
        if let Some(tables) = self.dir_tables.get_mut(&parent) {
            if let Some(t) = tables.get_mut(&key) {
                apply_alter_actions(t, &alter.actions);
            }
        }
        if let Some(t) = self.global_tables.get_mut(&key) {
            apply_alter_actions(t, &alter.actions);
        }
    }

    pub fn get_table(&self, file_str: &str, name: &str) -> Option<&TableDef> {
        let key = normalize_name(name);

        // 1. File-level tables
        if let Some(tables) = self.file_tables.get(file_str) {
            if let Some(t) = tables.get(&key) {
                return Some(t);
            }
        }

        // 2. Directory-level tables
        let parent = std::path::Path::new(file_str)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        if let Some(tables) = self.dir_tables.get(&parent) {
            if let Some(t) = tables.get(&key) {
                return Some(t);
            }
        }

        // 3. Global fallback
        self.global_tables.get(&key)
    }
}

fn apply_alter_actions(table: &mut TableDef, actions: &[AlterAction]) {
    for action in actions {
        match action {
            AlterAction::AddColumn(col) => {
                table.columns.push(col.clone());
            }
            AlterAction::DropColumn(name) => {
                let col_key = normalize_name(name);
                table.columns.retain(|c| normalize_name(&c.name) != col_key);
            }
            AlterAction::AddConstraint(c) => {
                table.constraints.push(c.clone());
            }
            AlterAction::DropConstraint(_) => {}
            AlterAction::ModifyColumn(col) => {
                let col_key = normalize_name(&col.name);
                if let Some(existing) = table.columns.iter_mut().find(|c| normalize_name(&c.name) == col_key) {
                    *existing = col.clone();
                } else {
                    table.columns.push(col.clone());
                }
            }
            _ => {}
        }
    }
}

pub fn normalize_name(name: &str) -> String {
    let clean = name.rsplit('.').next().unwrap_or(name);
    clean
        .trim_matches(|c| c == '`' || c == '"' || c == '[' || c == ']')
        .to_ascii_lowercase()
}

#[derive(Debug, Clone, Default)]
pub struct ExprGuardContext {
    pub guarded_vars: HashSet<String>,
    pub intervals: HashMap<String, SqlInterval>,
    pub non_eq_consts: HashMap<String, Vec<i64>>,
}

impl ExprGuardContext {
    pub fn get_interval(&self, name: &str) -> SqlInterval {
        self.intervals
            .get(name)
            .copied()
            .unwrap_or_else(SqlInterval::unknown)
    }

    pub fn set_interval(&mut self, name: &str, iv: SqlInterval) {
        self.intervals.insert(name.to_string(), iv);
    }

    pub fn add_non_eq(&mut self, name: &str, c: i64) {
        let entry = self.non_eq_consts.entry(name.to_string()).or_default();
        if !entry.contains(&c) {
            entry.push(c);
        }
    }
}

pub struct Verifier<'a> {
    pub file_path: String,
    pub schema: &'a SchemaContext,
    pub functions_lowered: usize,
    pub obligations_total: usize,
    pub obligations_proved_safe: usize,
    pub findings: Vec<Finding>,
    last_insert_table: Option<String>,
    local_tables: HashMap<String, TableDef>,
}

impl<'a> Verifier<'a> {
    pub fn new(file_path: &str, schema: &'a SchemaContext) -> Self {
        Verifier {
            file_path: file_path.to_string(),
            schema,
            functions_lowered: 0,
            obligations_total: 0,
            obligations_proved_safe: 0,
            findings: Vec::new(),
            last_insert_table: None,
            local_tables: HashMap::new(),
        }
    }

    fn lookup_table(&self, name: &str) -> Option<&TableDef> {
        self.schema
            .get_table(&self.file_path, name)
            .or_else(|| self.local_tables.get(&normalize_name(name)))
    }

    fn apply_table_checks(&self, table_name: &str, ctx: &mut ExprGuardContext) {
        let Some(table) = self.lookup_table(table_name) else {
            return;
        };
        let mut checks: Vec<Expr> = Vec::new();
        for col in &table.columns {
            if let Some(ref expr) = col.check_expr {
                checks.push(expr.clone());
            }
        }
        for c in &table.constraints {
            if let TableConstraint::Check(ref expr) = c {
                checks.push(expr.clone());
            }
        }
        for expr in &checks {
            extract_guarded_vars(expr, &mut ctx.guarded_vars);
            refine_sql_cond(expr, ctx, true);
        }
    }

    pub fn verify_statement(&mut self, stmt: &Statement) {
        let _vir_func = statement_to_vir_function(stmt);
        match stmt {
            Statement::CreateTable(create) => {
                self.functions_lowered += 1;
                self.local_tables.insert(
                    normalize_name(&create.name),
                    TableDef {
                        name: create.name.clone(),
                        columns: create.columns.clone(),
                        constraints: create.constraints.clone(),
                    },
                );
                for col in &create.columns {
                    if let Some(ref expr) = col.check_expr {
                        let ctx = ExprGuardContext::default();
                        self.check_expr(expr, &ctx);
                    }
                }
                for c in &create.constraints {
                    if let TableConstraint::Check(ref expr) = c {
                        let ctx = ExprGuardContext::default();
                        self.check_expr(expr, &ctx);
                    }
                }
            }
            Statement::AlterTable(alter) => {
                if let Some(t) = self.local_tables.get_mut(&normalize_name(&alter.table_name)) {
                    apply_alter_actions(t, &alter.actions);
                }
                for action in &alter.actions {
                    if let AlterAction::AddConstraint(TableConstraint::Check(ref expr)) = action {
                        let ctx = ExprGuardContext::default();
                        self.check_expr(expr, &ctx);
                    }
                }
            }
            Statement::CreateFunction(func) => {
                self.functions_lowered += 1;
                for inner in &func.body {
                    self.verify_statement(inner);
                }
            }
            Statement::CreateProcedure(proc) => {
                self.functions_lowered += 1;
                for inner in &proc.body {
                    self.verify_statement(inner);
                }
            }
            Statement::CreateTrigger(trig) => {
                self.functions_lowered += 1;
                for inner in &trig.body {
                    self.verify_statement(inner);
                }
            }
            Statement::CreateView(view) => {
                self.functions_lowered += 1;
                self.verify_select(&view.query);
            }
            Statement::Select(select) => {
                self.functions_lowered += 1;
                self.verify_select(select);
            }
            Statement::Insert(insert) => {
                // Count data loader batches
                let is_new_batch = match &self.last_insert_table {
                    Some(tbl) => tbl != &insert.table_name,
                    None => true,
                };
                if is_new_batch || insert.select_query.is_some() {
                    self.functions_lowered += 1;
                    self.last_insert_table = Some(insert.table_name.clone());
                }

                if let Some(ref q) = insert.select_query {
                    self.verify_select(q);
                }
                self.verify_insert(insert);
            }
            Statement::Update(update) => {
                self.functions_lowered += 1;
                self.verify_update(update);
            }
            Statement::Delete(delete) => {
                self.functions_lowered += 1;
                self.verify_delete(delete);
            }
            Statement::DropTable(_) | Statement::Other { .. } => {}
        }
    }

    fn verify_update(&mut self, update: &UpdateStmt) {
        // 5. sql-unguarded-update-delete
        self.obligations_total += 1;
        if update.where_clause.is_none() {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: update.line,
                class: "sql-unguarded-update-delete".to_string(),
                verdict: "proved-defect".to_string(),
                message: format!(
                    "Unguarded UPDATE: statement modifies table '{}' without a WHERE clause",
                    update.table_name
                ),
            });
        } else {
            self.obligations_proved_safe += 1;
        }

        let mut ctx = ExprGuardContext::default();
        self.apply_table_checks(&update.table_name, &mut ctx);
        if let Some(ref wh) = update.where_clause {
            extract_guarded_vars(wh, &mut ctx.guarded_vars);
            refine_sql_cond(wh, &mut ctx, true);
            self.check_expr(wh, &ctx);
        }

        for (_col, expr) in &update.assignments {
            self.check_expr(expr, &ctx);
        }
    }

    fn verify_delete(&mut self, delete: &DeleteStmt) {
        // 5. sql-unguarded-update-delete
        self.obligations_total += 1;
        if delete.where_clause.is_none() {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line: delete.line,
                class: "sql-unguarded-update-delete".to_string(),
                verdict: "proved-defect".to_string(),
                message: format!(
                    "Unguarded DELETE: statement truncates/deletes from table '{}' without a WHERE clause",
                    delete.table_name
                ),
            });
        } else {
            self.obligations_proved_safe += 1;
        }

        if let Some(ref wh) = delete.where_clause {
            let mut ctx = ExprGuardContext::default();
            self.apply_table_checks(&delete.table_name, &mut ctx);
            extract_guarded_vars(wh, &mut ctx.guarded_vars);
            refine_sql_cond(wh, &mut ctx, true);
            self.check_expr(wh, &ctx);
        }
    }

    fn verify_insert(&mut self, insert: &InsertStmt) {
        // 2. sql-not-null-violation
        let table_opt = self.schema.get_table(&self.file_path, &insert.table_name);

        if let Some(table) = table_opt {
            let mut violated = false;

            if !insert.columns.is_empty() {
                // Columns explicitly listed
                for row in &insert.values {
                    for (col_name, val_expr) in insert.columns.iter().zip(row.iter()) {
                        let col_key = normalize_name(col_name);
                        if let Some(col_def) = table.columns.iter().find(|c| normalize_name(&c.name) == col_key) {
                            if col_def.not_null && !col_def.is_auto_increment {
                                if val_expr.is_literal_null() {
                                    violated = true;
                                    self.findings.push(Finding {
                                        file: self.file_path.clone(),
                                        line: insert.line,
                                        class: "sql-not-null-violation".to_string(),
                                        verdict: "proved-defect".to_string(),
                                        message: format!(
                                            "NOT NULL violation: column '{}' in table '{}' is declared NOT NULL, but INSERT supplies explicit NULL",
                                            col_def.name, insert.table_name
                                        ),
                                    });
                                }
                            }
                        }
                    }

                    // Check for omitted non-default NOT NULL columns
                    for col_def in &table.columns {
                        if col_def.not_null && !col_def.has_default && !col_def.is_auto_increment {
                            let col_key = normalize_name(&col_def.name);
                            let present = insert.columns.iter().any(|c| normalize_name(c) == col_key);
                            if !present {
                                violated = true;
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line: insert.line,
                                    class: "sql-not-null-violation".to_string(),
                                    verdict: "proved-defect".to_string(),
                                    message: format!(
                                        "NOT NULL violation: non-nullable column '{}' in table '{}' without DEFAULT is omitted from INSERT column list",
                                        col_def.name, insert.table_name
                                    ),
                                });
                            }
                        }
                    }
                }
            } else if !insert.values.is_empty() {
                // Columns not listed: positional mapping
                for row in &insert.values {
                    for (i, val_expr) in row.iter().enumerate() {
                        if let Some(col_def) = table.columns.get(i) {
                            if col_def.not_null && !col_def.is_auto_increment {
                                if val_expr.is_literal_null() {
                                    violated = true;
                                    self.findings.push(Finding {
                                        file: self.file_path.clone(),
                                        line: insert.line,
                                        class: "sql-not-null-violation".to_string(),
                                        verdict: "proved-defect".to_string(),
                                        message: format!(
                                            "NOT NULL violation: column '{}' in table '{}' is declared NOT NULL, but INSERT supplies explicit NULL at position {}",
                                            col_def.name, insert.table_name, i + 1
                                        ),
                                    });
                                }
                            }
                        }
                    }

                    if row.len() < table.columns.len() {
                        for j in row.len()..table.columns.len() {
                            let col_def = &table.columns[j];
                            if col_def.not_null && !col_def.has_default && !col_def.is_auto_increment {
                                violated = true;
                                self.findings.push(Finding {
                                    file: self.file_path.clone(),
                                    line: insert.line,
                                    class: "sql-not-null-violation".to_string(),
                                    verdict: "proved-defect".to_string(),
                                    message: format!(
                                        "NOT NULL violation: non-nullable column '{}' in table '{}' without DEFAULT is omitted from values list",
                                        col_def.name, insert.table_name
                                    ),
                                });
                            }
                        }
                    }
                }
            }

            self.obligations_total += 1;
            if !violated {
                self.obligations_proved_safe += 1;
            }
        }

        // Check expressions in values
        let ctx = ExprGuardContext::default();
        for row in &insert.values {
            for expr in row {
                self.check_expr(expr, &ctx);
            }
        }
    }

    fn verify_select(&mut self, select: &SelectStmt) {
        self.verify_select_with_ctx(select, &ExprGuardContext::default());
    }

    fn verify_select_with_ctx(&mut self, select: &SelectStmt, outer_ctx: &ExprGuardContext) {
        let mut ctx = outer_ctx.clone();

        // 3. sql-recursive-cte-unbounded
        if let Some(ref with_clause) = select.with_cte {
            for cte in &with_clause.ctes {
                let cte_norm = normalize_name(&cte.name);
                let is_recursive_cte = with_clause.recursive || is_query_recursive(&cte.query, &cte_norm);

                if is_recursive_cte {
                    self.obligations_total += 1;
                    let bounded = is_recursive_leg_bounded(&cte.query, &cte_norm, select.limit.is_some());
                    if bounded {
                        self.obligations_proved_safe += 1;
                    } else {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: cte.line,
                            class: "sql-recursive-cte-unbounded".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Unbounded recursive CTE: CTE '{}' has recursive leg without WHERE termination condition or LIMIT",
                                cte.name
                            ),
                        });
                    }
                }
                self.verify_select_with_ctx(&cte.query, &ctx);

                if cte.query.union.is_none()
                    && cte.query.union_all.is_none()
                    && !is_query_recursive(&cte.query, &cte_norm)
                {
                    for item in &cte.query.projections {
                        if let Some(ref alias) = item.alias {
                            if let Some(val) = sql_eval_const_int(&item.expr) {
                                ctx.set_interval(&normalize_name(alias), SqlInterval::point(val));
                            }
                        }
                    }
                }
            }
        }
        for tbl in &select.from {
            self.apply_table_checks(&tbl.name, &mut ctx);
        }
        for join in &select.joins {
            self.apply_table_checks(&join.table.name, &mut ctx);
        }
        if let Some(ref wh) = select.where_clause {
            extract_guarded_vars(wh, &mut ctx.guarded_vars);
            refine_sql_cond(wh, &mut ctx, true);
            self.check_expr(wh, &ctx);
        }

        for item in &select.projections {
            self.check_expr(&item.expr, &ctx);
        }

        for join in &select.joins {
            if let Some(ref on_expr) = join.on_clause {
                self.check_expr(on_expr, &ctx);
            }
        }

        for gb in &select.group_by {
            self.check_expr(gb, &ctx);
        }

        if let Some(ref having) = select.having {
            self.check_expr(having, &ctx);
        }

        if let Some(ref u_all) = select.union_all {
            self.verify_select(u_all);
        }

        if let Some(ref u) = select.union {
            self.verify_select(u);
        }
    }

    fn check_div_obligation(&mut self, right: &Expr, line: usize, ctx: &ExprGuardContext) {
        self.obligations_total += 1;
        let const_val = sql_eval_const_int(right);
        if right.is_literal_zero() || const_val == Some(0) {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "sql-division-by-zero".to_string(),
                verdict: "proved-defect".to_string(),
                message: "Division by zero: divisor evaluates to constant 0 without guard"
                    .to_string(),
            });
            return;
        }
        if right.is_literal_nonzero() || const_val.is_some() {
            self.obligations_proved_safe += 1;
            return;
        }
        let right_iv = eval_sql_interval(right, ctx);
        if right_iv.has_non_trivial_bounds() && (right_iv.min > 0 || right_iv.max < 0) {
            self.obligations_proved_safe += 1;
            return;
        }

        if let Some((div_vir, extra_assumptions, vars, has_bound)) =
            build_sql_div_smt_query(right, ctx)
        {
            if has_bound {
                if let Some(verdict) =
                    verify_div_with_vir_smt(ctx, &div_vir, &extra_assumptions, &vars)
                {
                    match verdict {
                        SolverVerdict::Pass => {
                            self.obligations_proved_safe += 1;
                            return;
                        }
                        SolverVerdict::Fail { model } => {
                            let witness = format_z3_witness(&vars, &model);
                            self.findings.push(Finding {
                                file: self.file_path.clone(),
                                line,
                                class: "sql-division-by-zero".to_string(),
                                verdict: "proved-defect".to_string(),
                                message: format!(
                                    "Division by zero reachable: divisor can evaluate to 0 under SQL constraints [Z3 witness: {witness}]"
                                ),
                            });
                            return;
                        }
                        SolverVerdict::Warn { .. } => {}
                    }
                }
            }
        }

        if right.is_nullif_guard() {
            self.obligations_proved_safe += 1;
        } else if let Expr::ColumnRef { ref column, .. } = *right {
            let col_norm = normalize_name(column);
            if ctx.guarded_vars.contains(&col_norm) {
                self.obligations_proved_safe += 1;
            } else {
                self.findings.push(Finding {
                    file: self.file_path.clone(),
                    line,
                    class: "sql-division-by-zero".to_string(),
                    verdict: "possible-defect".to_string(),
                    message: format!(
                        "Potential division by zero: divisor '{}' can evaluate to 0 without NULLIF or CASE guard",
                        column
                    ),
                });
            }
        } else {
            self.findings.push(Finding {
                file: self.file_path.clone(),
                line,
                class: "sql-division-by-zero".to_string(),
                verdict: "possible-defect".to_string(),
                message: "Potential division by zero: divisor in division expression can evaluate to 0 without NULLIF or CASE guard".to_string(),
            });
        }
    }

    pub fn check_expr(&mut self, expr: &Expr, ctx: &ExprGuardContext) {
        match expr {
            Expr::Literal(_) => {}
            Expr::ColumnRef { .. } => {}
            Expr::BinaryOp {
                left,
                op,
                right,
                line,
            } => {
                // 1. sql-division-by-zero
                if matches!(*op, BinaryOpKind::Div | BinaryOpKind::Mod) {
                    self.check_div_obligation(right, *line, ctx);
                }

                // 4. sql-null-comparison
                if matches!(
                    *op,
                    BinaryOpKind::Eq
                        | BinaryOpKind::NotEq
                        | BinaryOpKind::Lt
                        | BinaryOpKind::LtEq
                        | BinaryOpKind::Gt
                        | BinaryOpKind::GtEq
                ) {
                    self.obligations_total += 1;
                    if left.is_literal_null() || right.is_literal_null() {
                        self.findings.push(Finding {
                            file: self.file_path.clone(),
                            line: *line,
                            class: "sql-null-comparison".to_string(),
                            verdict: "proved-defect".to_string(),
                            message: format!(
                                "Comparison with literal NULL using operator '{:?} NULL'; ANSI SQL three-valued logic requires 'IS NULL' or 'IS NOT NULL'",
                                op
                            ),
                        });
                    } else {
                        self.obligations_proved_safe += 1;
                    }
                }

                if *op == BinaryOpKind::And {
                    self.check_expr(left, ctx);
                    let mut right_ctx = ctx.clone();
                    extract_guarded_vars(left, &mut right_ctx.guarded_vars);
                    refine_sql_cond(left, &mut right_ctx, true);
                    self.check_expr(right, &right_ctx);
                    return;
                }

                self.check_expr(left, ctx);
                self.check_expr(right, ctx);
            }
            Expr::UnaryOp { expr: inner, .. } => {
                self.check_expr(inner, ctx);
            }
            Expr::FunctionCall { args, .. } => {
                for arg in args {
                    self.check_expr(arg, ctx);
                }
            }
            Expr::Case {
                operand,
                when_clauses,
                else_clause,
                line,
            } => {
                if let Some(ref op) = operand {
                    self.check_expr(op, ctx);
                }
                let mut running_else_ctx = ctx.clone();
                for (cond, result) in when_clauses {
                    self.check_expr(cond, &running_else_ctx);
                    let effective_cond = match operand {
                        Some(op) => Expr::BinaryOp {
                            left: op.clone(),
                            op: BinaryOpKind::Eq,
                            right: Box::new(cond.clone()),
                            line: *line,
                        },
                        None => cond.clone(),
                    };
                    let mut then_ctx = running_else_ctx.clone();
                    extract_guarded_vars(&effective_cond, &mut then_ctx.guarded_vars);
                    refine_sql_cond(&effective_cond, &mut then_ctx, true);
                    self.check_expr(result, &then_ctx);

                    extract_else_guarded_vars(&effective_cond, &mut running_else_ctx.guarded_vars);
                    refine_sql_cond(&effective_cond, &mut running_else_ctx, false);
                }
                if let Some(ref el) = else_clause {
                    self.check_expr(el, &running_else_ctx);
                }
            }
            Expr::IsNull { expr: inner, .. } => {
                self.check_expr(inner, ctx);
            }
            Expr::InList { expr: inner, list, .. } => {
                self.check_expr(inner, ctx);
                for item in list {
                    self.check_expr(item, ctx);
                }
            }
            Expr::InSubquery {
                expr: inner,
                subquery,
                ..
            } => {
                self.check_expr(inner, ctx);
                self.verify_select(subquery);
            }
            Expr::Between {
                expr: inner,
                low,
                high,
                ..
            } => {
                self.check_expr(inner, ctx);
                self.check_expr(low, ctx);
                self.check_expr(high, ctx);
            }
            Expr::Subquery(sub) => {
                self.verify_select(sub);
            }
            Expr::List(list) => {
                for item in list {
                    self.check_expr(item, ctx);
                }
            }
            Expr::Raw(_) => {}
        }
    }
}

/// Extract variables that are guarded against zero in a positive condition (`col <> 0`, `col != 0`, `col > 0`).
fn extract_guarded_vars(expr: &Expr, vars: &mut HashSet<String>) {
    match expr {
        Expr::BinaryOp {
            left, op, right, ..
        } => {
            if *op == BinaryOpKind::And {
                extract_guarded_vars(left, vars);
                extract_guarded_vars(right, vars);
            } else if *op == BinaryOpKind::NotEq {
                if right.is_literal_zero() {
                    if let Expr::ColumnRef { column, .. } = &**left {
                        vars.insert(normalize_name(column));
                    }
                } else if left.is_literal_zero() {
                    if let Expr::ColumnRef { column, .. } = &**right {
                        vars.insert(normalize_name(column));
                    }
                }
            } else if *op == BinaryOpKind::Gt {
                if right.is_literal_zero() {
                    if let Expr::ColumnRef { column, .. } = &**left {
                        vars.insert(normalize_name(column));
                    }
                }
            }
        }
        _ => {}
    }
}

/// Extract variables that are guarded in the ELSE branch of `CASE WHEN col = 0 THEN ... ELSE ... END`.
fn extract_else_guarded_vars(expr: &Expr, vars: &mut HashSet<String>) {
    if let Expr::BinaryOp {
        left, op, right, ..
    } = expr
    {
        if *op == BinaryOpKind::Eq {
            if right.is_literal_zero() {
                if let Expr::ColumnRef { column, .. } = &**left {
                    vars.insert(normalize_name(column));
                }
            } else if left.is_literal_zero() {
                if let Expr::ColumnRef { column, .. } = &**right {
                    vars.insert(normalize_name(column));
                }
            }
        }
    }
}

fn is_query_recursive(query: &SelectStmt, cte_name: &str) -> bool {
    if query_references_table(query, cte_name) {
        return true;
    }
    if let Some(ref u_all) = query.union_all {
        if query_references_table(u_all, cte_name) {
            return true;
        }
    }
    if let Some(ref u) = query.union {
        if query_references_table(u, cte_name) {
            return true;
        }
    }
    false
}

fn query_references_table(query: &SelectStmt, target_table: &str) -> bool {
    let target = normalize_name(target_table);
    for t in &query.from {
        if normalize_name(&t.name) == target {
            return true;
        }
    }
    for j in &query.joins {
        if normalize_name(&j.table.name) == target {
            return true;
        }
    }
    false
}

fn is_recursive_leg_bounded(query: &SelectStmt, cte_name: &str, outer_bounded: bool) -> bool {
    if outer_bounded || query.limit.is_some() {
        return true;
    }

    let target = normalize_name(cte_name);

    // Look in UNION ALL recursive leg
    if let Some(ref rec_query) = query.union_all {
        if query_references_table(rec_query, &target) {
            return rec_query.where_clause.is_some() || rec_query.limit.is_some();
        }
    }
    if let Some(ref rec_query) = query.union {
        if query_references_table(rec_query, &target) {
            return rec_query.where_clause.is_some() || rec_query.limit.is_some();
        }
    }

    if query_references_table(query, &target) {
        return query.where_clause.is_some() || query.limit.is_some();
    }

    true
}

// ─── Keller-VIR Lowering & Bounded Z3 SMT Verification ─────────────────────────

/// Lowers an AST SQL statement into an optimized Keller-VIR `VirFunction`.
pub fn statement_to_vir_function(stmt: &Statement) -> VirFunction {
    let mut name = "sql_stmt".to_string();
    let mut params = Vec::new();
    let mut blocks = Vec::new();
    let mut effects = EffectSet::default();
    let mut entry_stmts = Vec::new();

    match stmt {
        Statement::Select(sel) => {
            name = "sql_select".to_string();
            lower_sql_select_to_vir(sel, &mut entry_stmts, &mut blocks, &mut effects);
        }
        Statement::CreateView(view) => {
            name = format!("view_{}", sanitize_ident(&view.name));
            lower_sql_select_to_vir(&view.query, &mut entry_stmts, &mut blocks, &mut effects);
        }
        Statement::Update(upd) => {
            name = format!("update_{}", sanitize_ident(&upd.table_name));
            if let Some(ref wh) = upd.where_clause {
                collect_sql_expr_obligations(wh, &mut entry_stmts, &mut effects);
            }
            for (col, expr) in &upd.assignments {
                collect_sql_expr_obligations(expr, &mut entry_stmts, &mut effects);
                entry_stmts.push(VirStatement::Assign(
                    sql_smt_var_name(&normalize_name(col)),
                    sql_expr_to_vir(expr),
                ));
            }
        }
        Statement::Delete(del) => {
            name = format!("delete_{}", sanitize_ident(&del.table_name));
            if let Some(ref wh) = del.where_clause {
                collect_sql_expr_obligations(wh, &mut entry_stmts, &mut effects);
            }
        }
        Statement::Insert(ins) => {
            name = format!("insert_{}", sanitize_ident(&ins.table_name));
            if let Some(ref sel) = ins.select_query {
                lower_sql_select_to_vir(sel, &mut entry_stmts, &mut blocks, &mut effects);
            }
            if let Some(first_row) = ins.values.first() {
                for expr in first_row {
                    collect_sql_expr_obligations(expr, &mut entry_stmts, &mut effects);
                }
            }
        }
        Statement::CreateTable(ct) => {
            name = format!("ddl_{}", sanitize_ident(&ct.name));
            for col in &ct.columns {
                params.push(VirParam {
                    name: sql_smt_var_name(&normalize_name(&col.name)),
                    ty: VirType::Int(64),
                });
                if let Some(ref check) = col.check_expr {
                    collect_sql_expr_obligations(check, &mut entry_stmts, &mut effects);
                }
            }
            for c in &ct.constraints {
                if let TableConstraint::Check(ref check) = c {
                    collect_sql_expr_obligations(check, &mut entry_stmts, &mut effects);
                }
            }
        }
        Statement::AlterTable(alt) => {
            name = format!("alter_{}", sanitize_ident(&alt.table_name));
            for act in &alt.actions {
                if let AlterAction::AddConstraint(TableConstraint::Check(ref check)) = act {
                    collect_sql_expr_obligations(check, &mut entry_stmts, &mut effects);
                }
            }
        }
        Statement::CreateFunction(r) | Statement::CreateProcedure(r) => {
            name = format!("routine_{}", sanitize_ident(&r.name));
            for p in &r.params {
                params.push(VirParam {
                    name: sql_smt_var_name(&normalize_name(p)),
                    ty: VirType::Int(64),
                });
            }
            for inner in &r.body {
                let sub = statement_to_vir_function(inner);
                for b in sub.blocks {
                    blocks.push(b);
                }
            }
        }
        Statement::CreateTrigger(t) => {
            name = format!("trigger_{}", sanitize_ident(&t.name));
            for inner in &t.body {
                let sub = statement_to_vir_function(inner);
                for b in sub.blocks {
                    blocks.push(b);
                }
            }
        }
        Statement::DropTable(_) | Statement::Other { .. } => {}
    }

    if effects.effects.is_empty() {
        effects.add(Effect::Pure);
    }

    blocks.insert(
        0,
        VirBasicBlock {
            label: "entry".to_string(),
            statements: entry_stmts,
            terminator: VirTerminator::Return(None),
        },
    );

    let vir_func = VirFunction {
        name,
        params,
        return_type: VirType::Tuple(Vec::new()),
        effects,
        blocks,
    };
    crate::vir::opt::optimize_function(vir_func)
}

fn lower_sql_select_to_vir(
    select: &SelectStmt,
    entry_stmts: &mut Vec<VirStatement>,
    blocks: &mut Vec<VirBasicBlock>,
    effects: &mut EffectSet,
) {
    if let Some(ref with_clause) = select.with_cte {
        for cte in &with_clause.ctes {
            let mut cte_stmts = Vec::new();
            lower_sql_select_to_vir(&cte.query, &mut cte_stmts, blocks, effects);
            let lbl = format!("cte_{}", sanitize_ident(&cte.name));
            blocks.push(VirBasicBlock {
                label: lbl,
                statements: cte_stmts,
                terminator: VirTerminator::Return(None),
            });
        }
    }
    if let Some(ref wh) = select.where_clause {
        collect_sql_expr_obligations(wh, entry_stmts, effects);
    }
    for item in &select.projections {
        collect_sql_expr_obligations(&item.expr, entry_stmts, effects);
        if let Some(ref alias) = item.alias {
            entry_stmts.push(VirStatement::Assign(
                sql_smt_var_name(&normalize_name(alias)),
                sql_expr_to_vir(&item.expr),
            ));
        }
    }
    for join in &select.joins {
        if let Some(ref on_expr) = join.on_clause {
            collect_sql_expr_obligations(on_expr, entry_stmts, effects);
        }
    }
    for gb in &select.group_by {
        collect_sql_expr_obligations(gb, entry_stmts, effects);
    }
    if let Some(ref having) = select.having {
        collect_sql_expr_obligations(having, entry_stmts, effects);
    }
    if let Some(ref u) = select.union_all {
        let mut sub_stmts = Vec::new();
        lower_sql_select_to_vir(u, &mut sub_stmts, blocks, effects);
        blocks.push(VirBasicBlock {
            label: "union_all".to_string(),
            statements: sub_stmts,
            terminator: VirTerminator::Return(None),
        });
    }
    if let Some(ref u) = select.union {
        let mut sub_stmts = Vec::new();
        lower_sql_select_to_vir(u, &mut sub_stmts, blocks, effects);
        blocks.push(VirBasicBlock {
            label: "union".to_string(),
            statements: sub_stmts,
            terminator: VirTerminator::Return(None),
        });
    }
}

/// Converts a SQL AST expression into Keller-VIR `VirExpr`.
pub fn sql_expr_to_vir(expr: &Expr) -> VirExpr {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Integer(n) => VirExpr::ConstInt(*n as i128, 64),
            Literal::Float(f) => VirExpr::ConstFloat(f.to_string()),
            Literal::Boolean(b) => VirExpr::ConstBool(*b),
            Literal::Null => VirExpr::ConstInt(1, 64),
            Literal::String(s) => VirExpr::Var(format!("str_{}", sanitize_ident(s))),
        },
        Expr::ColumnRef { column, .. } => VirExpr::Var(sql_smt_var_name(&normalize_name(column))),
        Expr::UnaryOp { op, expr: inner, .. } => match op {
            UnaryOpKind::Minus => {
                VirExpr::Unary(VirUnaryOp::Neg, Box::new(sql_expr_to_vir(inner)))
            }
            UnaryOpKind::Not => {
                VirExpr::Unary(VirUnaryOp::Not, Box::new(sql_expr_to_vir(inner)))
            }
            UnaryOpKind::Plus => sql_expr_to_vir(inner),
        },
        Expr::BinaryOp {
            left, op, right, ..
        } => {
            let l = Box::new(sql_expr_to_vir(left));
            let r = Box::new(sql_expr_to_vir(right));
            match op {
                BinaryOpKind::Add => VirExpr::Binary(VirBinaryOp::Add, l, r),
                BinaryOpKind::Sub => VirExpr::Binary(VirBinaryOp::Sub, l, r),
                BinaryOpKind::Mul => VirExpr::Binary(VirBinaryOp::Mul, l, r),
                BinaryOpKind::Div => VirExpr::Binary(VirBinaryOp::Div, l, r),
                BinaryOpKind::Mod => VirExpr::Binary(VirBinaryOp::Rem, l, r),
                BinaryOpKind::BitAnd => VirExpr::Binary(VirBinaryOp::BitAnd, l, r),
                BinaryOpKind::BitOr => VirExpr::Binary(VirBinaryOp::BitOr, l, r),
                BinaryOpKind::Shl => VirExpr::Binary(VirBinaryOp::Shl, l, r),
                BinaryOpKind::Shr => VirExpr::Binary(VirBinaryOp::Shr, l, r),
                BinaryOpKind::Eq => VirExpr::Binary(VirBinaryOp::Eq, l, r),
                BinaryOpKind::NotEq => VirExpr::Binary(VirBinaryOp::Ne, l, r),
                BinaryOpKind::Lt => VirExpr::Binary(VirBinaryOp::Lt, l, r),
                BinaryOpKind::LtEq => VirExpr::Binary(VirBinaryOp::Le, l, r),
                BinaryOpKind::Gt => VirExpr::Binary(VirBinaryOp::Gt, l, r),
                BinaryOpKind::GtEq => VirExpr::Binary(VirBinaryOp::Ge, l, r),
                BinaryOpKind::And => VirExpr::Binary(VirBinaryOp::And, l, r),
                BinaryOpKind::Or => VirExpr::Binary(VirBinaryOp::Or, l, r),
                BinaryOpKind::Concat | BinaryOpKind::Like => VirExpr::Call {
                    target: format!("sql.{op:?}"),
                    args: vec![*l, *r],
                },
            }
        }
        Expr::FunctionCall { name, args, .. } => {
            if name.eq_ignore_ascii_case("nullif") && args.len() >= 2 {
                let a0 = sql_expr_to_vir(&args[0]);
                let a1 = sql_expr_to_vir(&args[1]);
                let eq = VirExpr::Binary(VirBinaryOp::Eq, Box::new(a0.clone()), Box::new(a1));
                VirExpr::Ite(
                    Box::new(eq),
                    Box::new(VirExpr::ConstInt(1, 64)),
                    Box::new(a0),
                )
            } else {
                VirExpr::Call {
                    target: name.to_ascii_lowercase(),
                    args: args.iter().map(sql_expr_to_vir).collect(),
                }
            }
        }
        Expr::Case {
            operand,
            when_clauses,
            else_clause,
            line,
        } => {
            let mut acc = else_clause
                .as_deref()
                .map(sql_expr_to_vir)
                .unwrap_or(VirExpr::ConstInt(1, 64));
            for (cond, res) in when_clauses.iter().rev() {
                let cond_expr = match operand {
                    Some(op) => Expr::BinaryOp {
                        left: op.clone(),
                        op: BinaryOpKind::Eq,
                        right: Box::new(cond.clone()),
                        line: *line,
                    },
                    None => cond.clone(),
                };
                acc = VirExpr::Ite(
                    Box::new(sql_expr_to_vir(&cond_expr)),
                    Box::new(sql_expr_to_vir(res)),
                    Box::new(acc),
                );
            }
            acc
        }
        Expr::Between {
            expr: inner,
            low,
            high,
            is_not,
            ..
        } => {
            let iv = sql_expr_to_vir(inner);
            let ge_low = VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(iv.clone()),
                Box::new(sql_expr_to_vir(low)),
            );
            let le_high = VirExpr::Binary(
                VirBinaryOp::Le,
                Box::new(iv),
                Box::new(sql_expr_to_vir(high)),
            );
            let conj = VirExpr::Binary(VirBinaryOp::And, Box::new(ge_low), Box::new(le_high));
            if *is_not {
                VirExpr::Unary(VirUnaryOp::Not, Box::new(conj))
            } else {
                conj
            }
        }
        _ => VirExpr::ConstInt(0, 64),
    }
}

fn collect_sql_expr_obligations(
    expr: &Expr,
    out: &mut Vec<VirStatement>,
    effects: &mut EffectSet,
) {
    match expr {
        Expr::BinaryOp {
            left, op, right, ..
        } => {
            collect_sql_expr_obligations(left, out, effects);
            collect_sql_expr_obligations(right, out, effects);
            if matches!(*op, BinaryOpKind::Div | BinaryOpKind::Mod) {
                effects.add(Effect::Panic);
                out.push(VirStatement::Assert(
                    VirExpr::Binary(
                        VirBinaryOp::Ne,
                        Box::new(sql_expr_to_vir(right)),
                        Box::new(VirExpr::ConstInt(0, 64)),
                    ),
                    DiagnosticKind::DivisionByZero,
                ));
            }
        }
        Expr::UnaryOp { expr: inner, .. } | Expr::IsNull { expr: inner, .. } => {
            collect_sql_expr_obligations(inner, out, effects);
        }
        Expr::FunctionCall { args, .. } | Expr::List(args) => {
            for a in args {
                collect_sql_expr_obligations(a, out, effects);
            }
        }
        Expr::Case {
            operand,
            when_clauses,
            else_clause,
            ..
        } => {
            if let Some(op) = operand {
                collect_sql_expr_obligations(op, out, effects);
            }
            for (c, r) in when_clauses {
                collect_sql_expr_obligations(c, out, effects);
                collect_sql_expr_obligations(r, out, effects);
            }
            if let Some(el) = else_clause {
                collect_sql_expr_obligations(el, out, effects);
            }
        }
        Expr::Between {
            expr: inner,
            low,
            high,
            ..
        } => {
            collect_sql_expr_obligations(inner, out, effects);
            collect_sql_expr_obligations(low, out, effects);
            collect_sql_expr_obligations(high, out, effects);
        }
        _ => {}
    }
}

fn sql_eval_const_int(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Literal(Literal::Integer(n)) => Some(*n),
        Expr::UnaryOp {
            op: UnaryOpKind::Minus,
            expr: inner,
            ..
        } => sql_eval_const_int(inner).map(|v| -v),
        Expr::UnaryOp {
            op: UnaryOpKind::Plus,
            expr: inner,
            ..
        } => sql_eval_const_int(inner),
        Expr::BinaryOp {
            left, op, right, ..
        } => {
            let l = sql_eval_const_int(left)?;
            let r = sql_eval_const_int(right)?;
            match op {
                BinaryOpKind::Add => l.checked_add(r),
                BinaryOpKind::Sub => l.checked_sub(r),
                BinaryOpKind::Mul => l.checked_mul(r),
                BinaryOpKind::Div => l.checked_div(r),
                BinaryOpKind::Mod => l.checked_rem(r),
                BinaryOpKind::BitAnd => Some(l & r),
                BinaryOpKind::BitOr => Some(l | r),
                BinaryOpKind::Shl => {
                    if (0..64).contains(&r) {
                        Some(l.wrapping_shl(r as u32))
                    } else {
                        None
                    }
                }
                BinaryOpKind::Shr => {
                    if (0..64).contains(&r) {
                        Some(l.wrapping_shr(r as u32))
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn eval_sql_interval(expr: &Expr, ctx: &ExprGuardContext) -> SqlInterval {
    match expr {
        Expr::Literal(Literal::Integer(n)) => SqlInterval::point(*n),
        Expr::ColumnRef { column, .. } => ctx.get_interval(&normalize_name(column)),
        Expr::UnaryOp {
            op: UnaryOpKind::Plus,
            expr: inner,
            ..
        } => eval_sql_interval(inner, ctx),
        Expr::UnaryOp {
            op: UnaryOpKind::Minus,
            expr: inner,
            ..
        } => {
            let iv = eval_sql_interval(inner, ctx);
            if !iv.has_non_trivial_bounds() {
                return SqlInterval::unknown();
            }
            SqlInterval::new(
                (-iv.max).max(SQL_INTERVAL_MIN),
                (-iv.min).min(SQL_INTERVAL_MAX),
            )
        }
        Expr::BinaryOp {
            left, op, right, ..
        } => {
            let l = eval_sql_interval(left, ctx);
            let r = eval_sql_interval(right, ctx);
            match op {
                BinaryOpKind::Add => l.add(&r),
                BinaryOpKind::Sub => l.sub(&r),
                BinaryOpKind::Mul => l.mul(&r),
                _ => SqlInterval::unknown(),
            }
        }
        Expr::FunctionCall { name, args, .. } if !args.is_empty() => {
            if name.eq_ignore_ascii_case("GREATEST") {
                let mins = args
                    .iter()
                    .map(|a| eval_sql_interval(a, ctx).min)
                    .max()
                    .unwrap_or(SQL_INTERVAL_MIN);
                let maxs = args
                    .iter()
                    .map(|a| eval_sql_interval(a, ctx).max)
                    .max()
                    .unwrap_or(SQL_INTERVAL_MAX);
                SqlInterval::new(mins, maxs)
            } else if name.eq_ignore_ascii_case("LEAST") {
                let mins = args
                    .iter()
                    .map(|a| eval_sql_interval(a, ctx).min)
                    .min()
                    .unwrap_or(SQL_INTERVAL_MIN);
                let maxs = args
                    .iter()
                    .map(|a| eval_sql_interval(a, ctx).max)
                    .min()
                    .unwrap_or(SQL_INTERVAL_MAX);
                SqlInterval::new(mins, maxs)
            } else {
                SqlInterval::unknown()
            }
        }
        _ => SqlInterval::unknown(),
    }
}

fn refine_sql_cond(cond: &Expr, ctx: &mut ExprGuardContext, is_true: bool) {
    match cond {
        Expr::UnaryOp {
            op: UnaryOpKind::Not,
            expr: inner,
            ..
        } => refine_sql_cond(inner, ctx, !is_true),
        Expr::Between {
            expr: inner,
            low,
            high,
            is_not,
            line,
        } => {
            let active_between = if *is_not { !is_true } else { is_true };
            if active_between {
                refine_sql_le(low, inner, ctx, true);
                refine_sql_le(inner, high, ctx, true);
                let _ = line;
            }
        }
        Expr::BinaryOp {
            left, op, right, ..
        } => match op {
            BinaryOpKind::And if is_true => {
                refine_sql_cond(left, ctx, true);
                refine_sql_cond(right, ctx, true);
            }
            BinaryOpKind::Or if !is_true => {
                refine_sql_cond(left, ctx, false);
                refine_sql_cond(right, ctx, false);
            }
            BinaryOpKind::Lt => refine_sql_lt(left, right, ctx, is_true),
            BinaryOpKind::LtEq => refine_sql_le(left, right, ctx, is_true),
            BinaryOpKind::Gt => refine_sql_lt(right, left, ctx, is_true),
            BinaryOpKind::GtEq => refine_sql_le(right, left, ctx, is_true),
            BinaryOpKind::Eq => {
                if is_true {
                    refine_sql_eq(left, right, ctx);
                } else {
                    refine_sql_ne(left, right, ctx);
                }
            }
            BinaryOpKind::NotEq => {
                if is_true {
                    refine_sql_ne(left, right, ctx);
                } else {
                    refine_sql_eq(left, right, ctx);
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn refine_sql_lt(lhs: &Expr, rhs: &Expr, ctx: &mut ExprGuardContext, is_true: bool) {
    if !is_true {
        refine_sql_le(rhs, lhs, ctx, true);
        return;
    }
    if let Expr::ColumnRef { column, .. } = lhs {
        let r = eval_sql_interval(rhs, ctx);
        if r.max < SQL_INTERVAL_MAX {
            let name = normalize_name(column);
            let cur = ctx.get_interval(&name);
            let new_max = cur.max.min(r.max.saturating_sub(1));
            ctx.set_interval(&name, SqlInterval::new(cur.min, new_max));
        }
    }
    if let Expr::ColumnRef { column, .. } = rhs {
        let l = eval_sql_interval(lhs, ctx);
        if l.min > SQL_INTERVAL_MIN {
            let name = normalize_name(column);
            let cur = ctx.get_interval(&name);
            let new_min = cur.min.max(l.min.saturating_add(1));
            ctx.set_interval(&name, SqlInterval::new(new_min, cur.max));
        }
    }
}

fn refine_sql_le(lhs: &Expr, rhs: &Expr, ctx: &mut ExprGuardContext, is_true: bool) {
    if !is_true {
        refine_sql_lt(rhs, lhs, ctx, true);
        return;
    }
    if let Expr::ColumnRef { column, .. } = lhs {
        let r = eval_sql_interval(rhs, ctx);
        if r.max < SQL_INTERVAL_MAX {
            let name = normalize_name(column);
            let cur = ctx.get_interval(&name);
            let new_max = cur.max.min(r.max);
            ctx.set_interval(&name, SqlInterval::new(cur.min, new_max));
        }
    }
    if let Expr::ColumnRef { column, .. } = rhs {
        let l = eval_sql_interval(lhs, ctx);
        if l.min > SQL_INTERVAL_MIN {
            let name = normalize_name(column);
            let cur = ctx.get_interval(&name);
            let new_min = cur.min.max(l.min);
            ctx.set_interval(&name, SqlInterval::new(new_min, cur.max));
        }
    }
}

fn refine_sql_eq(lhs: &Expr, rhs: &Expr, ctx: &mut ExprGuardContext) {
    if let Expr::ColumnRef { column, .. } = lhs {
        let r = eval_sql_interval(rhs, ctx);
        if r.has_non_trivial_bounds() {
            let name = normalize_name(column);
            let cur = ctx.get_interval(&name);
            let lo = cur.min.max(r.min);
            let hi = cur.max.min(r.max);
            if lo <= hi {
                ctx.set_interval(&name, SqlInterval::new(lo, hi));
            } else {
                ctx.set_interval(&name, r);
            }
        }
    } else if let Expr::ColumnRef { column, .. } = rhs {
        let l = eval_sql_interval(lhs, ctx);
        if l.has_non_trivial_bounds() {
            let name = normalize_name(column);
            let cur = ctx.get_interval(&name);
            let lo = cur.min.max(l.min);
            let hi = cur.max.min(l.max);
            if lo <= hi {
                ctx.set_interval(&name, SqlInterval::new(lo, hi));
            } else {
                ctx.set_interval(&name, l);
            }
        }
    }
}

fn refine_sql_ne(lhs: &Expr, rhs: &Expr, ctx: &mut ExprGuardContext) {
    if let Expr::ColumnRef { column, .. } = lhs {
        let r = eval_sql_interval(rhs, ctx);
        if r.is_constant() {
            let c = r.min;
            let name = normalize_name(column);
            ctx.add_non_eq(&name, c);
            let cur = ctx.get_interval(&name);
            if cur.min == c && cur.max > c {
                ctx.set_interval(&name, SqlInterval::new(c + 1, cur.max));
            } else if cur.max == c && cur.min < c {
                ctx.set_interval(&name, SqlInterval::new(cur.min, c - 1));
            }
        }
    } else if let Expr::ColumnRef { column, .. } = rhs {
        let l = eval_sql_interval(lhs, ctx);
        if l.is_constant() {
            let c = l.min;
            let name = normalize_name(column);
            ctx.add_non_eq(&name, c);
            let cur = ctx.get_interval(&name);
            if cur.min == c && cur.max > c {
                ctx.set_interval(&name, SqlInterval::new(c + 1, cur.max));
            } else if cur.max == c && cur.min < c {
                ctx.set_interval(&name, SqlInterval::new(cur.min, c - 1));
            }
        }
    }
}

fn sql_cond_has_interval_bound(expr: &Expr) -> bool {
    match expr {
        Expr::Between { .. } => true,
        Expr::UnaryOp {
            op: UnaryOpKind::Not,
            expr: inner,
            ..
        } => sql_cond_has_interval_bound(inner),
        Expr::BinaryOp {
            left, op, right, ..
        } => match op {
            BinaryOpKind::Eq
            | BinaryOpKind::NotEq
            | BinaryOpKind::Lt
            | BinaryOpKind::LtEq
            | BinaryOpKind::Gt
            | BinaryOpKind::GtEq => {
                (matches!(&**left, Expr::ColumnRef { .. }) && sql_eval_const_int(right).is_some())
                    || (matches!(&**right, Expr::ColumnRef { .. })
                        && sql_eval_const_int(left).is_some())
            }
            BinaryOpKind::And | BinaryOpKind::Or => {
                sql_cond_has_interval_bound(left) || sql_cond_has_interval_bound(right)
            }
            _ => false,
        },
        _ => false,
    }
}

fn sql_expr_to_smt_vir_rec(expr: &Expr, vars: &mut Vec<String>) -> Option<VirExpr> {
    match expr {
        Expr::Literal(Literal::Integer(n)) => Some(VirExpr::ConstInt(*n as i128, 64)),
        Expr::Literal(Literal::Boolean(b)) => Some(VirExpr::ConstBool(*b)),
        Expr::ColumnRef { column, .. } => {
            let norm = normalize_name(column);
            if !vars.contains(&norm) {
                vars.push(norm.clone());
            }
            Some(VirExpr::Var(sql_smt_var_name(&norm)))
        }
        Expr::UnaryOp { op, expr: inner, .. } => match op {
            UnaryOpKind::Plus => sql_expr_to_smt_vir_rec(inner, vars),
            UnaryOpKind::Minus => {
                let inner_v = sql_expr_to_smt_vir_rec(inner, vars)?;
                Some(VirExpr::Unary(VirUnaryOp::Neg, Box::new(inner_v)))
            }
            UnaryOpKind::Not => {
                let inner_v = sql_expr_to_smt_vir_rec(inner, vars)?;
                Some(VirExpr::Unary(VirUnaryOp::Not, Box::new(inner_v)))
            }
        },
        Expr::BinaryOp {
            left, op, right, ..
        } => {
            let vop = match op {
                BinaryOpKind::Add => VirBinaryOp::Add,
                BinaryOpKind::Sub => VirBinaryOp::Sub,
                BinaryOpKind::Mul => {
                    if sql_eval_const_int(left).is_none() && sql_eval_const_int(right).is_none() {
                        return None;
                    }
                    VirBinaryOp::Mul
                }
                BinaryOpKind::BitAnd => VirBinaryOp::BitAnd,
                BinaryOpKind::BitOr => VirBinaryOp::BitOr,
                BinaryOpKind::Shl => VirBinaryOp::Shl,
                BinaryOpKind::Shr => VirBinaryOp::Shr,
                BinaryOpKind::Eq => VirBinaryOp::Eq,
                BinaryOpKind::NotEq => VirBinaryOp::Ne,
                BinaryOpKind::Lt => VirBinaryOp::Lt,
                BinaryOpKind::LtEq => VirBinaryOp::Le,
                BinaryOpKind::Gt => VirBinaryOp::Gt,
                BinaryOpKind::GtEq => VirBinaryOp::Ge,
                BinaryOpKind::And => VirBinaryOp::And,
                BinaryOpKind::Or => VirBinaryOp::Or,
                _ => return None,
            };
            let l = sql_expr_to_smt_vir_rec(left, vars)?;
            let r = sql_expr_to_smt_vir_rec(right, vars)?;
            Some(VirExpr::Binary(vop, Box::new(l), Box::new(r)))
        }
        Expr::Between {
            expr: inner,
            low,
            high,
            is_not,
            ..
        } => {
            let iv = sql_expr_to_smt_vir_rec(inner, vars)?;
            let lv = sql_expr_to_smt_vir_rec(low, vars)?;
            let hv = sql_expr_to_smt_vir_rec(high, vars)?;
            let conj = VirExpr::Binary(
                VirBinaryOp::And,
                Box::new(VirExpr::Binary(
                    VirBinaryOp::Ge,
                    Box::new(iv.clone()),
                    Box::new(lv),
                )),
                Box::new(VirExpr::Binary(VirBinaryOp::Le, Box::new(iv), Box::new(hv))),
            );
            if *is_not {
                Some(VirExpr::Unary(VirUnaryOp::Not, Box::new(conj)))
            } else {
                Some(conj)
            }
        }
        Expr::FunctionCall { name, args, .. }
            if name.eq_ignore_ascii_case("nullif") && args.len() >= 2 =>
        {
            let a0 = sql_expr_to_smt_vir_rec(&args[0], vars)?;
            let a1 = sql_expr_to_smt_vir_rec(&args[1], vars)?;
            let eq = VirExpr::Binary(VirBinaryOp::Eq, Box::new(a0.clone()), Box::new(a1));
            Some(VirExpr::Ite(
                Box::new(eq),
                Box::new(VirExpr::ConstInt(1, 64)),
                Box::new(a0),
            ))
        }
        _ => None,
    }
}

fn sql_vir_uses_bitwise(expr: &VirExpr) -> bool {
    match expr {
        VirExpr::Unary(_, inner) => sql_vir_uses_bitwise(inner),
        VirExpr::Binary(op, l, r) => {
            matches!(
                op,
                VirBinaryOp::BitAnd
                    | VirBinaryOp::BitOr
                    | VirBinaryOp::BitXor
                    | VirBinaryOp::Shl
                    | VirBinaryOp::Shr
            ) || sql_vir_uses_bitwise(l)
                || sql_vir_uses_bitwise(r)
        }
        VirExpr::Ite(c, t, e) => {
            sql_vir_uses_bitwise(c) || sql_vir_uses_bitwise(t) || sql_vir_uses_bitwise(e)
        }
        VirExpr::Load { address, .. } => sql_vir_uses_bitwise(address),
        VirExpr::Call { args, .. } => args.iter().any(sql_vir_uses_bitwise),
        _ => false,
    }
}

fn sql_case_branch_to_smt_vir(expr: &Expr, vars: &mut Vec<String>) -> Option<VirExpr> {
    if expr.is_literal_null() {
        // Division by NULL evaluates to NULL in SQL (never division by zero)
        return Some(VirExpr::ConstInt(1, 64));
    }
    sql_expr_to_smt_vir_rec(expr, vars)
}

fn build_sql_div_smt_query(
    divisor: &Expr,
    ctx: &ExprGuardContext,
) -> Option<(VirExpr, Vec<VirExpr>, Vec<String>, bool)> {
    let mut vars = Vec::new();
    let mut extra_assumptions = Vec::new();
    let mut case_has_bound = false;

    let div_vir = match divisor {
        Expr::FunctionCall { name, args, .. }
            if name.eq_ignore_ascii_case("nullif") && args.len() >= 2 =>
        {
            let x = sql_expr_to_smt_vir_rec(&args[0], &mut vars)?;
            let y = sql_expr_to_smt_vir_rec(&args[1], &mut vars)?;
            extra_assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ne,
                Box::new(x.clone()),
                Box::new(y),
            ));
            x
        }
        Expr::Case {
            operand,
            when_clauses,
            else_clause,
            line,
        } => {
            let mut acc = match else_clause.as_deref() {
                Some(el) => sql_case_branch_to_smt_vir(el, &mut vars)?,
                None => VirExpr::ConstInt(1, 64),
            };
            for (cond, res) in when_clauses.iter().rev() {
                let effective_cond = match operand {
                    Some(op) => Expr::BinaryOp {
                        left: op.clone(),
                        op: BinaryOpKind::Eq,
                        right: Box::new(cond.clone()),
                        line: *line,
                    },
                    None => cond.clone(),
                };
                if sql_cond_has_interval_bound(&effective_cond) {
                    case_has_bound = true;
                }
                let c_vir = sql_expr_to_smt_vir_rec(&effective_cond, &mut vars)?;
                let r_vir = sql_case_branch_to_smt_vir(res, &mut vars)?;
                acc = VirExpr::Ite(Box::new(c_vir), Box::new(r_vir), Box::new(acc));
            }
            acc
        }
        _ => sql_expr_to_smt_vir_rec(divisor, &mut vars)?,
    };

    let has_ctx_bound = vars.iter().any(|v| {
        ctx.get_interval(v).has_non_trivial_bounds()
            || ctx.guarded_vars.contains(v)
            || ctx.non_eq_consts.contains_key(v)
    });
    let has_bound = has_ctx_bound || case_has_bound || sql_vir_uses_bitwise(&div_vir);
    Some((div_vir, extra_assumptions, vars, has_bound))
}

fn collect_vir_vars_rec(expr: &VirExpr, out: &mut Vec<String>) {
    match expr {
        VirExpr::Var(name) => {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        VirExpr::Unary(_, inner) => collect_vir_vars_rec(inner, out),
        VirExpr::Binary(_, l, r) => {
            collect_vir_vars_rec(l, out);
            collect_vir_vars_rec(r, out);
        }
        VirExpr::Ite(c, t, e) => {
            collect_vir_vars_rec(c, out);
            collect_vir_vars_rec(t, out);
            collect_vir_vars_rec(e, out);
        }
        VirExpr::Load { address, .. } => collect_vir_vars_rec(address, out),
        VirExpr::Call { args, .. } => {
            for a in args {
                collect_vir_vars_rec(a, out);
            }
        }
        _ => {}
    }
}

fn verify_div_with_vir_smt(
    ctx: &ExprGuardContext,
    div_vir: &VirExpr,
    extra_assumptions: &[VirExpr],
    var_names: &[String],
) -> Option<SolverVerdict> {
    if var_names.is_empty() {
        return None;
    }

    let mut assumptions = Vec::new();
    for name in var_names {
        let smt_name = sql_smt_var_name(name);
        let var_expr = VirExpr::Var(smt_name);
        let iv = ctx.get_interval(name);
        if iv.min > SQL_INTERVAL_MIN {
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ge,
                Box::new(var_expr.clone()),
                Box::new(VirExpr::ConstInt(iv.min as i128, 64)),
            ));
        }
        if iv.max < SQL_INTERVAL_MAX {
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Le,
                Box::new(var_expr.clone()),
                Box::new(VirExpr::ConstInt(iv.max as i128, 64)),
            ));
        }
        if ctx.guarded_vars.contains(name) {
            assumptions.push(VirExpr::Binary(
                VirBinaryOp::Ne,
                Box::new(var_expr.clone()),
                Box::new(VirExpr::ConstInt(0, 64)),
            ));
        }
        if let Some(neqs) = ctx.non_eq_consts.get(name) {
            for &c in neqs {
                assumptions.push(VirExpr::Binary(
                    VirBinaryOp::Ne,
                    Box::new(var_expr.clone()),
                    Box::new(VirExpr::ConstInt(c as i128, 64)),
                ));
            }
        }
    }
    assumptions.extend(extra_assumptions.iter().cloned());

    let violation = VirExpr::Binary(
        VirBinaryOp::Eq,
        Box::new(div_vir.clone()),
        Box::new(VirExpr::ConstInt(0, 64)),
    );

    let mut clean_vars = Vec::new();
    for a in &assumptions {
        collect_vir_vars_rec(a, &mut clean_vars);
    }
    collect_vir_vars_rec(&violation, &mut clean_vars);

    if clean_vars.is_empty() {
        return None;
    }

    Some(crate::vir::obligations::discharge_vir_obligation(
        &assumptions,
        &violation,
        &clean_vars,
        1500,
    ))
}

fn sql_smt_var_name(name: &str) -> String {
    let clean = sanitize_ident(name);
    match clean.as_str() {
        "div" | "mod" | "and" | "or" | "not" | "select" | "store" | "abs" | "ite"
        | "true" | "false" | "as" | "let" | "distinct" | "xor" | "assert" | "Int"
        | "Bool" | "Real" => format!("v_{clean}"),
        _ => clean,
    }
}

fn format_z3_model_value(raw: &str) -> String {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("#x") {
        if let Ok(v) = u64::from_str_radix(hex, 16) {
            return (v as i64).to_string();
        }
    }
    if let Some(bin) = s.strip_prefix("#b") {
        if let Ok(v) = u64::from_str_radix(bin, 2) {
            if bin.len() == 64 {
                return (v as i64).to_string();
            }
            return v.to_string();
        }
    }
    if let Some(inner) = s.strip_prefix("(-").and_then(|r| r.strip_suffix(')')) {
        let num = inner.trim();
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
            return format!("-{num}");
        }
    }
    s.to_string()
}

fn format_z3_witness(vars: &[String], model: &HashMap<String, String>) -> String {
    let mut parts = Vec::new();
    for v in vars {
        let smt_name = sql_smt_var_name(v);
        if let Some(val) = model.get(&smt_name).or_else(|| model.get(v)) {
            parts.push(format!("{v}={}", format_z3_model_value(val)));
        }
    }
    if parts.is_empty() && !model.is_empty() {
        let mut keys: Vec<&String> = model.keys().collect();
        keys.sort();
        for k in keys {
            if let Some(val) = model.get(k) {
                parts.push(format!("{k}={}", format_z3_model_value(val)));
            }
        }
    }
    if parts.is_empty() {
        "counterexample found".to_string()
    } else {
        parts.join(", ")
    }
}
