#![allow(dead_code, unused_variables, unused_imports, private_interfaces)]

//! C# source language frontend engine for Keller-VIR formal verification.
//!
//! Provides static verification of 5 critical defect classes in C#:
//! 1. `cs-null-reference`: Dereferencing nullable `T?` or unverified null without null-check (`if (x != null)`) or null-coalescing (`??`)
//! 2. `cs-index-out-of-range`: Array indexing `arr[i]` where index is not provably within `0 <= i < arr.Length`
//! 3. `cs-span-oob`: `Span<T>` or `ReadOnlySpan<T>` slicing/indexing beyond length
//! 4. `cs-div-by-zero`: Division/modulo by integer variable that can be zero
//! 5. `cs-invalid-cast`: Explicit casting without preceding `is` or `as` check

pub mod ast;
pub mod lower;
pub mod parser;

use std::fs;
use std::path::{Path, PathBuf};

/// Result of an audit-only verification pass over a single C# target.
#[derive(Debug, Clone)]
pub struct AuditReport {
    pub source: PathBuf,
    pub null_violations: Vec<NullViolation>,
    pub bounds_violations: Vec<BoundsViolation>,
    pub xunit_fixture: String,
}

#[derive(Debug, Clone)]
pub struct NullViolation {
    pub location: ast::SourceLoc,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct BoundsViolation {
    pub location: ast::SourceLoc,
    pub message: String,
}

/// Audit a path (.cs file or directory containing .cs files) in audit-only mode.
pub fn audit_path(path: &Path) -> Result<crate::langaudit::LangAudit, String> {
    let mut audit = crate::langaudit::LangAudit::new("csharp", path);
    let files = crate::langaudit::collect_files(path, &["cs"]);
    audit.files_scanned = files.len();

    for file in files {
        let file_str = file.display().to_string();
        let bytes = match fs::read(&file) {
            Ok(b) => b,
            Err(e) => {
                audit.files_unparsed += 1;
                audit.notes.push(format!("{}: io error: {e}", file_str));
                continue;
            }
        };

        let src = String::from_utf8_lossy(&bytes);
        match parser::parse(&src) {
            Ok(unit) => {
                let mut verifier = lower::Verifier::new(&file_str);
                let res = verifier.verify_unit(&unit);
                audit.functions_lowered += res.functions_lowered;
                audit.obligations_total += res.obligations_total;
                audit.obligations_proved_safe += res.obligations_proved_safe;
                audit.findings.extend(res.findings);
            }
            Err(e) => {
                audit.files_unparsed += 1;
                audit.notes.push(format!("{}: parse error: {e}", file_str));
            }
        }
    }

    Ok(audit)
}

/// Backward compatibility entry point: parse + lower + audit a single C# source file.
pub fn audit_source(path: &PathBuf) -> Result<AuditReport, String> {
    let source = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {}", path.display(), e))?;

    let unit = parser::parse(&source).map_err(|e| format!("parse error: {}", e))?;
    let mut verifier = lower::Verifier::new(&path.display().to_string());
    let res = verifier.verify_unit(&unit);

    let mut null_violations = Vec::new();
    let mut bounds_violations = Vec::new();

    for f in res.findings {
        if f.class == "cs-null-reference" {
            null_violations.push(NullViolation {
                location: ast::SourceLoc::new(f.line, 1),
                message: f.message,
            });
        } else if f.class == "cs-index-out-of-range" || f.class == "cs-span-oob" {
            bounds_violations.push(BoundsViolation {
                location: ast::SourceLoc::new(f.line, 1),
                message: f.message,
            });
        }
    }

    Ok(AuditReport {
        source: path.clone(),
        null_violations,
        bounds_violations,
        xunit_fixture: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_null_reference_vulnerable() {
        let src = r#"
        public class Test {
            class Node { public int Val; }

            public int BadParam(Node n) {
                return n.Val;
            }

            public int BadNullable(Node? n) {
                return n.Val;
            }

            public int BadExplicitNull() {
                Node n = null;
                return n.Val;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-null-reference")
            .collect();
        assert_eq!(findings.len(), 3, "expected 3 null reference findings");
        assert!(findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    #[test]
    fn test_unqualified_field_uses_field_state() {
        let src = r#"
        public class Holder {
            private static readonly byte[] Table = new byte[4];
            private string text = "x";
            private string? label = null;

            public int SafeInitializedField() {
                return Table.Length;
            }

            public int SafeNonNullField() {
                return text.Length;
            }

            public int UnsafeNullField() {
                return label.Length;
            }

            public int ShadowedField(string text) {
                return text.Length;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let nulls: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-null-reference")
            .collect();
        // `label` is definitely null and the parameter shadows the field: both stay
        // findings. The two initialized fields are proved.
        assert_eq!(nulls.len(), 2, "expected 2 null findings, got: {:?}", nulls);
        assert!(
            nulls.iter().any(|f| f.verdict == "proved-defect"),
            "the null field must stay a proved defect: {:?}",
            nulls
        );
        assert!(
            res.obligations_proved_safe >= 2,
            "initialized fields must be proved: {:?}",
            res.findings
        );
    }

    #[test]
    fn test_byte_index_fits_a_256_table() {
        let src = r#"
        public class Test {
            private static readonly byte[] Table = new byte[256];
            private static readonly byte[] Small = new byte[128];

            public byte SafeIdent(byte b) {
                return Table[b];
            }

            public byte SafeXor(byte b, byte c) {
                return Table[b ^ c];
            }

            public byte UnsafeSmall(byte b) {
                return Small[b];
            }

            public byte UnsafeSigned(sbyte b) {
                return Table[b];
            }

            public byte UnsafeParam(byte[] table, byte b) {
                return table[b];
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let oob: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-index-out-of-range")
            .collect();
        // The byte index into the 256-byte table is proved, with and without `^`.
        assert!(
            res.obligations_proved_safe >= 2,
            "both byte indexes must be proved: {:?}",
            res.findings
        );
        assert!(
            !oob.iter().any(|f| f.message.contains("^")),
            "a byte xor index into a 256-byte table is in range: {:?}",
            oob
        );
        // A 128-element table, a signed `sbyte` index and an array of unknown length stay
        // findings — only unsigned `byte` bounds an index at 255.
        assert_eq!(oob.len(), 3, "expected 3 findings, got: {:?}", oob);
    }

    #[test]
    fn test_for_loop_neq_bound() {
        let src = r#"
        public class Test {
            public void SafeStep(int[] arr) {
                for (var i = 0; i != arr.Length; i++) {
                    arr[i] = 0;
                }
            }

            public void SafeReversed(int[] arr) {
                for (var i = 0; arr.Length != i; i++) {
                    arr[i] = 0;
                }
            }

            public void UnsafeStep(int[] arr) {
                for (var i = 0; i != arr.Length; i += 2) {
                    arr[i] = 0;
                }
            }

            public void UnsafeBody(int[] arr) {
                for (var i = 0; i != arr.Length; i++) {
                    i = i + 5;
                    arr[i] = 0;
                }
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let oob: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-index-out-of-range")
            .collect();
        // Only the two unsafe loops keep a finding; a step of 2 or a write to `i` inside
        // the body can jump past the length, so `i != len` proves nothing there.
        assert_eq!(oob.len(), 2, "expected 2 findings, got: {:?}", oob);
    }

    #[test]
    fn test_null_reference_safe() {
        let src = r#"
        public class Test {
            class Node { public int Val; }

            public int SafeIf(Node n) {
                if (n != null) {
                    return n.Val;
                }
                return 0;
            }

            public int SafeGuardReturn(Node n) {
                if (n == null) return 0;
                return n.Val;
            }

            public int SafeNullConditional(Node? n) {
                return n?.Val ?? 0;
            }

            public int SafeNew() {
                Node n = new Node();
                return n.Val;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let null_findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-null-reference")
            .collect();
        assert!(
            null_findings.is_empty(),
            "expected no null findings, got: {:?}",
            null_findings
        );
        assert!(res.obligations_proved_safe > 0);
    }

    #[test]
    fn test_index_out_of_range_vulnerable() {
        let src = r#"
        public class Test {
            public int BadNeg(int[] arr) {
                return arr[-1];
            }

            public int BadParam(int[] arr, int i) {
                return arr[i];
            }

            public int BadSize() {
                int[] arr = new int[5];
                return arr[10];
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-index-out-of-range")
            .collect();
        assert_eq!(findings.len(), 3, "expected 3 index findings");
        assert!(findings.iter().any(|f| f.verdict == "proved-defect"));
    }

    #[test]
    fn test_index_out_of_range_safe() {
        let src = r#"
        public class Test {
            public int SafeForLoop(int[] arr) {
                int sum = 0;
                for (int i = 0; i < arr.Length; i++) {
                    sum += arr[i];
                }
                return sum;
            }

            public int SafeGuarded(int[] arr, int i) {
                if (i < arr.Length) {
                    return arr[i];
                }
                return 0;
            }

            public int SafeKnownSize() {
                int[] arr = new int[5];
                return arr[2];
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-index-out-of-range")
            .collect();
        assert!(
            findings.is_empty(),
            "expected no index findings, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_span_oob_vulnerable() {
        let src = r#"
        public class Test {
            public int BadSpanIndex(Span<int> span, int i) {
                return span[i];
            }

            public Span<byte> BadSpanSlice(ReadOnlySpan<byte> spanBytes, int start) {
                return spanBytes.Slice(start);
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-span-oob")
            .collect();
        assert_eq!(findings.len(), 2, "expected 2 span findings");
    }

    #[test]
    fn test_span_oob_safe() {
        let src = r#"
        public class Test {
            public int SafeSpanLoop(Span<int> span) {
                int sum = 0;
                for (int i = 0; i < span.Length; i++) {
                    sum += span[i];
                }
                return sum;
            }

            public int SafeSpanGuarded(Span<int> span, int i) {
                if (i < span.Length) {
                    return span[i];
                }
                return 0;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-span-oob")
            .collect();
        assert!(
            findings.is_empty(),
            "expected no span findings, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_div_by_zero_vulnerable() {
        let src = r#"
        public class Test {
            public int BadConst(int x) {
                return x / 0;
            }

            public int BadVar(int a, int b) {
                return a / b;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-div-by-zero")
            .collect();
        assert_eq!(findings.len(), 2, "expected 2 div-by-zero findings");
        assert!(findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    #[test]
    fn test_div_by_zero_safe() {
        let src = r#"
        public class Test {
            public int SafeConst(int x) {
                return x / 2;
            }

            public int SafeGuarded(int a, int b) {
                if (b != 0) {
                    return a / b;
                }
                return 0;
            }

            public int SafeGuardReturn(int a, int b) {
                if (b == 0) return 0;
                return a / b;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-div-by-zero")
            .collect();
        assert!(
            findings.is_empty(),
            "expected no div findings, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_invalid_cast_vulnerable() {
        let src = r#"
        public class Test {
            public string BadCast(object obj) {
                return (string)obj;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-invalid-cast")
            .collect();
        assert_eq!(findings.len(), 1, "expected 1 cast finding");
    }

    #[test]
    fn test_invalid_cast_safe() {
        let src = r#"
        public class Test {
            public string SafeIs(object obj) {
                if (obj is string) {
                    return (string)obj;
                }
                return "";
            }

            public int SafeNumericCast(double d) {
                return (int)d;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.cs");
        let res = verifier.verify_unit(&unit);
        let findings: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "cs-invalid-cast")
            .collect();
        assert!(
            findings.is_empty(),
            "expected no cast findings, got: {:?}",
            findings
        );
    }

    #[test]
    fn test_audit_path_csharp_cases() {
        let path = Path::new("tests/csharp_cases");
        let audit = audit_path(path).expect("audit_path failed");
        assert_eq!(audit.files_scanned, 2);
        assert_eq!(audit.files_unparsed, 0);
        assert!(audit.functions_lowered >= 10);
        assert!(audit.obligations_total > 0);
        assert!(audit.obligations_proved_safe > 0);
        assert!(!audit.findings.is_empty());

        let vuln_findings: Vec<_> = audit
            .findings
            .iter()
            .filter(|f| f.file.contains("VulnCases.cs"))
            .collect();
        assert!(
            vuln_findings.iter().any(|f| f.class == "cs-null-reference"),
            "expected cs-null-reference findings in VulnCases"
        );
        assert!(
            vuln_findings.iter().any(|f| f.class == "cs-index-out-of-range"),
            "expected cs-index-out-of-range findings in VulnCases"
        );
        assert!(
            vuln_findings.iter().any(|f| f.class == "cs-span-oob"),
            "expected cs-span-oob findings in VulnCases"
        );
        assert!(
            vuln_findings.iter().any(|f| f.class == "cs-div-by-zero"),
            "expected cs-div-by-zero findings in VulnCases"
        );
        assert!(
            vuln_findings.iter().any(|f| f.class == "cs-invalid-cast"),
            "expected cs-invalid-cast findings in VulnCases"
        );

        let safe_findings: Vec<_> = audit
            .findings
            .iter()
            .filter(|f| f.file.contains("SafeCases.cs"))
            .collect();
        assert!(
            safe_findings.is_empty(),
            "expected 0 findings in SafeCases, got: {:?}",
            safe_findings
        );
    }

    #[test]
    fn test_vir_smt_discharge_in_csharp() {
        let safe_src = r#"
        public class BoundedSafeCs {
            public int SafeAll(int[] arr, Span<int> span, int i, int start, int d) {
                if (arr == null) {
                    return 0;
                }
                int[] fixedArr = new int[5];
                int sum = 0;
                if (i >= 0 && i < 3) {
                    sum += fixedArr[i + 2];
                }
                if (i >= 0 && i < arr.Length) {
                    sum += arr[i];
                }
                if (i < arr.Length) {
                    sum += arr[i];
                }
                Span<int> sp = new int[5];
                if (i >= 0 && i < 4) {
                    sum += sp[i + 1];
                }
                if (start >= 0 && start <= 3) {
                    var sub1 = sp.Slice(start, 2);
                    sum += sub1.Length;
                }
                if (i >= 0 && i <= span.Length) {
                    var sub2 = span.Slice(i);
                    sum += sub2.Length;
                }
                if (d >= 1 && d <= 8) {
                    sum += 100 / d;
                }
                if (d != 0) {
                    sum += 42 / d;
                }
                if (1 == 1) {
                    return sum;
                } else {
                    return -1;
                }
            }
        }
        "#;

        let safe_unit = parser::parse(safe_src).expect("safe C# parse failed");
        let lowered_vir = lower::lower_unit_to_vir(&safe_unit);
        assert!(
            !lowered_vir.is_empty(),
            "expected C# unit lowered to VirFunction"
        );
        let mut safe_verifier = lower::Verifier::new("BoundedSafe.cs");
        let safe_res = safe_verifier.verify_unit(&safe_unit);
        assert!(
            !safe_res.vir_functions.is_empty(),
            "expected Verifier to record optimized VirFunction list"
        );
        assert!(
            safe_res.vir_functions[0]
                .blocks
                .iter()
                .all(|b| !b.label.starts_with("if_else")),
            "expected optimize_function to prune constant false else block, got blocks: {:?}",
            safe_res.vir_functions[0]
                .blocks
                .iter()
                .map(|b| &b.label)
                .collect::<Vec<_>>()
        );
        assert!(
            safe_res.findings.is_empty(),
            "expected zero findings on bounded safe C# code, got: {:?}",
            safe_res.findings
        );
        assert!(
            safe_res.obligations_proved_safe >= 6,
            "expected bounded C# obligations proved safe, got {}",
            safe_res.obligations_proved_safe
        );

        let vuln_src = r#"
        public class BoundedVulnCs {
            public void LoopOob() {
                int[] fixedArr = new int[5];
                for (int i = 0; i <= 5; i++) {
                    fixedArr[i] = i;
                }
            }

            public int BoundedNegativeArrayIndex(int[] arr, int i) {
                if (i >= -1 && i < arr.Length) {
                    return arr[i];
                }
                return 0;
            }

            public int BoundedSpanIndexOob(int i) {
                Span<int> sp = new int[5];
                if (i >= 0 && i <= 5) {
                    return sp[i];
                }
                return 0;
            }

            public int BoundedSpanSliceOob(int start) {
                Span<int> sp = new int[5];
                if (start >= 0 && start <= 4) {
                    var s = sp.Slice(start, 2);
                    return s.Length;
                }
                return 0;
            }

            public int BoundedDivZero(int d, int x) {
                int acc = 0;
                if (d >= -1 && d <= 3) {
                    acc += 100 / d;
                }
                if (x >= 2 && x <= 6) {
                    acc += 100 / (x - 4);
                }
                return acc;
            }

            public int Unconstrained(int[] arr, Span<int> span, int idx, int div) {
                return arr[idx] + span[idx] + (10 / div);
            }
        }
        "#;

        let vuln_unit = parser::parse(vuln_src).expect("vuln C# parse failed");
        let mut vuln_verifier = lower::Verifier::new("BoundedVuln.cs");
        let vuln_res = vuln_verifier.verify_unit(&vuln_unit);

        let arr_oob: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.class == "cs-index-out-of-range" && f.verdict == "proved-defect")
            .collect();
        assert!(
            arr_oob
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("i=5")),
            "expected Z3 witness i=5 for cs-index-out-of-range loop, got: {:?}",
            vuln_res.findings
        );
        assert!(
            arr_oob
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("i=-1")),
            "expected Z3 witness i=-1 for cs-index-out-of-range lower bound, got: {:?}",
            vuln_res.findings
        );

        let span_oob: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.class == "cs-span-oob" && f.verdict == "proved-defect")
            .collect();
        assert!(
            span_oob
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("i=5")),
            "expected Z3 witness i=5 for cs-span-oob indexing, got: {:?}",
            vuln_res.findings
        );
        assert!(
            span_oob
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("start=4")),
            "expected Z3 witness start=4 for cs-span-oob slicing, got: {:?}",
            vuln_res.findings
        );

        let div_zero: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.class == "cs-div-by-zero" && f.verdict == "proved-defect")
            .collect();
        assert!(
            div_zero
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("d=0")),
            "expected Z3 witness d=0 for cs-div-by-zero, got: {:?}",
            vuln_res.findings
        );
        assert!(
            div_zero
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("x=4")),
            "expected Z3 witness x=4 for cs-div-by-zero (x - 4), got: {:?}",
            vuln_res.findings
        );

        let unconstrained_possible: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.verdict == "possible-defect" && !f.message.contains("[Z3 witness:"))
            .collect();
        assert!(
            unconstrained_possible.len() >= 3,
            "expected unconstrained array, span, and div checks to remain possible-defect, got: {:?}",
            vuln_res.findings
        );
    }

    #[test]
    fn test_csharp_interproc_bv_and_field_nullability() {
        let safe_src = r#"
using System;

public class Node {
    public string Name { get; set; }
    public int Value;
}

public class Service {
    private Node? _node;
    public Node? Current { get; set; }

    static int Mask7(int x) {
        return x & 7;
    }

    static int NonZeroPositive(int x) {
        if (x > 0) return x;
        return 1;
    }

    static bool IsValidIndex(int i) {
        return i >= 0 && i < 8;
    }

    public int SafeBitwise(int x) {
        int[] arr = new int[8];
        int a = arr[x & 7];
        int b = arr[(x & 3) | 1];
        int c = arr[(x & 0xFF) >> 5];
        return a + b + c;
    }

    public int SafeInterproc(int x, int i) {
        int[] arr = new int[8];
        int m = Mask7(x);
        int a = arr[m];
        int d = 100 / NonZeroPositive(x);
        int g = 0;
        if (IsValidIndex(i)) {
            g = arr[i];
        }
        return a + d + g;
    }

    public int SafeFieldAndProperty(Node obj, string? s, string? ws) {
        int total = 0;
        if (this._node != null) {
            total += _node.Value;
        }
        if (obj.Name != null) {
            total += obj.Name.Length;
        }
        ArgumentNullException.ThrowIfNull(Current);
        total += Current.Value;
        if (!string.IsNullOrEmpty(s)) {
            total += s.Length;
        }
        if (!string.IsNullOrWhiteSpace(ws)) {
            total += ws.Length;
        }
        if (this._node is not null) {
            total += this._node.Value;
        }
        return total;
    }
}
"#;

        let safe_unit = parser::parse(safe_src).expect("safe C# parse failed");
        let mut safe_verifier = lower::Verifier::new("InterprocBvNullSafe.cs");
        let safe_res = safe_verifier.verify_unit(&safe_unit);
        assert!(
            safe_res.findings.is_empty(),
            "expected zero findings for safe interproc/bv/field cases, got: {:?}",
            safe_res.findings
        );
        assert!(
            safe_res.obligations_proved_safe >= 10,
            "expected >= 10 proved safe obligations, got {}",
            safe_res.obligations_proved_safe
        );

        let vuln_src = r#"
using System;

public class Node {
    public int Value;
}

public class VulnService {
    private Node? _node;

    public int UnsafeBitwiseOob(int x) {
        int[] arr = new int[4];
        return arr[x & 7];
    }

    public int UnsafeFieldDeref() {
        return this._node.Value;
    }
}
"#;

        let vuln_unit = parser::parse(vuln_src).expect("vuln C# parse failed");
        let mut vuln_verifier = lower::Verifier::new("InterprocBvNullVuln.cs");
        let vuln_res = vuln_verifier.verify_unit(&vuln_unit);
        assert!(
            vuln_res.findings.iter().any(|f| {
                f.class == "cs-index-out-of-range"
                    && f.verdict == "proved-defect"
                    && f.message.contains("[Z3 witness:")
            }),
            "expected Z3 witness for unsafe bitwise OOB `arr[x & 7]` on int[4], got: {:?}",
            vuln_res.findings
        );
        assert!(
            vuln_res.findings.iter().any(|f| {
                f.class == "cs-null-reference" && f.message.contains("this._node")
            }),
            "expected cs-null-reference for unguarded nullable field `this._node`, got: {:?}",
            vuln_res.findings
        );
    }
}
