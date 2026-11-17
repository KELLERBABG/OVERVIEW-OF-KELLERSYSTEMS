//! Formal inductive verification.
//!
//! Implements the Keller tri-clause inductive proof (masterplan Pillar 1) as a
//! general, solver-backed engine rather than a single hard-coded loop schema:
//!
//! ```text
//! Base case:     P                       ⟹ I
//! Inductive step: I ∧ guard              ⟹ I[next]
//! Safety goal:   I ∧ ¬guard              ⟹ goal
//! ```
//!
//! Each obligation is discharged by asking native Z3 whether its *negation* is
//! satisfiable. UNSAT means the implication holds; SAT yields a concrete
//! counter-example valuation; unknown/error is reported as inconclusive.
//!
//! Honesty boundary: `Proven` means the supplied symbolic model
//! (`init`/`invariant`/`guard`/`transitions`/`goal`) is inductively valid. It is a
//! genuine Hoare-style proof *relative to that model*, not a claim about arbitrary
//! deployed bytecode. Faithfully extracting the model from bytecode is the job of
//! the loop-induction pipeline; an unfaithful model proves nothing about the
//! contract. The engine never invents a proof when the solver is unavailable.

use crate::path_constraints::PathConstraint;
use crate::smt::{SmtModelValue, SmtResult, SmtSolver};
use crate::types::{SymExpr, SymVarId, SymbolicValue};
use serde::Serialize;
use std::collections::BTreeMap;

/// How severe a violated invariant is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InvariantSeverity {
    /// Critical — likely leads to loss of funds or unauthorized access.
    Critical,
    /// High — serious security concern.
    High,
    /// Medium — potential issue in edge cases.
    Medium,
    /// Low — informational or best-practice.
    Low,
}

/// The outcome of verifying a property.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VerificationResult {
    /// Every obligation discharged (UNSAT): the model is inductively valid.
    Proven,
    /// An obligation is satisfiable — a concrete counter-example exists.
    Violated {
        /// The failing obligation(s) and their solver valuation.
        counter_example: String,
    },
    /// The solver could not decide an obligation (unknown/error/timeout).
    Inconclusive(String),
}

/// One variable's next-state assignment in the loop body.
#[derive(Debug, Clone)]
pub struct Transition {
    /// The pre-state variable being updated.
    pub variable: SymVarId,
    /// Its next-state value, expressed over pre-state variables.
    pub next: SymbolicValue,
}

/// A general inductive verification problem (the tri-clause model).
#[derive(Debug, Clone)]
pub struct InductionProblem {
    /// Human-readable name.
    pub name: String,
    /// Precondition `P` constraining the initial state (conjoined).
    pub init: Vec<SymbolicValue>,
    /// Candidate inductive invariant `I` (nonzero = true).
    pub invariant: SymbolicValue,
    /// Loop continuation guard (nonzero = continue iterating).
    pub guard: SymbolicValue,
    /// Simultaneous next-state assignments for the loop body.
    pub transitions: Vec<Transition>,
    /// Safety goal that must hold on loop exit (`I ∧ ¬guard ⟹ goal`).
    pub goal: SymbolicValue,
    /// Severity if the invariant is violated.
    pub severity: InvariantSeverity,
}

/// Which tri-clause obligation a report describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Obligation {
    /// `P ⟹ I`.
    Base,
    /// `I ∧ guard ⟹ I[next]`.
    Step,
    /// `I ∧ ¬guard ⟹ goal`.
    Safety,
}

/// The solver verdict for a single obligation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObligationStatus {
    /// Negation UNSAT — the implication holds.
    Discharged,
    /// Negation SAT — a counter-example exists.
    Counterexample,
    /// Solver returned unknown or error.
    Unknown,
}

/// Per-obligation proof report.
#[derive(Debug, Clone, Serialize)]
pub struct ObligationReport {
    /// The obligation checked.
    pub obligation: Obligation,
    /// Its verdict.
    pub status: ObligationStatus,
    /// Counter-example valuation (empty unless `Counterexample`).
    pub model: Vec<SmtModelValue>,
}

/// The full result of an inductive proof attempt.
#[derive(Debug, Clone, Serialize)]
pub struct InductionProof {
    /// Problem name.
    pub name: String,
    /// Aggregated verdict.
    pub result: VerificationResult,
    /// Per-obligation reports (base, step, safety).
    pub obligations: Vec<ObligationReport>,
}

/// Simultaneously replace each symbolic variable with its next-state expression.
///
/// Replacement expressions are not re-substituted (a single structural pass),
/// which gives the simultaneous-update semantics required for an inductive step:
/// `I[next]` evaluates every updated variable against the *same* pre-state.
pub fn substitute(
    value: &SymbolicValue,
    next: &BTreeMap<SymVarId, SymbolicValue>,
) -> SymbolicValue {
    match value {
        SymbolicValue::Concrete(_) => value.clone(),
        SymbolicValue::Symbolic(id) => next.get(id).cloned().unwrap_or_else(|| value.clone()),
        SymbolicValue::Expression(expr) => {
            let s = |v: &SymbolicValue| substitute(v, next);
            let rebuilt = match expr.as_ref() {
                SymExpr::Add(a, b) => SymExpr::Add(s(a), s(b)),
                SymExpr::Sub(a, b) => SymExpr::Sub(s(a), s(b)),
                SymExpr::Mul(a, b) => SymExpr::Mul(s(a), s(b)),
                SymExpr::Div(a, b) => SymExpr::Div(s(a), s(b)),
                SymExpr::Mod(a, b) => SymExpr::Mod(s(a), s(b)),
                SymExpr::And(a, b) => SymExpr::And(s(a), s(b)),
                SymExpr::Or(a, b) => SymExpr::Or(s(a), s(b)),
                SymExpr::Xor(a, b) => SymExpr::Xor(s(a), s(b)),
                SymExpr::Not(a) => SymExpr::Not(s(a)),
                SymExpr::Shl(a, b) => SymExpr::Shl(s(a), s(b)),
                SymExpr::Shr(a, b) => SymExpr::Shr(s(a), s(b)),
                SymExpr::Byte(n, a) => SymExpr::Byte(*n, s(a)),
                SymExpr::Keccak256(a) => SymExpr::Keccak256(s(a)),
                SymExpr::MappingSlot(a, b) => SymExpr::MappingSlot(s(a), s(b)),
                SymExpr::Eq(a, b) => SymExpr::Eq(s(a), s(b)),
                SymExpr::Lt(a, b) => SymExpr::Lt(s(a), s(b)),
                SymExpr::Gt(a, b) => SymExpr::Gt(s(a), s(b)),
                SymExpr::Sload(a) => SymExpr::Sload(s(a)),
                SymExpr::CalldataLoad(a) => SymExpr::CalldataLoad(s(a)),
                SymExpr::Ite(c, a, b) => SymExpr::Ite(s(c), s(a), s(b)),
            };
            rebuilt.into()
        }
    }
}

fn format_model(model: &[SmtModelValue]) -> String {
    if model.is_empty() {
        return "no valuation returned".to_string();
    }
    model
        .iter()
        .map(|entry| format!("{} = {}", entry.variable, entry.value))
        .collect::<Vec<_>>()
        .join(", ")
}

fn aggregate(reports: &[ObligationReport]) -> VerificationResult {
    let violated: Vec<&ObligationReport> = reports
        .iter()
        .filter(|report| report.status == ObligationStatus::Counterexample)
        .collect();
    if !violated.is_empty() {
        let detail = violated
            .iter()
            .map(|report| {
                format!(
                    "{:?} obligation: {}",
                    report.obligation,
                    format_model(&report.model)
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        return VerificationResult::Violated {
            counter_example: detail,
        };
    }
    if let Some(unknown) = reports
        .iter()
        .find(|report| report.status == ObligationStatus::Unknown)
    {
        return VerificationResult::Inconclusive(format!(
            "solver returned unknown/error on the {:?} obligation",
            unknown.obligation
        ));
    }
    VerificationResult::Proven
}

fn check_obligation(
    solver: &SmtSolver,
    obligation: Obligation,
    conditions: Vec<SymbolicValue>,
) -> ObligationReport {
    let query = PathConstraint {
        conditions,
        feasible: true,
    };
    let (status, model) = match solver.check_sat(&query) {
        SmtResult::Unsat => (ObligationStatus::Discharged, Vec::new()),
        SmtResult::Sat(model) => (ObligationStatus::Counterexample, model),
        SmtResult::Unknown | SmtResult::Error(_) => (ObligationStatus::Unknown, Vec::new()),
    };
    ObligationReport {
        obligation,
        status,
        model,
    }
}

/// Prove (or refute) an inductive problem with the tri-clause obligation checks.
pub fn prove_inductive(solver: &SmtSolver, problem: &InductionProblem) -> InductionProof {
    let next: BTreeMap<SymVarId, SymbolicValue> = problem
        .transitions
        .iter()
        .map(|transition| (transition.variable, transition.next.clone()))
        .collect();
    let invariant_next = substitute(&problem.invariant, &next);

    let mut base = problem.init.clone();
    base.push(problem.invariant.is_zero());
    let step = vec![
        problem.invariant.clone(),
        problem.guard.clone(),
        invariant_next.is_zero(),
    ];
    let safety = vec![
        problem.invariant.clone(),
        problem.guard.is_zero(),
        problem.goal.is_zero(),
    ];

    let obligations = vec![
        check_obligation(solver, Obligation::Base, base),
        check_obligation(solver, Obligation::Step, step),
        check_obligation(solver, Obligation::Safety, safety),
    ];
    let result = aggregate(&obligations);
    InductionProof {
        name: problem.name.clone(),
        result,
        obligations,
    }
}

/// Batch inductive verification engine.
#[derive(Debug, Clone)]
pub struct Verifier {
    /// SMT solver used for every obligation.
    pub solver: SmtSolver,
    /// Registered problems.
    pub problems: Vec<InductionProblem>,
}

impl Verifier {
    /// Create a verifier backed by `solver`.
    pub fn new(solver: SmtSolver) -> Self {
        Self {
            solver,
            problems: Vec::new(),
        }
    }

    /// Register a problem for verification.
    pub fn add_problem(&mut self, problem: InductionProblem) {
        self.problems.push(problem);
    }

    /// Verify a single problem.
    pub fn verify_problem(&self, problem: &InductionProblem) -> InductionProof {
        prove_inductive(&self.solver, problem)
    }

    /// Verify every registered problem.
    pub fn verify_all(&self) -> Vec<InductionProof> {
        self.problems
            .iter()
            .map(|problem| self.verify_problem(problem))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smt::SmtConfig;

    const I: SymVarId = SymVarId(60_000);
    const N: SymVarId = SymVarId(60_001);

    fn solver() -> SmtSolver {
        SmtSolver::new(SmtConfig {
            timeout_ms: 20_000,
            ..SmtConfig::default()
        })
    }

    fn i() -> SymbolicValue {
        SymbolicValue::fresh(I)
    }
    fn n() -> SymbolicValue {
        SymbolicValue::fresh(N)
    }
    fn le(a: SymbolicValue, b: SymbolicValue) -> SymbolicValue {
        let gt: SymbolicValue = SymExpr::Gt(a, b).into();
        gt.is_zero()
    }
    fn counter_problem() -> InductionProblem {
        InductionProblem {
            name: "bounded_counter".to_string(),
            init: vec![SymExpr::Eq(i(), SymbolicValue::concrete(0)).into()],
            invariant: le(i(), n()),
            guard: SymExpr::Lt(i(), n()).into(),
            transitions: vec![Transition {
                variable: I,
                next: SymExpr::Add(i(), SymbolicValue::concrete(1)).into(),
            }],
            goal: SymExpr::Eq(i(), n()).into(),
            severity: InvariantSeverity::High,
        }
    }

    #[test]
    fn substitute_is_simultaneous() {
        let a = SymbolicValue::fresh(SymVarId(1));
        let b = SymbolicValue::fresh(SymVarId(2));
        let mut next = BTreeMap::new();
        next.insert(SymVarId(1), b.clone());
        next.insert(SymVarId(2), a.clone());
        let swapped: SymbolicValue = SymExpr::Add(a.clone(), b.clone()).into();
        assert_eq!(
            substitute(&swapped, &next),
            SymExpr::Add(b.clone(), a.clone()).into()
        );
        assert_eq!(substitute(&a, &next), SymbolicValue::fresh(SymVarId(2)));
        assert_eq!(
            substitute(&SymbolicValue::concrete(7), &next),
            SymbolicValue::concrete(7)
        );
        let unmapped = SymbolicValue::fresh(SymVarId(99));
        assert_eq!(substitute(&unmapped, &next), unmapped);
    }

    #[test]
    fn aggregate_prioritizes_counterexample_then_unknown() {
        let discharged = ObligationReport {
            obligation: Obligation::Base,
            status: ObligationStatus::Discharged,
            model: Vec::new(),
        };
        assert_eq!(
            aggregate(&[discharged.clone(), discharged.clone(), discharged.clone()]),
            VerificationResult::Proven
        );
        let unknown = ObligationReport {
            obligation: Obligation::Step,
            status: ObligationStatus::Unknown,
            model: Vec::new(),
        };
        assert!(matches!(
            aggregate(&[discharged.clone(), unknown.clone(), discharged.clone()]),
            VerificationResult::Inconclusive(_)
        ));
        let counterexample = ObligationReport {
            obligation: Obligation::Safety,
            status: ObligationStatus::Counterexample,
            model: vec![SmtModelValue {
                variable: "sym_60000".to_string(),
                value: "#x0000000000000000000000000000000000000000000000000000000000000001"
                    .to_string(),
            }],
        };
        assert!(matches!(
            aggregate(&[discharged, unknown, counterexample]),
            VerificationResult::Violated { .. }
        ));
    }

    #[test]
    fn bounded_counter_is_inductively_proven() {
        let proof = prove_inductive(&solver(), &counter_problem());
        assert_eq!(proof.result, VerificationResult::Proven);
        assert!(proof
            .obligations
            .iter()
            .all(|report| report.status == ObligationStatus::Discharged));
    }

    #[test]
    fn weak_invariant_fails_the_step() {
        let mut problem = counter_problem();
        problem.invariant = SymExpr::Eq(i(), SymbolicValue::concrete(0)).into();
        let proof = prove_inductive(&solver(), &problem);
        assert!(matches!(proof.result, VerificationResult::Violated { .. }));
        let step = proof
            .obligations
            .iter()
            .find(|report| report.obligation == Obligation::Step)
            .unwrap();
        assert_eq!(step.status, ObligationStatus::Counterexample);
        assert!(!step.model.is_empty());
    }

    #[test]
    fn missing_precondition_fails_the_base() {
        let mut problem = counter_problem();
        problem.init = Vec::new();
        problem.invariant = SymExpr::Eq(i(), SymbolicValue::concrete(0)).into();
        let proof = prove_inductive(&solver(), &problem);
        assert!(matches!(proof.result, VerificationResult::Violated { .. }));
        let base = proof
            .obligations
            .iter()
            .find(|report| report.obligation == Obligation::Base)
            .unwrap();
        assert_eq!(base.status, ObligationStatus::Counterexample);
    }

    #[test]
    fn wrong_exit_goal_fails_safety() {
        let mut problem = counter_problem();
        problem.goal = SymExpr::Eq(i(), SymbolicValue::concrete(0)).into();
        let proof = prove_inductive(&solver(), &problem);
        assert!(matches!(proof.result, VerificationResult::Violated { .. }));
        let safety = proof
            .obligations
            .iter()
            .find(|report| report.obligation == Obligation::Safety)
            .unwrap();
        assert_eq!(safety.status, ObligationStatus::Counterexample);
    }

    #[test]
    fn verifier_batches_problems() {
        let mut verifier = Verifier::new(solver());
        verifier.add_problem(counter_problem());
        let mut bad = counter_problem();
        bad.name = "weak".to_string();
        bad.invariant = SymExpr::Eq(i(), SymbolicValue::concrete(0)).into();
        verifier.add_problem(bad);
        let proofs = verifier.verify_all();
        assert_eq!(proofs.len(), 2);
        assert_eq!(proofs[0].result, VerificationResult::Proven);
        assert!(matches!(
            proofs[1].result,
            VerificationResult::Violated { .. }
        ));
    }

    #[test]
    fn concrete_model_short_circuits_without_solver() {
        let problem = InductionProblem {
            name: "concrete".to_string(),
            init: vec![SymbolicValue::concrete(1)],
            invariant: SymbolicValue::concrete(1),
            guard: SymbolicValue::concrete(0),
            transitions: Vec::new(),
            goal: SymbolicValue::concrete(1),
            severity: InvariantSeverity::Low,
        };
        let proof = prove_inductive(&solver(), &problem);
        assert_eq!(proof.result, VerificationResult::Proven);
    }
}
