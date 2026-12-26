//! C Language Engine for Keller-Verify.
//!
//! Provides C frontend parsing, lowering to C-RMM (Reduced Memory Model),
//! and verification of spatial & temporal memory safety invariants:
//! - `c-buffer-overflow`
//! - `c-use-after-free`
//! - `c-double-free`
//! - `c-null-deref`
//! - `c-div-by-zero`
//! - `c-signed-overflow`

pub mod ast;
pub mod lexer;
pub mod parser;
pub mod crmm;
pub mod analyzer;

#[allow(unused_imports)]
pub use ast::*;
pub use lexer::Lexer;
pub use parser::Parser;
pub use crmm::CrmmLowering;
pub use analyzer::Analyzer;

use crate::langaudit::{collect_files, LangAudit};
use std::fs;
use std::path::Path;

/// Object-like `#define NAME <integer literal>` macros of one translation unit. Function-like
/// macros, expressions and string values are ignored: only a plain number is a safe constant.
fn c_int_macros(source: &str) -> std::collections::HashMap<String, i64> {
    let mut out = std::collections::HashMap::new();
    for raw in source.lines() {
        let line = raw.trim();
        let Some(rest) = line.strip_prefix('#') else { continue };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix("define") else { continue };
        let rest = rest.trim_start();
        let mut parts = rest.splitn(2, |c: char| c.is_whitespace());
        let Some(name) = parts.next() else { continue };
        if name.is_empty() || name.contains('(') {
            continue;
        }
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let Some(value) = parts.next() else { continue };
        let value = value.split("//").next().unwrap_or("").trim();
        let value = value.trim_end_matches(|c: char| matches!(c, 'U' | 'u' | 'L' | 'l'));
        let parsed = if let Some(hex) = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
            i64::from_str_radix(hex, 16).ok()
        } else {
            value.parse::<i64>().ok()
        };
        if let Some(v) = parsed {
            out.insert(name.to_string(), v);
        }
    }
    out
}

/// Entry point for the C frontend audit.
///
/// Audit-only by construction: reads source files and never modifies them.
pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    if !path.exists() {
        return Err(format!("path does not exist: {}", path.display()));
    }

    let files = if path.is_file() {
        vec![path.to_path_buf()]
    } else {
        collect_files(path, &["c"])
    };

    let mut audit = LangAudit::new("c", path);
    audit.notes.push(
        "C-RMM reduced memory model with abstract interpretation & spatial/temporal invariant checking".into()
    );

    for file in &files {
        audit.files_scanned += 1;
        let source = match fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                audit.files_unparsed += 1;
                audit.notes.push(format!("could not read {}: {}", file.display(), e));
                continue;
            }
        };

        let mut lexer = Lexer::new(&source);
        let tokens = lexer.tokenize();

        let mut parser = Parser::new(tokens);
        let tu = parser.parse_translation_unit();

        if tu.functions.is_empty() {
            // Check if source contains function-like declarations that failed to parse
            if source.contains('(') && source.contains('{') {
                audit.files_unparsed += 1;
                audit.notes.push(format!("no functions parsed in {}", file.display()));
            }
            continue;
        }

        let file_str = file.display().to_string();
        let int_macros = c_int_macros(&source);

        // Lower all functions in the translation unit to VIR and compute interprocedural summaries
        let mut vir_funcs = Vec::with_capacity(tu.functions.len());
        for func in &tu.functions {
            let mut crmm_lowering = CrmmLowering::new();
            crmm_lowering.lower_function(func);
            vir_funcs.push(crmm_lowering.to_vir_function(func));
        }
        let mut summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
        analyzer::enrich_c_heap_summaries(&tu, &mut summaries);

        for func in &tu.functions {
            audit.functions_lowered += 1;

            // Analyze invariants using C-RMM + interprocedural VIR summaries
            let mut analyzer = Analyzer::with_summaries(&file_str, summaries.clone());
            analyzer.int_macros = int_macros.clone();
            analyzer.analyze_function(func);

            audit.obligations_total += analyzer.obligations_total;
            audit.obligations_proved_safe += analyzer.obligations_proved_safe;
            audit.findings.extend(analyzer.findings);
        }
    }

    Ok(audit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_audit_safe_cases() {
        let path = PathBuf::from("tests/c_cases/safe_cases.c");
        let audit = audit_path(&path).expect("audit should succeed");
        assert_eq!(audit.files_scanned, 1);
        assert_eq!(audit.files_unparsed, 0);
        assert!(audit.functions_lowered >= 5);
        assert!(audit.obligations_total > 0);
        assert!(audit.obligations_proved_safe > 0);

        // Safe cases should not have any proved defects
        let proved_defects: Vec<_> = audit
            .findings
            .iter()
            .filter(|f| f.verdict == "proved-defect")
            .collect();
        assert_eq!(proved_defects.len(), 0, "expected 0 proved defects in safe cases, got: {:?}", proved_defects);
    }

    #[test]
    fn test_audit_vuln_cases() {
        let path = PathBuf::from("tests/c_cases/vuln_cases.c");
        let audit = audit_path(&path).expect("audit should succeed");
        assert_eq!(audit.files_scanned, 1);
        assert_eq!(audit.files_unparsed, 0);

        let classes: Vec<String> = audit.findings.iter().map(|f| f.class.clone()).collect();

        // Assert all 6 defect classes are detected
        assert!(classes.contains(&"c-buffer-overflow".to_string()), "missing c-buffer-overflow");
        assert!(classes.contains(&"c-use-after-free".to_string()), "missing c-use-after-free");
        assert!(classes.contains(&"c-double-free".to_string()), "missing c-double-free");
        assert!(classes.contains(&"c-null-deref".to_string()), "missing c-null-deref");
        assert!(classes.contains(&"c-div-by-zero".to_string()), "missing c-div-by-zero");
        assert!(classes.contains(&"c-signed-overflow".to_string()), "missing c-signed-overflow");
    }

    #[test]
    fn test_buffer_overflow_direct() {
        let code = r#"
            void test_overflow() {
                int arr[5];
                arr[5] = 10;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.c");
        analyzer.analyze_function(&tu.functions[0]);
        assert!(analyzer.findings.iter().any(|f| f.class == "c-buffer-overflow"));
    }

    #[test]
    fn test_use_after_free_direct() {
        let code = r#"
            void test_uaf() {
                int *p = malloc(10);
                free(p);
                *p = 1;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.c");
        analyzer.analyze_function(&tu.functions[0]);
        assert!(analyzer.findings.iter().any(|f| f.class == "c-use-after-free"));
    }

    #[test]
    fn test_double_free_direct() {
        let code = r#"
            void test_df() {
                int *p = malloc(10);
                free(p);
                free(p);
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.c");
        analyzer.analyze_function(&tu.functions[0]);
        assert!(analyzer.findings.iter().any(|f| f.class == "c-double-free"));
    }

    #[test]
    fn test_null_deref_direct() {
        let code = r#"
            void test_null() {
                int *p = NULL;
                *p = 42;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.c");
        analyzer.analyze_function(&tu.functions[0]);
        assert!(analyzer.findings.iter().any(|f| f.class == "c-null-deref"));
    }

    #[test]
    fn test_div_by_zero_direct() {
        let code = r#"
            void test_div0() {
                int x = 10 / 0;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.c");
        analyzer.analyze_function(&tu.functions[0]);
        assert!(analyzer.findings.iter().any(|f| f.class == "c-div-by-zero"));
    }

    #[test]
    fn test_signed_overflow_direct() {
        let code = r#"
            void test_overflow() {
                int x = 2147483647 + 1;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.c");
        analyzer.analyze_function(&tu.functions[0]);
        assert!(analyzer.findings.iter().any(|f| f.class == "c-signed-overflow"));
    }

    #[test]
    fn test_unsigned_indices_and_standard_macros() {
        let code = r#"
            int put_unsigned(unsigned int index, char *buf) {
                buf[index] = 'a';
                return 0;
            }
            int put_signed(int k, char *buf) {
                buf[k] = 'a';
                return 0;
            }
            int negative_index(int *a, int i) {
                if (i >= -5 && i <= 5) {
                    a[i] = 1;
                }
                return 0;
            }
            int non_negative_index(int *a, int i) {
                if (i >= 0 && i <= 5) {
                    a[i] = 1;
                }
                return 0;
            }
            double ticks(void) {
                return 1.0 / CLOCKS_PER_SEC;
            }
            double scaled(void) {
                return 1.0 / RAND_MAX;
            }
            int integer_zero_divisor(int a) {
                int b = 0;
                return a / b;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 7);

        let mut findings = Vec::new();
        for func in &tu.functions {
            let mut analyzer = Analyzer::new("test_unsigned.c");
            analyzer.analyze_function(func);
            findings.extend(analyzer.findings);
        }

        // An unsigned index is never negative ...
        assert!(!findings.iter().any(|f| f.line == 3), "findings: {:?}", findings);
        // ... and an index without any bound is not evidence either: the old report claimed the
        // placeholder -1000000000 was the index, so nothing is claimed without a measured bound.
        assert!(!findings.iter().any(|f| f.line == 7), "findings: {:?}", findings);
        // A measured index range that reaches below 0 is still reported (counter-probe) ...
        let under: Vec<_> = findings.iter().filter(|f| f.line == 12).collect();
        assert_eq!(under.len(), 1, "findings: {:?}", findings);
        assert_eq!(under[0].class, "c-buffer-overflow");
        // ... while `i >= 0` is proved safe (counter-probe) ...
        assert!(!findings.iter().any(|f| f.line == 18), "findings: {:?}", findings);
        // ... positive standard macros / float division are not divisors that can trap ...
        assert!(!findings.iter().any(|f| f.line == 23), "findings: {:?}", findings);
        assert!(!findings.iter().any(|f| f.line == 26), "findings: {:?}", findings);
        // ... while an integer divisor that is 0 stays a proved defect (counter-probe).
        let zero: Vec<_> = findings.iter().filter(|f| f.line == 30).collect();
        assert_eq!(zero.len(), 1, "findings: {:?}", findings);
        assert_eq!(zero[0].class, "c-div-by-zero");
        assert_eq!(zero[0].verdict, "proved-defect");
    }

    #[test]
    fn test_float_literal_and_increment_intervals() {
        let code = r#"
            int scan_line(char *buff) {
                int n;
                n = 0;
                while (buff[n++] != 10) {
                }
                return n;
            }
            double fahrenheit(double c) {
                return (c * 9.0 / 5.0) + 32.0;
            }
            double divide_by_zero_literal(double c) {
                return c / 0.0;
            }
            void unknown_index(char *buff, int k) {
                buff[k] = 'x';
            }
            int integer_zero_divisor(int a) {
                return a / 0;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 5);

        let mut findings = Vec::new();
        let mut proved_safe = 0;
        for func in &tu.functions {
            let mut analyzer = Analyzer::new("test_intervals.c");
            analyzer.analyze_function(func);
            proved_safe += analyzer.obligations_proved_safe;
            findings.extend(analyzer.findings);
        }

        // `buff[n++]` with `n = 0` before the loop: the index is the old value of `n` (0).
        assert!(
            !findings.iter().any(|f| f.line == 5),
            "findings: {:?}",
            findings
        );
        // `c / 5.0` is a non-zero float literal ...
        assert!(
            !findings.iter().any(|f| f.line == 10),
            "findings: {:?}",
            findings
        );
        // ... and `c / 0.0` is IEEE-754: inf, not a trap, so not a C defect ...
        assert!(
            !findings.iter().any(|f| f.line == 13),
            "findings: {:?}",
            findings
        );
        // ... an index without a measured bound is not claimed ...
        assert!(
            !findings.iter().any(|f| f.line == 16),
            "findings: {:?}",
            findings
        );
        // ... while integer division by a literal 0 stays a proved defect (counter-probe).
        let zero: Vec<_> = findings.iter().filter(|f| f.line == 19).collect();
        assert_eq!(zero.len(), 1, "findings: {:?}", findings);
        assert_eq!(zero[0].class, "c-div-by-zero");
        assert_eq!(zero[0].verdict, "proved-defect");
        assert!(proved_safe > 0);
    }

    #[test]
    fn test_vir_smt_discharge_in_c_analyzer() {
        let code = r#"
            void test_safe_and_unsafe(int i) {
                int arr[5];
                if (i >= 0 && i < 5) {
                    arr[i] = 1;
                }
                if (i >= 0 && i <= 5) {
                    arr[i] = 1;
                }
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1);

        let mut crmm_lowering = CrmmLowering::new();
        crmm_lowering.lower_function(&tu.functions[0]);
        let vir_func = crmm_lowering.to_vir_function(&tu.functions[0]);
        assert_eq!(vir_func.name, "test_safe_and_unsafe");
        assert!(!vir_func.blocks.is_empty());

        let mut analyzer = Analyzer::new("test_smt.c");
        analyzer.analyze_function(&tu.functions[0]);

        let overflow_findings: Vec<&crate::langaudit::Finding> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "c-buffer-overflow")
            .collect();
        assert_eq!(overflow_findings.len(), 1);
        assert_eq!(overflow_findings[0].verdict, "proved-defect");
        assert!(
            overflow_findings[0].message.contains("Z3 witness")
                && overflow_findings[0].message.contains("5"),
            "Expected Z3 witness for index 5, got: {}",
            overflow_findings[0].message
        );
    }

    #[test]
    fn test_c_interproc_and_bv_z3() {
        let code = r#"
            int clamp5(int x) {
                if (x < 0) return 0;
                if (x >= 5) return 4;
                return x;
            }

            int is_valid_idx(int i) {
                return i >= 0 && i < 5;
            }

            void safe_consumers(int x, int y) {
                int arr5[5];
                int arr8[8];
                int idx = clamp5(x);
                arr5[idx] = 1;
                if (is_valid_idx(y)) {
                    arr5[y] = 2;
                }
                arr8[x & 7] = 3;
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 3);

        let mut vir_funcs = Vec::new();
        for f in &tu.functions {
            let lowering = CrmmLowering::new();
            vir_funcs.push(lowering.to_vir_function(f));
        }
        let mut summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
        analyzer::enrich_c_heap_summaries(&tu, &mut summaries);

        let mut analyzer = Analyzer::with_summaries("interproc_bv.c", summaries);
        analyzer.analyze_function(&tu.functions[2]);
        let overflow_findings: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "c-buffer-overflow")
            .collect();
        assert_eq!(
            overflow_findings.len(),
            0,
            "Expected 0 overflow findings via interproc summaries + QF_BV, got: {:?}",
            overflow_findings
        );
    }

    #[test]
    fn test_c_region_aliasing_and_pointer_arith() {
        let code = r#"
void alias_uaf_and_double_free() {
    int *p = malloc(16);
    int *q = p;
    free(p);
    int v = *q;
    free(q);
}

void ptr_arith_oob() {
    int arr[5];
    int *p = arr + 3;
    p[2] = 1;
    *(arr + 5) = 2;
}

void ptr_arith_safe() {
    int arr[5];
    int *p = arr + 3;
    p[1] = 1;
    *(arr + 4) = 2;
}
"#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 3);

        let mut a1 = Analyzer::new("alias_uaf.c");
        a1.analyze_function(&tu.functions[0]);
        assert!(
            a1.findings.iter().any(|f| f.class == "c-use-after-free"),
            "Expected alias UAF finding, got: {:?}",
            a1.findings
        );
        assert!(
            a1.findings.iter().any(|f| f.class == "c-double-free"),
            "Expected alias double-free finding, got: {:?}",
            a1.findings
        );

        let mut a2 = Analyzer::new("ptr_oob.c");
        a2.analyze_function(&tu.functions[1]);
        let oob: Vec<_> = a2
            .findings
            .iter()
            .filter(|f| f.class == "c-buffer-overflow")
            .collect();
        assert_eq!(
            oob.len(),
            2,
            "Expected 2 pointer-arithmetic OOB findings, got: {:?}",
            oob
        );

        let mut a3 = Analyzer::new("ptr_safe.c");
        a3.analyze_function(&tu.functions[2]);
        assert_eq!(
            a3.findings.len(),
            0,
            "Expected 0 findings for safe pointer arithmetic, got: {:?}",
            a3.findings
        );
    }

    #[test]
    fn test_c_field_sensitivity_and_weak_updates() {
        let code = r#"
struct Buf {
    int len;
    int *data;
};

void safe_struct_alias() {
    struct Buf b;
    struct Buf *p = &b;
    p->len = 3;
    int arr[5];
    arr[b.len] = 1;
    b.data = malloc(4);
    b.data[2] = 7;
}

void vuln_struct_field_oob_and_uaf() {
    struct Buf b;
    b.data = malloc(4);
    b.data[4] = 9;
    int *d = b.data;
    free(b.data);
    *d = 1;
}

void vuln_weak_update(int c) {
    struct Buf a;
    struct Buf b;
    a.len = 2;
    b.len = 2;
    struct Buf *p = &a;
    if (c) {
        p = &a;
    } else {
        p = &b;
    }
    p->len = 10;
    int arr[5];
    arr[a.len] = 1;
}
"#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 3);

        let mut a1 = Analyzer::new("struct_safe.c");
        a1.analyze_function(&tu.functions[0]);
        assert_eq!(
            a1.findings.len(),
            0,
            "Expected 0 findings for safe struct field access, got: {:?}",
            a1.findings
        );

        let mut a2 = Analyzer::new("struct_vuln.c");
        a2.analyze_function(&tu.functions[1]);
        assert!(
            a2.findings.iter().any(|f| f.class == "c-buffer-overflow"),
            "Expected OOB on b.data[4], got: {:?}",
            a2.findings
        );
        assert!(
            a2.findings.iter().any(|f| f.class == "c-use-after-free"),
            "Expected UAF on *d after free(b.data), got: {:?}",
            a2.findings
        );

        let mut a3 = Analyzer::new("weak_update.c");
        a3.analyze_function(&tu.functions[2]);
        assert!(
            a3.findings.iter().any(|f| f.class == "c-buffer-overflow"),
            "Expected OOB from weak update on a.len, got: {:?}",
            a3.findings
        );
    }

    #[test]
    fn test_c_interproc_heap_summaries() {
        let code = r#"
struct Buf {
    int len;
    int *data;
};

int *make_buf(int n) {
    int *r = malloc(n);
    return r;
}

void free_wrapper(int *p) {
    free(p);
}

void init_buf(struct Buf *b) {
    b->len = 3;
    b->data = malloc(4);
}

void destroy_buf(struct Buf *b) {
    free(b->data);
}

void safe_interproc_heap() {
    int *p = make_buf(4);
    p[3] = 1;
    struct Buf b;
    init_buf(&b);
    int arr[5];
    arr[b.len] = 1;
    b.data[2] = 5;
}

void vuln_interproc_heap() {
    int *p = make_buf(4);
    p[4] = 2;
    free_wrapper(p);
    *p = 1;
    free(p);
    struct Buf b;
    init_buf(&b);
    destroy_buf(&b);
    *b.data = 9;
}
"#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 6);

        let mut vir_funcs = Vec::with_capacity(tu.functions.len());
        for f in &tu.functions {
            let lowering = CrmmLowering::new();
            vir_funcs.push(lowering.to_vir_function(f));
        }
        let mut summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
        analyzer::enrich_c_heap_summaries(&tu, &mut summaries);

        let mut a_safe = Analyzer::with_summaries("interproc_heap_safe.c", summaries.clone());
        a_safe.analyze_function(&tu.functions[4]);
        assert_eq!(
            a_safe.findings.len(),
            0,
            "Expected 0 findings in safe_interproc_heap, got: {:?}",
            a_safe.findings
        );

        let mut a_vuln = Analyzer::with_summaries("interproc_heap_vuln.c", summaries);
        a_vuln.analyze_function(&tu.functions[5]);
        assert!(
            a_vuln.findings.iter().any(|f| f.class == "c-buffer-overflow"),
            "Expected OOB on make_buf(4) p[4], got: {:?}",
            a_vuln.findings
        );
        assert!(
            a_vuln.findings.iter().any(|f| f.class == "c-double-free"),
            "Expected double-free after free_wrapper(p); free(p), got: {:?}",
            a_vuln.findings
        );
        let uaf_count = a_vuln
            .findings
            .iter()
            .filter(|f| f.class == "c-use-after-free")
            .count();
        assert!(
            uaf_count >= 2,
            "Expected >= 2 UAF findings (*p and *b.data), got: {:?}",
            a_vuln.findings
        );
    }

    fn analyze_all(code: &str) -> Vec<crate::langaudit::Finding> {
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        let mut vir_funcs = Vec::with_capacity(tu.functions.len());
        for f in &tu.functions {
            let lowering = CrmmLowering::new();
            vir_funcs.push(lowering.to_vir_function(f));
        }
        let mut summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
        analyzer::enrich_c_heap_summaries(&tu, &mut summaries);
        let mut out = Vec::new();
        for f in &tu.functions {
            let mut a = Analyzer::with_summaries("probe.c", summaries.clone());
            a.analyze_function(f);
            out.extend(a.findings);
        }
        out
    }

    #[test]
    fn test_c_free_of_null_argument_is_not_a_double_free() {
        // `free(NULL)` is a no-op: a callee that frees its parameter does not
        // free anything when the argument is provably NULL.
        let safe = r#"
            void release(int *p) { free(p); }

            void caller_null(void) {
                int *a = NULL;
                release(a);
                release(a);
            }
        "#;
        let findings = analyze_all(safe);
        assert!(
            !findings.iter().any(|f| f.class == "c-double-free"),
            "free(NULL) must not be a double free, got: {:?}",
            findings
        );

        let vuln = r#"
            void release(int *p) { free(p); }

            void caller_real(void) {
                int *a = malloc(8);
                release(a);
                release(a);
            }
        "#;
        let findings = analyze_all(vuln);
        assert!(
            findings.iter().any(|f| f.class == "c-double-free"),
            "real double free through a callee must stay a finding, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_c_exit_branch_does_not_leak_freed_state() {
        // `exit` never returns, so the branch that freed the buffer cannot reach the
        // code after the `if`.
        let safe = r#"
            typedef struct { char *digits; unsigned int n; } large_num;

            void delete_number(large_num *num) {
                free(num->digits);
                free(num);
            }

            void add_digit(large_num *num, unsigned int value) {
                if (value > 9) {
                    delete_number(num);
                    exit(1);
                }
                num->n++;
                num->digits[num->n - 1] = 0;
            }
        "#;
        let findings = analyze_all(safe);
        assert!(
            !findings.iter().any(|f| f.class == "c-use-after-free"),
            "a branch ending in exit() must not free the buffer, got: {:?}",
            findings
        );

        // Same body with a plain fall-through keeps the use-after-free.
        let vuln = r#"
            typedef struct { char *digits; unsigned int n; } large_num;

            void delete_number(large_num *num) {
                free(num->digits);
                free(num);
            }

            void add_digit(large_num *num, unsigned int value) {
                if (value > 9) {
                    delete_number(num);
                }
                num->n++;
                num->digits[num->n - 1] = 0;
            }
        "#;
        let findings = analyze_all(vuln);
        assert!(
            findings.iter().any(|f| f.class == "c-use-after-free"),
            "fall-through into the freed buffer must stay a finding, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_c_call_result_replaces_stale_null_state() {
        // The callee rebuilds the node, so the NULL the caller passed in is gone.
        let safe = r#"
            struct Node { struct Node *left; int freq; };

            struct Node *fill(struct Node *root) {
                root = (struct Node *)malloc(sizeof(struct Node));
                return root;
            }

            void caller(void) {
                struct Node *root = NULL;
                root = fill(root);
                root->freq = 1;
            }
        "#;
        let findings = analyze_all(safe);
        assert!(
            !findings.iter().any(|f| f.class == "c-null-deref"),
            "the call result replaces the stale NULL, got: {:?}",
            findings
        );

        let vuln = r#"
            struct Node { struct Node *left; int freq; };

            void caller(void) {
                struct Node *root = NULL;
                root->freq = 1;
            }
        "#;
        let findings = analyze_all(vuln);
        assert!(
            findings.iter().any(|f| f.class == "c-null-deref"),
            "a NULL dereference must stay a finding, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_c_ternary_guards_its_else_branch() {
        let safe = r#"
            double ratio(double dt, double err) {
                return dt == 0 ? 0 : err / dt;
            }
        "#;
        let findings = analyze_all(safe);
        assert!(
            !findings.iter().any(|f| f.class == "c-div-by-zero"),
            "`c ? 0 : x / c` divides only when c != 0, got: {:?}",
            findings
        );

        let vuln = r#"
            double ratio(double dt, double err) {
                return err / dt;
            }
        "#;
        let findings = analyze_all(vuln);
        assert!(
            findings.iter().any(|f| f.class == "c-div-by-zero"),
            "an unguarded division must stay a finding, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_c_loop_reassigned_buffer_stays_live() {
        // `free(dp); dp = next;` on every iteration: the pre-loop buffer is not the
        // value the loop carries, so the code after the loop is not a use-after-free.
        let safe = r#"
            int* refresh(int n) {
                int *dp = calloc(n, sizeof(int));
                for (int i = 0; i < n; i++) {
                    int *next = calloc(n, sizeof(int));
                    next[0] = dp[0];
                    free(dp);
                    dp = next;
                }
                dp[0] = 1;
                return dp;
            }
        "#;
        let findings = analyze_all(safe);
        assert!(
            !findings.iter().any(|f| f.class == "c-use-after-free")
                && !findings.iter().any(|f| f.class == "c-double-free"),
            "a buffer reassigned in the loop stays live, got: {:?}",
            findings
        );

        let vuln = r#"
            void twice(int n) {
                int *p = malloc(4);
                for (int i = 0; i < n; i++) {
                    free(p);
                }
                *p = 1;
            }
        "#;
        let findings = analyze_all(vuln);
        assert!(
            findings.iter().any(|f| f.class == "c-double-free")
                || findings.iter().any(|f| f.class == "c-use-after-free"),
            "freeing in a loop then using the pointer must stay a finding, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_c_init_list_array_preserves_extent_and_catches_off_by_one() {
        let safe = r#"
            int ok(int i) {
                int a[4] = {1, 2, 3, 4};
                if (i >= 0 && i < 4) {
                    return a[i];
                }
                return 0;
            }
        "#;
        assert!(analyze_all(safe).is_empty(), "{:?}", analyze_all(safe));

        let vuln = r#"
            int off_by_one(int i) {
                int a[4] = {1, 2, 3, 4};
                if (i >= 0 && i <= 4) {
                    return a[i];
                }
                return 0;
            }
        "#;
        let findings = analyze_all(vuln);
        assert!(
            findings.iter().any(|f| f.class == "c-buffer-overflow"),
            "i <= 4 on int a[4] = {{...}} must report c-buffer-overflow, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_c_leading_attribute_macro_before_return_type() {
        let code = r#"
            static ZSTD_ALLOW_POINTER_OVERFLOW_ATTR
            void fill(int i) {
                int a[2] = {1, 2};
                a[2] = i;
            }
            static MY_T ident(MY_T v) { return v; }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 2, "both functions must parse");
        assert_eq!(tu.functions[0].name, "fill");
        assert_eq!(tu.functions[1].name, "ident");
        assert!(
            analyze_all(code).iter().any(|f| f.class == "c-buffer-overflow"),
            "body behind the attribute macro must be analyzed"
        );
    }

    #[test]
    fn test_c_ternary_null_pointer_is_possible_null_deref() {
        let vuln = r#"
            int f(int cond) {
                int x = 1;
                int *p = cond ? &x : 0;
                return *p;
            }
        "#;
        assert!(
            analyze_all(vuln)
                .iter()
                .any(|f| f.class == "c-null-deref" && f.verdict == "possible-defect"),
            "{:?}",
            analyze_all(vuln)
        );
        let safe = r#"
            int g(int cond) {
                int x = 1;
                int *p = cond ? &x : 0;
                if (p != 0) {
                    return *p;
                }
                return 0;
            }
        "#;
        assert!(analyze_all(safe).is_empty(), "{:?}", analyze_all(safe));
    }

    #[test]
    fn test_c_function_like_macro_headers() {
        let code = r#"
            TEST_IMPL(get_loadavg) {
                int a[2] = {1, 2};
                a[2] = 0;
                return 0;
            }
            REDIS_NO_SANITIZE("bounds")
            void sanitized(int i) {
                int b[2] = {1, 2};
                b[2] = i;
            }
            static_assert(sizeof(int) == 4, "int is 4 bytes");
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        let names: Vec<&str> = tu.functions.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"TEST_IMPL"), "macro-headed function: {:?}", names);
        assert!(names.contains(&"sanitized"), "attribute-macro function: {:?}", names);
        let overflows = analyze_all(code)
            .iter()
            .filter(|f| f.class == "c-buffer-overflow")
            .count();
        assert_eq!(overflows, 2, "both bodies must be analyzed");
    }

    #[test]
    fn test_c_macro_qualifier_in_function_header() {
        let code = r#"
            uLong ZEXPORT adler32_z(uLong adler, int n) {
                int a[2] = {1, 2};
                return a[2];
            }
        "#;
        let mut lexer = Lexer::new(code);
        let mut parser = Parser::new(lexer.tokenize());
        let tu = parser.parse_translation_unit();
        assert_eq!(tu.functions.len(), 1, "should parse ZEXPORT-qualified function");
        assert_eq!(tu.functions[0].name, "adler32_z");
        let findings = analyze_all(code);
        assert!(
            findings.iter().any(|f| f.class == "c-buffer-overflow"),
            "body of ZEXPORT-qualified function must be analyzed: {:?}",
            findings
        );
    }
}
