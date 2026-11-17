#![allow(dead_code, unused_variables, unused_imports, private_interfaces)]

//! Java source language frontend for Keller-VIR formal verification.
//!
//! Provides static verification of 5 critical defect classes in Java:
//! 1. `java-npe`: Null pointer dereferences without null check.
//! 2. `java-array-oob`: Array indexing without bounds check.
//! 3. `java-div-by-zero`: Integer division/modulo by zero without guard.
//! 4. `java-class-cast`: Downcast without preceding instanceof guard.
//! 5. `java-negative-array-size`: Array creation with potentially negative dimension.

pub mod ast;
pub mod lower;
pub mod parser;

use std::fs;
use std::path::Path;

/// Audit a path (.java file or directory containing .java files) in audit-only mode.
pub fn audit_path(path: &Path) -> Result<crate::langaudit::LangAudit, String> {
    let mut audit = crate::langaudit::LangAudit::new("java", path);
    let files = crate::langaudit::collect_files(path, &["java"]);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_npe_vulnerable() {
        let src = r#"
        public class Test {
            static class Node { int val; }

            public int badParam(Node n) {
                return n.val;
            }

            public int badNull() {
                Node n = null;
                return n.val;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let npe_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-npe").collect();
        assert!(!npe_findings.is_empty(), "expected NPE findings");
        assert!(npe_findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(npe_findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    #[test]
    fn test_npe_safe() {
        let src = r#"
        public class Test {
            static class Node { int val; }

            public int safeGuardIf(Node n) {
                if (n != null) {
                    return n.val;
                }
                return 0;
            }

            public int safeGuardReturn(Node n) {
                if (n == null) {
                    return 0;
                }
                return n.val;
            }

            public int safeNew() {
                Node n = new Node();
                return n.val;
            }

            public int safeThis() {
                return this.hashCode();
            }

            public int safeStatic() {
                return Math.max(1, 2);
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let npe_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-npe").collect();
        assert!(npe_findings.is_empty(), "expected no NPE findings in safe code");
        assert!(res.obligations_proved_safe > 0);
    }

    #[test]
    fn test_type_parameter_cast_is_erased() {
        let src = r#"
        public class Gen<T> {
            public T pick(Object o) {
                return (T) o;
            }

            public String named(Object o) {
                return (String) o;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Gen.java");
        let res = verifier.verify_unit(&unit);
        let casts: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "java-class-cast")
            .collect();
        // The erased cast to `T` cannot throw; the unguarded `(String)` cast still can.
        assert_eq!(casts.len(), 1, "findings: {:?}", res.findings);
        assert!(casts[0].message.contains("String"));
    }

    #[test]
    fn test_element_store_keeps_array_facts() {
        let src = r#"
        public class Store {
            public int insideFrame() {
                int[] a = new int[4];
                a[0] = 1;
                return a[3];
            }

            public int beyondFrame() {
                int[] b = new int[4];
                b[0] = 1;
                return b[10];
            }

            public int nullArray() {
                int[] c = null;
                c[0] = 1;
                return 0;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Store.java");
        let res = verifier.verify_unit(&unit);
        let oob: Vec<_> = res
            .findings
            .iter()
            .filter(|f| f.class == "java-array-oob")
            .collect();
        // The element store did not erase the known size 4: `a[3]` is in bounds and no
        // longer a finding, while the out-of-frame `b[10]` stays a proved defect.
        assert!(
            oob.iter().all(|f| f.line != 8),
            "a[3] inside the frame must not be reported: {:?}",
            res.findings
        );
        assert!(
            oob.iter()
                .any(|f| f.verdict == "proved-defect" && f.line == 12),
            "b[10] stays a proved defect: {:?}",
            res.findings
        );
        assert!(
            res.findings
                .iter()
                .any(|f| f.class == "java-npe" && f.verdict == "proved-defect"),
            "the null array element store must stay a finding: {:?}",
            res.findings
        );
    }

    #[test]
    fn test_array_oob_vulnerable() {
        let src = r#"
        public class Test {
            public int badNegative(int[] arr) {
                return arr[-1];
            }

            public int badUnchecked(int[] arr, int i) {
                return arr[i];
            }

            public int badConstExceed() {
                int[] arr = new int[5];
                return arr[10];
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let oob_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-array-oob").collect();
        assert!(!oob_findings.is_empty(), "expected array OOB findings");
        assert!(oob_findings.iter().any(|f| f.verdict == "proved-defect"));
    }

    #[test]
    fn test_array_oob_safe() {
        let src = r#"
        public class Test {
            public int safeForLoop(int[] arr) {
                int sum = 0;
                for (int i = 0; i < arr.length; i++) {
                    sum += arr[i];
                }
                return sum;
            }

            public int safeGuarded(int[] arr, int i) {
                if (i >= 0 && i < arr.length) {
                    return arr[i];
                }
                return -1;
            }

            public int safeConst() {
                int[] arr = new int[5];
                return arr[2];
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let oob_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-array-oob").collect();
        assert!(oob_findings.is_empty(), "expected no array OOB findings in safe code");
        assert!(res.obligations_proved_safe > 0);
    }

    #[test]
    fn test_div_by_zero_vulnerable() {
        let src = r#"
        public class Test {
            public int badConst(int x) {
                return x / 0;
            }

            public int badMod(int x) {
                return x % 0;
            }

            public int badVar(int a, int b) {
                return a / b;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let div_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-div-by-zero").collect();
        assert!(!div_findings.is_empty(), "expected div-by-zero findings");
        assert!(div_findings.iter().any(|f| f.verdict == "proved-defect"));
    }

    #[test]
    fn test_div_by_zero_safe() {
        let src = r#"
        public class Test {
            public int safeConst(int x) {
                return x / 2;
            }

            public int safeGuarded(int a, int b) {
                if (b != 0) {
                    return a / b;
                }
                return 0;
            }

            public int safeGuardReturn(int a, int b) {
                if (b == 0) {
                    return 0;
                }
                return a / b;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let div_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-div-by-zero").collect();
        assert!(div_findings.is_empty(), "expected no div-by-zero findings in safe code");
        assert!(res.obligations_proved_safe > 0);
    }

    #[test]
    fn test_class_cast_vulnerable() {
        let src = r#"
        public class Test {
            public String badCast(Object obj) {
                return (String) obj;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let cast_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-class-cast").collect();
        assert!(!cast_findings.is_empty(), "expected class-cast findings");
    }

    #[test]
    fn test_class_cast_safe() {
        let src = r#"
        public class Test {
            public String safeCastIf(Object obj) {
                if (obj instanceof String) {
                    return (String) obj;
                }
                return "";
            }

            public Object safeUpcast(String s) {
                return (Object) s;
            }

            public int safePrimitiveCast(double d) {
                return (int) d;
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let cast_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-class-cast").collect();
        assert!(cast_findings.is_empty(), "expected no class-cast findings in safe code");
        assert!(res.obligations_proved_safe > 0);
    }

    #[test]
    fn test_negative_array_size_vulnerable() {
        let src = r#"
        public class Test {
            public int[] badConst() {
                return new int[-5];
            }

            public int[] badVar(int n) {
                return new int[n];
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let size_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-negative-array-size").collect();
        assert!(!size_findings.is_empty(), "expected negative-array-size findings");
        assert!(size_findings.iter().any(|f| f.verdict == "proved-defect"));
    }

    #[test]
    fn test_negative_array_size_safe() {
        let src = r#"
        public class Test {
            public int[] safeConst() {
                return new int[10];
            }

            public int[] safeZero() {
                return new int[0];
            }

            public int[] safeGuarded(int n) {
                if (n >= 0) {
                    return new int[n];
                }
                return new int[0];
            }

            public int[] safeGuardReturn(int n) {
                if (n < 0) {
                    return new int[0];
                }
                return new int[n];
            }

            public int[] safeFromLength(int[] arr) {
                return new int[arr.length];
            }
        }
        "#;
        let unit = parser::parse(src).expect("parse failed");
        let mut verifier = lower::Verifier::new("Test.java");
        let res = verifier.verify_unit(&unit);
        let size_findings: Vec<_> = res.findings.iter().filter(|f| f.class == "java-negative-array-size").collect();
        assert!(size_findings.is_empty(), "expected no negative-array-size findings in safe code");
        assert!(res.obligations_proved_safe > 0);
    }

    #[test]
    fn test_audit_path_on_java_cases() {
        let cases_dir = Path::new("tests/java_cases");
        let audit = audit_path(cases_dir).expect("audit_path failed");
        assert_eq!(audit.files_scanned, 2);
        assert_eq!(audit.files_unparsed, 0);
        assert!(audit.functions_lowered > 0);
        assert!(audit.obligations_total > 0);
        assert!(audit.obligations_proved_safe > 0);

        let safe_findings: Vec<_> = audit
            .findings
            .iter()
            .filter(|f| f.file.ends_with("SafeCases.java"))
            .collect();
        assert!(
            safe_findings.is_empty(),
            "expected 0 findings in SafeCases.java, got: {:#?}",
            safe_findings
        );

        let vuln_findings: Vec<_> = audit
            .findings
            .iter()
            .filter(|f| f.file.ends_with("VulnCases.java"))
            .collect();
        assert!(
            !vuln_findings.is_empty(),
            "expected findings in VulnCases.java"
        );

        let classes: std::collections::HashSet<_> =
            vuln_findings.iter().map(|f| f.class.as_str()).collect();
        assert!(classes.contains("java-npe"));
        assert!(classes.contains("java-array-oob"));
        assert!(classes.contains("java-div-by-zero"));
        assert!(classes.contains("java-class-cast"));
        assert!(classes.contains("java-negative-array-size"));
    }

    #[test]
    fn test_vir_smt_discharge_in_java() {
        let safe_src = r#"
        public class BoundedSafe {
            public int safeOobAndDiv(int[] arr, int i, int n, int d) {
                if (arr == null) {
                    return 0;
                }
                int[] fixed = new int[5];
                int sum = 0;
                if (i >= 0 && i < 3) {
                    sum += fixed[i + 2];
                }
                if (i >= 0 && i < arr.length) {
                    sum += arr[i];
                }
                if (n >= 0 && n <= 10) {
                    int[] sized = new int[n];
                    sum += sized.length;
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

        let safe_unit = parser::parse(safe_src).expect("safe parse failed");
        let mut safe_verifier = lower::Verifier::new("BoundedSafe.java");
        let safe_res = safe_verifier.verify_unit(&safe_unit);
        assert!(
            !safe_res.vir_functions.is_empty(),
            "expected Java methods lowered to VirFunction"
        );
        // Constant branch `1 == 1` should fold to Goto and eliminate unreachable else block
        assert!(
            safe_res.vir_functions[0]
                .blocks
                .iter()
                .all(|b| !b.label.starts_with("if_else")),
            "expected VirFunction CFG to eliminate unreachable else block via optimize_function, got blocks: {:?}",
            safe_res.vir_functions[0]
                .blocks
                .iter()
                .map(|b| &b.label)
                .collect::<Vec<_>>()
        );
        assert!(
            safe_res.findings.is_empty(),
            "expected zero findings on bounded safe Java code, got: {:?}",
            safe_res.findings
        );
        assert!(
            safe_res.obligations_proved_safe >= 5,
            "expected bounded obligations proved safe, got {}",
            safe_res.obligations_proved_safe
        );

        let vuln_src = r#"
        public class BoundedVuln {
            public void boundedOobLoop(int[] arr) {
                int[] fixed = new int[5];
                for (int i = 0; i <= 5; i++) {
                    fixed[i] = i;
                }
            }

            public int boundedNegativeIndex(int[] arr, int i) {
                if (i >= -1 && i < arr.length) {
                    return arr[i];
                }
                return 0;
            }

            public int[] boundedNegArraySize(int n) {
                if (n >= -2 && n <= 5) {
                    return new int[n];
                }
                return new int[0];
            }

            public int boundedDivZero(int d, int x) {
                int acc = 0;
                if (d >= -1 && d <= 3) {
                    acc += 100 / d;
                }
                if (x >= 2 && x <= 6) {
                    acc += 100 / (x - 4);
                }
                return acc;
            }

            public int unconstrained(int[] arr, int idx, int div, int sz) {
                int[] tmp = new int[sz];
                return arr[idx] + (10 / div) + tmp.length;
            }
        }
        "#;

        let vuln_unit = parser::parse(vuln_src).expect("vuln parse failed");
        let mut vuln_verifier = lower::Verifier::new("BoundedVuln.java");
        let vuln_res = vuln_verifier.verify_unit(&vuln_unit);

        let oob_loop: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.class == "java-array-oob" && f.verdict == "proved-defect")
            .collect();
        assert!(
            oob_loop
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("i=5")),
            "expected Z3 witness for loop OOB i=5, got: {:?}",
            vuln_res.findings
        );
        assert!(
            oob_loop
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("i=-1")),
            "expected Z3 witness for bounded negative OOB i=-1, got: {:?}",
            vuln_res.findings
        );

        let neg_sz: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.class == "java-negative-array-size" && f.verdict == "proved-defect")
            .collect();
        assert!(
            neg_sz
                .iter()
                .any(|f| f.message.contains("[Z3 witness:")),
            "expected Z3 witness for bounded negative array size, got: {:?}",
            vuln_res.findings
        );

        let div_zero: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.class == "java-div-by-zero" && f.verdict == "proved-defect")
            .collect();
        assert!(
            div_zero
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("d=0")),
            "expected Z3 witness d=0 for bounded div-by-zero, got: {:?}",
            vuln_res.findings
        );
        assert!(
            div_zero
                .iter()
                .any(|f| f.message.contains("[Z3 witness:") && f.message.contains("x=4")),
            "expected Z3 witness x=4 for bounded arithmetic divisor (x - 4), got: {:?}",
            vuln_res.findings
        );

        // Unconstrained parameters must stay possible-defect without Z3 witness
        let unconstrained_possible: Vec<_> = vuln_res
            .findings
            .iter()
            .filter(|f| f.verdict == "possible-defect" && !f.message.contains("[Z3 witness:"))
            .collect();
        assert!(
            unconstrained_possible.len() >= 3,
            "expected unconstrained oob, div, and neg-array-size to stay possible-defect, got: {:?}",
            vuln_res.findings
        );
    }

    #[test]
    fn test_java_interproc_bv_and_field_nullability() {
        let safe_src = r#"
        import java.util.Objects;

        public class Holder {
            public String text;
            public int len = 4;
            public int[] data = new int[8];

            public Holder(String t) {
                this.text = Objects.requireNonNull(t);
            }
        }

        public class InterprocBvFieldSafe {
            private final String greeting = "hello";
            private final int[] table;
            private final int cap;
            private String dynamicField;

            public InterprocBvFieldSafe() {
                this.table = new int[8];
                this.cap = 8;
            }

            public static int clamp(int x) {
                if (x < 0) {
                    return 0;
                }
                if (x > 7) {
                    return 7;
                }
                return x;
            }

            public static int safeDivisor(int d) {
                if (d <= 0) {
                    return 1;
                }
                if (d > 16) {
                    return 16;
                }
                return d;
            }

            public static boolean isValidIdx(int i) {
                return i >= 0 && i < 8;
            }

            public static boolean isValidForArray(int i, int[] a) {
                if (a != null && i >= 0 && i < a.length) {
                    return true;
                }
                return false;
            }

            public int verifyAll(Holder h, int x, int i, int[] extArr) {
                int[] arr = new int[8];
                int idx = clamp(x);
                int acc = arr[idx] + this.table[clamp(x)];

                int div = safeDivisor(x);
                acc += 100 / div;
                acc += 100 / safeDivisor(i);

                if (isValidIdx(i)) {
                    acc += arr[i];
                    acc += this.table[i];
                }

                if (isValidForArray(i, extArr)) {
                    acc += extArr[i];
                }

                // Bitwise QF_BV obligations
                acc += arr[x & 7];
                acc += this.table[(x >>> 2) & 7];
                acc += 100 / ((x & 7) | 1);
                if (x >= 0 && x <= 1) {
                    acc += arr[(x << 2) ^ 1];
                }

                // Initialized class fields (declaration & constructor)
                acc += this.greeting.length();
                acc += greeting.length();
                if (i >= 0 && i < this.cap) {
                    acc += this.table[i];
                }

                // Field null checks on this.field and obj.field + obj.len interval
                if (this.dynamicField != null) {
                    acc += this.dynamicField.length();
                }
                if (h != null && h.text != null) {
                    acc += h.text.length();
                }
                if (h != null && h.data != null && h.len > 0 && h.len <= 4 && i >= 0 && i < h.len) {
                    if (h.data.length >= 4) {
                        acc += h.data[i];
                    }
                }

                Holder localHolder = new Holder("ok");
                acc += localHolder.text.length();
                if (i >= 0 && i < localHolder.len) {
                    acc += localHolder.data[i];
                }

                Objects.requireNonNull(this.dynamicField);
                acc += this.dynamicField.length();

                return acc;
            }
        }
        "#;

        let safe_unit = parser::parse(safe_src).expect("safe parse failed");
        let mut safe_verifier = lower::Verifier::new("InterprocBvFieldSafe.java");
        let safe_res = safe_verifier.verify_unit(&safe_unit);
        assert!(
            safe_res.findings.is_empty(),
            "expected 0 findings on safe interproc + QF_BV + field nullability Java code, got: {:#?}",
            safe_res.findings
        );
        assert!(
            safe_res.obligations_proved_safe >= 15,
            "expected >= 15 obligations proved safe, got {}",
            safe_res.obligations_proved_safe
        );

        // Verify genuine defects on bitwise mask overflow and unguarded null field are caught
        let vuln_src = r#"
        public class InterprocBvFieldVuln {
            private String uninit;

            public int badMaskAndField(int x) {
                int[] arr = new int[8];
                int a = arr[x & 15];
                return a + this.uninit.length();
            }
        }
        "#;
        let vuln_unit = parser::parse(vuln_src).expect("vuln parse failed");
        let mut vuln_verifier = lower::Verifier::new("InterprocBvFieldVuln.java");
        let vuln_res = vuln_verifier.verify_unit(&vuln_unit);
        assert!(
            vuln_res
                .findings
                .iter()
                .any(|f| f.class == "java-array-oob" && f.verdict == "proved-defect"),
            "expected proved-defect java-array-oob for arr[x & 15] on length 8, got: {:#?}",
            vuln_res.findings
        );
    }
}
