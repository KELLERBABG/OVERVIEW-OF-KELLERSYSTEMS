use crate::path_constraints::PathConstraint;
use crate::smt::{SmtModelValue, SmtResult, SmtSolver};
use crate::state_explorer::ExplorationResult;
use crate::types::{SymExpr, SymVarId, SymbolicValue, U256};
use crate::verification::{
    prove_inductive, InductionProblem, InvariantSeverity, Transition, VerificationResult,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub struct LoopAssessment {
    pub header: usize,
    pub latch: usize,
    pub proof: String,
    pub gas_per_iteration: u64,
    pub gas_exhaustion: bool,
    pub model: Vec<SmtModelValue>,
    #[serde(skip)]
    pub observation: Option<crate::types::ExecutionState>,
}
fn path(conditions: Vec<SymbolicValue>) -> PathConstraint {
    PathConstraint {
        conditions,
        feasible: true,
    }
}
fn le(a: SymbolicValue, b: SymbolicValue) -> SymbolicValue {
    let gt: SymbolicValue = SymExpr::Gt(a, b).into();
    gt.is_zero()
}

/// Prove a monotonic up-counter loop `while (c < bound) { c += stride }` terminates
/// with `c >= bound` on exit, for any concrete positive `stride` and initial `c`.
///
/// The inductive invariant is `c <= bound + (stride - 1)` (the counter overshoots
/// the bound by at most `stride - 1`) conjoined with a non-overflow precondition
/// `bound <= MAX - (stride - 1)` so the bitvector addition cannot wrap. Base,
/// preservation, and exit obligations are discharged by the general inductive
/// engine. `stride == 1` reduces to the classic unit-stride proof.
pub fn prove_monotonic_counter(
    solver: &SmtSolver,
    init: SymbolicValue,
    stride: U256,
    bound: SymbolicValue,
) -> bool {
    if stride == U256::ZERO {
        return false;
    }
    let counter = SymbolicValue::fresh(SymVarId(50_000));
    let overshoot = stride.wrapping_sub(U256::ONE);
    let upper: SymbolicValue =
        SymExpr::Add(bound.clone(), SymbolicValue::Concrete(overshoot)).into();
    let max_safe = U256::MAX.wrapping_sub(overshoot);
    let non_overflow = le(bound.clone(), SymbolicValue::Concrete(max_safe));
    let invariant: SymbolicValue =
        SymExpr::And(le(counter.clone(), upper), non_overflow.clone()).into();
    let guard: SymbolicValue = SymExpr::Lt(counter.clone(), bound.clone()).into();
    let problem = InductionProblem {
        name: "monotonic_counter".to_string(),
        init: vec![
            SymExpr::Eq(counter.clone(), init.clone()).into(),
            le(init, bound.clone()),
            non_overflow,
        ],
        invariant,
        guard: guard.clone(),
        transitions: vec![Transition {
            variable: SymVarId(50_000),
            next: SymExpr::Add(counter, SymbolicValue::Concrete(stride)).into(),
        }],
        goal: guard.is_zero(),
        severity: InvariantSeverity::Medium,
    };
    matches!(
        prove_inductive(solver, &problem).result,
        VerificationResult::Proven
    )
}

/// Classic unit-stride counter proof (`init = 0`, `stride = 1`).
pub fn prove_unit_stride(solver: &SmtSolver, bound: SymbolicValue) -> bool {
    prove_monotonic_counter(solver, SymbolicValue::concrete(0), U256::ONE, bound)
}

/// A recognized monotonic counter loop model extracted from a trace cycle.
#[derive(Debug, Clone)]
struct CounterModel {
    init: SymbolicValue,
    stride: U256,
    bound: SymbolicValue,
}

fn is_valid(solver: &SmtSolver, constraints: &[SymbolicValue], claim: SymbolicValue) -> bool {
    let mut conditions = constraints.to_vec();
    conditions.push(claim.is_zero());
    matches!(solver.check_sat(&path(conditions)), SmtResult::Unsat)
}

/// Strip concrete `stride` additions from a counter expression to recover its
/// initial value (e.g. `Add(Add(0, 1), 1)` with stride 1 peels to `0`).
fn peel_stride(value: &SymbolicValue, stride: U256) -> SymbolicValue {
    let mut current = value.clone();
    loop {
        let peeled = match &current {
            SymbolicValue::Expression(expr) => match expr.as_ref() {
                SymExpr::Add(a, b) if b.as_concrete() == Some(stride) => Some(a.clone()),
                SymExpr::Add(a, b) if a.as_concrete() == Some(stride) => Some(b.clone()),
                _ => None,
            },
            _ => None,
        };
        match peeled {
            Some(next) => current = next,
            None => return current,
        }
    }
}

/// Recover the counter's initial value at loop entry. A concrete counter folds
/// during execution, so subtract `(iterations - 1) * stride` arithmetically; a
/// symbolic counter keeps its `Add` chain, so peel the stride layers instead.
fn recover_init(counter: &SymbolicValue, stride: U256, iterations: usize) -> SymbolicValue {
    let added = U256::from((iterations - 1) as u64).wrapping_mul(stride);
    if let Some(value) = counter.as_concrete() {
        return SymbolicValue::Concrete(value.wrapping_sub(added));
    }
    peel_stride(counter, stride)
}

/// Recognize a monotonic up-counter loop semantically rather than by a fixed
/// instruction layout: a cycle that adds a concrete positive stride to one stack
/// counter, guards it with `counter < bound`, and whose cross-iteration header
/// stacks confirm (via Z3) that the counter advances by exactly `stride` while the
/// bound stays invariant. Side-effecting cycles (calls, storage writes, creates,
/// selfdestruct) and unrecognized schemas return `None` (inconclusive).
fn recognize_counter_loop(
    solver: &SmtSolver,
    cycle: &[crate::types::TraceEvent],
    state: &crate::types::ExecutionState,
    previous: Option<&crate::types::ExecutionState>,
    iterations: usize,
) -> Option<CounterModel> {
    if cycle.iter().any(|event| {
        matches!(
            event.opcode,
            0x55 | 0x5d | 0xf0 | 0xf1 | 0xf2 | 0xf4 | 0xf5 | 0xfa | 0xff
        )
    }) {
        return None;
    }
    let previous = previous?;
    if state.stack.len() < 2 || state.stack.len() != previous.stack.len() {
        return None;
    }
    let stride = cycle
        .iter()
        .filter(|event| event.opcode == 0x01)
        .find_map(|event| {
            event
                .inputs
                .iter()
                .find_map(|value| value.as_concrete())
                .filter(|value| *value > U256::ZERO)
        })?;
    let mut counter_slot = None;
    let mut invariant_slots = Vec::new();
    for slot in 0..state.stack.len() {
        if state.stack[slot] == previous.stack[slot] {
            invariant_slots.push(slot);
        } else if counter_slot.is_none() {
            counter_slot = Some(slot);
        } else {
            return None;
        }
    }
    let counter_slot = counter_slot?;
    let advance: SymbolicValue = SymExpr::Eq(
        state.stack[counter_slot].clone(),
        SymExpr::Add(
            previous.stack[counter_slot].clone(),
            SymbolicValue::Concrete(stride),
        )
        .into(),
    )
    .into();
    if !is_valid(solver, &state.constraints, advance) {
        return None;
    }
    let lt = cycle.iter().find(|event| event.opcode == 0x10)?;
    // The cycle is the body that produced `state` from `previous`, so its guard
    // compares the pre-body counter (`previous`), not the post-body counter.
    if lt.inputs.len() < 2 || lt.inputs[0] != previous.stack[counter_slot] {
        return None;
    }
    let bound = lt.inputs[1].clone();
    let bound_slot = invariant_slots
        .iter()
        .find(|&&slot| state.stack[slot] == bound)?;
    let bound_invariant: SymbolicValue = SymExpr::Eq(
        state.stack[*bound_slot].clone(),
        previous.stack[*bound_slot].clone(),
    )
    .into();
    if !is_valid(solver, &state.constraints, bound_invariant) {
        return None;
    }
    let init = recover_init(&state.stack[counter_slot], stride, iterations);
    Some(CounterModel {
        init,
        stride,
        bound,
    })
}

/// Recognize a monotonic up-counter whose counter lives in a single concrete
/// storage slot: a cycle that guards `counter < bound` and SSTOREs
/// `counter + stride` back to the same slot, with the stack and every other
/// storage slot invariant across iterations and the cross-iteration delta
/// corroborated by Z3. Symbolic mapping slots (Keccak aliasing), multi-slot
/// writes, and call/create/selfdestruct cycles return `None` (inconclusive).
fn recognize_storage_counter_loop(
    solver: &SmtSolver,
    cycle: &[crate::types::TraceEvent],
    state: &crate::types::ExecutionState,
    previous: Option<&crate::types::ExecutionState>,
    iterations: usize,
) -> Option<CounterModel> {
    if cycle.iter().any(|event| {
        matches!(
            event.opcode,
            0x5d | 0xf0 | 0xf1 | 0xf2 | 0xf4 | 0xf5 | 0xfa | 0xff
        )
    }) {
        return None;
    }
    let previous = previous?;
    // The counter lives in storage, so the stack must be unchanged across iterations.
    if state.stack != previous.stack {
        return None;
    }
    let mut stores = cycle.iter().filter(|event| event.opcode == 0x55);
    let store = stores.next()?;
    if stores.next().is_some() {
        return None;
    }
    let slot = store.inputs.first()?.as_concrete()?;
    let slot_value = |storage: &[(SymbolicValue, SymbolicValue)]| {
        storage
            .iter()
            .find(|(key, _)| key.as_concrete() == Some(slot))
            .map(|(_, value)| value.clone())
    };
    let prev_value = slot_value(&previous.storage)?;
    let now_value = slot_value(&state.storage)?;
    // No aliasing writes: every other slot must be present and unchanged.
    if state.storage.len() != previous.storage.len() {
        return None;
    }
    for (key, value) in &state.storage {
        if key.as_concrete() == Some(slot) {
            continue;
        }
        if !previous
            .storage
            .iter()
            .any(|(other_key, other_value)| other_key == key && other_value == value)
        {
            return None;
        }
    }
    let stride = cycle
        .iter()
        .filter(|event| event.opcode == 0x01)
        .find_map(|event| {
            event
                .inputs
                .iter()
                .find_map(|value| value.as_concrete())
                .filter(|value| *value > U256::ZERO)
        })?;
    let advance: SymbolicValue = SymExpr::Eq(
        now_value.clone(),
        SymExpr::Add(prev_value.clone(), SymbolicValue::Concrete(stride)).into(),
    )
    .into();
    if !is_valid(solver, &state.constraints, advance) {
        return None;
    }
    let lt = cycle.iter().find(|event| event.opcode == 0x10)?;
    // The cycle is the body that produced `state` from `previous`, so its guard
    // compares the pre-body counter loaded from storage (`previous`).
    if lt.inputs.len() < 2 || lt.inputs[0] != prev_value {
        return None;
    }
    let bound = lt.inputs[1].clone();
    let init = recover_init(&now_value, stride, iterations);
    Some(CounterModel {
        init,
        stride,
        bound,
    })
}

pub fn assess_loops(
    exploration: &ExplorationResult,
    solver: &SmtSolver,
    block_gas_limit: u64,
) -> Vec<LoopAssessment> {
    let mut results = Vec::new();
    for observation in &exploration.loops {
        if observation.iterations < 2 {
            continue;
        }
        let state = &observation.state;
        let Some(start) = state
            .trace
            .iter()
            .rposition(|event| event.pc == observation.header)
        else {
            continue;
        };
        let cycle = &state.trace[start..];
        let gas: u64 = cycle.iter().map(|event| event.gas_cost).sum();
        let previous = exploration.loops.iter().find(|other| {
            other.header == observation.header
                && other.latch == observation.latch
                && other.iterations + 1 == observation.iterations
                && state.trace.starts_with(&other.state.trace)
        });
        let pure=cycle.iter().all(|e|matches!(e.opcode,0x01..=0x04|0x06|0x10|0x11|0x14..=0x19|0x1a..=0x1c|0x50|0x56..=0x58|0x5b|0x5f|0x60..=0x9f));
        let fixed = previous.is_some_and(|previous| previous.state.stack == state.stack)
            && pure
            && !cycle.iter().any(|e| e.opcode == 0x57);
        if fixed && gas > 0 {
            let query = path(state.constraints.clone());
            let feasible = solver.check_sat(&query);
            let model = if let SmtResult::Sat(model) = &feasible {
                model.clone()
            } else {
                Vec::new()
            };
            results.push(LoopAssessment {header:observation.header,latch:observation.latch,proof:"Repeated pure machine state proves a non-terminating cycle under the path precondition".into(),gas_per_iteration:gas,gas_exhaustion:matches!(feasible,SmtResult::Sat(_)),model,observation:Some(state.clone())});
            continue;
        }
        let previous_state = previous.map(|other| &other.state);
        let recognized =
            recognize_counter_loop(solver, cycle, state, previous_state, observation.iterations)
                .or_else(|| {
                    recognize_storage_counter_loop(
                        solver,
                        cycle,
                        state,
                        previous_state,
                        observation.iterations,
                    )
                });
        if let Some(model) = recognized {
            if prove_monotonic_counter(
                solver,
                model.init.clone(),
                model.stride,
                model.bound.clone(),
            ) {
                let threshold = block_gas_limit / gas.max(1);
                let floor: SymbolicValue = SymExpr::Add(
                    model.init,
                    SymbolicValue::Concrete(model.stride.wrapping_mul(U256::from(threshold))),
                )
                .into();
                let defect: SymbolicValue = SymExpr::Gt(model.bound, floor).into();
                let mut conditions = state.constraints.clone();
                conditions.push(defect);
                let query = solver.check_sat(&path(conditions));
                let model = if let SmtResult::Sat(model) = &query {
                    model.clone()
                } else {
                    Vec::new()
                };
                results.push(LoopAssessment {header:observation.header,latch:observation.latch,proof:"UNSAT base, strided-counter preservation, and exit obligations for a recognized monotonic counter loop; gas lower bound is ceil((bound-init)/stride) times cycle cost".into(),gas_per_iteration:gas,gas_exhaustion:matches!(query,SmtResult::Sat(_)),model,observation:Some(state.clone())});
                continue;
            }
        }
        if previous.is_none() {
            continue;
        }
        results.push(LoopAssessment {
            header: observation.header,
            latch: observation.latch,
            proof: "Inconclusive: loop does not match a supported inductive schema".into(),
            gas_per_iteration: gas,
            gas_exhaustion: false,
            model: Vec::new(),
            observation: None,
        });
    }
    let mut assessments: BTreeMap<(usize, usize), LoopAssessment> = BTreeMap::new();
    for result in results {
        let key = (result.header, result.latch);
        let rank = |assessment: &LoopAssessment| {
            (
                assessment.gas_exhaustion,
                !assessment.proof.starts_with("Inconclusive"),
            )
        };
        if assessments
            .get(&key)
            .is_none_or(|previous| rank(&result) > rank(previous))
        {
            assessments.insert(key, result);
        }
    }
    assessments.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smt::SmtConfig;

    fn solver() -> SmtSolver {
        SmtSolver::new(SmtConfig {
            timeout_ms: 20_000,
            ..SmtConfig::default()
        })
    }

    #[test]
    fn unit_stride_is_proven() {
        assert!(prove_unit_stride(
            &solver(),
            SymbolicValue::fresh(SymVarId(4))
        ));
    }

    #[test]
    fn arbitrary_stride_and_init_are_proven() {
        let bound = SymbolicValue::fresh(SymVarId(5));
        assert!(prove_monotonic_counter(
            &solver(),
            SymbolicValue::concrete(0),
            U256::from(3u64),
            bound.clone()
        ));
        assert!(prove_monotonic_counter(
            &solver(),
            SymbolicValue::concrete(7),
            U256::from(2u64),
            bound
        ));
    }

    #[test]
    fn zero_stride_is_not_proven() {
        assert!(!prove_monotonic_counter(
            &solver(),
            SymbolicValue::concrete(0),
            U256::ZERO,
            SymbolicValue::fresh(SymVarId(6))
        ));
    }

    #[test]
    fn peel_stride_recovers_symbolic_initial_value() {
        let symbolic_init = SymbolicValue::fresh(SymVarId(9));
        let one = SymbolicValue::concrete(1);
        let counter: SymbolicValue = SymExpr::Add(
            SymExpr::Add(symbolic_init.clone(), one.clone()).into(),
            one.clone(),
        )
        .into();
        assert_eq!(peel_stride(&counter, U256::ONE), symbolic_init);
        let strided: SymbolicValue =
            SymExpr::Add(symbolic_init.clone(), SymbolicValue::concrete(2)).into();
        assert_eq!(peel_stride(&strided, U256::from(2u64)), symbolic_init);
    }

    #[test]
    fn recover_init_handles_folded_concrete_counter() {
        // A concrete counter folds to 2 after two unit strides (iteration 3).
        assert_eq!(
            recover_init(&SymbolicValue::concrete(2), U256::ONE, 3),
            SymbolicValue::concrete(0)
        );
        assert_eq!(
            recover_init(&SymbolicValue::concrete(11), U256::from(3u64), 4),
            SymbolicValue::concrete(2)
        );
        let symbolic_init = SymbolicValue::fresh(SymVarId(9));
        let strided: SymbolicValue =
            SymExpr::Add(symbolic_init.clone(), SymbolicValue::concrete(2)).into();
        assert_eq!(recover_init(&strided, U256::from(2u64), 2), symbolic_init);
    }
}
