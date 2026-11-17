use crate::evm::{executor::SymbolicExecutor, parser::ParsedBytecode};
use crate::path_constraints::{ConstraintCollector, PathConstraint};
use crate::smt::{SmtResult, SmtSolver};
use crate::types::{ExecutionError, ExecutionState, ExecutionStatus, SymExpr, SymbolicValue};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchStrategy {
    Bfs,
    Dfs,
    CoverageGuided,
    Heuristic,
}
#[derive(Debug, Clone)]
pub struct ExplorerConfig {
    pub strategy: SearchStrategy,
    pub max_depth: usize,
    pub max_paths: usize,
    pub timeout_secs: u64,
    pub unroll_loops: bool,
    pub max_unroll: usize,
    pub enable_merging: bool,
    pub max_merged_per_pc: usize,
    pub summaries: crate::summaries::SummaryRegistry,
}
impl Default for ExplorerConfig {
    fn default() -> Self {
        Self {
            strategy: SearchStrategy::Bfs,
            max_depth: 1024,
            max_paths: 10_000,
            timeout_secs: 300,
            unroll_loops: true,
            max_unroll: 4,
            enable_merging: false,
            max_merged_per_pc: 8,
            summaries: crate::summaries::SummaryRegistry::new(),
        }
    }
}
#[derive(Debug, Clone)]
pub struct StateSnapshot {
    pub state: ExecutionState,
    pub depth: usize,
    pub path_index: usize,
}
#[derive(Debug, Clone)]
pub struct MergedState {
    pub state: ExecutionState,
    pub merge_count: usize,
    pub path_constraints: Vec<PathConstraint>,
}
#[derive(Debug, Clone)]
pub struct LoopObservation {
    pub header: usize,
    pub latch: usize,
    pub state: ExecutionState,
    pub iterations: usize,
}
#[derive(Debug, Clone)]
pub struct ExplorationResult {
    pub terminal_states: Vec<StateSnapshot>,
    pub paths_explored: usize,
    pub states_visited: usize,
    pub terminated_early: bool,
    pub merges_performed: usize,
    pub cutoffs: Vec<StateSnapshot>,
    pub loops: Vec<LoopObservation>,
    pub errors: Vec<String>,
    pub solver_queries: usize,
    pub infeasible_paths: usize,
}
#[derive(Debug, Clone)]
pub struct StateExplorer {
    pub config: ExplorerConfig,
    pub constraints: ConstraintCollector,
    pub merged_states: BTreeMap<usize, Vec<MergedState>>,
}
impl StateExplorer {
    pub fn new(config: ExplorerConfig) -> Self {
        Self {
            config,
            constraints: ConstraintCollector::new(),
            merged_states: BTreeMap::new(),
        }
    }
    pub fn try_merge(&mut self, a: &ExecutionState, b: &ExecutionState) -> Option<ExecutionState> {
        if a.pc != b.pc
            || a.stack.len() != b.stack.len()
            || a.call_depth != b.call_depth
            || a.memory != b.memory
            || a.memory_size != b.memory_size
            || a.storage != b.storage
            || a.transient_storage != b.transient_storage
            || a.gas != b.gas
            || a.calldata != b.calldata
            || a.callvalue != b.callvalue
            || a.trace != b.trace
            || a.status != b.status
            || a.warm_storage != b.warm_storage
            || a.warm_accounts != b.warm_accounts
            || a.original_storage != b.original_storage
            || a.returndata != b.returndata
            || a.symbolic_calldata != b.symbolic_calldata
            || a.symbol_namespace != b.symbol_namespace
            || a.initial_gas != b.initial_gas
            || a.limitations != b.limitations
            || a.frame_snapshot != b.frame_snapshot
        {
            return None;
        }
        fn conjunction(values: &[SymbolicValue]) -> SymbolicValue {
            values
                .iter()
                .fold(SymbolicValue::concrete(1), |result, value| {
                    SymExpr::And(result, value.is_zero().is_zero()).into()
                })
        }
        let selector = conjunction(&a.constraints);
        let mut merged = a.clone();
        merged.stack = a
            .stack
            .iter()
            .zip(&b.stack)
            .map(|(x, y)| SymExpr::Ite(selector.clone(), x.clone(), y.clone()).into())
            .collect();
        merged.constraints = vec![SymExpr::Or(selector, conjunction(&b.constraints)).into()];
        Some(merged)
    }
    pub fn record_merged(&mut self, pc: usize, merged: MergedState) {
        self.merged_states.entry(pc).or_default().push(merged);
    }
    pub fn explore(&mut self, initial: ExecutionState) -> ExplorationResult {
        let bytecode = ParsedBytecode::parse(&[]).unwrap();
        self.explore_bytecode(bytecode, initial, &SmtSolver::new(Default::default()))
    }
    pub fn explore_bytecode(
        &mut self,
        bytecode: ParsedBytecode,
        initial: ExecutionState,
        solver: &SmtSolver,
    ) -> ExplorationResult {
        let started = Instant::now();
        let mut executor = SymbolicExecutor::new(bytecode);
        executor.set_summaries(self.config.summaries.clone());
        let mut queue = VecDeque::from([(initial, 0usize, BTreeMap::<usize, usize>::new())]);
        let mut result = ExplorationResult {
            terminal_states: Vec::new(),
            paths_explored: 0,
            states_visited: 0,
            terminated_early: false,
            merges_performed: 0,
            cutoffs: Vec::new(),
            loops: Vec::new(),
            errors: Vec::new(),
            solver_queries: 0,
            infeasible_paths: 0,
        };
        while let Some((mut state, depth, mut visits)) =
            if matches!(self.config.strategy, SearchStrategy::Dfs) {
                queue.pop_back()
            } else {
                queue.pop_front()
            }
        {
            if started.elapsed() >= Duration::from_secs(self.config.timeout_secs)
                || result.paths_explored >= self.config.max_paths
            {
                result.terminated_early = true;
                result.cutoffs.push(StateSnapshot {
                    state,
                    depth,
                    path_index: result.paths_explored,
                });
                break;
            }
            result.states_visited += 1;
            if depth >= self.config.max_depth {
                result.terminated_early = true;
                result.cutoffs.push(StateSnapshot {
                    state,
                    depth,
                    path_index: result.paths_explored,
                });
                result.paths_explored += 1;
                continue;
            }
            let pc = state.pc;
            *visits.entry(pc).or_default() += 1;
            if state
                .trace
                .last()
                .is_some_and(|event| event.pc >= pc && matches!(event.opcode, 0x56 | 0x57))
            {
                let iterations = *visits.get(&pc).unwrap();
                result.loops.push(LoopObservation {
                    header: pc,
                    latch: state.trace.last().unwrap().pc,
                    state: state.clone(),
                    iterations,
                });
                if iterations > self.config.max_unroll.max(1) {
                    result.terminated_early = true;
                    result.cutoffs.push(StateSnapshot {
                        state,
                        depth,
                        path_index: result.paths_explored,
                    });
                    result.paths_explored += 1;
                    continue;
                }
            }
            let stepped = match executor.step(&mut state) {
                Ok(step) => step,
                Err(error) => {
                    match error {
                        ExecutionError::StackUnderflow
                        | ExecutionError::StackOverflow
                        | ExecutionError::InvalidJumpDestination(_) => {
                            state.status = ExecutionStatus::InvalidInstruction
                        }
                        _ => {
                            result.errors.push(format!("pc {pc}: {error}"));
                            result.terminated_early = true;
                            state.limitations.insert(error.to_string());
                        }
                    }
                    result.cutoffs.push(StateSnapshot {
                        state,
                        depth,
                        path_index: result.paths_explored,
                    });
                    result.paths_explored += 1;
                    continue;
                }
            };
            if let Some(branch) = stepped.branch_constraints {
                let target = executor.jump_target(&branch.target);
                for (taken, condition) in [(false, branch.not_taken), (true, branch.taken)] {
                    let mut fork = state.clone();
                    fork.constraints.push(condition);
                    if !feasible(&mut fork, solver, &mut result) {
                        continue;
                    }
                    if taken {
                        match &target {
                            Ok(target) => fork.pc = *target,
                            Err(ExecutionError::InvalidJumpDestination(_)) => {
                                fork.status = ExecutionStatus::InvalidInstruction;
                                fork.gas = 0;
                                fork.rollback_frame();
                            }
                            Err(error) => {
                                result.errors.push(error.to_string());
                                result.terminated_early = true;
                                continue;
                            }
                        }
                    } else {
                        fork.pc = branch.fallthrough;
                    }
                    if fork.status != ExecutionStatus::Running {
                        result.terminal_states.push(StateSnapshot {
                            state: fork,
                            depth: depth + 1,
                            path_index: result.paths_explored,
                        });
                        result.paths_explored += 1;
                    } else {
                        queue.push_back((fork, depth + 1, visits.clone()));
                    }
                }
            } else if state.status != ExecutionStatus::Running {
                if feasible(&mut state, solver, &mut result) {
                    result.terminal_states.push(StateSnapshot {
                        state,
                        depth: depth + 1,
                        path_index: result.paths_explored,
                    });
                    result.paths_explored += 1;
                }
            } else {
                queue.push_back((state, depth + 1, visits));
            }
            if queue.len() > self.config.max_paths {
                result.terminated_early = true;
                result.errors.push("pending path limit exceeded".into());
                break;
            }
        }
        result
    }
}
fn feasible(
    state: &mut ExecutionState,
    solver: &SmtSolver,
    result: &mut ExplorationResult,
) -> bool {
    result.solver_queries += 1;
    let constraint = PathConstraint {
        conditions: state.constraints.clone(),
        feasible: true,
    };
    match solver.check_sat(&constraint) {
        SmtResult::Unsat => {
            result.infeasible_paths += 1;
            false
        }
        SmtResult::Sat(_) => true,
        SmtResult::Unknown => {
            result.terminated_early = true;
            state.limitations.insert("solver returned unknown".into());
            true
        }
        SmtResult::Error(error) => {
            result.terminated_early = true;
            state.limitations.insert(error);
            true
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_preserves_choices_and_rejects_different_stack_shapes() {
        let mut explorer = StateExplorer::new(Default::default());
        let a = ExecutionState {
            stack: vec![SymbolicValue::concrete(1)],
            constraints: vec![SymbolicValue::fresh(crate::types::SymVarId(7))],
            ..Default::default()
        };
        let mut b = a.clone();
        b.stack[0] = SymbolicValue::concrete(2);
        b.constraints = vec![a.constraints[0].is_zero()];
        assert!(matches!(
            explorer.try_merge(&a, &b).unwrap().stack[0],
            SymbolicValue::Expression(_)
        ));
        b.stack.push(SymbolicValue::concrete(3));
        assert!(explorer.try_merge(&a, &b).is_none());
    }
    #[test]
    fn empty_code_halts() {
        let mut explorer = StateExplorer::new(Default::default());
        let result = explorer.explore(Default::default());
        assert_eq!(result.paths_explored, 1);
        assert_eq!(
            result.terminal_states[0].state.status,
            ExecutionStatus::Halted
        );
    }
}
