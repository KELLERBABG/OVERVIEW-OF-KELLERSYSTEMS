//! Assembly Micro-Op Verifier (TASK-05)
//!
//! Analyzes x86_64 (AT&T & Intel syntax) and AArch64 assembly sources,
//! verifying memory safety, stack frame integrity, callee-saved register
//! preservation, alignment invariants, and arithmetic safety under C-RMM.
//!
//! Entry point: `audit_path(path: &Path) -> Result<LangAudit, String>`.
//! Audit-only by construction: reads source files and never mutates them.

#![allow(unused_imports, dead_code)]

pub mod ast;
pub mod parser;
pub mod lower;

pub use ast::{Arch, Function, Instruction, Operand, Reg, RegClass};
pub use parser::{ParseError, Parser};
pub use lower::{LowerError, LoweringResult, MicroOp, OpKind, Verifier};

use std::fs;
use std::path::Path;
use crate::langaudit::{collect_files, LangAudit};

/// Audit a path (.s/.S file or directory of assembly files) in audit-only mode.
pub fn audit_path(path: &Path) -> Result<LangAudit, String> {
    if !path.exists() {
        return Err(format!("path does not exist: {}", path.display()));
    }

    let files = if path.is_file() {
        vec![path.to_path_buf()]
    } else {
        collect_files(path, &["s", "S"])
    };

    let mut audit = LangAudit::new("asm", path);
    audit.notes.push("Assembly (x86_64 / AArch64) C-RMM static verification engine".into());

    for file in &files {
        audit.files_scanned += 1;
        let file_str = file.display().to_string();

        let content = match fs::read(file) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                audit.files_unparsed += 1;
                audit.notes.push(format!("could not read {}: {}", file_str, e));
                continue;
            }
        };

        // Files for instruction sets the verifier does not model are reported as
        // unparsed instead of being forced through the x86_64/AArch64 mapping.
        if let Some(reason) = Parser::unsupported_isa(&content) {
            audit.files_unparsed += 1;
            audit
                .notes
                .push(format!("{}: unsupported instruction set ({})", file_str, reason));
            continue;
        }

        let arch = Parser::detect_arch(&file_str, &content);
        let (functions, unparsed_lines) = Parser::parse_file(arch, &content);

        if functions.is_empty() {
            // Check if source contains executable assembly instructions that could not be parsed
            if Parser::has_unparsed_executable_code(arch, &content, unparsed_lines) {
                audit.files_unparsed += 1;
                audit.notes.push(format!("no functions parsed from {}", file_str));
            }
            continue;
        }

        let verifier = Verifier::new(arch)
            .with_stack_return_slot(Parser::stack_return_address_on_stack(&content));
        for func in &functions {
            let _vir_func = verifier.to_vir_function(func);
            let res = verifier.verify_function(func, &file_str);
            audit.functions_lowered += res.functions_lowered;
            audit.obligations_total += res.obligations_total;
            audit.obligations_proved_safe += res.obligations_proved_safe;
            audit.findings.extend(res.findings);
        }
    }

    Ok(audit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_address_computation_is_not_a_memory_write() {
        // Alpha `lda sp, -FRAME(sp)` computes a stack address; it must not be read as a
        // store into the return-address slot.
        let src = r#"
        .globl addr_math
        addr_math:
            lda sp, -16(sp)
            lda sp, 16(sp)
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        assert!(
            res.findings.iter().all(|f| f.class != "asm-stack-smash"),
            "address computation must not count as a store: {:?}",
            res.findings
        );

        // The same holds for `lea`, whose memory operand is a source.
        let lea = r#"
        .globl lea_safe
        lea_safe:
            leaq -8(%rsp), %rax
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, lea);
        let res = verifier.verify_function(&funcs[0], "test.s");
        assert!(
            res.findings.iter().all(|f| f.class != "asm-stack-smash"),
            "lea must not count as a store: {:?}",
            res.findings
        );

        // A load whose memory operand is written in the non-x86 `reg, disp(base)` form is
        // a source as well; only the register is written.
        let load = r#"
        .globl load_safe
        load_safe:
            ldw a0, (sp, 20)
            ld.w a3, (sp, 32)
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, load);
        let res = verifier.verify_function(&funcs[0], "test.s");
        assert!(
            res.findings.iter().all(|f| f.class != "asm-stack-smash"),
            "a load must not count as a stack write: {:?}",
            res.findings
        );

        // A store keeps the memory operand as its destination.
        let store = r#"
        .globl store_vuln
        store_vuln:
            stw a0, (sp, 0)
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, store);
        let res = verifier.verify_function(&funcs[0], "test.s");
        assert!(
            res.findings.iter().any(|f| f.class == "asm-stack-smash"),
            "a store to (sp, 0) must stay a finding: {:?}",
            res.findings
        );

        // A genuine store to (%rsp) stays a proved defect.
        let vuln = r#"
        .globl real_store
        real_store:
            movq $0, (%rsp)
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, vuln);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let smash = res
            .findings
            .iter()
            .find(|f| f.class == "asm-stack-smash")
            .expect("a real (%rsp) store must stay a finding");
        assert_eq!(smash.verdict, "proved-defect");
    }

    #[test]
    fn test_x87_loads_are_not_stack_writes() {
        // `fldl`/`fldt` read memory into st(0); only `fst*` stores.
        let src = r#"
        .globl x87_load
        x87_load:
            fldl 8(%rsp)
            fldt (%rsp)
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        assert!(
            res.findings.iter().all(|f| f.class != "asm-stack-smash"),
            "x87 loads must not count as stack writes: {:?}",
            res.findings
        );
        // ... but they do carry the read obligation for the addresses they touch, and a
        // read inside the frame / caller argument area is proved safe instead of dropped.
        assert!(
            res.obligations_total >= 2 && res.obligations_proved_safe == res.obligations_total,
            "x87 stack reads must be accounted and proved: {} of {}",
            res.obligations_proved_safe,
            res.obligations_total
        );

        // A real x87 store to (%rsp) stays a finding.
        let vuln = r#"
        .globl x87_store
        x87_store:
            fstl (%rsp)
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, vuln);
        let res = verifier.verify_function(&funcs[0], "test.s");
        assert!(
            res.findings.iter().any(|f| f.class == "asm-stack-smash"),
            "an x87 store to (%rsp) must stay a finding: {:?}",
            res.findings
        );
    }

    #[test]
    fn test_stack_smash_vuln_entry() {
        let src = r#"
        .globl vuln_entry_smash
        vuln_entry_smash:
            movq $0, (%rsp)
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let smash = res.findings.iter().find(|f| f.class == "asm-stack-smash");
        assert!(smash.is_some(), "expected stack-smash finding for write to (%rsp)");
        assert_eq!(smash.unwrap().verdict, "proved-defect");
    }

    #[test]
    fn test_stack_smash_vuln_overflow() {
        let src = r#"
        .globl vuln_overflow
        vuln_overflow:
            subq $32, %rsp
            movq %rax, 40(%rsp)
            addq $32, %rsp
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let smash = res.findings.iter().find(|f| f.class == "asm-stack-smash");
        assert!(smash.is_some(), "expected stack-smash finding for write exceeding frame");
        assert_eq!(smash.unwrap().verdict, "proved-defect");
    }

    #[test]
    fn test_stack_smash_safe() {
        let src = r#"
        .globl safe_stack
        safe_stack:
            subq $32, %rsp
            movq %rax, 16(%rsp)
            addq $32, %rsp
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let smash = res.findings.iter().find(|f| f.class == "asm-stack-smash");
        assert!(smash.is_none(), "unexpected stack smash finding in safe code");
        assert!(res.obligations_proved_safe > 0);
    }

    #[test]
    fn test_unaligned_simd_vuln() {
        let src = r#"
        .globl vuln_simd
        vuln_simd:
            subq $32, %rsp
            movaps 8(%rsp), %xmm0
            addq $32, %rsp
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let simd = res.findings.iter().find(|f| f.class == "asm-unaligned-simd");
        assert!(simd.is_some(), "expected unaligned SIMD finding");
        assert_eq!(simd.unwrap().verdict, "proved-defect");
    }

    #[test]
    fn test_unaligned_simd_safe() {
        let src = r#"
        .globl safe_simd
        safe_simd:
            pushq %rbp
            movq %rsp, %rbp
            subq $32, %rsp
            movaps -16(%rbp), %xmm0
            leave
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let simd = res.findings.iter().find(|f| f.class == "asm-unaligned-simd");
        assert!(simd.is_none(), "unexpected unaligned SIMD finding in safe aligned code");
    }

    #[test]
    fn test_callee_saved_clobber_vuln() {
        let src = r#"
        .globl vuln_clobber
        vuln_clobber:
            movq $42, %rbx
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let clobber = res.findings.iter().find(|f| f.class == "asm-callee-saved-clobber");
        assert!(clobber.is_some(), "expected callee-saved clobber finding for rbx");
        assert_eq!(clobber.unwrap().verdict, "proved-defect");
    }

    #[test]
    fn test_callee_saved_clobber_safe() {
        let src = r#"
        .globl safe_clobber
        safe_clobber:
            pushq %rbx
            movq $42, %rbx
            popq %rbx
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let clobber = res.findings.iter().find(|f| f.class == "asm-callee-saved-clobber");
        assert!(clobber.is_none(), "unexpected callee-saved clobber finding in safe code");
    }

    #[test]
    fn test_stack_imbalance_vuln() {
        let src = r#"
        .globl vuln_imbalance
        vuln_imbalance:
            subq $16, %rsp
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let imbal = res.findings.iter().find(|f| f.class == "asm-stack-imbalance");
        assert!(imbal.is_some(), "expected stack imbalance finding");
        assert_eq!(imbal.unwrap().verdict, "proved-defect");
    }

    #[test]
    fn test_stack_imbalance_safe() {
        let src = r#"
        .globl safe_balance
        safe_balance:
            subq $16, %rsp
            addq $16, %rsp
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let imbal = res.findings.iter().find(|f| f.class == "asm-stack-imbalance");
        assert!(imbal.is_none(), "unexpected stack imbalance finding in safe code");
    }

    #[test]
    fn test_div_by_zero_vuln_constant() {
        let src = r#"
        .globl vuln_div0
        vuln_div0:
            xorq %rcx, %rcx
            idivq %rcx
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let div0 = res.findings.iter().find(|f| f.class == "asm-div-by-zero");
        assert!(div0.is_some(), "expected div by zero finding");
        assert_eq!(div0.unwrap().verdict, "proved-defect");
    }

    #[test]
    fn test_div_by_zero_vuln_unguarded() {
        let src = r#"
        .globl vuln_div_unguarded
        vuln_div_unguarded:
            idivq %rsi
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let div0 = res.findings.iter().find(|f| f.class == "asm-div-by-zero");
        assert!(div0.is_some(), "expected div by zero finding for unguarded divisor");
        assert_eq!(div0.unwrap().verdict, "possible-defect");
    }

    #[test]
    fn test_div_by_zero_safe_guarded() {
        let src = r#"
        .globl safe_div
        safe_div:
            testq %rsi, %rsi
            jz 1f
            idivq %rsi
        1:
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "test.s");
        let div0 = res.findings.iter().find(|f| f.class == "asm-div-by-zero");
        assert!(div0.is_none(), "unexpected div by zero finding in guarded code");
    }

    #[test]
    fn test_intel_syntax() {
        let src = r#"
        vuln_intel:
            sub rsp, 32
            mov [rsp + 40], rax
            add rsp, 32
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::X86_64);
        let res = verifier.verify_function(&funcs[0], "intel.s");
        let smash = res.findings.iter().find(|f| f.class == "asm-stack-smash");
        assert!(smash.is_some(), "expected stack smash in Intel syntax");
    }

    #[test]
    fn test_aarch64_clobber_and_imbalance() {
        let src = r#"
        vuln_aarch64:
            sub sp, sp, #32
            mov x19, #42
            sdiv x0, x1, xzr
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::AArch64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::AArch64);
        let res = verifier.verify_function(&funcs[0], "aarch64.s");

        assert!(res.findings.iter().any(|f| f.class == "asm-stack-imbalance"));
        assert!(res.findings.iter().any(|f| f.class == "asm-callee-saved-clobber"));
        assert!(res.findings.iter().any(|f| f.class == "asm-div-by-zero"));
    }

    #[test]
    fn test_aarch64_safe() {
        let src = r#"
        safe_aarch64:
            stp x29, x30, [sp, #-32]!
            stp x19, x20, [sp, #16]
            mov x19, #42
            ldp x19, x20, [sp, #16]
            ldp x29, x30, [sp], #32
            ret
        "#;
        let (funcs, _) = Parser::parse_file(Arch::AArch64, src);
        assert_eq!(funcs.len(), 1);
        let verifier = Verifier::new(Arch::AArch64);
        let res = verifier.verify_function(&funcs[0], "safe_aarch64.s");
        assert!(res.findings.is_empty(), "expected 0 findings in safe aarch64 code: {:?}", res.findings);
    }

    #[test]
    fn test_asm_cases_suite() {
        let path = Path::new("tests/asm_cases");
        let audit = audit_path(path).expect("audit_path failed on tests/asm_cases");
        assert_eq!(audit.files_scanned, 2);
        assert_eq!(audit.files_unparsed, 0);
        assert!(audit.functions_lowered >= 15, "functions: {}", audit.functions_lowered);
        assert!(audit.obligations_total > 0);
        assert!(audit.obligations_proved_safe > 0);

        let classes: std::collections::HashSet<&str> = audit.findings.iter().map(|f| f.class.as_str()).collect();
        assert!(classes.contains("asm-stack-smash"), "missing asm-stack-smash: {:?}", classes);
        assert!(classes.contains("asm-unaligned-simd"), "missing asm-unaligned-simd: {:?}", classes);
        assert!(classes.contains("asm-callee-saved-clobber"), "missing asm-callee-saved-clobber: {:?}", classes);
        assert!(classes.contains("asm-stack-imbalance"), "missing asm-stack-imbalance: {:?}", classes);
        assert!(classes.contains("asm-div-by-zero"), "missing asm-div-by-zero: {:?}", classes);
    }

    #[test]
    fn test_vir_smt_discharge_in_asm() {
        let src = r#"
        .globl safe_bounded_div
        safe_bounded_div:
            cmpq $1, %rsi
            jl .Lout1
            cmpq $10, %rsi
            jg .Lout1
            idivq %rsi
            ret

        .globl unsafe_bounded_div
        unsafe_bounded_div:
            cmpq $0, %rsi
            jl .Lout2
            cmpq $5, %rsi
            jg .Lout2
            idivq %rsi
            ret

        .globl safe_indexed_stack
        safe_indexed_stack:
            subq $32, %rsp
            cmpq $0, %rcx
            jl .Lout3
            cmpq $2, %rcx
            jg .Lout3
            movq %rax, 8(%rsp, %rcx, 8)
            addq $32, %rsp
            ret

        .globl unsafe_indexed_stack
        unsafe_indexed_stack:
            subq $32, %rsp
            cmpq $0, %rcx
            jl .Lout4
            cmpq $3, %rcx
            jg .Lout4
            movq %rax, 8(%rsp, %rcx, 8)
            addq $32, %rsp
            ret

        .globl unguarded_div
        unguarded_div:
            idivq %rsi
            ret
        "#;

        let (funcs, _) = Parser::parse_file(Arch::X86_64, src);
        assert_eq!(funcs.len(), 5);
        let verifier = Verifier::new(Arch::X86_64);

        // Verify VirFunction lowering + optimize_function
        let vir_fn = verifier.to_vir_function(&funcs[0]);
        assert_eq!(vir_fn.name, "safe_bounded_div");
        assert!(!vir_fn.blocks.is_empty());

        // 1. Safe bounded division (1 <= rsi <= 10) -> UNSAT -> proved safe
        let r0 = verifier.verify_function(&funcs[0], "vir_asm.s");
        assert!(r0.findings.is_empty(), "safe_bounded_div findings: {:?}", r0.findings);
        assert!(r0.obligations_proved_safe >= 1);

        // 2. Unsafe bounded division (0 <= rsi <= 5) -> SAT -> proved-defect with rsi=0
        let r1 = verifier.verify_function(&funcs[1], "vir_asm.s");
        let div_defects: Vec<_> = r1
            .findings
            .iter()
            .filter(|f| f.class == "asm-div-by-zero" && f.verdict == "proved-defect")
            .collect();
        assert_eq!(div_defects.len(), 1, "unsafe_bounded_div findings: {:?}", r1.findings);
        assert!(
            div_defects[0].message.contains("[Z3 witness:") && div_defects[0].message.contains("rsi=0"),
            "unexpected witness: {}",
            div_defects[0].message
        );

        // 3. Safe indexed stack write (frame 32, offset 8 + rcx*8, 0 <= rcx <= 2 -> [8, 24])
        let r2 = verifier.verify_function(&funcs[2], "vir_asm.s");
        assert!(r2.findings.is_empty(), "safe_indexed_stack findings: {:?}", r2.findings);
        assert!(r2.obligations_proved_safe >= 1);

        // 4. Unsafe indexed stack write (frame 32, offset 8 + rcx*8, 0 <= rcx <= 3 -> 32 == frame_size)
        let r3 = verifier.verify_function(&funcs[3], "vir_asm.s");
        let stack_defects: Vec<_> = r3
            .findings
            .iter()
            .filter(|f| f.class == "asm-stack-smash" && f.verdict == "proved-defect")
            .collect();
        assert_eq!(stack_defects.len(), 1, "unsafe_indexed_stack findings: {:?}", r3.findings);
        assert!(
            stack_defects[0].message.contains("[Z3 witness:") && stack_defects[0].message.contains("rcx=3"),
            "unexpected stack witness: {}",
            stack_defects[0].message
        );

        // 5. Unconstrained register must remain possible-defect without spawning Z3
        let r4 = verifier.verify_function(&funcs[4], "vir_asm.s");
        assert_eq!(r4.findings.len(), 1);
        assert_eq!(r4.findings[0].class, "asm-div-by-zero");
        assert_eq!(r4.findings[0].verdict, "possible-defect");
    }

    #[test]
    fn test_gnu_s_preprocessing_entry_endproc_and_macro_headers() {
        let gnu_src = r#"
/* Copyright (C) Free Software Foundation, Inc.
   <https://www.gnu.org/licenses/> */
#include <sysdep.h>
#ifdef __x86_64__
# define ARG_REG %rdi
# define MULTI_LINE_MACRO(x) \
    /* multi-line comment inside macro \
       with movq and ret: inside comment */ \
    movq x, %rax; \
    ret
#endif

.macro HELPER_MACRO dst, src
    movq \src, \dst
    ret
.endm

ENTRY(glibc_fast_copy)
    cfi_startproc
    pushq %rbp
    movq %rsp, %rbp
    movq ARG_REG, %rax
    popq %rbp
    cfi_endproc
    ret
END(glibc_fast_copy)
libc_hidden_builtin_def (glibc_fast_copy)

GLOBAL(glibc_helper_fn)
    pushq %rbp
    movq %rsp, %rbp
    movq $42, %rax
    popq %rbp
    ret
ENDPROC(glibc_helper_fn)
weak_alias (glibc_helper_fn, __glibc_helper_fn)
"#;

        let (funcs, unparsed) = Parser::parse_file(Arch::X86_64, gnu_src);
        assert_eq!(unparsed, 0);
        assert_eq!(funcs.len(), 2);
        assert_eq!(funcs[0].name, "glibc_fast_copy");
        assert_eq!(funcs[1].name, "glibc_helper_fn");

        let verifier = Verifier::new(Arch::X86_64);
        let r0 = verifier.verify_function(&funcs[0], "glibc_fast_copy.S");
        assert!(r0.findings.is_empty());
        let r1 = verifier.verify_function(&funcs[1], "glibc_helper_fn.S");
        assert!(r1.findings.is_empty());

        // Pure macro / preprocessor header-only .S file must not count as files_unparsed
        let header_only_s = r#"
/* GNU C Library header-only .S wrapper
   See <https://www.gnu.org/licenses/>.  */
#include <sysdep.h>
#ifndef MEMSET_SET_VEC0
# define MEMSET_SET_VEC0(val, reg) \
    movq val, reg; \
    ret
#endif
.macro VEC_NOP
    nop
.endm
libc_hidden_builtin_def (memset)
"#;
        let (hdr_funcs, hdr_unparsed) = Parser::parse_file(Arch::X86_64, header_only_s);
        assert!(hdr_funcs.is_empty());
        assert_eq!(hdr_unparsed, 0);
        assert!(!Parser::has_unparsed_executable_code(
            Arch::X86_64,
            header_only_s,
            hdr_unparsed
        ));

        // Verify via audit_path on a temporary directory containing both files
        let tmp_dir = std::env::temp_dir().join("keller_test_gnu_s_audit");
        let _ = fs::create_dir_all(&tmp_dir);
        let header_path = tmp_dir.join("header_only.S");
        let impl_path = tmp_dir.join("impl_entry.S");
        fs::write(&header_path, header_only_s).unwrap();
        fs::write(&impl_path, gnu_src).unwrap();

        let audit = audit_path(&tmp_dir).expect("audit_path should succeed");
        let _ = fs::remove_file(&header_path);
        let _ = fs::remove_file(&impl_path);
        let _ = fs::remove_dir(&tmp_dir);

        assert_eq!(audit.files_scanned, 2);
        assert_eq!(
            audit.files_unparsed, 0,
            "expected 0 unparsed files, got notes: {:?}",
            audit.notes
        );
        assert_eq!(audit.functions_lowered, 2);
    }
}
