//! C++ Language Engine for Keller-Verify.
//!
//! Provides C++ frontend parsing, lowering to Keller-VIR SSA hypergraphs,
//! and verification of 7 critical defect classes:
//! - `cpp-iterator-invalidation`: Vector modification while iterating or using invalid iterators
//! - `cpp-pure-virtual-call`: Calling pure virtual method from constructor/destructor or deleted object
//! - `cpp-use-after-delete`: Accessing pointer after delete or delete[]
//! - `cpp-double-delete`: Deleting pointer twice without nulling
//! - `cpp-null-deref`: Pointer dereference without null check
//! - `cpp-vector-oob`: Unbounded vector index vec[i] or .at(i)
//! - `cpp-div-by-zero`: Division by variable that can evaluate to 0

pub mod ast;
pub mod parser;
pub mod lower;
pub mod analyzer;

#[allow(unused_imports)]
pub use ast::*;
pub use parser::CppParser;
#[allow(unused_imports)]
pub use lower::{lower_cpp, LowerResult, AuditReport};
pub use analyzer::Analyzer;

use crate::langaudit::{collect_files, LangAudit};
use std::fs;
use std::path::Path;

/// Entry point for the C++ frontend audit.
///
/// Audit-only by construction: reads source files and never modifies them.
pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    if !path.exists() {
        return Err(format!("path does not exist: {}", path.display()));
    }

    let files = if path.is_file() {
        vec![path.to_path_buf()]
    } else {
        collect_files(path, &["cpp", "cc", "cxx", "h", "hpp"])
    };

    let mut audit = LangAudit::new("cpp", path);
    audit.notes.push(
        "C++ frontend with Keller-VIR SSA hypergraph invariant verification (iterator invalidation, pure virtual calls, use-after-delete, double-delete, null dereference, vector bounds, div-by-zero)".into()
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

        let parser = CppParser::from_source(&source);
        let tu = parser.parse();

        // Check if file had function-like code but nothing parsed
        if tu.functions.is_empty() && tu.classes.is_empty() {
            if source.contains('(') && source.contains('{') {
                audit.files_unparsed += 1;
                audit.notes.push(format!("no functions or classes parsed in {}", file.display()));
            }
            continue;
        }

        let mut global_container_sizes: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for c in &tu.containers {
            if let Some(sz) = c.initial_size {
                global_container_sizes.insert(c.var_name.clone(), sz);
            }
        }
        let mut vir_funcs = Vec::new();
        for func in &tu.functions {
            let vir_func = lower::lower_function_to_vir(func, &global_container_sizes);
            vir_funcs.push(vir_func);
        }

        audit.functions_lowered += vir_funcs.len();

        let mut summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
        analyzer::enrich_cpp_summaries(&vir_funcs, &mut summaries);

        let file_str = file.display().to_string();
        let mut analyzer = Analyzer::with_summaries(&file_str, summaries);
        analyzer.set_file_constants(analyzer::collect_file_int_constants(&source));
        analyzer.analyze_tu(&tu);

        audit.obligations_total += analyzer.obligations_total;
        audit.obligations_proved_safe += analyzer.obligations_proved_safe;
        audit.findings.extend(analyzer.findings);
    }

    Ok(audit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_audit_safe_cases() {
        let path = PathBuf::from("tests/cpp_cases/safe_cases.cpp");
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
        assert_eq!(
            proved_defects.len(),
            0,
            "expected 0 proved defects in safe cases, got: {:?}",
            proved_defects
        );
    }

    #[test]
    fn test_audit_vuln_cases() {
        let path = PathBuf::from("tests/cpp_cases/vuln_cases.cpp");
        let audit = audit_path(&path).expect("audit should succeed");
        assert_eq!(audit.files_scanned, 1);
        assert_eq!(audit.files_unparsed, 0);

        let classes: Vec<String> = audit.findings.iter().map(|f| f.class.clone()).collect();

        // Assert all 7 defect classes are detected
        assert!(
            classes.contains(&"cpp-iterator-invalidation".to_string()),
            "missing cpp-iterator-invalidation"
        );
        assert!(
            classes.contains(&"cpp-pure-virtual-call".to_string()),
            "missing cpp-pure-virtual-call"
        );
        assert!(
            classes.contains(&"cpp-use-after-delete".to_string()),
            "missing cpp-use-after-delete"
        );
        assert!(
            classes.contains(&"cpp-double-delete".to_string()),
            "missing cpp-double-delete"
        );
        assert!(
            classes.contains(&"cpp-null-deref".to_string()),
            "missing cpp-null-deref"
        );
        assert!(
            classes.contains(&"cpp-vector-oob".to_string()),
            "missing cpp-vector-oob"
        );
        assert!(
            classes.contains(&"cpp-div-by-zero".to_string()),
            "missing cpp-div-by-zero"
        );
    }

    #[test]
    fn test_iterator_invalidation_direct() {
        let code = r#"
            void test_inval() {
                std::vector<int> v = {1, 2, 3};
                for (auto &x : v) {
                    v.push_back(x);
                }
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);
        assert!(analyzer.findings.iter().any(|f| f.class == "cpp-iterator-invalidation"));
    }

    #[test]
    fn test_pure_virtual_call_direct() {
        let code = r#"
            class Base {
            public:
                virtual void foo() = 0;
                Base() {
                    foo();
                }
            };
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.classes.len(), 1);

        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);
        assert!(analyzer.findings.iter().any(|f| f.class == "cpp-pure-virtual-call"));
    }

    #[test]
    fn test_use_after_delete_direct() {
        let code = r#"
            void test_uad() {
                int *p = new int(10);
                delete p;
                *p = 20;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);
        assert!(analyzer.findings.iter().any(|f| f.class == "cpp-use-after-delete"));
    }

    #[test]
    fn test_double_delete_direct() {
        let code = r#"
            void test_dd() {
                int *p = new int(10);
                delete p;
                delete p;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);
        assert!(analyzer.findings.iter().any(|f| f.class == "cpp-double-delete"));
    }

    #[test]
    fn test_null_deref_direct() {
        let code = r#"
            void test_nd() {
                int *p = nullptr;
                *p = 42;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);
        assert!(analyzer.findings.iter().any(|f| f.class == "cpp-null-deref"));
    }

    #[test]
    fn test_vector_oob_direct() {
        let code = r#"
            void test_oob() {
                std::vector<int> v(5);
                v[5] = 10;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);
        assert!(analyzer.findings.iter().any(|f| f.class == "cpp-vector-oob"));
    }

    #[test]
    fn test_sizeof_and_literal_divisors_are_nonzero() {
        let code = r#"
            #include <cstddef>
            int sized(int x) {
                int a = x / sizeof(int);
                int b = x / sizeof(x);
                int c = sizeof(x) / sizeof(x[0]);
                return a + b + c;
            }
            int literal(int x) {
                return x / 100.f + x / 1e6 + x / 2.0;
            }
            int unsound(int x, int n) {
                return x / n + x / (sizeof(int) * n);
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);

        let sizes: Vec<usize> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-div-by-zero")
            .map(|f| f.line)
            .collect();
        // Only the unconstrained `n` divisors stay findings (lines 12 and 13 of the source).
        assert_eq!(sizes.len(), 2, "findings: {:?}", analyzer.findings);
        assert!(sizes.iter().all(|l| *l >= 12), "findings: {:?}", analyzer.findings);
        assert!(analyzer.obligations_proved_safe >= 6);
    }

    #[test]
    fn test_operator_overload_is_not_a_division() {
        let code = r#"
            class num {
            public:
                num operator/(const num &p) const { return *this; }
                num operator%(const num &p) const { return *this; }
            };
            int plain(int a, int b) {
                return a / b;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);

        let divs: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-div-by-zero")
            .collect();
        // The operator declarations are not divisions; the real `a / b` stays a finding.
        assert_eq!(divs.len(), 1, "findings: {:?}", analyzer.findings);
        assert!(divs[0].line >= 7, "findings: {:?}", analyzer.findings);
    }

    #[test]
    fn test_div_by_zero_direct() {
        let code = r#"
            void test_div0() {
                int x = 10 / 0;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.functions.len(), 1);

        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);
        assert!(analyzer.findings.iter().any(|f| f.class == "cpp-div-by-zero"));
    }

    #[test]
    fn test_vir_smt_discharge_in_cpp() {
        let code = r#"
            #include <vector>
            void bounded_vector_check(int i) {
                std::vector<int> v(5);
                if (i >= 0 && i < 5) {
                    v[i] = 10;
                }
                if (i >= 0 && i <= 5) {
                    v[i] = 20;
                }
            }
            int bounded_div_check(int d) {
                int a = 0;
                if (d >= 1 && d <= 10) {
                    a = 100 / d;
                }
                if (d >= 0 && d <= 2) {
                    a = 100 / d;
                }
                return a;
            }
            int unconstrained_check(int x, int d) {
                std::vector<int> v(5);
                v[x] = 1;
                return 10 / d;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        assert_eq!(tu.functions.len(), 3);

        // Verify VirFunction lowering + optimize_function on C++ AST
        let vir_vec = lower::to_vir_function(&tu.functions[0]);
        assert_eq!(vir_vec.name, "bounded_vector_check");
        assert_eq!(vir_vec.params.len(), 1);
        assert_eq!(vir_vec.params[0].name, "i");
        assert!(!vir_vec.blocks.is_empty());

        let mut analyzer = Analyzer::new("vir_smt_test.cpp");
        analyzer.analyze_tu(&tu);

        // 2 safe bounded checks (v[i] under i<5 and 100/d under d>=1) should pass via Z3
        assert_eq!(
            analyzer.obligations_proved_safe, 2,
            "expected 2 proved-safe bounded obligations, got {}; findings: {:?}",
            analyzer.obligations_proved_safe, analyzer.findings
        );

        // 2 unsafe bounded checks should yield proved-defect with Z3 witnesses
        let oob_proved: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-vector-oob" && f.verdict == "proved-defect")
            .collect();
        assert_eq!(oob_proved.len(), 1, "findings: {:?}", analyzer.findings);
        assert!(
            oob_proved[0].message.contains("[Z3 witness:") && oob_proved[0].message.contains("i=5"),
            "unexpected OOB witness message: {}",
            oob_proved[0].message
        );

        let div_proved: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-div-by-zero" && f.verdict == "proved-defect")
            .collect();
        assert_eq!(div_proved.len(), 1, "findings: {:?}", analyzer.findings);
        assert!(
            div_proved[0].message.contains("[Z3 witness:") && div_proved[0].message.contains("d=0"),
            "unexpected div witness message: {}",
            div_proved[0].message
        );

        // Unconstrained accesses must remain possible-defect without spawning Z3
        let possible: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.verdict == "possible-defect")
            .collect();
        assert_eq!(possible.len(), 2, "expected 2 possible-defects, got {:?}", possible);
    }

    #[test]
    fn test_cpp_interproc_bv_and_field_sensitivity() {
        let src = r#"
            #include <vector>

            int mask_idx(int x) {
                return x & 7;
            }

            int nonzero_denom(int x) {
                return (x & 7) + 1;
            }

            bool valid_guard(int idx, int den) {
                return idx >= 0 && idx < 8 && den != 0;
            }

            class Packet {
            public:
                int len;
                int *ptr;

                int safe_member_ops(int x) {
                    std::vector<int> v(8);
                    this->len = 5;
                    int a = v[this->len];
                    if (this->ptr != nullptr) {
                        a += *this->ptr;
                    }
                    return a + (100 / (x | 1));
                }

                int bad_member_null() {
                    this->ptr = nullptr;
                    return *this->ptr;
                }

                int bad_member_uaf() {
                    this->ptr = new int(9);
                    delete this->ptr;
                    return *this->ptr;
                }
            };

            int safe_interproc_and_bv(int x, int i, int d) {
                std::vector<int> buf(8);
                Packet pkt;
                pkt.len = mask_idx(x);
                int acc = buf[pkt.len];
                acc += buf[x & 7];
                acc += 100 / nonzero_denom(x);
                if (valid_guard(i, d)) {
                    acc += buf[i] + (100 / d);
                }
                return acc;
            }

            int bad_bv_oob_and_div(int x) {
                std::vector<int> small(4);
                int a = small[x & 7];
                int b = 100 / (x & 3);
                return a + b;
            }

            int bad_region_alias_uaf() {
                int *q = new int(42);
                int *p = q;
                delete p;
                return *q;
            }

            void bad_region_alias_double_delete() {
                int *q = new int(42);
                int *p = q;
                delete p;
                delete q;
            }
        "#;

        let parser = CppParser::from_source(src);
        let tu = parser.parse();

        let mut global_container_sizes = std::collections::HashMap::new();
        for c in &tu.containers {
            if let Some(sz) = c.initial_size {
                global_container_sizes.insert(c.var_name.clone(), sz);
            }
        }
        let vir_funcs: Vec<_> = tu
            .functions
            .iter()
            .map(|f| lower::lower_function_to_vir(f, &global_container_sizes))
            .collect();
        let mut summaries = crate::vir::interproc::ProgramSummaries::from_functions(&vir_funcs);
        analyzer::enrich_cpp_summaries(&vir_funcs, &mut summaries);

        let mut analyzer = Analyzer::with_summaries("interproc_bv_field.cpp", summaries);
        analyzer.analyze_tu(&tu);

        // Verify all safe obligations (member len, member guarded ptr, x|1, mask_idx, x&7 in 8,
        // nonzero_denom, valid_guard(i, d), plus 3 first-deletes) are proved safe!
        assert!(
            analyzer.obligations_proved_safe >= 10,
            "expected >= 10 proved-safe obligations, got {}; findings: {:?}",
            analyzer.obligations_proved_safe,
            analyzer.findings
        );

        let has_finding = |cls: &str, verdict: &str, substr: &str| -> bool {
            analyzer
                .findings
                .iter()
                .any(|f| f.class == cls && f.verdict == verdict && f.message.contains(substr))
        };

        assert!(
            has_finding("cpp-null-deref", "proved-defect", "this->ptr")
                || has_finding("cpp-null-deref", "proved-defect", "ptr"),
            "expected member null-deref on this->ptr, got: {:?}",
            analyzer.findings
        );
        assert!(
            has_finding("cpp-use-after-delete", "proved-defect", "this->ptr")
                || has_finding("cpp-use-after-delete", "proved-defect", "ptr"),
            "expected member use-after-delete on this->ptr, got: {:?}",
            analyzer.findings
        );
        assert!(
            has_finding("cpp-use-after-delete", "proved-defect", "'q'"),
            "expected region-aliased use-after-delete on 'q', got: {:?}",
            analyzer.findings
        );
        assert!(
            has_finding("cpp-double-delete", "proved-defect", "'q'"),
            "expected region-aliased double-delete on 'q', got: {:?}",
            analyzer.findings
        );
        assert!(
            has_finding("cpp-vector-oob", "proved-defect", "x & 7"),
            "expected QF_BV proved-defect OOB on small[x & 7], got: {:?}",
            analyzer.findings
        );
        assert!(
            has_finding("cpp-div-by-zero", "proved-defect", "x & 3"),
            "expected QF_BV proved-defect div-by-zero on 100 / (x & 3), got: {:?}",
            analyzer.findings
        );
        assert_eq!(
            analyzer.findings.len(),
            6,
            "expected exactly 6 defects (0 false positives on safe cases), got: {:?}",
            analyzer.findings
        );
    }
    /// A cast is not a variable: `x / static_cast<double>(d)` divides by `d`,
    /// file-wide integer constants are known values, and a guard that evaluates
    /// `n / i` proves `i != 0` for the branch body. Every rule keeps its
    /// counter-proof: a zero constant, a shadowing parameter, an unguarded
    /// divisor and a divisor that is only a parameter stay findings.
    #[test]
    fn test_cpp_divisor_casts_constants_and_guards() {
        let code = r#"
            const int MOD = 1000000007;
            #define SPAN 16
            #define ZERO_DIVISOR 0

            int by_cast_of_constant(int x) {
                return static_cast<double>(x) / static_cast<double>(RAND_MAX);
            }
            int by_const(int x) {
                return x % MOD;
            }
            int by_define(int x) {
                return x % SPAN;
            }
            int by_zero_define(int x) {
                return x % ZERO_DIVISOR;
            }
            int by_param(int x, int d) {
                return x / static_cast<double>(d);
            }
            int shadowed(int MOD) {
                return 42 % MOD;
            }
            int guarded_loop(uint64_t n) {
                uint64_t count = 0;
                for (uint64_t i = 5; n / i >= 1; i *= 5) {
                    count += static_cast<uint64_t>(n) / i;
                }
                return count;
            }
            int unguarded(int n, int d) {
                return n / d;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.set_file_constants(analyzer::collect_file_int_constants(code));
        analyzer.analyze_tu(&tu);

        let divs: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-div-by-zero")
            .collect();
        assert_eq!(
            divs.len(),
            4,
            "expected 4 real divisor findings, got: {:?}",
            analyzer.findings
        );
        // The constant `0` is a defect; a parameter named `MOD` shadows the
        // file-wide constant; the cast operand `d` and `n / d` stay unproven.
        assert!(
            divs.iter().any(|f| f.message.contains("ZERO_DIVISOR")
                && f.verdict == "proved-defect"),
            "zero constant: {:?}",
            analyzer.findings
        );
        assert!(
            divs.iter()
                .any(|f| f.message.contains("divisor 'MOD'") && f.line == 22),
            "shadowing parameter: {:?}",
            analyzer.findings
        );
        assert!(
            divs.iter().any(|f| f.message.contains("divisor 'd'")),
            "cast operand: {:?}",
            analyzer.findings
        );
        // No finding may name a cast target type as the divisor.
        assert!(
            divs.iter()
                .all(|f| !f.message.contains("divisor 'static_cast'")),
            "cast name leaked: {:?}",
            analyzer.findings
        );
        assert!(divs.iter().all(|f| f.line != 24), "guarded loop: {:?}", analyzer.findings);
        assert!(
            analyzer.obligations_proved_safe >= 4,
            "proved: {}",
            analyzer.obligations_proved_safe
        );
    }

    /// A pointer that is reassigned is not still null, and a vector whose
    /// contents were replaced wholesale has no remembered size. Both
    /// counter-cases (a literal null dereference, a write into an empty
    /// vector) must stay findings.
    #[test]
    fn test_cpp_stale_null_and_container_size_reset() {
        let code = r#"
            #include <vector>
            struct Node {
                int data;
                Node *next;
            };
            void walk(Node **head, int i) {
                Node *temp = nullptr;
                if (!head[i]) {
                    return;
                }
                temp = head[i];
                while (temp != nullptr) {
                    temp = temp->next;
                }
            }
            void deref_null() {
                Node *p = nullptr;
                p->data = 1;
            }
            int first_of(std::vector<int> &w) {
                std::vector<int> v;
                v = w;
                return v[3];
            }
            void write_empty(int i) {
                std::vector<int> e;
                e[i] = 3;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);

        let nulls: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-null-deref")
            .collect();
        assert_eq!(
            nulls.len(),
            1,
            "only the literal null dereference is a defect: {:?}",
            analyzer.findings
        );
        assert!(nulls[0].message.contains("'p'"), "{:?}", analyzer.findings);

        let oobs: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-vector-oob")
            .collect();
        assert_eq!(
            oobs.len(),
            1,
            "writing into the empty vector is the only bounds defect: {:?}",
            analyzer.findings
        );
        assert!(oobs[0].message.contains("'e'"), "{:?}", analyzer.findings);
    }

    /// An out-of-bounds claim needs a measured index domain: with a free index
    /// variable Z3 can always pick a counter-example, while a guard that ties
    /// the index to the size is a real proof.
    #[test]
    fn test_cpp_oob_needs_measured_index() {
        let code = r#"
            #include <vector>
            void free_index(int j) {
                std::vector<int> a(5);
                a[j] = 1;
            }
            void loop_guarded() {
                std::vector<int> b(8);
                for (std::size_t i = 0; i < b.size(); i++) {
                    b[i] = 2;
                }
            }
            void literal_size(int j) {
                std::vector<int> c(5);
                c[j] = 3;
            }
        "#;
        let parser = CppParser::from_source(code);
        let tu = parser.parse();
        let mut analyzer = Analyzer::new("test.cpp");
        analyzer.analyze_tu(&tu);

        let oobs: Vec<_> = analyzer
            .findings
            .iter()
            .filter(|f| f.class == "cpp-vector-oob")
            .collect();
        // The free index on `a` and on `c` stays a finding; the guarded loop
        // over `b` is proved.
        assert_eq!(oobs.len(), 2, "findings: {:?}", analyzer.findings);
        assert!(
            oobs.iter().all(|f| f.verdict == "possible-defect"),
            "no witness from an unmeasured domain: {:?}",
            analyzer.findings
        );
        assert!(
            !oobs.iter().any(|f| f.message.contains("'b'")),
            "guarded loop flagged: {:?}",
            analyzer.findings
        );
    }
}
