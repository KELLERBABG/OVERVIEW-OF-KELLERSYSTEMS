#![allow(dead_code, unused_variables, unused_imports)]

//! SQL frontend engine for Keller-VIR formal verification.
//!
//! Provides static formal verification and obligation tracking for 5 SQL defect classes:
//! 1. `sql-division-by-zero`: Division `/` in select/expressions where divisor column or value can evaluate to 0 without `NULLIF(col, 0)` or `CASE WHEN col <> 0` guard.
//! 2. `sql-not-null-violation`: `INSERT` statements supplying `NULL` (or omitting columns) for columns declared `NOT NULL` without `DEFAULT`.
//! 3. `sql-recursive-cte-unbounded`: Recursive Common Table Expressions (`WITH RECURSIVE`) without termination condition or depth limit in the recursive leg.
//! 4. `sql-null-comparison`: Using `= NULL` or `<> NULL` instead of `IS NULL` / `IS NOT NULL`.
//! 5. `sql-unguarded-update-delete`: `UPDATE` or `DELETE` statements without a `WHERE` clause.

pub mod ast;
pub mod parser;
pub mod token;
pub mod verifier;

use crate::langaudit::LangAudit;
use std::fs;
use std::path::Path;

/// Audit a path (.sql file or directory containing .sql files) in audit-only mode.
pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    let mut audit = LangAudit::new("sql", path);
    let files = crate::langaudit::collect_files(path, &["sql"]);
    audit.files_scanned = files.len();

    // Pass 1: Global Schema Discovery
    // Collect all table declarations and alterations to build schema context
    let mut schema = verifier::SchemaContext::new();
    let mut file_sources: Vec<(String, String)> = Vec::new();

    for file in &files {
        let file_str = file.display().to_string();
        let bytes = match fs::read(file) {
            Ok(b) => b,
            Err(e) => {
                audit.files_unparsed += 1;
                audit.notes.push(format!("{}: io error: {e}", file_str));
                continue;
            }
        };

        let src = String::from_utf8_lossy(&bytes).to_string();

        // Populate table schemas
        let mut p = parser::Parser::from_src(&src);
        while let Some(stmt) = p.next_statement() {
            match stmt {
                ast::Statement::CreateTable(create) => {
                    schema.add_table(&file_str, create);
                }
                ast::Statement::AlterTable(ref alter) => {
                    schema.alter_table(&file_str, alter);
                }
                _ => {}
            }
        }

        file_sources.push((file_str, src));
    }

    // Pass 2: Formal Verification Pass
    for (file_str, src) in file_sources {
        let mut verifier = verifier::Verifier::new(&file_str, &schema);
        let mut p = parser::Parser::from_src(&src);

        while let Some(stmt) = p.next_statement() {
            verifier.verify_statement(&stmt);
        }

        audit.functions_lowered += verifier.functions_lowered;
        audit.obligations_total += verifier.obligations_total;
        audit.obligations_proved_safe += verifier.obligations_proved_safe;
        audit.findings.extend(verifier.findings);
    }

    Ok(audit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verify_sql(src: &str, schema: &verifier::SchemaContext) -> verifier::Verifier<'static> {
        let leaked_schema: &'static verifier::SchemaContext = Box::leak(Box::new(schema.clone()));
        let mut verifier = verifier::Verifier::new("test.sql", leaked_schema);
        let mut p = parser::Parser::from_src(src);
        while let Some(stmt) = p.next_statement() {
            verifier.verify_statement(&stmt);
        }
        verifier
    }

    // ─── 1. sql-division-by-zero ─────────────────────────────────────────────

    #[test]
    fn test_division_by_zero_literal_zero_vulnerable() {
        let src = "SELECT a / 0 FROM items;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-division-by-zero").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_division_by_zero_column_vulnerable() {
        let src = "SELECT a / b FROM items;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-division-by-zero").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].verdict, "possible-defect");
    }

    #[test]
    fn test_division_by_zero_nullif_safe() {
        let src = "SELECT a / NULLIF(b, 0) FROM items;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-division-by-zero").collect();
        assert!(f.is_empty(), "expected NULLIF(b, 0) to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_division_by_zero_case_safe() {
        let src = "SELECT CASE WHEN b <> 0 THEN a / b ELSE NULL END FROM items;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-division-by-zero").collect();
        assert!(f.is_empty(), "expected CASE WHEN b <> 0 to guard division");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_division_by_zero_where_safe() {
        let src = "SELECT a / b FROM items WHERE b <> 0;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-division-by-zero").collect();
        assert!(f.is_empty(), "expected WHERE b <> 0 to guard division");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_division_by_zero_constant_safe() {
        let src = "SELECT a / 100 FROM items;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-division-by-zero").collect();
        assert!(f.is_empty(), "expected non-zero constant divisor to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    // ─── 2. sql-not-null-violation ───────────────────────────────────────────

    #[test]
    fn test_not_null_explicit_null_vulnerable() {
        let schema_src = "CREATE TABLE users (id INT NOT NULL, name VARCHAR(50) NOT NULL, bio TEXT);";
        let mut schema = verifier::SchemaContext::new();
        let mut p = parser::Parser::from_src(schema_src);
        if let Some(ast::Statement::CreateTable(c)) = p.next_statement() {
            schema.add_table("test.sql", c);
        }

        let insert_src = "INSERT INTO users (id, name, bio) VALUES (1, NULL, 'Developer');";
        let v = verify_sql(insert_src, &schema);
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-not-null-violation").collect();
        assert!(!f.is_empty(), "expected NOT NULL violation on explicit NULL");
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_not_null_omitted_column_vulnerable() {
        let schema_src = "CREATE TABLE users (id INT NOT NULL, name VARCHAR(50) NOT NULL, bio TEXT);";
        let mut schema = verifier::SchemaContext::new();
        let mut p = parser::Parser::from_src(schema_src);
        if let Some(ast::Statement::CreateTable(c)) = p.next_statement() {
            schema.add_table("test.sql", c);
        }

        let insert_src = "INSERT INTO users (id, bio) VALUES (1, 'Developer');";
        let v = verify_sql(insert_src, &schema);
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-not-null-violation").collect();
        assert!(!f.is_empty(), "expected NOT NULL violation on omitted non-nullable column");
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_not_null_positional_null_vulnerable() {
        let schema_src = "CREATE TABLE users (id INT NOT NULL, name VARCHAR(50) NOT NULL, bio TEXT);";
        let mut schema = verifier::SchemaContext::new();
        let mut p = parser::Parser::from_src(schema_src);
        if let Some(ast::Statement::CreateTable(c)) = p.next_statement() {
            schema.add_table("test.sql", c);
        }

        let insert_src = "INSERT INTO users VALUES (1, NULL, 'Developer');";
        let v = verify_sql(insert_src, &schema);
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-not-null-violation").collect();
        assert!(!f.is_empty(), "expected NOT NULL violation on positional NULL");
    }

    #[test]
    fn test_not_null_valid_insert_safe() {
        let schema_src = "CREATE TABLE users (id INT NOT NULL, name VARCHAR(50) NOT NULL, bio TEXT);";
        let mut schema = verifier::SchemaContext::new();
        let mut p = parser::Parser::from_src(schema_src);
        if let Some(ast::Statement::CreateTable(c)) = p.next_statement() {
            schema.add_table("test.sql", c);
        }

        let insert_src = "INSERT INTO users (id, name, bio) VALUES (1, 'Alice', 'Engineer');";
        let v = verify_sql(insert_src, &schema);
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-not-null-violation").collect();
        assert!(f.is_empty(), "expected valid insert to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_not_null_default_column_omitted_safe() {
        let schema_src = "CREATE TABLE items (id INT NOT NULL, status VARCHAR(20) NOT NULL DEFAULT 'active');";
        let mut schema = verifier::SchemaContext::new();
        let mut p = parser::Parser::from_src(schema_src);
        if let Some(ast::Statement::CreateTable(c)) = p.next_statement() {
            schema.add_table("test.sql", c);
        }

        let insert_src = "INSERT INTO items (id) VALUES (1);";
        let v = verify_sql(insert_src, &schema);
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-not-null-violation").collect();
        assert!(f.is_empty(), "expected omitting NOT NULL column with DEFAULT to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    // ─── 3. sql-recursive-cte-unbounded ──────────────────────────────────────

    #[test]
    fn test_recursive_cte_unbounded_vulnerable() {
        let src = r#"
        WITH RECURSIVE cnt(x) AS (
            SELECT 1
            UNION ALL
            SELECT x + 1 FROM cnt
        )
        SELECT * FROM cnt;
        "#;
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-recursive-cte-unbounded").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_recursive_cte_bounded_where_safe() {
        let src = r#"
        WITH RECURSIVE cnt(x) AS (
            SELECT 1
            UNION ALL
            SELECT x + 1 FROM cnt WHERE x < 100
        )
        SELECT * FROM cnt;
        "#;
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-recursive-cte-unbounded").collect();
        assert!(f.is_empty(), "expected recursive CTE bounded by WHERE to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_recursive_cte_bounded_limit_safe() {
        let src = r#"
        WITH RECURSIVE cnt(x) AS (
            SELECT 1
            UNION ALL
            SELECT x + 1 FROM cnt
        )
        SELECT * FROM cnt LIMIT 50;
        "#;
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-recursive-cte-unbounded").collect();
        assert!(f.is_empty(), "expected recursive CTE bounded by query LIMIT to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    // ─── 4. sql-null-comparison ──────────────────────────────────────────────

    #[test]
    fn test_null_comparison_eq_vulnerable() {
        let src = "SELECT * FROM users WHERE status = NULL;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-null-comparison").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_null_comparison_neq_vulnerable() {
        let src = "SELECT * FROM users WHERE status <> NULL;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-null-comparison").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_null_comparison_safe_is_null() {
        let src = "SELECT * FROM users WHERE status IS NULL;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-null-comparison").collect();
        assert!(f.is_empty(), "expected IS NULL to be safe");
    }

    #[test]
    fn test_null_comparison_safe_is_not_null() {
        let src = "SELECT * FROM users WHERE status IS NOT NULL;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-null-comparison").collect();
        assert!(f.is_empty(), "expected IS NOT NULL to be safe");
    }

    // ─── 5. sql-unguarded-update-delete ──────────────────────────────────────

    #[test]
    fn test_unguarded_update_vulnerable() {
        let src = "UPDATE store SET manager_staff_id = 1;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-unguarded-update-delete").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_guarded_update_safe() {
        let src = "UPDATE store SET manager_staff_id = 1 WHERE store_id = 10;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-unguarded-update-delete").collect();
        assert!(f.is_empty(), "expected UPDATE with WHERE to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_postgres_sakila_schema() {
        let path = Path::new("benchmarks/repos/sql/sakila/postgres-sakila-db/postgres-sakila-schema.sql");
        if !path.exists() { return; }
        let src = fs::read_to_string(path).unwrap();
        let mut p = parser::Parser::from_src(&src);
        let mut count = 0;
        let mut has_payment = false;
        while let Some(stmt) = p.next_statement() {
            if let ast::Statement::CreateTable(c) = stmt {
                count += 1;
                if c.name.eq_ignore_ascii_case("payment") {
                    has_payment = true;
                }
            }
        }
        assert!(count >= 15);
        assert!(has_payment, "expected payment table to be found");
    }

    #[test]
    fn test_unguarded_delete_vulnerable() {
        let src = "DELETE FROM payment;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-unguarded-update-delete").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].verdict, "proved-defect");
    }

    #[test]
    fn test_guarded_delete_safe() {
        let src = "DELETE FROM payment WHERE payment_id = 42;";
        let v = verify_sql(src, &verifier::SchemaContext::new());
        let f: Vec<_> = v.findings.iter().filter(|x| x.class == "sql-unguarded-update-delete").collect();
        assert!(f.is_empty(), "expected DELETE with WHERE to be safe");
        assert!(v.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_vir_smt_discharge_in_sql() {
        // 1. Verify Keller-VIR lowering + optimize_function for SQL statements
        let mut p = parser::Parser::from_src("SELECT a / b FROM items WHERE b > 0;");
        let stmt = p.next_statement().expect("expected SELECT statement");
        let vir_fn = verifier::statement_to_vir_function(&stmt);
        assert_eq!(vir_fn.name, "sql_select");
        assert!(!vir_fn.blocks.is_empty());
        assert!(vir_fn.blocks[0].statements.iter().any(|s| matches!(
            s,
            crate::vir::ast::VirStatement::Assert(_, crate::vir::ast::DiagnosticKind::DivisionByZero)
        )));

        // 2. WHERE predicate bounds
        let v_where_safe = verify_sql(
            "SELECT a / b FROM items WHERE b BETWEEN 1 AND 10;",
            &verifier::SchemaContext::new(),
        );
        let f_where_safe: Vec<_> = v_where_safe
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert!(f_where_safe.is_empty(), "WHERE BETWEEN 1 AND 10 should prove safe: {:?}", f_where_safe);
        assert!(v_where_safe.obligations_proved_safe >= 1);

        let v_where_unsafe = verify_sql(
            "SELECT a / b FROM items WHERE b >= 0 AND b <= 10;",
            &verifier::SchemaContext::new(),
        );
        let f_where_unsafe: Vec<_> = v_where_unsafe
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert_eq!(f_where_unsafe.len(), 1);
        assert_eq!(f_where_unsafe[0].verdict, "proved-defect");
        assert!(
            f_where_unsafe[0].message.contains("Z3 witness") && f_where_unsafe[0].message.contains("b=0"),
            "expected Z3 witness b=0, got: {}",
            f_where_unsafe[0].message
        );

        // 3. CASE WHEN bounds (both divisor CASE and enclosing CASE)
        let v_case_safe = verify_sql(
            "SELECT a / CASE WHEN b > 0 THEN b ELSE 1 END FROM items;",
            &verifier::SchemaContext::new(),
        );
        let f_case_safe: Vec<_> = v_case_safe
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert!(f_case_safe.is_empty(), "CASE WHEN b > 0 divisor should be proved safe: {:?}", f_case_safe);
        assert!(v_case_safe.obligations_proved_safe >= 1);

        let v_case_unsafe = verify_sql(
            "SELECT a / CASE WHEN b >= 0 THEN b ELSE 1 END FROM items;",
            &verifier::SchemaContext::new(),
        );
        let f_case_unsafe: Vec<_> = v_case_unsafe
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert_eq!(f_case_unsafe.len(), 1);
        assert_eq!(f_case_unsafe[0].verdict, "proved-defect");
        assert!(f_case_unsafe[0].message.contains("b=0"));

        let v_case_else_safe = verify_sql(
            "SELECT CASE WHEN b <= 0 THEN 1 ELSE a / b END FROM items;",
            &verifier::SchemaContext::new(),
        );
        assert!(
            v_case_else_safe
                .findings
                .iter()
                .all(|x| x.class != "sql-division-by-zero"),
            "CASE WHEN b <= 0 ELSE branch should refine b >= 1"
        );

        // 4. NULLIF with bounded columns
        let v_nullif_safe = verify_sql(
            "SELECT a / NULLIF(b, 0) FROM items WHERE b >= 0 AND b <= 10;",
            &verifier::SchemaContext::new(),
        );
        assert!(
            v_nullif_safe
                .findings
                .iter()
                .all(|x| x.class != "sql-division-by-zero")
        );
        assert!(v_nullif_safe.obligations_proved_safe >= 1);

        let v_nullif_unsafe = verify_sql(
            "SELECT a / NULLIF(b, 1) FROM items WHERE b >= 0 AND b <= 10;",
            &verifier::SchemaContext::new(),
        );
        let f_nullif_unsafe: Vec<_> = v_nullif_unsafe
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert_eq!(f_nullif_unsafe.len(), 1);
        assert_eq!(f_nullif_unsafe[0].verdict, "proved-defect");
        assert!(f_nullif_unsafe[0].message.contains("b=0"));

        // 5. CHECK constraint bounds via SchemaContext
        let schema_src = "CREATE TABLE metrics_safe (a INT, b INT CHECK (b > 0));\nCREATE TABLE metrics_unsafe (a INT, b INT, CHECK (b >= 0 AND b <= 5));";
        let mut schema = verifier::SchemaContext::new();
        let mut sp = parser::Parser::from_src(schema_src);
        while let Some(s) = sp.next_statement() {
            if let ast::Statement::CreateTable(ct) = s {
                schema.add_table("test.sql", ct);
            }
        }

        let v_check_safe = verify_sql("SELECT a / b FROM metrics_safe;", &schema);
        assert!(
            v_check_safe
                .findings
                .iter()
                .all(|x| x.class != "sql-division-by-zero")
        );
        assert!(v_check_safe.obligations_proved_safe >= 1);

        let v_check_unsafe = verify_sql("SELECT a / b FROM metrics_unsafe;", &schema);
        let f_check_unsafe: Vec<_> = v_check_unsafe
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert_eq!(f_check_unsafe.len(), 1);
        assert_eq!(f_check_unsafe[0].verdict, "proved-defect");
        assert!(f_check_unsafe[0].message.contains("b=0"));
    }

    #[test]
    fn test_sql_z3_witness_and_bitwise_vir_lowering() {
        let schema = verifier::SchemaContext::new();

        // 1. Bounded arithmetic division proved-defect attaches [Z3 witness: ...]
        let v_arith_defect = verify_sql(
            "SELECT a / (b - 3) FROM items WHERE b >= 1 AND b <= 5;",
            &schema,
        );
        let f_arith: Vec<_> = v_arith_defect
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert_eq!(f_arith.len(), 1);
        assert_eq!(f_arith[0].verdict, "proved-defect");
        assert!(
            f_arith[0].message.contains("[Z3 witness: b=3]"),
            "expected [Z3 witness: b=3], got: {}",
            f_arith[0].message
        );

        // 2. Bitwise & + 1 is strictly positive [1, 8] under 64-bit QF_BV -> proved safe
        let v_bitand_safe = verify_sql("SELECT a / ((b & 7) + 1) FROM items;", &schema);
        assert_eq!(
            v_bitand_safe
                .findings
                .iter()
                .filter(|x| x.class == "sql-division-by-zero")
                .count(),
            0
        );

        // 3. Bitwise | with non-zero mask is never 0 under 64-bit QF_BV -> proved safe
        let v_bitor_safe = verify_sql("SELECT a / (b | 1) FROM items;", &schema);
        assert_eq!(
            v_bitor_safe
                .findings
                .iter()
                .filter(|x| x.class == "sql-division-by-zero")
                .count(),
            0
        );

        // 4. Bitwise & mask can be 0 when b=8 in [1, 8] -> proved-defect with Z3 witness
        let v_bitand_defect = verify_sql(
            "SELECT a / (b & 7) FROM items WHERE b >= 1 AND b <= 8;",
            &schema,
        );
        let f_bitand: Vec<_> = v_bitand_defect
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert_eq!(f_bitand.len(), 1);
        assert_eq!(f_bitand[0].verdict, "proved-defect");
        assert!(
            f_bitand[0].message.contains("[Z3 witness: b="),
            "expected [Z3 witness: b=...], got: {}",
            f_bitand[0].message
        );

        // 5. Bitwise shift right (b >> 1) == 0 when b=1 in [1, 4] -> proved-defect with Z3 witness
        let v_shr_defect = verify_sql(
            "SELECT a / (b >> 1) FROM items WHERE b >= 1 AND b <= 4;",
            &schema,
        );
        let f_shr: Vec<_> = v_shr_defect
            .findings
            .iter()
            .filter(|x| x.class == "sql-division-by-zero")
            .collect();
        assert_eq!(f_shr.len(), 1);
        assert_eq!(f_shr[0].verdict, "proved-defect");
        assert!(
            f_shr[0].message.contains("[Z3 witness: b="),
            "expected [Z3 witness: b=...], got: {}",
            f_shr[0].message
        );

        // 6. Bitwise shift left (1 << 2) is constant non-zero -> proved safe
        let v_shl_safe = verify_sql("SELECT a / (1 << 2) FROM items;", &schema);
        assert_eq!(
            v_shl_safe
                .findings
                .iter()
                .filter(|x| x.class == "sql-division-by-zero")
                .count(),
            0
        );
    }

    #[test]
    fn test_sql_standard_backslash_string_greatest_and_cte_constants() {
        let schema = verifier::SchemaContext::new();

        // Standard SQL '...' treats backslash as literal, not an escape for the closing quote.
        let v_str = verify_sql(
            "INSERT INTO t VALUES ('\\');\nINSERT INTO t VALUES ('/\\Slash/\\Beast/\\');",
            &schema,
        );
        assert!(
            !v_str
                .findings
                .iter()
                .any(|f| f.class == "sql-division-by-zero"),
            "literal backslash in '...' must not unbalance quotes: {:?}",
            v_str.findings
        );

        // GREATEST(x, 1) is bounded >= 1, so division is proved safe.
        let v_greatest = verify_sql("SELECT x / GREATEST(y, 1) FROM t;", &schema);
        assert!(v_greatest.findings.is_empty(), "{:?}", v_greatest.findings);
        assert!(v_greatest.obligations_proved_safe >= 1);

        // Constant CTE projection aliases propagate into sibling CTEs and the outer SELECT.
        let v_cte = verify_sql(
            "WITH constants AS (SELECT 8 AS chunk_size), cols AS (SELECT typlen % chunk_size FROM pg_type JOIN constants ON true) SELECT * FROM cols;",
            &schema,
        );
        assert!(v_cte.findings.is_empty(), "{:?}", v_cte.findings);
        assert!(v_cte.obligations_proved_safe >= 1);
    }

    #[test]
    fn test_sql_greatest_zero_and_cte_zero_stay_flagged() {
        let schema = verifier::SchemaContext::new();

        // GREATEST(y, 0) has lower bound 0, so 0 is still reachable -> must NOT prove safe.
        let v_g0 = verify_sql("SELECT x / GREATEST(y, 0) FROM t;", &schema);
        assert!(
            v_g0.findings.iter().any(|f| f.class == "sql-division-by-zero"),
            "GREATEST(y, 0) can still be 0: {:?}",
            v_g0.findings
        );

        // CTE constant 0 must be proved-defect when used as divisor.
        let v_cte_zero = verify_sql(
            "WITH z AS (SELECT 0 AS d) SELECT x / d FROM t JOIN z ON true;",
            &schema,
        );
        assert!(
            v_cte_zero
                .findings
                .iter()
                .any(|f| f.class == "sql-division-by-zero" && f.verdict == "proved-defect"),
            "constant 0 from CTE must report proved-defect: {:?}",
            v_cte_zero.findings
        );
    }

    #[test]
    fn test_sql_mysql_backslash_escape_and_jinja_tags() {
        let schema = verifier::SchemaContext::new();

        // MySQL DDL with backslash-escaped quotes inside a string literal containing %Y-%m-%d.
        let v_mysql = verify_sql(
            "CREATE TABLE t (id INT) ENGINE = InnoDB;\nINSERT INTO t VALUES ('SELECT DATE_FORMAT(created_at, \\'%Y-%m-%d\\') FROM logs');",
            &schema,
        );
        assert!(
            !v_mysql
                .findings
                .iter()
                .any(|f| f.class == "sql-division-by-zero"),
            "MySQL escaped quotes must not turn %Y/%m into modulo: {:?}",
            v_mysql.findings
        );

        // dbt/Jinja template tags {% ... %} and {# ... #} must not be lexed as SQL modulo.
        let v_jinja = verify_sql(
            "SELECT * {% if var(\"x\", \"none\") != \"none\" %} {# comment % #} {% endif %} FROM events;",
            &schema,
        );
        assert!(
            !v_jinja
                .findings
                .iter()
                .any(|f| f.class == "sql-division-by-zero"),
            "Jinja template tags must not trigger sql-division-by-zero: {:?}",
            v_jinja.findings
        );
    }
}
