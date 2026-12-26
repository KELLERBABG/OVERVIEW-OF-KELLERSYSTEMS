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
    // The verifier walks expression and statement trees recursively, and a declaration-heavy
    // corpus nests them deeply. A debug build's frames are large, so the analysis runs on a
    // thread with an explicit stack instead of the process's main-thread stack (1 MiB on
    // Windows), where a legitimate deep tree would abort the whole run.
    let owned = path.to_path_buf();
    let handle = std::thread::Builder::new()
        .name("keller-ts-audit".to_string())
        .stack_size(256 * 1024 * 1024)
        .spawn(move || audit_path_inner(&owned))
        .map_err(|e| format!("could not start the audit thread: {e}"))?;
    match handle.join() {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn audit_path_inner(path: &Path) -> Result<crate::langaudit::LangAudit, String> {
    let mut audit = crate::langaudit::LangAudit::new("ts", path);
    let files = crate::langaudit::collect_files(
        path,
        &["ts", "js", "tsx", "jsx", "mts", "cts", "mjs", "cjs"],
    );
    audit.files_scanned = files.len();

    // Pass 1: index the declarations of the project itself plus the declaration files a compiler
    // would load (`node_modules`, `@types`, `tsconfig.json` `types`/`typeRoots`). A callback
    // passed to a helper in a sibling file is typed by that helper's parameter annotation, and a
    // member reached through an interface is typed by the interface's declaration. Dependency
    // declarations are indexed for typing only: they are never audit targets, so they cannot
    // inflate `obligations_total`.
    let mut project = lower::ProjectIndex::default();
    project.prime(&path.display().to_string());
    for file in &files {
        let file_str = file.display().to_string();
        if let Ok(bytes) = fs::read(file) {
            let src = String::from_utf8_lossy(&bytes);
            if let Ok(source_file) = parser::parse(&src, &file_str) {
                project.record_file(&file_str, &source_file);
            }
        }
    }

    let entries: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    let mut queue: Vec<String> = project.type_root_files(&entries, 64);
    for entry in &entries {
        queue.extend(project.import_targets(entry));
        queue.extend(project.reexport_targets(entry));
    }
    let mut seen: std::collections::HashSet<String> = entries
        .iter()
        .map(|entry| lower::normalize_path(entry))
        .collect();
    let mut indexed_dependencies = 0usize;
    let dependency_cap = 4_000usize;
    while let Some(target) = queue.pop() {
        if !seen.insert(target.clone()) {
            continue;
        }
        if indexed_dependencies >= dependency_cap {
            project.notes.push(format!(
                "module resolution: stopped indexing dependency declarations after {dependency_cap} files"
            ));
            break;
        }
        // Only typing sources are read from dependencies: shipped JavaScript carries no typing
        // information. TypeScript source counts as a typing source — a workspace package
        // publishes `main: ./index.js` and the compiler resolves it to the package's `index.ts`,
        // so a monorepo's framework types live in `.ts`, not only in `.d.ts`. Either way these
        // files are indexed for typing only and never become audit targets.
        let lower_target = target.to_lowercase();
        let is_declaration = [
            ".d.ts", ".d.mts", ".d.cts", ".ts", ".tsx", ".mts", ".cts",
        ]
        .iter()
        .any(|ext| lower_target.ends_with(ext));
        if !is_declaration {
            continue;
        }
        let Ok(bytes) = fs::read(&target) else {
            continue;
        };
        let src = String::from_utf8_lossy(&bytes);
        let Ok(source_file) = parser::parse(&src, &target) else {
            continue;
        };
        project.record_file(&target, &source_file);
        project.module_files += 1;
        indexed_dependencies += 1;
        queue.extend(project.import_targets(&target));
        queue.extend(project.reexport_targets(&target));
    }

    project.link();
    if project.module_files > 0 {
        audit.notes.push(format!(
            "module resolution: indexed {} dependency typing source(s), resolved {} bare specifier(s)",
            project.module_files, project.resolved_bare
        ));
    }
    if !project.lock_state.is_empty() {
        audit.notes.push(format!(
            "dependency lockfile: {} (types read from the installed tree)",
            project.lock_state.join(", ")
        ));
    } else if project.module_files == 0 {
        audit.notes.push(
            "module resolution: no installed dependency types found; run scripts/install_ts_deps.ps1 to install lockfile dependencies"
                .to_string(),
        );
    }
    audit.notes.extend(project.notes.iter().cloned());
    let project = std::sync::Arc::new(project);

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
                let mut verifier =
                    lower::Verifier::with_project(&file_str, std::sync::Arc::clone(&project));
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
    use crate::typescript::ast::{SourceFile, Stmt, TypeAnnotation};

    #[test]
    fn test_keyword_property_keys_keep_following_statements_parsed() {
        // `function:`, `default:` and `array:` are valid property names. When the object literal
        // stopped at a keyword key, the remaining properties leaked out as statements and the
        // following declarations were swallowed (zod's locale files lost their whole body).
        let src = r#"
        const dict = { nan: "NaN", function: "funkce", array: "pole", default: "vychozi" };
        function afterKeywordKeys(x: number): number { return x + 1; }
        "#;
        let file = parser::parse(src, "keyword-keys.ts").expect("parse failed");
        assert_eq!(file.statements.len(), 2, "statements: {:?}", file.statements);
        let mut verifier = lower::Verifier::new("keyword-keys.ts");
        verifier.verify_source_file(&file);
        assert_eq!(
            verifier.functions_lowered, 1,
            "the declaration after the object literal must still be verified"
        );
    }

    #[test]
    fn test_string_concatenation_chain_is_not_nan_arithmetic() {
        let concat = r#"
        function label(a: number, b: unknown): string {
            return "loaded:" + a + b;
        }
        "#;
        let file = parser::parse(concat, "concat.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("concat.ts");
        verifier.verify_source_file(&file);
        assert!(
            !verifier
                .findings
                .iter()
                .any(|f| f.class == "ts-nan-propagation"),
            "string concatenation must not demand a Number.isNaN guard: {:?}",
            verifier.findings
        );

        let call_src = r#"
        function combine(obj: { getText(a: string, b: string): string }, flag: string, cur: string): string {
            let out = "";
            out += `?${cur}`;
            return obj.getText(flag, cur) + obj.getText(flag, "default") + out;
        }
        "#;
        let call_file = parser::parse(call_src, "call_concat.ts").expect("parse failed");
        let mut call_verifier = lower::Verifier::new("call_concat.ts");
        call_verifier.verify_source_file(&call_file);
        assert!(
            !call_verifier
                .findings
                .iter()
                .any(|f| f.class == "ts-nan-propagation"),
            "non-conversion calls with string args and += template literals must not trigger ts-nan-propagation: {:?}",
            call_verifier.findings
        );

        let arithmetic = r#"
        function total(raw: string, b: number): number {
            return Number(raw) + b;
        }
        "#;
        let file = parser::parse(arithmetic, "arith.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("arith.ts");
        verifier.verify_source_file(&file);
        assert!(
            verifier
                .findings
                .iter()
                .any(|f| f.class == "ts-nan-propagation"),
            "an unguarded Number() addition must stay a finding: {:?}",
            verifier.findings
        );
    }

    #[test]
    fn test_local_callback_contextual_typing() {
        let typed = r#"
        type Handler = (req: Req, res: Res) => void;
        function listen(handler: Handler) { return handler; }
        function caller() {
            listen((req, res) => { res.end(); });
        }
        const handler: Handler = (req) => { req.end(); };
        "#;
        let file = parser::parse(typed, "typed.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("typed.ts");
        verifier.verify_source_file(&file);
        assert!(
            !verifier.findings.iter().any(|f| f.class == "ts-null-undefined-deref"),
            "locally typed callback parameters should be non-null: {:?}",
            verifier.findings
        );

        let nullable = r#"
        type MaybeHandler = (req: Req | null) => void;
        function use(handler: MaybeHandler) { return handler; }
        use((req) => { req.value; });
        "#;
        let file = parser::parse(nullable, "nullable.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("nullable.ts");
        verifier.verify_source_file(&file);
        assert!(
            verifier.findings.iter().any(|f| f.class == "ts-null-undefined-deref"),
            "nullable callback parameter must remain a finding: {:?}",
            verifier.findings
        );

        let untyped = r#"
        function useAny(handler: any) { return handler; }
        useAny((req) => { req.value; });
        "#;
        let file = parser::parse(untyped, "untyped.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("untyped.ts");
        verifier.verify_source_file(&file);
        assert!(
            verifier.findings.iter().any(|f| f.class == "ts-null-undefined-deref"),
            "untyped callback parameter must remain a finding: {:?}",
            verifier.findings
        );
    }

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

    fn findings_of(src: &str, class: &str) -> Vec<(usize, String, String)> {
        let file = parser::parse(src, "test.ts").expect("parse failed");
        let mut verifier = lower::Verifier::new("test.ts");
        verifier.verify_source_file(&file);
        verifier
            .findings
            .iter()
            .filter(|f| f.class == class)
            .map(|f| (f.line, f.verdict.clone(), f.message.clone()))
            .collect()
    }

    #[test]
    fn test_promise_executor_with_type_arguments_is_callable() {
        let src = r#"
        function typedExecutor() {
            return new Promise<void>((resolve, reject) => {
                resolve();
            });
        }

        function typedValue() {
            return new Promise<number>(resolve => resolve(1));
        }

        const connect = (url: string) =>
            new Promise<'open' | 'closed' | number>(resolve => {
                resolve('open');
            });

        function untypedCallable(fn: any) {
            fn(1);
        }
        "#;
        let calls = findings_of(src, "ts-type-error-call");
        // `new Promise<T>(...)` declares its executor parameters as functions; the type
        // argument changes nothing about that contract.
        assert!(
            !calls.iter().any(|(_, _, m)| m.contains("'resolve'") || m.contains("'reject'")),
            "findings: {:?}",
            calls
        );
        // Counter-probe: a plain `any` parameter is still an unverified call.
        assert!(
            calls.iter().any(|(_, _, m)| m.contains("'fn'")) && calls.len() == 1,
            "findings: {:?}",
            calls
        );
    }

    #[test]
    fn test_array_is_array_guard_proves_a_real_array() {
        let src = r#"
        function guardedPositive(x: any) {
            if (Array.isArray(x)) {
                return x.name;
            }
            return 0;
        }

        function guardedNegative(x: any) {
            if (!Array.isArray(x)) return 0;
            return x.name;
        }

        function shadowed(isArray: any, x: any) {
            if (isArray(x)) {
                return x.name;
            }
            return 0;
        }
        "#;
        let nulls = findings_of(src, "ts-null-undefined-deref");
        // `Array.isArray(x)` is true only for real arrays, so `x` is neither null nor
        // undefined in both the positive and the early-return (negated) form ...
        assert!(
            !nulls.iter().any(|(line, _, _)| *line == 4 || *line == 11),
            "findings: {:?}",
            nulls
        );
        // ... while a same-named local function proves nothing (counter-probe).
        assert!(
            nulls.iter().any(|(line, _, m)| *line == 16 && m.contains("'x'")) && nulls.len() == 1,
            "findings: {:?}",
            nulls
        );
    }

    #[test]
    fn test_continue_and_break_guard_the_rest_of_the_body() {
        let src = r#"
        function guarded(items: string[], maybe: any) {
            let seen = 0;
            for (const item of items) {
                if (!maybe) continue;
                if (maybe.name === item) seen += 1;
            }
            return seen;
        }

        function unguarded(items: string[], maybe: any) {
            let seen = 0;
            for (const item of items) {
                if (maybe.name === item) seen += 1;
            }
            return seen;
        }

        function viaBreak(items: string[], maybe: any) {
            for (const item of items) {
                if (!maybe) break;
                if (maybe.name === item) return 1;
            }
            return 0;
        }
        "#;
        let nulls = findings_of(src, "ts-null-undefined-deref");
        // `if (!maybe) continue;` / `break;` exit the block, so the statements after them
        // only run when `maybe` is set ...
        assert_eq!(nulls.len(), 1, "findings: {:?}", nulls);
        // ... and the loop without that guard keeps its finding (counter-probe).
        assert_eq!(nulls[0].0, 14, "findings: {:?}", nulls);
    }

    #[test]
    fn test_typeof_comparison_proves_non_null_in_both_branches() {
        let src = r#"
        function both(x: boolean | { value: number }) {
            if (typeof x === "boolean") {
                return x.valueOf();
            }
            return x.value;
        }

        function objectBranch(x: { value: number } | null) {
            if (typeof x === "object") {
                return x.value;
            }
            return 0;
        }
        "#;
        let nulls = findings_of(src, "ts-null-undefined-deref");
        // `typeof x === "boolean"` is false only for a non-boolean, which is never null either.
        assert!(
            !nulls.iter().any(|(line, _, _)| *line == 4 || *line == 6),
            "findings: {:?}",
            nulls
        );
        // `typeof x === "object"` is also true for `null`, so the true branch proves nothing
        // (counter-probe).
        assert!(
            nulls.iter().any(|(line, _, _)| *line == 11),
            "findings: {:?}",
            nulls
        );
    }

    #[test]
    fn test_interface_members_are_parsed() {
        let src = r#"
export interface Callable {
    (issue: { code: string }): string | undefined;
    prop: string;
    method(a: number): void;
}
"#;
        let file = parser::parse(src, "iface.ts").expect("parse failed");
        match &file.statements[0] {
            crate::typescript::ast::Stmt::Export(exp) => match exp.decl.as_deref() {
                Some(crate::typescript::ast::Stmt::InterfaceDecl(i)) => {
                    assert_eq!(i.members.len(), 3, "members: {:?}", i.members);
                    assert!(
                        matches!(
                            i.members[0],
                            crate::typescript::ast::InterfaceMember::Call { .. }
                        ),
                        "first member: {:?}",
                        i.members[0]
                    );
                }
                other => panic!("unexpected export: {:?}", other),
            },
            other => panic!("unexpected statement: {:?}", other),
        }
    }

    #[test]
    fn test_interface_call_signature_types_the_returned_callback() {
        let dir = std::env::temp_dir().join(format!("keller-ts-iface-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let errors = dir.join("errors.ts");
        let mapper = dir.join("mapper.ts");
        std::fs::write(
            &errors,
            "export interface Mapper {\n    (issue: { minimum?: number; code: string }): string | undefined;\n}\n",
        )
        .expect("write errors");
        let mapper_src = r#"
import type * as errors from './errors.js';

export const error: () => errors.Mapper = () => {
    return issue => String(issue.minimum);
};

export const loose = () => {
    return issue => String(issue.minimum);
};
"#;
        std::fs::write(&mapper, mapper_src).expect("write mapper");
        let mut index = lower::ProjectIndex::default();
        for path in [&errors, &mapper] {
            let src = std::fs::read_to_string(path).expect("read");
            let parsed = parser::parse(&src, &path.display().to_string()).expect("parse");
            index.record_file(&path.display().to_string(), &parsed);
        }
        index.link();
        let file_str = mapper.display().to_string();
        let file = parser::parse(mapper_src, &file_str).expect("parse failed");
        let mut verifier = lower::Verifier::with_project(&file_str, std::sync::Arc::new(index));
        verifier.verify_source_file(&file);
        let nulls: Vec<usize> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref")
            .map(|f| f.line)
            .collect();
        // The declared return type `errors.Mapper` is callable: `issue` is its parameter.
        assert!(!nulls.contains(&5), "findings: {:?}", nulls);
        // Without an annotation the returned callback stays untyped (counter-probe).
        assert!(nulls.contains(&9), "findings: {:?}", nulls);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_tsconfig_paths_alias_resolves_into_the_corpus() {
        let dir = std::env::temp_dir().join(format!("keller-ts-alias-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("lib")).expect("temp dir");
        std::fs::create_dir_all(dir.join("app")).expect("temp dir");
        std::fs::write(
            dir.join("tsconfig.json"),
            "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"@lib/*\":[\"./lib/*\"]}}}",
        )
        .expect("write tsconfig");
        let util = dir.join("lib").join("util.ts");
        std::fs::write(
            &util,
            "export type Conn = { transmit: (s: string) => number };\n\nexport function withConn(cb: (conn: Conn) => void) {\n    return cb;\n}\n",
        )
        .expect("write util");
        let app = dir.join("app").join("use.ts");
        let app_src = "\nimport { withConn } from '@lib/util';\n\nexport function run() {\n    return withConn(conn => conn.transmit('x'));\n}\n";
        std::fs::write(&app, app_src).expect("write app");
        let mut index = lower::ProjectIndex::default();
        for path in [&util, &app] {
            let src = std::fs::read_to_string(path).expect("read");
            let parsed = parser::parse(&src, &path.display().to_string()).expect("parse");
            index.record_file(&path.display().to_string(), &parsed);
        }
        index.link();
        let file_str = app.display().to_string();
        let file = parser::parse(app_src, &file_str).expect("parse failed");
        let mut verifier = lower::Verifier::with_project(&file_str, std::sync::Arc::new(index));
        verifier.verify_source_file(&file);
        let nulls: Vec<usize> = verifier
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref")
            .map(|f| f.line)
            .collect();
        assert!(!nulls.contains(&5), "findings: {:?}", nulls);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_keyword_types_do_not_swallow_the_next_token() {
        let src = r#"
function noResult(cb: () => void): void {
    cb();
}

function keywordParams(a: null | undefined, b: typeof globalThis) {
    return a;
}
"#;
        let file = parser::parse(src, "keyword-types.ts").expect("parse failed");
        assert_eq!(
            file.statements.len(),
            2,
            "statements: {:?}",
            file.statements
        );
        match &file.statements[0] {
            crate::typescript::ast::Stmt::FunctionDecl(f) => {
                assert_eq!(f.params.len(), 1, "params: {:?}", f.params);
                assert!(
                    matches!(
                        f.params[0].ty,
                        Some(crate::typescript::ast::TypeAnnotation::Function { .. })
                    ),
                    "the inline function type must survive: {:?}",
                    f.params[0].ty
                );
                assert!(f.body.is_some(), "the body must stay inside the function");
            }
            other => panic!("unexpected statement: {:?}", other),
        }
    }

    #[test]
    fn test_imported_helper_types_its_callback() {
        let dir = std::env::temp_dir().join(format!("keller-ts-index-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let helper = dir.join("helper.ts");
        let user = dir.join("user.ts");
        let user_src = r#"
import { withConn } from './helper.js';

export function run() {
    return withConn(conn => conn.transmit('x'), 1);
}
"#;
        std::fs::write(&user, user_src).expect("write user");

        let index_for = |helper_src: &str| -> std::sync::Arc<lower::ProjectIndex> {
            std::fs::write(&helper, helper_src).expect("write helper");
            let mut index = lower::ProjectIndex::default();
            for path in [&helper, &user] {
                let src = std::fs::read_to_string(path).expect("read");
                let parsed = parser::parse(&src, &path.display().to_string()).expect("parse");
                index.record_file(&path.display().to_string(), &parsed);
            }
            std::sync::Arc::new(index)
        };

        let file_str = user.display().to_string();
        let file = parser::parse(user_src, &file_str).expect("parse failed");
        let is_null_finding =
            |v: &lower::Verifier| v.findings.iter().any(|f| f.class == "ts-null-undefined-deref");

        // Without the project index the imported helper has no signature to type `conn` with.
        let mut plain = lower::Verifier::new(&file_str);
        plain.verify_source_file(&file);
        assert!(is_null_finding(&plain), "findings: {:?}", plain.findings);

        // Its `(conn: Conn) => void` parameter type comes from the sibling file ...
        let typed_index = index_for(
            "export type Conn = { transmit: (s: string) => number };

export function withConn(cb: (conn: Conn) => void, other: number) {
    return cb;
}
",
        );
        let mut indexed = lower::Verifier::with_project(&file_str, typed_index);
        indexed.verify_source_file(&file);
        assert!(
            !is_null_finding(&indexed),
            "findings: {:?}",
            indexed.findings
        );

        // ... while a helper that takes `any` says nothing (counter-probe).
        let mut loose = lower::Verifier::with_project(
            &file_str,
            index_for("export function withConn(cb: any, other: number) {
    return cb;
}
"),
        );
        loose.verify_source_file(&file);
        assert!(is_null_finding(&loose), "findings: {:?}", loose.findings);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_helper_declared_in_a_block_types_its_callback() {
        let src = r#"
        type Cb = (conn: { transmit: (s: string) => number }) => void;

        function suite() {
            (() => {
                function withConn(cb: Cb) {
                    cb({ transmit: (s: string) => 1 });
                }
                const run = () => withConn(conn => conn.transmit('x'));
                const loose = (handler: any) => handler;
                const run2 = () => loose(conn => conn.transmit('y'));
            })();
        }
        "#;
        let nulls = findings_of(src, "ts-null-undefined-deref");
        // The helper is declared inside a block, but its `Cb` parameter still contextually types
        // the callback argument, so `conn` is a real object rather than an untyped input.
        assert!(
            !nulls.iter().any(|(line, _, _)| *line == 9),
            "findings: {:?}",
            nulls
        );
        // A helper whose parameter is `any` says nothing about the callback's parameter
        // (counter-probe).
        assert!(
            nulls.iter().any(|(line, _, _)| *line == 11),
            "findings: {:?}",
            nulls
        );
    }

    #[test]
    fn test_array_element_write_is_not_an_out_of_bounds_read() {
        let src = r#"
        function writeBeyondEnd() {
            const arr = [1, 2];
            arr[5] = 1;
            return arr.length;
        }

        function readBeyondEnd() {
            const arr = [1, 2];
            return arr[5];
        }

        function compoundBeyondEnd() {
            const arr = [1, 2];
            arr[5] += 1;
            return arr.length;
        }
        "#;
        let oob = findings_of(src, "ts-array-oob");
        // In JavaScript `arr[5] = 1` on a two-element array reads nothing: the write extends
        // the array. Only the read (`arr[5]`) and the read-modify-write (`arr[5] += 1`) are
        // claims about an element that may not exist.
        assert!(
            !oob.iter().any(|(line, _, _)| *line == 4),
            "findings: {:?}",
            oob
        );
        assert!(
            oob.iter().any(|(line, _, _)| *line == 10),
            "findings: {:?}",
            oob
        );
        assert!(
            oob.iter().any(|(line, _, _)| *line == 15),
            "findings: {:?}",
            oob
        );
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

    #[test]
    fn test_shebang_is_skipped_and_not_parsed_as_division() {
        let src = "#!/usr/bin/env node\nexport function ok(x: number): number { return x + 1; }\n";
        let file = parser::parse(src, "cli.mjs").expect("parse failed");
        let mut verifier = lower::Verifier::new("cli.mjs");
        verifier.verify_source_file(&file);
        assert!(
            verifier.findings.is_empty(),
            "shebang must not trigger div-by-zero on env, got: {:?}",
            verifier.findings
        );
    }

    #[test]
    fn test_jsdoc_param_and_nullable_guard_soundness() {
        let src = r#"
        /**
         * @param {string} name
         * @param {string | null} maybeTag
         */
        function greet(name, maybeTag) {
            const clean = name.trim();
            return clean + maybeTag.trim();
        }
        "#;
        let file = parser::parse(src, "greet.js").expect("parse failed");
        let mut verifier = lower::Verifier::new("greet.js");
        verifier.verify_source_file(&file);
        assert_eq!(
            verifier.findings.len(),
            1,
            "name.trim() should be proved safe via JSDoc, maybeTag.trim() must remain a finding: {:?}",
            verifier.findings
        );
        assert!(verifier.findings[0].message.contains("maybeTag"));
    }    // ─── .d.ts parsing: declare forms & CommonJS interop ────────────────────

    #[test]
    fn test_declare_forms_are_parsed() {
        let src = r#"
declare function convert(value: string): string;
declare function convert(value: number): number;
declare const settings: { mode: string };
declare let counter: number;
declare class Base { run(step: number): void; }
declare module "virtual-pkg" { export interface Item { name: string } }
declare namespace Outer.Inner { interface Leaf { ok: boolean } }
declare global { interface Window { custom: string } }
"#;
        let file = parser::parse(src, "decls.d.ts").expect("parse failed");
        let declares = file
            .statements
            .iter()
            .filter(|s| matches!(s, Stmt::Declare { .. }))
            .count();
        assert_eq!(declares, 8, "statements: {:?}", file.statements);

        // Two `declare function` statements of the same name are the two overloads.
        let overloads = file
            .statements
            .iter()
            .filter_map(|stmt| match stmt {
                Stmt::Declare { inner, .. } => match inner.as_ref() {
                    Stmt::FunctionDecl(function) if function.name.as_deref() == Some("convert") => {
                        Some(function)
                    }
                    _ => None,
                },
                _ => None,
            })
            .count();
        assert_eq!(overloads, 2, "overloads: {:?}", file.statements);

        let module = file
            .statements
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Declare { inner, .. } => match inner.as_ref() {
                    Stmt::TsModule {
                        is_external: true,
                        name,
                        ..
                    } => name.clone(),
                    _ => None,
                },
                _ => None,
            })
            .expect("quoted module declaration");
        assert_eq!(module, "virtual-pkg");

        let namespace = file
            .statements
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Declare { inner, .. } => match inner.as_ref() {
                    Stmt::TsModule {
                        is_external: false,
                        is_global: false,
                        name,
                        ..
                    } => name.clone(),
                    _ => None,
                },
                _ => None,
            })
            .expect("namespace declaration");
        assert_eq!(namespace, "Outer.Inner");

        assert!(
            file.statements.iter().any(|stmt| matches!(
                stmt,
                Stmt::Declare { inner, .. }
                    if matches!(inner.as_ref(), Stmt::TsModule { is_global: true, .. })
            )),
            "global augmentation: {:?}",
            file.statements
        );
    }

    #[test]
    fn test_commonjs_export_and_import_equals() {
        let src = r#"
import lib = require('./lib');
export = lib;
"#;
        let file = parser::parse(src, "cjs.ts").expect("parse failed");
        assert!(
            matches!(
                &file.statements[0],
                Stmt::ImportEquals { name, source, .. } if name == "lib" && source == "./lib"
            ),
            "import equals: {:?}",
            file.statements
        );
        assert!(
            matches!(&file.statements[1], Stmt::ExportAssign { .. }),
            "export equals: {:?}",
            file.statements
        );

        // Counter-probe: an ordinary ESM import is not an `import =` declaration.
        let esm = parser::parse("import lib from './lib';\n", "esm.ts").expect("parse failed");
        assert!(
            matches!(&esm.statements[0], Stmt::Import(_)),
            "esm import: {:?}",
            esm.statements
        );
    }

    #[test]
    fn test_interface_members_keep_names_and_optionality() {
        let src = r#"
interface Device<T> {
    (input: T): string;
    readonly id: string;
    label?: string;
    configure(settings: T): void;
    configure(settings: T, done: (err: Error) => void): void;
    optionalHook?(value: T): void;
}
"#;
        let file = parser::parse(src, "members.d.ts").expect("parse failed");
        let interface = match &file.statements[0] {
            Stmt::InterfaceDecl(interface) => interface,
            other => panic!("unexpected statement: {:?}", other),
        };
        assert!(matches!(
            interface.members[0],
            crate::typescript::ast::InterfaceMember::Call { .. }
        ));
        assert!(
            matches!(
                &interface.members[1],
                crate::typescript::ast::InterfaceMember::Property { name, .. } if name == "id"
            ),
            "readonly property: {:?}",
            interface.members[1]
        );
        // `label?: string` stays nullable: the property may be absent.
        let label = interface.members.iter().find_map(|m| match m {
            crate::typescript::ast::InterfaceMember::Property { name, ty, .. }
                if name == "label" =>
            {
                Some(ty)
            }
            _ => None,
        });
        assert!(
            matches!(label, Some(Some(TypeAnnotation::Union(parts))) if parts.len() == 2),
            "optional property must keep undefined in its type: {:?}",
            label
        );
        let configure = interface
            .members
            .iter()
            .filter(|m| {
                matches!(
                    m,
                    crate::typescript::ast::InterfaceMember::Method { name, .. } if name == "configure"
                )
            })
            .count();
        assert_eq!(configure, 2, "method overloads: {:?}", interface.members);
        // `optionalHook?` is not a directly callable member.
        assert!(
            !interface.members.iter().any(|m| matches!(
                m,
                crate::typescript::ast::InterfaceMember::Method { name, .. } if name == "optionalHook"
            )),
            "optional method must not become an unconditional method: {:?}",
            interface.members
        );
    }

    // ─── structural typing through declarations ─────────────────────────────

    /// Write a throwaway project and audit it.
    fn audit_fixture(
        name: &str,
        files: &[(&str, &str)],
    ) -> (crate::langaudit::LangAudit, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("keller-ts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        for (relative, contents) in files {
            let full = dir.join(relative);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).expect("fixture dir");
            }
            std::fs::write(&full, contents).expect("write fixture");
        }
        let audit = audit_path(&dir).expect("audit");
        (audit, dir)
    }

    fn null_findings(audit: &crate::langaudit::LangAudit) -> Vec<(usize, String)> {
        audit
            .findings
            .iter()
            .filter(|f| f.class == "ts-null-undefined-deref")
            .map(|f| (f.line, f.message.clone()))
            .collect()
    }

    #[test]
    fn test_structural_member_types_prove_required_properties() {
        let (audit, dir) = audit_fixture(
            "structural",
            &[
                (
                    "types.d.ts",
                    "interface Sink { write(text: string): void }\ninterface Recorder {\n    sink: Sink;\n    maybeNull: Sink | null;\n    maybeAbsent?: Sink;\n}\n",
                ),
                (
                    "use.ts",
                    "export function required(rec: Recorder) {\n    rec.sink.write('x');\n}\nexport function explicitNull(rec: Recorder) {\n    rec.maybeNull.write('x');\n}\nexport function optional(rec: Recorder) {\n    rec.maybeAbsent.write('x');\n}\nexport function untyped(rec: any) {\n    rec.sink.write('x');\n}\n",
                ),
            ],
        );
        let findings = null_findings(&audit);
        // A required, non-nullable member is proved by its declaration ...
        assert!(
            !findings.iter().any(|(line, _)| *line == 2),
            "required member must be proved: {:?}",
            findings
        );
        // ... while `Sink | null`, `Sink` behind `?`, and an `any` receiver stay open.
        for line in [5, 8, 11] {
            assert!(
                findings.iter().any(|(finding_line, _)| *finding_line == line),
                "line {line} must remain a finding: {:?}",
                findings
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_generic_substitution_reaches_member_callback_params() {
        let (audit, dir) = audit_fixture(
            "generics",
            &[
                (
                    "stream.d.ts",
                    "export interface Stream<T> {\n    subscribe(observer: (value: T) => void): void;\n}\n",
                ),
                (
                    "use.ts",
                    "import type { Stream } from './stream.js';\nexport function concrete(stream: Stream<number>) {\n    stream.subscribe(value => value.toFixed(2));\n}\nexport function nullable(stream: Stream<number | null>) {\n    stream.subscribe(value => value.toFixed(2));\n}\nexport function unmapped<T>(stream: Stream<T>) {\n    stream.subscribe(value => value.toFixed(2));\n}\n",
                ),
            ],
        );
        let findings = null_findings(&audit);
        assert!(
            !findings.iter().any(|(line, _)| *line == 3),
            "`Stream<number>` types the observer parameter: {:?}",
            findings
        );
        assert!(
            findings.iter().any(|(line, _)| *line == 6),
            "`Stream<number | null>` must stay nullable: {:?}",
            findings
        );
        // An unmapped type parameter is neither `null` nor `undefined` in the declaration.
        assert!(
            !findings.iter().any(|(line, _)| *line == 9),
            "an unconstrained type parameter is non-null on its own: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_constructor_signatures_type_callback_arguments() {
        let (audit, dir) = audit_fixture(
            "ctor",
            &[
                (
                    "emitter.d.ts",
                    "export declare class Emitter<T> {\n    constructor(handler: (value: T) => void);\n    emit(value: T): void;\n}\n",
                ),
                (
                    "use.ts",
                    "import { Emitter } from './emitter.js';\nexport function wire() {\n    const emitter = new Emitter<number>(value => value.toFixed(2));\n    emitter.emit(1);\n}\nexport function nullable() {\n    const emitter = new Emitter<number | null>(value => value.toFixed(2));\n    emitter.emit(null);\n}\n",
                ),
            ],
        );
        let findings = null_findings(&audit);
        assert!(
            !findings.iter().any(|(line, _)| *line == 3),
            "constructor type argument types the handler parameter: {:?}",
            findings
        );
        assert!(
            findings.iter().any(|(line, _)| *line == 7),
            "`Emitter<number | null>` must stay nullable: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_overload_arity_selects_the_callback_signature() {
        let (audit, dir) = audit_fixture(
            "overloads",
            &[
                (
                    "channel.d.ts",
                    "export interface Problem { code: number }\nexport interface Channel {\n    send(payload: string): void;\n    send(payload: string, done: (err: Problem) => void): void;\n}\n",
                ),
                (
                    "use.ts",
                    "import type { Channel } from './channel.js';\nexport function ok(channel: Channel) {\n    channel.send('x', err => err.code.toFixed(0));\n}\nexport function tooManyArgs(channel: Channel) {\n    channel.send('x', err => err.code.toFixed(0), 1);\n}\n",
                ),
            ],
        );
        let findings = null_findings(&audit);
        assert!(
            !findings.iter().any(|(line, _)| *line == 3),
            "two arguments select the two-parameter overload: {:?}",
            findings
        );
        // No overload accepts three arguments, so nothing is assumed about `err`.
        assert!(
            findings.iter().any(|(line, _)| *line == 6),
            "unmatched arity must not be typed: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_conflicting_overloads_do_not_type_the_callback() {
        let (audit, dir) = audit_fixture(
            "overload-conflict",
            &[
                (
                    "conflict.d.ts",
                    "export interface Alpha { alpha: number }\nexport interface Beta { beta: number }\nexport interface Registry {\n    on(tag: string, handler: (source: Alpha) => void): void;\n    on(tag: string, handler: (source: Beta) => void): void;\n}\n",
                ),
                (
                    "use.ts",
                    "import type { Registry } from './conflict.js';\nexport function wire(registry: Registry) {\n    registry.on('x', source => source.alpha.toFixed(0));\n}\n",
                ),
            ],
        );
        let findings = null_findings(&audit);
        // Both overloads accept the call and disagree on the handler parameter: no type is used.
        assert!(
            findings.iter().any(|(line, _)| *line == 3),
            "ambiguous overloads must stay untyped: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─── the dependency declaration chain, end to end ───────────────────────

    #[test]
    fn test_dependency_declaration_types_callback_parameter_end_to_end() {
        // The full chain in one fixture: a `node_modules` declaration file is indexed, the member
        // `onMessage` is found on the declared `Source<T>`, the concrete type argument `Fixture`
        // is substituted for `T`, and that type becomes the callback parameter's contextual type.
        let (audit, dir) = audit_fixture(
            "dep-chain",
            &[
                (
                    "node_modules/feeds/package.json",
                    "{\"name\":\"feeds\",\"types\":\"index.d.ts\"}",
                ),
                (
                    "node_modules/feeds/index.d.ts",
                    "export interface Checks { ok(value: number): void }\nexport interface Fixture { checks: Checks }\nexport interface Source<T> {\n    onMessage(listener: (payload: T) => void): void;\n}\n",
                ),
                (
                    "use.ts",
                    "import type { Source, Fixture } from 'feeds';\nexport function wire(source: Source<Fixture>) {\n    source.onMessage(payload => payload.checks.ok(1));\n}\n",
                ),
            ],
        );
        assert_eq!(
            audit.files_scanned, 1,
            "dependency declarations are not audit targets"
        );
        assert!(
            audit
                .notes
                .iter()
                .any(|note| note.contains("module resolution: indexed")),
            "the fixture package must be indexed: {:?}",
            audit.notes
        );
        let findings = null_findings(&audit);
        assert!(
            !findings.iter().any(|(line, _)| *line == 3),
            "declaration -> member -> substitution -> contextual type must prove the callback parameter: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_open_callback_parameter_types_from_dependencies_stay_unproven() {
        // `any`, `unknown`, `T | null`, `T | undefined` and an optional parameter all say nothing
        // about the value, so none of them may become a non-null contextual parameter type.
        let (audit, dir) = audit_fixture(
            "dep-open",
            &[
                (
                    "node_modules/boxes/package.json",
                    "{\"name\":\"boxes\",\"types\":\"index.d.ts\"}",
                ),
                (
                    "node_modules/boxes/index.d.ts",
                    "export interface Checks { ok(value: number): void }\nexport interface Fixture { checks: Checks }\nexport interface Box<T> {\n    onAny(handler: (value: any) => void): void;\n    onUnknown(handler: (value: unknown) => void): void;\n    onNullable(handler: (value: T | null) => void): void;\n    onMaybe(handler: (value: T | undefined) => void): void;\n    onOptional(handler?: (value: T) => void): void;\n}\n",
                ),
                (
                    "use.ts",
                    "import type { Box, Fixture } from 'boxes';\nexport function wire(box: Box<Fixture>) {\n    box.onAny(value => value.checks.ok(1));\n    box.onUnknown(value => value.checks.ok(1));\n    box.onNullable(value => value.checks.ok(1));\n    box.onMaybe(value => value.checks.ok(1));\n    box.onOptional(value => value.checks.ok(1));\n}\n",
                ),
            ],
        );
        assert_eq!(audit.files_scanned, 1, "files_scanned: {}", audit.files_scanned);
        let findings = null_findings(&audit);
        for line in [3, 4, 5, 6, 7] {
            assert!(
                findings.iter().any(|(finding_line, _)| *finding_line == line),
                "line {line} is an open parameter type and must stay a finding: {:?}",
                findings
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_unresolved_bare_specifier_contributes_no_types() {
        // A bare specifier with no `node_modules` entry resolves to nothing: no declarations are
        // indexed and the callback parameter therefore has no contextual type to prove. Another
        // installed package is present on purpose — an unresolved specifier must not be allowed to
        // fall back to an unrelated package's declarations.
        let (audit, dir) = audit_fixture(
            "dep-missing",
            &[
                (
                    "node_modules/other/package.json",
                    "{\"name\":\"other\",\"types\":\"index.d.ts\"}",
                ),
                (
                    "node_modules/other/index.d.ts",
                    "export interface Checks { ok(value: number): void }\nexport interface Payload { checks: Checks }\nexport function open(handler: (payload: Payload) => void): void;\n",
                ),
                (
                    "use.ts",
                    "import { open } from 'missing-boxes';\nexport function wire() {\n    open(payload => payload.checks.ok(1));\n}\n",
                ),
            ],
        );
        assert_eq!(audit.files_scanned, 1, "files_scanned: {}", audit.files_scanned);
        assert!(
            audit
                .notes
                .iter()
                .any(|note| note.contains("no installed dependency types found")),
            "an unresolved specifier must index nothing: {:?}",
            audit.notes
        );
        assert!(
            audit
                .notes
                .iter()
                .all(|note| !note.contains("indexed ") || note.contains("indexed 0 ")),
            "no dependency typing source may be indexed: {:?}",
            audit.notes
        );
        let findings = null_findings(&audit);
        assert!(
            findings.iter().any(|(line, _)| *line == 3),
            "without a declaration the callback parameter stays unproven: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─── node_modules / @types resolution ───────────────────────────────────

    #[test]
    fn test_node_modules_types_field_and_at_types_fallbacks() {
        let (audit, dir) = audit_fixture(
            "node-modules",
            &[
                (
                    "use.ts",
                    "import { Widget } from 'widget';\nimport { Doodad } from 'doodad';\nimport { Thing } from '@scope/thing';\nimport { Menu } from 'menu';\nexport function ok(widget: Widget, doodad: Doodad, thing: Thing, menu: Menu) {\n    widget.shop.paint();\n    doodad.shop.spin();\n    thing.shop.roll();\n    menu.shop.expand();\n}\nexport function bad(widget: Widget) {\n    widget.spare.paint();\n}\n",
                ),
                (
                    "node_modules/widget/package.json",
                    "{\"name\":\"widget\",\"types\":\"lib/index.d.ts\"}",
                ),
                (
                    "node_modules/widget/lib/index.d.ts",
                    "export interface Workshop { paint(): void }\nexport interface Widget { shop: Workshop; spare: Workshop | null }\n",
                ),
                (
                    "node_modules/@types/doodad/index.d.ts",
                    "export interface Workshop { spin(): void }\nexport interface Doodad { shop: Workshop; spare: Workshop | null }\n",
                ),
                (
                    "node_modules/@types/scope__thing/index.d.ts",
                    "export interface Workshop { roll(): void }\nexport interface Thing { shop: Workshop; spare: Workshop | null }\n",
                ),
                (
                    "node_modules/menu/package.json",
                    "{\"name\":\"menu\",\"exports\":{\".\":{\"types\":\"./dist/menu.d.ts\",\"default\":\"./dist/menu.js\"}}}",
                ),
                (
                    "node_modules/menu/dist/menu.d.ts",
                    "export interface Workshop { expand(): void }\nexport interface Menu { shop: Workshop; spare: Workshop | null }\n",
                ),
            ],
        );
        // Only the audited source is a target: dependency declarations never inflate the count.
        assert_eq!(audit.files_scanned, 1, "files_scanned: {}", audit.files_scanned);
        let findings = null_findings(&audit);
        for line in [6, 7, 8, 9] {
            assert!(
                !findings.iter().any(|(finding_line, _)| *finding_line == line),
                "line {line} must resolve through node_modules: {:?}",
                findings
            );
        }
        assert!(
            findings.iter().any(|(line, _)| *line == 12),
            "a nullable member must stay a finding: {:?}",
            findings
        );
        assert!(
            audit
                .notes
                .iter()
                .any(|note| note.contains("module resolution: indexed")),
            "notes must record dependency ingestion: {:?}",
            audit.notes
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_package_barrel_reexports_are_followed_to_declarations() {
        // A published entry is usually a barrel: `export { X } from './internal/X'`. The index has
        // to follow those links, otherwise the package resolves but none of its declarations exist.
        let (audit, dir) = audit_fixture(
            "barrel-chain",
            &[
                (
                    "node_modules/streams/package.json",
                    "{\"name\":\"streams\",\"types\":\"index.d.ts\"}",
                ),
                (
                    "node_modules/streams/index.d.ts",
                    "export { Observable } from './internal/Observable';\n",
                ),
                (
                    "node_modules/streams/internal/Observable.d.ts",
                    "import { Subscriber } from './Subscriber';\nexport declare class Observable<T> {\n    constructor(subscribe?: (subscriber: Subscriber<T>) => void);\n}\n",
                ),
                (
                    "node_modules/streams/internal/Subscriber.d.ts",
                    "export interface Subscriber<T> { readonly closed: boolean; next(value: T): void }\n",
                ),
                (
                    "use.ts",
                    "import { Observable } from 'streams';\nexport function make() {\n    return new Observable(subscriber => {\n        subscriber.next(1);\n        if (subscriber.closed) {\n            return;\n        }\n    });\n}\n",
                ),
            ],
        );
        assert_eq!(
            audit.files_scanned, 1,
            "dependency declarations are not audit targets"
        );
        assert!(
            !null_findings(&audit)
                .iter()
                .any(|(line, _)| *line == 4 || *line == 5),
            "the re-exported declaration must type the callback parameter: {:?}",
            audit.findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_nested_generic_type_arguments_close_on_a_folded_shift_token() {
        // `Partial<Observer<T>> | ((value: T) => void)` lexes the closing `>>` as one shift token,
        // while a type needs one `>` per list. Missing this dropped the whole member.
        let src = "export declare class C<T> {\n    m(a?: Partial<Observer<T>> | ((value: T) => void)): void;\n}\n";
        let file = parser::parse(src, "nested.d.ts").expect("parse");
        let parsed = format!("{:?}", file.statements);
        assert!(
            parsed.contains("ClassDecl") && parsed.contains("\"m\""),
            "the member with a nested generic argument must survive parsing: {parsed}"
        );
    }

    #[test]
    fn test_shift_operator_stays_an_expression_operator() {
        // Splitting a run of `>` must not turn an expression shift into two comparisons.
        let src = "export function f(a: number, b: number) {\n    return a >> b;\n}\n";
        let file = parser::parse(src, "shift.ts").expect("parse");
        let parsed = format!("{:?}", file.statements);
        assert!(parsed.contains("Shr"), "`a >> b` must stay a shift: {parsed}");
    }

    #[test]
    fn test_pnpm_layout_resolves_declaration_files() {
        let (audit, dir) = audit_fixture(
            "pnpm",
            &[
                (
                    "use.ts",
                    "import { Crate } from 'crate';\nexport function ok(crate: Crate) {\n    crate.shop.stack();\n}\nexport function bad(crate: Crate) {\n    crate.spare.stack();\n}\n",
                ),
                (
                    "node_modules/.pnpm/crate@2.1.0/node_modules/crate/package.json",
                    "{\"name\":\"crate\",\"types\":\"index.d.ts\"}",
                ),
                (
                    "node_modules/.pnpm/crate@2.1.0/node_modules/crate/index.d.ts",
                    "export interface Shelf { stack(): void }\nexport interface Crate { shop: Shelf; spare: Shelf | null }\n",
                ),
            ],
        );
        let findings = null_findings(&audit);
        assert!(
            !findings.iter().any(|(line, _)| *line == 3),
            "pnpm store layout must resolve: {:?}",
            findings
        );
        assert!(
            findings.iter().any(|(line, _)| *line == 6),
            "pnpm store layout must also expose the nullable member: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_tsconfig_types_are_indexed() {
        let (audit, dir) = audit_fixture(
            "type-roots",
            &[
                (
                    "tsconfig.json",
                    "{\"compilerOptions\":{\"types\":[\"globals\"]}}",
                ),
                (
                    "node_modules/@types/globals/index.d.ts",
                    "interface Globals { panel: Panel }\ninterface Panel { open(): void }\n",
                ),
                (
                    "use.ts",
                    "export function ok(globals: Globals) {\n    globals.panel.open();\n}\n",
                ),
            ],
        );
        assert!(
            !null_findings(&audit).iter().any(|(line, _)| *line == 2),
            "a global type from `compilerOptions.types` must be indexed: {:?}",
            audit.findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_types_entry_resolves_through_a_parent_node_modules() {
        // A workspace member has no node_modules of its own, and the compiler still resolves its
        // `types` entry from the workspace root, so the nullable member has to be known.
        let (audit, dir) = audit_fixture(
            "type-roots-hoisted",
            &[
                (
                    "packages/app/tsconfig.json",
                    "{\"compilerOptions\":{\"types\":[\"node\"]}}",
                ),
                (
                    "node_modules/@types/node/index.d.ts",
                    "interface Globals { panel: Panel | null }
interface Panel { open(): void }
",
                ),
                (
                    "packages/app/src/use.ts",
                    "export function ok(globals: Globals) {
    globals.panel.open();
}
",
                ),
            ],
        );
        assert!(
            null_findings(&audit).iter().any(|(line, _)| *line == 2),
            "the hoisted global type must be known, exposing the nullable member: {:?}",
            audit.findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_types_entry_does_not_pull_in_unlisted_packages() {
        // An explicit `types` list replaces implicit inclusion: a package that is not listed is
        // not part of the program, so its declarations must never prove a deref safe.
        let (audit, dir) = audit_fixture(
            "type-roots-explicit",
            &[
                (
                    "packages/app/tsconfig.json",
                    "{\"compilerOptions\":{\"types\":[\"node\"]}}",
                ),
                (
                    "node_modules/@types/node/index.d.ts",
                    "interface NodeThing { id: number }
",
                ),
                (
                    "node_modules/@types/extra/index.d.ts",
                    "interface Globals { panel: Panel | null }
interface Panel { open(): void }
",
                ),
                (
                    "packages/app/src/use.ts",
                    "export function ok(globals: Globals) {
    globals.panel.open();
}
",
                ),
            ],
        );
        assert!(
            !null_findings(&audit).iter().any(|(line, _)| *line == 2),
            "an unlisted @types package must not be part of the program: {:?}",
            audit.findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_declare_module_resolves_without_an_installed_package() {
        let (audit, dir) = audit_fixture(
            "ambient-module",
            &[
                (
                    "virtual.d.ts",
                    "declare module \"virtual-host\" {\n    export interface Port { dial(): void }\n    export interface Host { port: Port; spare: Port | null }\n}\n",
                ),
                (
                    "use.ts",
                    "import { Host } from 'virtual-host';\nexport function ok(host: Host) {\n    host.port.dial();\n}\nexport function bad(host: Host) {\n    host.spare.dial();\n}\n",
                ),
            ],
        );
        let findings = null_findings(&audit);
        assert!(
            !findings.iter().any(|(line, _)| *line == 3),
            "`declare module` must satisfy the import: {:?}",
            findings
        );
        assert!(
            findings.iter().any(|(line, _)| *line == 6),
            "a nullable member of an ambient module must stay a finding: {:?}",
            findings
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_post_deref_flow_reports_first_access_only_once() {
        let src = r#"
export function sequential(t) {
    t.a();
    t.b();
    t.c();
}

export function branched(t, cond: boolean) {
    if (cond) {
        t.a();
    }
    t.b();
}
"#;
        let (audit, dir) = audit_fixture("post-deref", &[("post_deref.ts", src)]);
        let findings: Vec<(usize, String, String)> = audit
            .findings
            .iter()
            .map(|f| (f.line, f.class.clone(), f.verdict.clone()))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);

        // `sequential`: first access (line 3) reports, lines 4 and 5 are dominated.
        assert!(
            findings.iter().any(|(line, _, _)| *line == 3),
            "first unguarded access must still report: {:?}",
            findings
        );
        assert!(
            !findings.iter().any(|(line, _, _)| *line == 4 || *line == 5),
            "subsequent dominated accesses should be suppressed: {:?}",
            findings
        );

        // `branched`: branch does not dominate join, so both line 10 and line 12 report.
        assert!(
            findings.iter().any(|(line, _, _)| *line == 10),
            "branch access must report: {:?}",
            findings
        );
        assert!(
            findings.iter().any(|(line, _, _)| *line == 12),
            "post-branch access must still report when branch may not run: {:?}",
            findings
        );
    }

    #[test]
    fn test_post_deref_invalidation_on_reassignment() {
        let src = r#"
function maybeNull(): { a(): void; b(): void } | null {
    return null;
}

export function reassignedIdent(t) {
    t.a();
    t = maybeNull();
    t.b();
}

export function reassignedMember(obj: { p: { a(): void; b(): void } | null }) {
    obj.p.a();
    obj.p = null;
    obj.p.b();
}
"#;
        let (audit, dir) = audit_fixture("post-deref-rebind", &[("rebind.ts", src)]);
        let findings: Vec<(usize, String, String)> = audit
            .findings
            .iter()
            .map(|f| (f.line, f.class.clone(), f.verdict.clone()))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);

        // `reassignedIdent`: line 7 reports, line 8 reassigns to nullable, so line 9 MUST report again.
        assert!(
            findings.iter().any(|(line, _, _)| *line == 7),
            "first access must report: {:?}",
            findings
        );
        assert!(
            findings.iter().any(|(line, _, _)| *line == 9),
            "reassigned nullable binding must not stay guarded_non_null: {:?}",
            findings
        );

        // `reassignedMember`: line 13 reports, line 14 assigns null, line 15 MUST report proved-defect.
        assert!(
            findings.iter().any(|(line, _, verdict)| *line == 15 && verdict == "proved-defect"),
            "member reassigned to null must report proved-defect: {:?}",
            findings
        );
    }
}
