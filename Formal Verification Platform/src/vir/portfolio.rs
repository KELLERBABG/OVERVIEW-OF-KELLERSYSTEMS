//! Keller Multi-Solver Portfolio Engine (`KELLER-SOLVE`).
//!
//! Orchestrates competitive racing across multiple SMT solvers:
//! - Z3 (Microsoft Research): Bitvector, Nonlinear real/integer arithmetic
//! - CVC5 (Stanford/Iowa): String theory, arrays, finite fields
//! - Bitwuzla: High-performance QF_BV bitvector solver
//!
//! Spawns competitive solver processes concurrently, returning the fastest conclusive verdict.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::Duration;

use crate::host_env::{self, Probe};

use serde::{Deserialize, Serialize};

use crate::python::solver::{parse_z3_model, SolverVerdict};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SolverBackendKind {
    KellerSat,
    Z3,
    Cvc5,
    Bitwuzla,
}

impl SolverBackendKind {
    pub fn name(&self) -> &'static str {
        match self {
            Self::KellerSat => "keller-sat",
            Self::Z3 => "z3",
            Self::Cvc5 => "cvc5",
            Self::Bitwuzla => "bitwuzla",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolverCandidate {
    pub kind: SolverBackendKind,
    pub path: PathBuf,
}

/// The file name of a Z3 binary on this platform.
fn z3_filename() -> &'static str {
    if cfg!(windows) {
        "z3.exe"
    } else {
        "z3"
    }
}

/// Every place a Z3 binary may live, in the order the portofolio should try them.
///
/// An explicit `Z3_PATH` always comes first, then the project-local install as the
/// audit's working directory sees it, then the one next to this crate, then
/// `Z3_HOME`, the platform default, and finally every `z3` on `PATH`. The list is
/// ordered rather than exclusive because a *present* binary can still be one the
/// host refuses to run: an install copied with text-mode damage, or a 32-bit build
/// on a 64-bit-only loader. Accepting such a file and then letting the solver fail
/// to spawn would turn every solver obligation into a fabricated counterexample.
fn z3_search_paths() -> Vec<PathBuf> {
    let name = z3_filename();
    let mut paths = Vec::new();
    if let Ok(explicit) = std::env::var("Z3_PATH") {
        if !explicit.is_empty() {
            paths.push(PathBuf::from(explicit));
        }
    }
    paths.push(PathBuf::from(".z3/current/bin").join(name));
    paths.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".z3/current/bin").join(name));
    if let Ok(home) = std::env::var("Z3_HOME") {
        if !home.is_empty() {
            paths.push(PathBuf::from(home).join("bin").join(name));
        }
    }
    paths.push(host_env::platform_default().join("bin").join(name));
    if let Ok(path_var) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for part in path_var.split(sep) {
            if !part.is_empty() {
                paths.push(PathBuf::from(part).join(name));
            }
        }
    }
    paths
}

/// The first candidate that is a file *and* actually starts.
fn first_runnable(paths: &[PathBuf], probe: &dyn Probe) -> Option<PathBuf> {
    paths
        .iter()
        .find(|path| probe.is_file(path) && probe.runs(path))
        .cloned()
}

/// Discover available SMT solvers installed on the host system or project-local directories.
pub fn discover_portfolio_solvers() -> Vec<SolverCandidate> {
    // The answer cannot change while a run lasts, and probing starts a process per
    // candidate: every obligation asks for this list, so it is resolved once.
    static DISCOVERED: OnceLock<Vec<SolverCandidate>> = OnceLock::new();
    DISCOVERED.get_or_init(discover_solvers_uncached).clone()
}

fn discover_solvers_uncached() -> Vec<SolverCandidate> {
    let mut candidates = Vec::new();

    // 1. Z3 solver discovery
    if let Some(path) = first_runnable(&z3_search_paths(), &host_env::RealProbe) {
        candidates.push(SolverCandidate {
            kind: SolverBackendKind::Z3,
            path,
        });
    }

    // 2. CVC5 solver discovery
    if let Ok(which_cvc5) = which("cvc5") {
        candidates.push(SolverCandidate {
            kind: SolverBackendKind::Cvc5,
            path: which_cvc5,
        });
    }

    // 3. Bitwuzla solver discovery
    if let Ok(which_bitwuzla) = which("bitwuzla") {
        candidates.push(SolverCandidate {
            kind: SolverBackendKind::Bitwuzla,
            path: which_bitwuzla,
        });
    }

    candidates
}

fn which(binary_name: &str) -> Result<PathBuf, ()> {
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let full_name = format!("{binary_name}{ext}");

    if let Ok(path_var) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for part in path_var.split(sep) {
            let candidate = PathBuf::from(part).join(&full_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(())
}

/// Dispatches an SMT query to a single solver backend.
pub fn solve_with_backend(
    smt_content: &str,
    candidate: &SolverCandidate,
    timeout_ms: u64,
) -> SolverVerdict {
    if candidate.kind == SolverBackendKind::KellerSat {
        return match crate::vir::sat::try_solve_bool_smt(smt_content) {
            Some(crate::vir::sat::BoolSmtResult::Unsat) => SolverVerdict::Pass,
            Some(crate::vir::sat::BoolSmtResult::Sat(model)) => SolverVerdict::Fail { model },
            None => SolverVerdict::Warn {
                reason: "keller-sat: query outside pure Boolean SMT-LIB2 subset".to_string(),
            },
        };
    }

    let mut cmd = Command::new(&candidate.path);
    let timeout_sec = (timeout_ms / 1000).max(1);

    match candidate.kind {
        SolverBackendKind::Z3 => {
            cmd.arg("-in").arg("-smt2").arg(format!("-T:{timeout_sec}"));
        }
        SolverBackendKind::Cvc5 => {
            cmd.arg("--lang=smt2.6")
                .arg(format!("--tlimit-per={timeout_ms}"))
                .arg("--produce-models");
        }
        SolverBackendKind::Bitwuzla => {
            cmd.arg("-m");
        }
        SolverBackendKind::KellerSat => unreachable!("handled in-process above"),
    }

    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return SolverVerdict::Warn {
                reason: format!("Failed to spawn {}: {e}", candidate.kind.name()),
            };
        }
    };

    if let Some(mut stdin) = child.stdin.take() {
        let input = format!("{}\n(get-model)\n", smt_content);
        let _ = stdin.write_all(input.as_bytes());
    }

    let output = match child.wait_with_output() {
        Ok(out) => out,
        Err(e) => {
            return SolverVerdict::Warn {
                reason: format!("{} execution failed: {e}", candidate.kind.name()),
            };
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();

    if trimmed.starts_with("unsat") {
        SolverVerdict::Pass
    } else if trimmed.starts_with("sat") {
        let model = parse_z3_model(&stdout);
        SolverVerdict::Fail { model }
    } else {
        SolverVerdict::Warn {
            reason: if trimmed.is_empty() {
                format!("{} returned empty response (timeout)", candidate.kind.name())
            } else {
                trimmed.lines().next().unwrap_or("unknown").to_string()
            },
        }
    }
}

/// Executes a competitive multi-solver race across all available solver backends.
///
/// Returns the first definitive verdict (`Pass` or `Fail`). If all available solvers
/// return inconclusive results or warnings, returns the first warning.
pub fn solve_racing_portfolio(
    smt_content: &str,
    candidates: &[SolverCandidate],
    timeout_ms: u64,
) -> SolverVerdict {
    // Zero-spawn fast path: if the query is pure propositional logic, solve it
    // in-process with `keller-sat` (model-verified on SAT, RUP-verified on UNSAT)
    // before spawning any external SMT solver process.
    match crate::vir::sat::try_solve_bool_smt(smt_content) {
        Some(crate::vir::sat::BoolSmtResult::Unsat) => return SolverVerdict::Pass,
        Some(crate::vir::sat::BoolSmtResult::Sat(model)) => return SolverVerdict::Fail { model },
        None => {}
    }

    if candidates.is_empty() {
        return SolverVerdict::Warn {
            reason: "No SMT solvers available in portfolio".to_string(),
        };
    }

    if candidates.len() == 1 {
        return solve_with_backend(smt_content, &candidates[0], timeout_ms);
    }

    let (tx, rx) = mpsc::channel();

    for candidate in candidates {
        let tx = tx.clone();
        let candidate = candidate.clone();
        let content = smt_content.to_string();

        std::thread::spawn(move || {
            let verdict = solve_with_backend(&content, &candidate, timeout_ms);
            let is_decisive = matches!(verdict, SolverVerdict::Pass | SolverVerdict::Fail { .. });
            let _ = tx.send((candidate.kind, verdict, is_decisive));
        });
    }

    drop(tx); // Close original sender

    let mut first_warn = None;
    let mut completed = 0;
    let total = candidates.len();

    while completed < total {
        if let Ok((_kind, verdict, is_decisive)) = rx.recv_timeout(Duration::from_millis(timeout_ms + 500)) {
            completed += 1;
            if is_decisive {
                return verdict;
            } else if first_warn.is_none() {
                first_warn = Some(verdict);
            }
        } else {
            break;
        }
    }

    first_warn.unwrap_or(SolverVerdict::Warn {
        reason: "All portfolio solvers timed out or returned unknown".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine description, so the ordering can be tested without unpacking two
    /// Z3 releases and breaking one of them.
    struct StubProbe {
        files: Vec<PathBuf>,
        broken: Vec<PathBuf>,
    }

    impl Probe for StubProbe {
        fn is_dir(&self, _path: &std::path::Path) -> bool {
            false
        }
        fn is_file(&self, path: &std::path::Path) -> bool {
            self.files.iter().any(|file| file == path)
        }
        fn runs(&self, path: &std::path::Path) -> bool {
            !self.broken.iter().any(|file| file == path)
        }
        fn read_dir(&self, _path: &std::path::Path) -> Vec<PathBuf> {
            Vec::new()
        }
    }

    #[test]
    fn test_a_present_but_broken_solver_is_skipped() {
        let broken = PathBuf::from(".z3/current/bin/z3.exe");
        let working = PathBuf::from("C:/z3/bin/z3.exe");
        let probe = StubProbe {
            files: vec![broken.clone(), working.clone()],
            broken: vec![broken.clone()],
        };
        assert_eq!(first_runnable(&[broken, working.clone()], &probe), Some(working));

        // Nothing that starts: no candidate at all, rather than a process that fails
        // on every obligation.
        let only_broken = StubProbe {
            files: vec![PathBuf::from(".z3/current/bin/z3.exe")],
            broken: vec![PathBuf::from(".z3/current/bin/z3.exe")],
        };
        assert_eq!(
            first_runnable(&[PathBuf::from(".z3/current/bin/z3.exe")], &only_broken),
            None
        );
    }

    #[test]
    fn test_solver_backend_names() {
        assert_eq!(SolverBackendKind::KellerSat.name(), "keller-sat");
        assert_eq!(SolverBackendKind::Z3.name(), "z3");
        assert_eq!(SolverBackendKind::Cvc5.name(), "cvc5");
        assert_eq!(SolverBackendKind::Bitwuzla.name(), "bitwuzla");
    }

    #[test]
    fn test_keller_sat_in_process_bool_fast_path() {
        let ksat = SolverCandidate {
            kind: SolverBackendKind::KellerSat,
            path: PathBuf::from("in-process"),
        };

        // UNSAT (RUP-verified in-process, no external solver needed)
        let unsat_smt = "(set-logic QF_UF)\n(declare-const a Bool)\n(declare-const b Bool)\n(assert (=> a b))\n(assert a)\n(assert (not b))\n(check-sat)\n";
        assert_eq!(solve_with_backend(unsat_smt, &ksat, 1000), SolverVerdict::Pass);
        assert_eq!(solve_racing_portfolio(unsat_smt, &[], 1000), SolverVerdict::Pass);

        // SAT (model-verified in-process, no external solver needed)
        let sat_smt = "(declare-const a Bool)\n(declare-const b Bool)\n(assert (xor a b))\n(assert a)\n(check-sat)\n";
        match solve_racing_portfolio(sat_smt, &[], 1000) {
            SolverVerdict::Fail { model } => {
                assert_eq!(model.get("a").map(String::as_str), Some("true"));
                assert_eq!(model.get("b").map(String::as_str), Some("false"));
            }
            other => panic!("expected SAT/Fail from keller-sat, got {other:?}"),
        }

        // Non-Boolean QF_BV query cleanly returns Warn on keller-sat so portfolio falls back
        let bv_smt = "(set-logic QF_BV)\n(declare-const x (_ BitVec 32))\n(assert (= x (_ bv1 32)))\n(check-sat)\n";
        assert!(matches!(solve_with_backend(bv_smt, &ksat, 1000), SolverVerdict::Warn { .. }));
    }

    #[test]
    fn test_portfolio_discovery_finds_z3() {
        let solvers = discover_portfolio_solvers();
        // Z3 is installed in the project root (.z3/current/bin/z3.exe)
        assert!(!solvers.is_empty(), "Should discover at least one solver");
        assert!(
            solvers.iter().any(|s| s.kind == SolverBackendKind::Z3),
            "Z3 should be present in discovered solvers"
        );
    }

    #[test]
    fn test_portfolio_solve_unsat_formula() {
        let solvers = discover_portfolio_solvers();
        if let Some(z3) = solvers.iter().find(|s| s.kind == SolverBackendKind::Z3) {
            let smt = "(set-logic QF_BV)\n(declare-const x (_ BitVec 32))\n(assert (bvult x (_ bv0 32)))\n(check-sat)\n";
            let verdict = solve_with_backend(smt, z3, 5000);
            assert_eq!(verdict, SolverVerdict::Pass);
        }
    }

    #[test]
    fn test_portfolio_solve_sat_formula() {
        let solvers = discover_portfolio_solvers();
        if let Some(z3) = solvers.iter().find(|s| s.kind == SolverBackendKind::Z3) {
            let smt = "(set-logic QF_BV)\n(declare-const x (_ BitVec 32))\n(assert (= x (_ bv42 32)))\n(check-sat)\n(get-model)\n";
            let verdict = solve_with_backend(smt, z3, 5000);
            match verdict {
                SolverVerdict::Fail { model } => {
                    assert!(model.contains_key("x") || model.len() > 0);
                }
                other => panic!("Expected SAT/Fail, got {:?}", other),
            }
        }
    }
}
