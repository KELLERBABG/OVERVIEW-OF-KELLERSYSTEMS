#![allow(dead_code, unused_variables, unused_imports)]

//! TypeScript and modern JavaScript frontend engine for Keller Verify.
//!
//! Provides static verification and obligation tracking for 6 defect classes:
//! 1. `ts-null-undefined-deref`
//! 2. `ts-type-error-call`
//! 3. `ts-array-oob`
//! 4. `ts-nan-propagation`
//! 5. `ts-prototype-pollution`
//! 6. `ts-div-by-zero`

pub mod ast;
pub mod lower;
pub mod parser;

use std::fs;
use std::path::Path;

/// Audit a path (.ts / .js file or directory containing TypeScript/JavaScript files) in audit-only mode.
pub fn audit_path(path: &Path) -> Result<crate::langaudit::LangAudit, String> {
    let mut audit = crate::langaudit::LangAudit::new("ts", path);
    let files = crate::langaudit::collect_files(
        path,
        &["ts", "js", "tsx", "jsx", "mts", "cts", "mjs", "cjs"],
    );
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
        match parser::parse(&src, &file_str) {
            Ok(source_file) => {
                let mut verifier = lower::Verifier::new(&file_str);
                verifier.verify_source_file(&source_file);
                let _vir_functions = &verifier.vir_functions;
                audit.functions_lowered += verifier.functions_lowered;
                audit.obligations_total += verifier.obligations_total;
                audit.obligations_proved_safe += verifier.obligations_proved_safe;
                audit.findings.extend(verifier.findings);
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
    fn test_null_undefined_deref_vulnerable() {
        let src = r#"
        function badNullDeref(node: any) {
            return node.value;
        }

        function badExplicitNull() {
            let x = null;
            return x.foo();
        }

        function badExplicitUndefined() {
            let y = undefined;
            return y.bar;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let null_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref")
            .collect();
        assert!(!null_findings.is_empty(), "expected null deref findings");
        assert!(null_findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(null_findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    fn count_of(src: &str, class: &str) -> (usize, Vec<(usize, String)>) {
        let file = parser::parse(src, "probe.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("probe.ts");
        verifier.verify_source_file(&file);
        let hits: Vec<(usize, String)> = verifier
            .findings
            .iter()
            .filter(|f| f.class == class)
            .map(|f| (f.line, f.message.clone()))
            .collect();
        (hits.len(), hits)
    }

    #[test]
    fn test_callback_params_are_typed_from_the_callee_signature() {
        // `handler: Handler` with `type Handler = (req: Req, res: Res) => void` is what TypeScript
        // uses to type the arrow's parameters; the frontend must do the same.
        let typed = r#"
        type Handler = (req: Req, res: Res) => void;

        function listen(handler: Handler) {
            return handler;
        }

        function caller() {
            listen((req, res) => {
                res.end();
            });
        }
        "#;
        let (n, hits) = count_of(typed, "ts-null-undefined-deref");
        assert_eq!(n, 0, "callback params are typed by the signature, got: {:?}", hits);

        // Counter-probe: an untyped callback parameter stays a finding.
        let untyped = r#"
        function untyped(handler: any) {
            return handler;
        }

        function caller2() {
            untyped((req, res) => {
                res.end();
            });
        }
        "#;
        let (n2, hits2) = count_of(untyped, "ts-null-undefined-deref");
        assert!(n2 >= 1, "untyped callback params stay findings, got: {:?}", hits2);
    }

    #[test]
    fn test_plus_assign_with_string_operand_is_concatenation() {
        let concat = r#"
        function concat(s: any, k: number) {
            s += `x${k}`;
            return s;
        }
        "#;
        let (n, hits) = count_of(concat, "ts-nan-propagation");
        assert_eq!(n, 0, "string concatenation is not NaN, got: {:?}", hits);

        let arithmetic = r#"
        function add(a: any, b: any) {
            a += b;
            return a;
        }
        "#;
        let (n2, hits2) = count_of(arithmetic, "ts-nan-propagation");
        assert!(n2 >= 1, "unverified addition stays a finding, got: {:?}", hits2);
    }

    #[test]
    fn test_promise_executor_params_are_callable() {
        let src = r#"
        function make(): Promise<number> {
            return new Promise((resolve, reject) => {
                resolve(1);
            });
        }
        "#;
        let (n, hits) = count_of(src, "ts-type-error-call");
        assert_eq!(n, 0, "the executor receives two functions, got: {:?}", hits);

        let unverified = r#"
        function caller(fn: any) {
            fn(1);
        }
        "#;
        let (n2, hits2) = count_of(unverified, "ts-type-error-call");
        assert!(n2 >= 1, "an untyped callee stays a finding, got: {:?}", hits2);
    }

    #[test]
    fn test_typed_array_annotation_has_no_fixed_size() {
        let typed = r#"
        function first(): string {
            const warnings: string[] = [];
            return warnings[0];
        }
        "#;
        let (n, hits) = count_of(typed, "ts-array-oob");
        assert_eq!(n, 0, "a typed array has no tuple size, got: {:?}", hits);

        // Counter-probe: an unannotated array literal keeps its measured length.
        let literal = r#"
        function beyond() {
            const items = ['a'];
            return items[5];
        }
        "#;
        let (n2, hits2) = count_of(literal, "ts-array-oob");
        assert!(n2 >= 1, "an array literal keeps its length, got: {:?}", hits2);
    }

    #[test]
    fn test_method_call_reports_object_deref_once() {
        let src = r#"
        function oneCall(req: any) {
            return req.get();
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let derefs: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref")
            .collect();
        assert_eq!(
            derefs.len(),
            1,
            "one method call has one object deref, got: {:?}",
            derefs
        );

        // Counter-probe: distinct dereferences of a chain stay separate findings.
        let src2 = r#"
        function chain(req: any) {
            return req.a.b;
        }

        function explicitNull() {
            const x = null;
            return x.foo();
        }
        "#;
        let file2 = parser::parse(src2, "test2.ts").expect("parse failed");
        let mut v2 = lower::Verifier::new("test2.ts");
        v2.verify_source_file(&file2);
        let derefs2: Vec<_> = v2
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref")
            .collect();
        assert!(
            derefs2.len() >= 3,
            "chain and explicit null must stay findings, got: {:?}",
            derefs2
        );
        assert!(
            derefs2.iter().any(|f| f.verdict == "proved-defect"),
            "explicit null deref must stay proved, got: {:?}",
            derefs2
        );
    }

    #[test]
    fn test_null_undefined_deref_safe() {
        let src = r#"
        function safeGuard(node: any) {
            if (node !== null && node !== undefined) {
                return node.value;
            }
            return null;
        }

        function safeOptionalChaining(node: any) {
            return node?.value;
        }

        function safeNullishCoalesce(node: any) {
            const fallback = { value: 42 };
            return (node ?? fallback).value;
        }

        function safeTruthiness(node: any) {
            if (!node) return 0;
            return node.value;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let null_defects: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref" && f.verdict != "info")
            .collect();
        assert!(
            null_defects.is_empty(),
            "expected no null deref defects in safe code, got: {:?}",
            null_defects
        );
        assert!(verifier.obligations_proved_safe > 0);
    }

    #[test]
    fn test_type_error_call_vulnerable() {
        let src = r#"
        function badLiteralCall() {
            const num = 42;
            num();
        }

        function badUnverifiedParam(cb: any) {
            cb();
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let call_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-type-error-call")
            .collect();
        assert!(!call_findings.is_empty(), "expected type error call findings");
        assert!(call_findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(call_findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    #[test]
    fn test_type_error_call_safe() {
        let src = r#"
        function helper() {
            return 1;
        }

        function safeCall(cb: any) {
            helper();
            if (typeof cb === 'function') {
                cb();
            }
            cb?.();
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let call_defects: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-type-error-call" && f.verdict != "info")
            .collect();
        assert!(
            call_defects.is_empty(),
            "expected no type error call defects in safe code, got: {:?}",
            call_defects
        );
    }

    #[test]
    fn test_numeric_alias_and_field_inference() {
        let src = r#"
        class Stats {
            private size: number = 0;
            loadFactor(buckets: number): number {
                return this.size / buckets;
            }
        }
        function mid(array: number[], offset: number): number {
            const arrayLength = array.length;
            let acc = 0;
            acc = arrayLength - 1;
            acc = Math.min(offset, acc) / 2;
            return acc;
        }
        function unsafe(raw: any): number {
            let out = 0;
            out = raw - 1;
            return out;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);

        let nan: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-nan-propagation")
            .collect();
        // The `any` parameter stays an unverified NaN source ...
        assert!(
            nan.iter().any(|f| f.message.contains("raw")),
            "findings: {:?}",
            nan
        );
        // ... while `.length` aliases, `Math.*` results and `number` fields are proven numeric.
        assert!(
            nan.iter()
                .all(|f| !f.message.contains("arrayLength") && !f.message.contains("size")),
            "findings: {:?}",
            nan
        );
    }

    #[test]
    fn test_array_oob_vulnerable() {
        let src = r#"
        function badNegativeIndex(arr: number[]) {
            return arr[-1];
        }

        function badMeasuredIndex() {
            const arr = [1, 2, 3];
            let total = 0;
            for (let i = 0; i < 10; i++) {
                total += arr[i];
            }
            return total;
        }

        function noEvidence(arr: number[], i: number) {
            return arr[i];
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let oob_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-array-oob")
            .collect();
        assert!(!oob_findings.is_empty(), "expected array oob findings");
        // A literal negative index is a proved defect ...
        assert!(
            oob_findings
                .iter()
                .any(|f| f.verdict == "proved-defect" && f.message.contains("Negative array index")),
            "findings: {:?}",
            oob_findings
        );
        // ... and so is a measured loop interval that leaves a literal array (i reaches 9, size 3).
        assert!(
            oob_findings
                .iter()
                .any(|f| f.verdict == "proved-defect" && f.line == 10),
            "findings: {:?}",
            oob_findings
        );
        // An index without any measured bound is not evidence of an out-of-bounds read: in
        // JavaScript it would read `undefined`, and claiming "unbounded array access" would invent
        // the violation (counter-probe for the old behaviour, line 16).
        assert!(
            !oob_findings.iter().any(|f| f.line == 16),
            "findings: {:?}",
            oob_findings
        );
    }

    #[test]
    fn test_typed_bindings_nan_sources_and_key_types() {
        let src = r#"
        class Box { value: number = 0 }
        function typedBox(box: Box) {
            box.value = 1
            return box.value
        }
        function literalNull() {
            const nothing = null
            return nothing.value
        }
        function mathDivisor(c: number) {
            return c / Math.PI
        }
        function unguardedDivisor(c: number, d: number) {
            return c / d
        }
        function nanSource(text: string) {
            return parseFloat(text) + 1
        }
        function typedArithmetic(a: number, b: number) {
            return a * b - 1
        }
        function comparator(edges: { w: number }[]) {
            edges.sort((p, q) => p.w - q.w)
            return edges.length
        }
        function stringKey(target: object, key: string) {
            target[key] = 1
        }
        function numericKey(values: number[], idx: number) {
            values[idx] = 1
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);

        // A declared, non-nullable type is the contract: `box.value` and `edges.sort((p, q) => ...)`
        // are not null-dereference candidates ...
        let null_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref")
            .collect();
        assert!(
            !null_findings
                .iter()
                .any(|f| f.message.contains("box") || f.message.contains("'p'") || f.message.contains("'q'")),
            "findings: {:?}",
            null_findings
        );
        // ... while a literal null dereference stays a proved defect (counter-probe).
        assert!(
            null_findings
                .iter()
                .any(|f| f.verdict == "proved-defect" && f.message.contains("nothing")),
            "findings: {:?}",
            null_findings
        );

        // `Math.PI` is a language constant, never a zero divisor ...
        let div_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-div-by-zero")
            .collect();
        assert!(
            !div_findings.iter().any(|f| f.message.contains("Math.PI")),
            "findings: {:?}",
            div_findings
        );
        // ... while an unguarded parameter divisor stays a finding (counter-probe).
        assert!(
            div_findings.iter().any(|f| f.message.contains("'d'")),
            "findings: {:?}",
            div_findings
        );

        // NaN propagation needs a NaN-capable source: `parseFloat` is one ...
        let nan_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-nan-propagation")
            .collect();
        assert_eq!(nan_findings.len(), 1, "findings: {:?}", nan_findings);
        assert_eq!(nan_findings[0].verdict, "possible-defect");
        // ... typed `number` arithmetic is not.

        // Prototype pollution needs a string key: `target[key]` is one ...
        let pollution: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-prototype-pollution")
            .collect();
        assert_eq!(pollution.len(), 1, "findings: {:?}", pollution);
        assert!(pollution[0].message.contains("'key'"), "findings: {:?}", pollution);
        // ... a numeric index into an array is not.
        assert!(
            !pollution.iter().any(|f| f.message.contains("idx")),
            "findings: {:?}",
            pollution
        );
    }

    #[test]
    fn test_array_oob_safe() {
        let src = r#"
        function safeLoop(arr: number[]) {
            let sum = 0;
            for (let i = 0; i < arr.length; i++) {
                sum += arr[i];
            }
            return sum;
        }

        function safeGuard(arr: number[], i: number) {
            if (i < 0 || i >= arr.length) return 0;
            return arr[i];
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let oob_defects: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-array-oob" && f.verdict != "info")
            .collect();
        assert!(
            oob_defects.is_empty(),
            "expected no array oob defects in safe code, got: {:?}",
            oob_defects
        );
    }

    #[test]
    fn test_nan_propagation_vulnerable() {
        let src = r#"
        function badNanLiteral() {
            return NaN + 10;
        }

        function badUndefinedArithmetic() {
            return undefined * 2;
        }

        function badUnverifiedParam(x: any) {
            return x * 5;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let nan_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-nan-propagation")
            .collect();
        assert!(!nan_findings.is_empty(), "expected nan propagation findings");
        assert!(nan_findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(nan_findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    #[test]
    fn test_nan_propagation_safe() {
        let src = r#"
        function safeArithmetic(a: number, b: number) {
            const x = 10;
            const y = 20;
            const z = x + y;
            if (!Number.isNaN(a)) {
                return a + z;
            }
            return 0;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let nan_defects: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-nan-propagation" && f.verdict != "info")
            .collect();
        assert!(
            nan_defects.is_empty(),
            "expected no nan propagation defects in safe code, got: {:?}",
            nan_defects
        );
    }

    #[test]
    fn test_prototype_pollution_vulnerable() {
        let src = r#"
        function badProtoDirect(obj: any, val: any) {
            obj.__proto__ = val;
        }

        function badProtoIndex(obj: any, val: any) {
            obj["__proto__"] = val;
        }

        function badConstructorProto(obj: any, val: any) {
            obj.constructor.prototype = val;
        }

        function badDynamicKey(obj: any, key: any, val: any) {
            obj[key] = val;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let proto_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-prototype-pollution")
            .collect();
        assert!(!proto_findings.is_empty(), "expected prototype pollution findings");
        assert!(proto_findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(proto_findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    #[test]
    fn test_prototype_pollution_safe() {
        let src = r#"
        function safeFixedProps(obj: any) {
            obj.name = "safe";
            obj["title"] = "ok";
        }

        function safeGuardedKey(obj: any, key: string, val: any) {
            if (key !== '__proto__' && key !== 'constructor' && key !== 'prototype') {
                obj[key] = val;
            }
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let proto_defects: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-prototype-pollution" && f.verdict != "info")
            .collect();
        assert!(
            proto_defects.is_empty(),
            "expected no prototype pollution defects in safe code, got: {:?}",
            proto_defects
        );
    }

    #[test]
    fn test_div_by_zero_vulnerable() {
        let src = r#"
        function badDivZeroLiteral(x: number) {
            return x / 0;
        }

        function badModZeroLiteral(x: number) {
            return x % 0;
        }

        function badDivVariable(a: number, b: number) {
            return a / b;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let div_findings: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-div-by-zero")
            .collect();
        assert!(!div_findings.is_empty(), "expected div by zero findings");
        assert!(div_findings.iter().any(|f| f.verdict == "proved-defect"));
        assert!(div_findings.iter().any(|f| f.verdict == "possible-defect"));
    }

    #[test]
    fn test_div_by_zero_safe() {
        let src = r#"
        function safeDivConst(x: number) {
            return x / 2;
        }

        function safeDivGuarded(a: number, b: number) {
            if (b === 0) return 0;
            return a / b;
        }

        function safeDivPositive(a: number, b: number) {
            if (b > 0) {
                return a / b;
            }
            return 0;
        }
        "#;
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        let div_defects: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-div-by-zero" && f.verdict != "info")
            .collect();
        assert!(
            div_defects.is_empty(),
            "expected no div by zero defects in safe code, got: {:?}",
            div_defects
        );
    }

    #[test]
    fn test_vir_smt_discharge_in_ts() {
        let src = r#"
        function testBoundedOps(i: number, b: number, xs: number[], a: number, u: number, v: number): number {
            const arr = [10, 20, 30, 40, 50];
            let sum = 0;

            if (i >= 0 && i < 5) {
                sum += arr[i];
            }
            if (i >= 0 && i <= 5) {
                sum += arr[i];
            }

            if (i >= 0 && i < xs.length) {
                sum += xs[i];
            }
            if (i >= 0 && i <= xs.length) {
                sum += xs[i];
            }

            if (b >= 1 && b <= 5) {
                sum += a / b;
                sum += a / (b - 3);
            }
            if (b >= 0 && b <= 5) {
                sum += a / b;
            }

            sum += arr[u];
            sum += a / v;
            return sum;
        }
        "#;

        let file = parser::parse(src, "test_vir_smt.ts").expect("parse failed");
        let vir_from_file = lower::lower_source_file_to_vir(&file);
        assert_eq!(vir_from_file.len(), 1);
        assert_eq!(vir_from_file[0].name, "testBoundedOps");
        assert!(!vir_from_file[0].blocks.is_empty());

        let mut verifier = lower::Verifier::new("test_vir_smt.ts");
        verifier.verify_source_file(&file);
        assert_eq!(verifier.vir_functions.len(), 1);
        assert_eq!(verifier.vir_functions[0].name, "testBoundedOps");
        assert!(!verifier.vir_functions[0].blocks.is_empty());
        assert!(verifier.obligations_proved_safe >= 3);

        let proved_oob: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-array-oob" && f.verdict == "proved-defect")
            .collect();
        assert_eq!(
            proved_oob.len(),
            2,
            "expected 2 proved OOB defects, got: {:?} (all findings: {:?})",
            proved_oob,
            verifier.findings
        );
        assert!(
            proved_oob[0].message.contains("[Z3 witness: i=5]"),
            "expected Z3 witness i=5, got: {}",
            proved_oob[0].message
        );
        assert!(
            proved_oob[1].message.contains("[Z3 witness:"),
            "expected Z3 witness on xs.length off-by-one, got: {}",
            proved_oob[1].message
        );

        let proved_div: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-div-by-zero" && f.verdict == "proved-defect")
            .collect();
        assert_eq!(
            proved_div.len(),
            2,
            "expected 2 proved div-by-zero defects, got: {:?} (all findings: {:?})",
            proved_div,
            verifier.findings
        );
        assert!(
            proved_div.iter().any(|f| f.message.contains("[Z3 witness: b=3]")),
            "expected Z3 witness b=3 for (b - 3), got: {:?}",
            proved_div
        );
        assert!(
            proved_div.iter().any(|f| f.message.contains("[Z3 witness: b=0]")),
            "expected Z3 witness b=0 for bounded b, got: {:?}",
            proved_div
        );

        // Every array-oob claim carries a witness: a constant index, a measured interval or a Z3
        // model. An index with no measured bound (`arr[u]`) is not evidence, so it produces no
        // claim at all instead of a "possible" one without any support.
        let unproved_oob: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-array-oob" && f.verdict != "proved-defect")
            .collect();
        assert!(
            unproved_oob.is_empty(),
            "every OOB claim needs a witness, got: {:?}",
            unproved_oob
        );
        assert!(
            !verifier
                .findings
                .iter()
                .any(|f| f.class == "ts-array-oob" && f.message.contains("arr[u]")),
            "arr[u] is unconstrained and must not be claimed: {:?}",
            verifier.findings
        );

        let possible_div: Vec<_> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-div-by-zero" && f.verdict == "possible-defect")
            .collect();
        assert_eq!(
            possible_div.len(),
            1,
            "unconstrained a / v must stay possible-defect without Z3: {:?}",
            possible_div
        );
        assert!(!possible_div[0].message.contains("Z3 witness"));

        let audit = audit_path(Path::new("tests/typescript_cases")).expect("audit_path should succeed");
        assert_eq!(audit.files_unparsed, 0);
        assert!(audit.functions_lowered > 0);
    }

    #[test]
    fn test_ts_interproc_bv_and_property_sensitivity() {
        let src = r#"
        function isValid(i: number): boolean {
            return i >= 0 && i < 4;
        }

        function isNonZero(d: number): boolean {
            if (d === 0) return false;
            return true;
        }

        function getBoundedIndex(): number {
            return 2;
        }

        function getNonZeroDivisor(): number {
            return 3;
        }

        function safeInterprocAndBitwise(x: number, y: number, i: number, d: number): number {
            const fixed = [10, 20, 30, 40];
            const buf = [1, 2, 3, 4, 5, 6, 7, 8];

            let sum = 0;
            if (isValid(i)) {
                sum = sum + fixed[i];
            }
            if (isNonZero(d)) {
                sum = sum + 100 / d;
            }

            const idx = getBoundedIndex();
            const div = getNonZeroDivisor();
            sum = sum + fixed[idx] + (10 / div);

            // Bitwise QF_BV safety & no false ts-nan-propagation
            const masked = x & 7;
            const combined = (x & 3) | (y ^ 1);
            const shifted = (combined << 1) >> 1;
            const ushifted = (x >>> 29);
            sum = sum + buf[x & 7] + buf[masked] + buf[ushifted] + shifted;
            return sum;
        }

        function safePropertySensitivity(obj: object, maybeObj: any): number {
            const a = maybeObj?.prop;
            const safeFallback = a ?? { x: 42 };
            const v0 = safeFallback.x;

            let v1 = 0;
            if (obj.prop !== null && obj.prop !== undefined) {
                v1 = obj.prop.x ? 1 : 0;
            }
            let v2 = 0;
            if (maybeObj?.nested) {
                v2 = maybeObj.nested.y ? 1 : 0;
            }

            obj.denom = 4;
            const q = 100 / obj.denom;
            return (v0 ? 1 : 0) + v1 + v2 + q;
        }

        function unsafeOptionalLeak(obj: any): number {
            const p = obj?.prop;
            return p.x;
        }
        "#;
        let file = parser::parse(src, "test_b5.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test_b5.ts");
        verifier.verify_source_file(&file);

        // `unsafeOptionalLeak` should be the ONLY finding (ts-null-undefined-deref on `p.x`).
        assert_eq!(
            verifier.findings.len(),
            1,
            "expected exactly 1 finding (on p.x in unsafeOptionalLeak), got: {:?}",
            verifier.findings
        );
        assert_eq!(verifier.findings[0].class, "ts-null-undefined-deref");
        assert_eq!(verifier.findings[0].verdict, "possible-defect");
        assert!(
            verifier.findings[0].message.contains("'p'"),
            "expected finding on 'p', got: {:?}",
            verifier.findings[0]
        );
    }
}
