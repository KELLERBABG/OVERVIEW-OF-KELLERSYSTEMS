use symbolic_execution_core::path_constraints::PathConstraint;
use symbolic_execution_core::state_explorer::{ExplorerConfig, StateExplorer};
use symbolic_execution_core::*;

fn execute(code: &[u8], mut state: ExecutionState) -> ExecutionState {
    let mut executor = SymbolicExecutor::new(ParsedBytecode::parse(code).unwrap());
    for _ in 0..1024 {
        if state.status != ExecutionStatus::Running {
            return state;
        }
        executor.step(&mut state).unwrap();
    }
    panic!("fixture exceeded step bound");
}
fn assert_native() -> SmtSolver {
    let solver = SmtSolver::new(Default::default());
    let mut path = PathConstraint::new();
    path.add_condition(SymbolicValue::fresh(SymVarId(9000)));
    assert!(
        matches!(solver.check_sat(&path), SmtResult::Sat(_)),
        "native Z3 must be installed; set SYMEX_Z3_LIBRARY to its shared library"
    );
    solver
}
fn call() -> Vec<u8> {
    vec![
        0x5f, 0x5f, 0x5f, 0x5f, 0x5f, 0x61, 0x10, 0x00, 0x61, 0xff, 0xff, 0xf1, 0x50,
    ]
}
fn write_slot() -> Vec<u8> {
    vec![0x60, 0x01, 0x5f, 0x55]
}
fn analyze(code: &[u8]) -> AnalysisReport {
    assert_native();
    AnalysisEngine::with_config(AnalysisConfig {
        calldata_size: 4,
        ..Default::default()
    })
    .analyze_bytecode(code)
}
#[test]
fn simple_contract_returns_word_and_exact_execution_gas() {
    let code = [0x60, 0x42, 0x60, 0, 0x52, 0x60, 0x20, 0x60, 0, 0xf3];
    let state = execute(&code, Default::default());
    assert_eq!(state.status, ExecutionStatus::Halted);
    assert_eq!(state.returndata.len(), 32);
    assert_eq!(state.returndata[31], SymbolicValue::concrete(0x42));
    assert_eq!(state.initial_gas - state.gas, 18);
    let report = analyze(&code);
    assert_eq!(report.ir.bytecode.len(), 10);
    assert_eq!(report.exploration.paths_explored, 1);
    assert_eq!(report.gas_results.len(), 1);
}
#[test]
fn arithmetic_uses_evm_operand_order_and_advances_pc() {
    let state = execute(&[0x60, 3, 0x60, 2, 0x03, 0x00], Default::default());
    assert_eq!(state.trace.len(), 4);
    assert_eq!(state.stack[0], SymbolicValue::Concrete(U256::MAX));
}
#[test]
fn division_zero_and_full_word_arithmetic() {
    assert_eq!(U256::MAX.wrapping_add(U256::ONE), U256::ZERO);
    assert_eq!(U256::ZERO.wrapping_sub(U256::ONE), U256::MAX);
    assert_eq!(U256::MAX.wrapping_mul(U256::MAX), U256::ONE);
    assert_eq!(U256::MAX.div_mod(U256::from(2)).1, U256::ONE);
    assert_eq!(U256::MAX.div_mod(U256::ZERO), (U256::ZERO, U256::ZERO));
    let big = U256::from_limbs([0, 1, 0, 0]);
    assert!(big > U256::from(u64::MAX));
    assert_eq!(big.shl_word(192), U256::ZERO);
}
#[test]
fn swap1_is_not_a_noop_and_stack_underflow_is_an_error() {
    let state = execute(&[0x60, 1, 0x60, 2, 0x90, 0], Default::default());
    assert_eq!(
        state.stack,
        vec![SymbolicValue::concrete(2), SymbolicValue::concrete(1)]
    );
    let mut executor = SymbolicExecutor::new(ParsedBytecode::parse(&[0x90]).unwrap());
    assert_eq!(
        executor.step(&mut ExecutionState::default()).unwrap_err(),
        ExecutionError::StackUnderflow
    );
}
#[test]
fn truncated_push_is_right_padded() {
    let parsed = ParsedBytecode::parse(&[0x61, 0x12]).unwrap();
    assert_eq!(parsed.instructions[0].push_data, Some(vec![0x12, 0]));
    assert_eq!(
        execute(&[0x61, 0x12], Default::default()).stack[0],
        SymbolicValue::concrete(0x1200)
    );
}
#[test]
fn concrete_false_jump_does_not_validate_or_take_invalid_target() {
    let state = execute(&[0x5f, 0x60, 0xff, 0x57, 0], Default::default());
    assert_eq!(state.status, ExecutionStatus::Halted);
    assert_eq!(state.trace[3].pc, 4);
}
#[test]
fn revert_has_distinct_status() {
    assert_eq!(
        execute(&[0x5f, 0x5f, 0xfd], Default::default()).status,
        ExecutionStatus::Reverted
    );
}
#[test]
fn memory_is_byte_addressable_and_zero_size_does_not_expand() {
    let state = execute(
        &[
            0x60, 0xab, 0x5f, 0x52, 0x60, 0xcd, 0x60, 31, 0x53, 0x5f, 0x51, 0,
        ],
        Default::default(),
    );
    assert_eq!(state.stack[0], SymbolicValue::concrete(0xcd));
    assert_eq!(state.memory_size, 32);
    assert_eq!(evm::gas::memory_expansion_cost(0, 32), 3);
    assert_eq!(evm::gas::memory_expansion_cost(0, 32 * 1024), 5120);
    let mut state = ExecutionState::default();
    assert_eq!(evm::memory::expand(&mut state, usize::MAX, 0).unwrap(), 0);
    assert_eq!(evm::gas::memory_expansion_cost(0, usize::MAX), u64::MAX);
}
#[test]
fn storage_memory_calldata_and_transient_are_disjoint() {
    let mut state = ExecutionState {
        calldata: vec![SymbolicValue::concrete(0xff)],
        ..Default::default()
    };
    state = execute(
        &[
            0x60, 7, 0x5f, 0x55, 0x60, 8, 0x5f, 0x5d, 0x5f, 0x54, 0x5f, 0x5c, 0,
        ],
        state,
    );
    assert_eq!(
        state.stack,
        vec![SymbolicValue::concrete(7), SymbolicValue::concrete(8)]
    );
    assert_eq!(state.memory_size, 0);
    assert_eq!(state.calldata[0], SymbolicValue::concrete(255));
    state.begin_transaction();
    assert!(state.transient_storage.is_empty());
    assert_eq!(state.storage[0].1, SymbolicValue::concrete(7));
}
#[test]
fn calldata_reads_zero_extend_and_out_of_range_is_zero() {
    let state = ExecutionState {
        calldata: vec![SymbolicValue::concrete(0x42)],
        ..Default::default()
    };
    let state = execute(&[0x5f, 0x35, 0x60, 64, 0x35, 0], state);
    assert_eq!(
        state.stack[0],
        SymbolicValue::Concrete(U256::from(0x42).shl_word(248))
    );
    assert_eq!(state.stack[1], SymbolicValue::concrete(0));
}
#[test]
fn sstore_metering_and_warm_access_are_charged() {
    assert_eq!(
        evm::gas::sstore_transition_gas(U256::ZERO, U256::ZERO, U256::ONE, true),
        22100
    );
    assert_eq!(
        evm::gas::sstore_transition_gas(U256::ONE, U256::ONE, U256::ZERO, true),
        5000
    );
    assert_eq!(
        evm::gas::sstore_transition_gas(U256::ZERO, U256::ONE, U256::ZERO, false),
        100
    );
    let state = execute(&[0x5f, 0x54, 0x50, 0x5f, 0x54, 0], Default::default());
    assert_eq!(state.trace[1].gas_cost, 2100);
    assert_eq!(state.trace[4].gas_cost, 100);
}
#[test]
fn native_solver_extracts_model_and_prunes_contradictions() {
    let solver = assert_native();
    let x = SymbolicValue::fresh(SymVarId(7));
    let mut path = PathConstraint::new();
    path.add_condition(SymExpr::Eq(x.clone(), SymbolicValue::concrete(42)).into());
    let SmtResult::Sat(model) = solver.check_sat(&path) else {
        panic!("expected SAT");
    };
    assert_eq!(model[0].variable, "sym_7");
    assert!(model[0].value.ends_with("2a"));
    path.add_negated(SymExpr::Eq(x, SymbolicValue::concrete(42)).into());
    assert_eq!(solver.check_sat(&path), SmtResult::Unsat);
}
#[test]
fn native_solver_handles_boolean_words_and_evm_division_by_zero() {
    let solver = assert_native();
    let x = SymbolicValue::fresh(SymVarId(7));
    let value: SymbolicValue = SymExpr::Div(x, SymbolicValue::concrete(0)).into();
    let mut path = PathConstraint::new();
    path.add_condition(value);
    assert_eq!(solver.check_sat(&path), SmtResult::Unsat);
}
#[test]
fn symbolic_branch_explores_both_feasible_paths() {
    let report = analyze(&[0x34, 0x60, 5, 0x57, 0, 0x5b, 0]);
    assert_eq!(report.terminal_states.len(), 2);
    assert!(!report.exploration.terminated_early);
}
#[test]
fn contradiction_is_pruned_from_execution() {
    let report = analyze(&[
        0x34, 0x80, 0x60, 8, 0x57, 0x50, 0, 0, 0x5b, 0x15, 0x60, 14, 0x57, 0, 0x5b, 0,
    ]);
    assert_eq!(report.terminal_states.len(), 2);
    assert!(report.exploration.infeasible_paths > 0);
}
#[test]
fn cfg_ignores_jumpdest_bytes_inside_push_data() {
    let parsed = ParsedBytecode::parse(&[0x60, 0x5b, 0x5b, 0]).unwrap();
    assert_eq!(parsed.jump_dests, vec![2]);
    let ir = build_ir(&[0x60, 4, 0x56, 0, 0x5b, 0]);
    assert_eq!(ir.cfg.blocks[&0].successors, vec![2]);
    assert!(!ir.cfg.reachable.contains(&1));
}
#[test]
fn reentrancy_call_before_write_has_a_feasible_witness() {
    let mut code = call();
    code.extend(write_slot());
    code.push(0);
    let report = analyze(&code);
    let finding = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == "Reentrancy")
        .expect("call/write ordering should be flagged");
    assert!(finding.evidence.contains("SAT"));
    assert!(!finding.model.is_empty());
    assert!(!report.witnesses.is_empty());
}
#[test]
fn checks_effects_interactions_does_not_report_reentrancy() {
    let mut code = write_slot();
    code.extend(call());
    code.push(0);
    assert!(!analyze(&code)
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Reentrancy"));
}
#[test]
fn storage_mutex_blocks_callback_and_does_not_report_reentrancy() {
    let mut code = vec![0x5f, 0x54, 0x15, 0x60, 9, 0x57, 0x5f, 0x5f, 0xfd, 0x5b];
    code.extend(write_slot());
    code.extend(call());
    code.extend([0x5f, 0x5f, 0x55, 0]);
    let report = analyze(&code);
    assert!(
        !report
            .vulnerabilities
            .vulnerabilities
            .iter()
            .any(|v| v.name == "Reentrancy"),
        "{:#?}",
        report.vulnerabilities
    );
}
fn cross_function_fixture(shared_guard: bool, transient: bool) -> Vec<u8> {
    let load = if transient { 0x5c } else { 0x54 };
    let store = if transient { 0x5d } else { 0x55 };
    let mut code = vec![
        0x5f, 0x35, 0x60, 224, 0x1c, 0x80, 0x63, 1, 2, 3, 4, 0x14, 0x60, 0, 0x57, 0x80, 0x63, 5, 6,
        7, 8, 0x14, 0x60, 0, 0x57, 0,
    ];
    let main = code.len();
    code[13] = main as u8;
    code.extend([
        0x5b,
        0x50,
        0x60,
        1,
        load,
        0x15,
        0x60,
        (main + 12) as u8,
        0x57,
        0x5f,
        0x5f,
        0xfd,
        0x5b,
    ]);
    code.extend([0x60, 1, 0x60, 1, store]);
    code.extend(call());
    code.extend(write_slot());
    code.extend([0x5f, 0x60, 1, store, 0]);
    let callback = code.len();
    code[23] = callback as u8;
    code.extend([0x5b, 0x50]);
    if shared_guard {
        code.extend([
            0x60,
            1,
            load,
            0x15,
            0x60,
            (callback + 12) as u8,
            0x57,
            0x5f,
            0x5f,
            0xfd,
            0x5b,
        ]);
    }
    code.extend(write_slot());
    code.push(0);
    code
}
#[test]
fn a_guard_on_one_function_does_not_protect_an_unguarded_callback_function() {
    assert_native();
    let report = AnalysisEngine::with_config(AnalysisConfig {
        calldata_size: 32,
        function_selectors: vec![[1, 2, 3, 4]],
        ..Default::default()
    })
    .analyze_bytecode(&cross_function_fixture(false, false));
    assert!(report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Reentrancy"));
}
#[test]
fn shared_guards_block_cross_function_callbacks_in_both_storage_regions() {
    assert_native();
    for transient in [false, true] {
        let report = AnalysisEngine::with_config(AnalysisConfig {
            calldata_size: 32,
            function_selectors: vec![[1, 2, 3, 4]],
            ..Default::default()
        })
        .analyze_bytecode(&cross_function_fixture(true, transient));
        assert!(
            !report
                .vulnerabilities
                .vulnerabilities
                .iter()
                .any(|v| v.name == "Reentrancy"),
            "{:?}",
            report.vulnerabilities
        );
    }
}
#[test]
fn low_gas_call_cannot_support_a_reentrancy_witness() {
    let mut code = call();
    code[9] = 0;
    code[10] = 0;
    code.extend(write_slot());
    code.push(0);
    assert!(!analyze(&code)
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Reentrancy"));
}
#[test]
fn reverted_call_write_path_is_not_reported_as_reentrancy() {
    let mut code = call();
    code.extend(write_slot());
    code.extend([0x5f, 0x5f, 0xfd]);
    assert!(analyze(&code).vulnerabilities.vulnerabilities.is_empty());
}
#[test]
fn unchecked_call_return_is_reported_but_checked_return_is_not() {
    let mut unchecked = call();
    unchecked.push(0);
    assert!(analyze(&unchecked)
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Unchecked Call Return"));
    let mut checked = call();
    checked.pop();
    let dest = checked.len() + 6;
    checked.extend([0x60, dest as u8, 0x57, 0x5f, 0x5f, 0xfd, 0x5b, 0]);
    assert!(!analyze(&checked)
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Unchecked Call Return"));
}
#[test]
fn pure_infinite_loop_proves_gas_exhaustion_without_running_millions_of_steps() {
    let report = analyze(&[0x5b, 0x5f, 0x56]);
    assert!(report.exploration.terminated_early);
    assert!(report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "GasExhaustionDoS"));
    assert!(report.exploration.states_visited < 30);
}
fn counter_loop(symbolic: bool, bound: u8) -> Vec<u8> {
    let mut code = if symbolic {
        vec![0x5f, 0x35, 0x5f]
    } else {
        vec![0x60, bound, 0x5f]
    };
    code.extend([
        0x5b, 0x81, 0x81, 0x10, 0x15, 0x60, 17, 0x57, 0x60, 1, 0x01, 0x60, 3, 0x56, 0x5b, 0,
    ]);
    code
}
#[test]
fn induction_proves_unit_stride_without_bitvector_wraparound() {
    let solver = assert_native();
    assert!(analysis::loop_induction::prove_unit_stride(
        &solver,
        SymbolicValue::fresh(SymVarId(4))
    ));
}
#[test]
fn bounded_small_loop_does_not_report_gas_exhaustion() {
    let report = analyze(&counter_loop(false, 2));
    assert!(!report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "GasExhaustionDoS"));
    assert_eq!(report.terminal_states.len(), 1);
}
#[test]
fn calldata_bounded_loop_has_solver_derived_exhaustion_input() {
    assert_native();
    let report = AnalysisEngine::new().analyze_bytecode(&counter_loop(true, 0));
    assert!(
        report
            .loop_assessments
            .iter()
            .any(|l| l.proof.starts_with("UNSAT")),
        "{:#?}",
        report.loop_assessments
    );
    assert!(report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "GasExhaustionDoS"));
    assert!(!report.witnesses.is_empty());
}
#[test]
fn unsupported_opcode_and_depth_bound_are_explicitly_incomplete() {
    let report = analyze(&[0x5f, 0x31, 0]);
    assert!(report.exploration.terminated_early);
    assert!(report.limitations.iter().any(|l| l.contains("Unsupported")));
    let solver = assert_native();
    let mut explorer = StateExplorer::new(ExplorerConfig {
        max_depth: 1,
        ..Default::default()
    });
    let result = explorer.explore_bytecode(
        ParsedBytecode::parse(&[0x5f, 0]).unwrap(),
        Default::default(),
        &solver,
    );
    assert!(result.terminated_early);
    assert!(!result.cutoffs.is_empty());
}
#[test]
fn concrete_runner_is_bounded_for_loops() {
    let evm = ConcreteEVM::new(ParsedBytecode::parse(&[0x5b, 0x5f, 0x56]).unwrap());
    assert!(matches!(
        evm.execute_concrete(&[], 0),
        Err(ExecutionError::Unsupported(_))
    ));
}
#[test]
fn failed_frames_restore_persistent_and_transient_storage() {
    let initial = ExecutionState {
        storage: vec![(SymbolicValue::concrete(0), SymbolicValue::concrete(7))],
        transient_storage: vec![(SymbolicValue::concrete(0), SymbolicValue::concrete(8))],
        ..Default::default()
    };
    for ending in [vec![0x5f, 0x5f, 0xfd], vec![0xfe]] {
        let mut code = write_slot();
        code.extend([0x60, 2, 0x5f, 0x5d]);
        code.extend(ending);
        let state = execute(&code, initial.clone());
        assert_eq!(state.storage, initial.storage);
        assert_eq!(state.transient_storage, initial.transient_storage);
        assert!(state.warm_storage.is_empty());
    }
    let state = execute(
        &write_slot(),
        ExecutionState {
            gas: 5000,
            ..Default::default()
        },
    );
    assert_eq!(state.status, ExecutionStatus::OutOfGas);
    assert_eq!(state.gas, 0);
    assert!(state.storage.is_empty());
}
#[test]
fn out_of_gas_symbolic_jump_does_not_fork() {
    let mut executor = SymbolicExecutor::new(ParsedBytecode::parse(&[0x57, 0x5b, 0]).unwrap());
    let mut state = ExecutionState {
        stack: vec![
            SymbolicValue::fresh(SymVarId(7)),
            SymbolicValue::concrete(1),
        ],
        gas: 0,
        ..Default::default()
    };
    let step = executor.step(&mut state).unwrap();
    assert_eq!(state.status, ExecutionStatus::OutOfGas);
    assert!(step.branch_constraints.is_none());
}
#[test]
fn callback_fresh_symbols_are_disjoint_from_outer_frame() {
    let mut code = call();
    code.pop();
    code.push(0);
    let outer = execute(&code, Default::default());
    let callback = execute(
        &code,
        ExecutionState {
            symbol_namespace: 1_000_000,
            ..Default::default()
        },
    );
    assert_ne!(outer.stack, callback.stack);
}
#[test]
fn loop_assessment_does_not_hide_a_feasible_path_behind_an_infeasible_one() {
    let solver = assert_native();
    let report = AnalysisEngine::new().analyze_bytecode(&counter_loop(true, 0));
    let mut exploration = report.exploration;
    let mut infeasible = exploration.loops[0].clone();
    infeasible
        .state
        .constraints
        .push(SymbolicValue::concrete(0));
    exploration.loops.insert(0, infeasible);
    assert!(
        analysis::loop_induction::assess_loops(&exploration, &solver, 30_000_000)
            .iter()
            .any(|assessment| assessment.gas_exhaustion)
    );
}
#[test]
fn native_backend_invalidates_models_when_assertions_change() {
    use symbolic_execution_core::z3_backend::{SolverResult, Z3Backend, Z3NativeBackend};
    assert_native();
    let mut backend = Z3NativeBackend::new(1000);
    let x = SymbolicValue::fresh(SymVarId(7));
    backend
        .assert_constraint(&SymExpr::Eq(x.clone(), SymbolicValue::concrete(42)).into())
        .unwrap();
    assert!(matches!(backend.check_sat().unwrap(), SolverResult::Sat(_)));
    assert!(backend.get_model_value("sym_7").is_some());
    backend.push().unwrap();
    backend
        .assert_constraint(&SymExpr::Eq(x, SymbolicValue::concrete(43)).into())
        .unwrap();
    assert!(backend.get_model_value("sym_7").is_none());
    assert_eq!(backend.check_sat().unwrap(), SolverResult::Unsat);
    backend.pop().unwrap();
    assert!(matches!(backend.check_sat().unwrap(), SolverResult::Sat(_)));
}
#[test]
fn emitted_calldata_model_replays_the_selected_branch() {
    let solver = assert_native();
    let mut report_config = AnalysisConfig {
        calldata_size: 32,
        ..Default::default()
    };
    report_config.explorer_config.max_depth = 64;
    let report = AnalysisEngine::with_config(report_config)
        .analyze_bytecode(&[0x5f, 0x35, 0x60, 42, 0x14, 0x60, 10, 0x57, 0, 0, 0x5b, 0]);
    let target = report
        .terminal_states
        .iter()
        .find(|s| s.state.trace.iter().any(|e| e.pc == 10))
        .unwrap();
    let model = solver
        .get_model(&PathConstraint {
            conditions: target.state.constraints.clone(),
            feasible: true,
        })
        .unwrap();
    let example =
        counter_examples::CounterExampleGenerator::new(solver).generate_from_model(&model, None);
    let concrete = ExecutionState {
        calldata: example
            .calldata
            .into_iter()
            .map(|b| SymbolicValue::concrete(b as u64))
            .collect(),
        ..Default::default()
    };
    assert!(execute(&report.ir.bytecode, concrete)
        .trace
        .iter()
        .any(|e| e.pc == 10));
}

fn reentrancy_finding() -> (Vec<u8>, Vulnerability) {
    let mut code = call();
    code.extend(write_slot());
    code.push(0);
    let report = analyze(&code);
    let finding = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == "Reentrancy")
        .expect("call/write ordering should be flagged")
        .clone();
    (code, finding)
}
#[test]
fn replay_verifies_reentrancy_witness_against_bytecode() {
    let (code, finding) = reentrancy_finding();
    let replay = testgen::replay_witness(&code, &finding, 4, 30_000_000);
    assert_eq!(
        replay.status,
        testgen::ReplayStatus::Verified,
        "{:?}",
        replay.error
    );
    assert_eq!(replay.observed_pcs, finding.trace);
    assert!(replay.observed_gas.is_some());
    assert!(!replay.assumptions.is_empty());
    let harness = testgen::foundry::generate(&code, &[replay]).unwrap();
    assert!(harness.contains("vm.etch(target, runtime)"));
    assert!(harness.contains("function testWitness0()"));
    assert!(harness.contains("require(ok"));
}
#[test]
fn replay_rejects_a_diverged_path() {
    let (code, mut finding) = reentrancy_finding();
    finding.trace = vec![999];
    let replay = testgen::replay_witness(&code, &finding, 4, 30_000_000);
    assert_eq!(replay.status, testgen::ReplayStatus::PathMismatch);
}
#[test]
fn replay_rejects_missing_trace_and_malformed_model() {
    let (code, mut finding) = reentrancy_finding();
    let mut no_trace = finding.clone();
    no_trace.trace.clear();
    assert_eq!(
        testgen::replay_witness(&code, &no_trace, 4, 30_000_000).status,
        testgen::ReplayStatus::Unsupported
    );
    finding.model = vec![smt::SmtModelValue {
        variable: "sym_0".into(),
        value: "not-hex".into(),
    }];
    assert_eq!(
        testgen::replay_witness(&code, &finding, 4, 30_000_000).status,
        testgen::ReplayStatus::InvalidModel
    );
}
#[test]
fn replay_verifies_gas_exhaustion_loop() {
    assert_native();
    let report = AnalysisEngine::with_config(AnalysisConfig {
        calldata_size: 4,
        gas_config: gas::GasAnalyzerConfig {
            block_gas_limit: 10_000,
            ..Default::default()
        },
        ..Default::default()
    })
    .analyze_bytecode(&counter_loop(true, 0));
    let finding = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == "GasExhaustionDoS")
        .expect("symbolic counter loop should prove exhaustion");
    let replay = testgen::replay_witness(&counter_loop(true, 0), finding, 4, 10_000);
    assert_eq!(
        replay.status,
        testgen::ReplayStatus::Verified,
        "{:?}",
        replay.error
    );
    assert!(
        replay
            .observed_pcs
            .iter()
            .filter(|pc| **pc == finding.pc)
            .count()
            >= 2
    );
    let harness = testgen::foundry::generate(&counter_loop(true, 0), &[replay]).unwrap();
    assert!(harness.contains("require(!ok"));
}
#[test]
fn gas_replay_budget_is_independent_of_analysis_block_limit() {
    assert_native();
    let report = AnalysisEngine::with_config(AnalysisConfig {
        calldata_size: 4,
        ..Default::default()
    })
    .analyze_bytecode(&counter_loop(true, 0));
    let finding = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == "GasExhaustionDoS")
        .expect("symbolic counter loop should prove exhaustion");
    let replay = testgen::replay_witness(&counter_loop(true, 0), finding, 4, 10_000);
    assert_eq!(
        replay.status,
        testgen::ReplayStatus::Verified,
        "{:?}",
        replay.error
    );
    assert_eq!(replay.gas_limit, 10_000);
    assert!(replay.observed_gas.unwrap_or(0) <= 10_000);
}
#[test]
fn foundry_generation_requires_a_verified_witness() {
    assert!(testgen::foundry::generate(&[0], &[]).is_err());
    let unsupported = testgen::WitnessReplay {
        finding: "Reentrancy".into(),
        pc: 0,
        status: testgen::ReplayStatus::Unsupported,
        calldata: vec![],
        callvalue: [0; 32],
        caller: [0; 20],
        storage: vec![],
        gas_limit: 100_000,
        observed_gas: None,
        observed_pcs: vec![],
        assumptions: vec![],
        error: Some("unsupported".into()),
    };
    assert!(testgen::foundry::generate(&[0], &[unsupported]).is_err());
}
#[test]
fn foundry_formats_callvalue_as_decimal() {
    let mut callvalue = [0u8; 32];
    callvalue[30..].copy_from_slice(&1000u16.to_be_bytes());
    let replay = testgen::WitnessReplay {
        finding: "Reentrancy".into(),
        pc: 0,
        status: testgen::ReplayStatus::Verified,
        calldata: vec![0xaa],
        callvalue,
        caller: [0x11; 20],
        storage: vec![],
        gas_limit: 100_000,
        observed_gas: Some(10),
        observed_pcs: vec![0],
        assumptions: vec![],
        error: None,
    };
    let harness = testgen::foundry::generate(&[0], std::slice::from_ref(&replay)).unwrap();
    assert!(harness.contains("value: 1000"));
    assert!(harness.contains("vm.deal"));
    assert!(harness.contains("vm.prank(address(0x1111111111111111111111111111111111111111))"));
    let mut max = replay;
    max.callvalue = U256::MAX.to_be_bytes();
    let harness = testgen::foundry::generate(&[0], &[max]).unwrap();
    assert!(harness.contains(
        "115792089237316195423570985008687907853269984665640564039457584007913129639935"
    ));
}
fn read_only_fixture() -> Vec<u8> {
    vec![
        0x5f, 0x35, 0x15, 0x60, 0x18, 0x57, // branch to the view when calldata word == 0
        0x60, 0x01, 0x5f, 0x55, // slot 0 = 1
        0x5f, 0x5f, 0x5f, 0x5f, 0x5f, // call arguments
        0x61, 0xff, 0xff, // target 0xffff
        0x61, 0x10, 0x00, // gas 0x1000
        0xf1, 0x50, 0x00, // CALL, POP, STOP
        0x5b, // view JUMPDEST (pc 24)
        0x5f, 0x54, // SLOAD slot 0 (pc 26)
        0x5f, 0x52, // MSTORE
        0x60, 0x20, 0x5f, 0xf3, // RETURN 32 bytes
    ]
}
#[test]
fn read_only_reentrancy_flags_view_of_slot_live_across_call() {
    let report = analyze(&read_only_fixture());
    let finding = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == "Read-Only Reentrancy")
        .expect("view of a slot written before a re-enterable call should be flagged");
    assert_eq!(finding.pc, 26);
    assert_eq!(finding.severity, vulnerabilities::Severity::High);
    assert!(finding.description.contains("intermediate state"));
    assert!(!finding.model.is_empty());
}
#[test]
fn read_only_reentrancy_not_flagged_without_reenterable_call() {
    let code = vec![
        0x5f, 0x35, 0x15, 0x60, 0x0b, 0x57, 0x60, 0x01, 0x5f, 0x55, 0x00, 0x5b, 0x5f, 0x54, 0x5f,
        0x52, 0x60, 0x20, 0x5f, 0xf3,
    ];
    assert!(!analyze(&code)
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Read-Only Reentrancy"));
}
#[test]
fn read_only_reentrancy_distinguishes_call_before_write() {
    let mut code = call();
    code.extend(write_slot());
    code.push(0);
    let report = analyze(&code);
    assert!(report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Reentrancy"));
    assert!(!report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "Read-Only Reentrancy"));
}
#[test]
fn baseline_gate_accepts_recorded_findings_and_flags_new_ones() {
    let accepted_code = read_only_fixture();
    let accepted = analyze(&accepted_code).vulnerabilities.vulnerabilities;
    assert!(!accepted.is_empty());
    let baseline = Baseline::from_findings(&accepted_code, &accepted);
    assert!(baseline.new_findings(&accepted).is_empty());

    let changed_code = counter_loop(true, 0);
    let changed = analyze(&changed_code).vulnerabilities.vulnerabilities;
    let new = baseline.new_findings(&changed);
    assert!(
        new.iter().any(|v| v.name == "GasExhaustionDoS"),
        "a finding absent from the baseline must be reported as new"
    );
    assert_ne!(
        baseline.contract_hash,
        baseline::contract_hash(&changed_code),
        "editing the bytecode must change the contract hash"
    );

    let text = serde_json::to_string(&baseline).unwrap();
    let parsed = Baseline::parse(&text).unwrap();
    assert!(parsed.new_findings(&accepted).is_empty());
}

fn finding_named(report: &AnalysisReport, name: &str) -> Option<Vulnerability> {
    report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == name)
        .cloned()
}

#[test]
fn strict_ether_balance_equality_is_flagged_only_when_eq_gates_a_branch() {
    // SELFBALANCE == 0x42 gating a JUMPI.
    let positive = [0x47, 0x60, 0x42, 0x14, 0x60, 0x08, 0x57, 0x00, 0x5b, 0x00];
    let finding = finding_named(&analyze(&positive), "Strict Ether Balance Equality")
        .expect("exact balance equality gating a branch must be flagged");
    assert_eq!(finding.pc, 3);
    assert_eq!(finding.severity, vulnerabilities::Severity::Medium);
    assert_eq!(finding.swc_id, Some(132));

    // Same shape but a strict-less-than comparison, not equality.
    let negative = [0x47, 0x60, 0x42, 0x10, 0x60, 0x08, 0x57, 0x00, 0x5b, 0x00];
    assert!(finding_named(&analyze(&negative), "Strict Ether Balance Equality").is_none());
}

#[test]
fn access_control_bypass_requires_an_unguarded_sensitive_write() {
    // Unconditional SSTORE with no caller-based branch.
    let positive = [0x60, 0x01, 0x5f, 0x55, 0x00];
    let finding = finding_named(&analyze(&positive), "Access Control Bypass")
        .expect("an unguarded state change must be flagged");
    assert_eq!(finding.pc, 3);
    assert_eq!(finding.severity, vulnerabilities::Severity::High);
    assert_eq!(finding.swc_id, Some(105));

    // SSTORE reachable only on the CALLER == owner branch.
    let negative = [
        0x33, 0x5f, 0x54, 0x14, 0x60, 0x08, 0x57, 0x00, 0x5b, 0x60, 0x01, 0x5f, 0x55, 0x00,
    ];
    assert!(finding_named(&analyze(&negative), "Access Control Bypass").is_none());
}

#[test]
fn signature_replay_flags_unbound_ecrecover_before_a_branch() {
    // STATICCALL to precompile 1, then a branch on success; no nonce/chainid binding.
    let positive = [
        0x5f, 0x5f, 0x5f, 0x5f, 0x60, 0x01, 0x61, 0xff, 0xff, 0xfa, 0x60, 0x0e, 0x57, 0x00, 0x5b,
        0x00,
    ];
    let finding = finding_named(&analyze(&positive), "Signature Replay")
        .expect("unbound ecrecover before an authorization branch must be flagged");
    assert_eq!(finding.pc, 9);
    assert_eq!(finding.severity, vulnerabilities::Severity::High);
    assert_eq!(finding.swc_id, Some(121));

    // Same call preceded by CHAINID, binding the digest to a chain.
    let negative = [
        0x46, 0x50, 0x5f, 0x5f, 0x5f, 0x5f, 0x60, 0x01, 0x61, 0xff, 0xff, 0xfa, 0x60, 0x10, 0x57,
        0x00, 0x5b, 0x00,
    ];
    assert!(finding_named(&analyze(&negative), "Signature Replay").is_none());
}

#[test]
fn uninitialized_storage_pointer_needs_calldata_write_to_slot_zero_without_read() {
    // CALLDATALOAD(0) written to slot 0 with no prior SLOAD.
    let positive = [0x5f, 0x35, 0x5f, 0x55, 0x00];
    let finding = finding_named(&analyze(&positive), "Uninitialized Storage Pointer")
        .expect("calldata written to slot 0 without a read must be flagged");
    assert_eq!(finding.pc, 3);
    assert_eq!(finding.severity, vulnerabilities::Severity::Medium);
    assert_eq!(finding.swc_id, Some(109));

    // A prior SLOAD of slot 0 means the pointer was initialized.
    let negative = [0x5f, 0x54, 0x50, 0x5f, 0x35, 0x5f, 0x55, 0x00];
    assert!(finding_named(&analyze(&negative), "Uninitialized Storage Pointer").is_none());
}

#[test]
fn flash_loan_price_manipulation_flags_unguarded_external_price_ratio() {
    use vulnerabilities::VulnerabilityDetector;
    let detector = vulnerabilities::FlashLoanPriceManipulationDetector;
    // Single-path stepping keeps a symbolic JUMPI condition in the trace without
    // forking, isolating the detector from the explorer's symbolic-branch search.
    let detect = |code: &[u8]| {
        let state = execute(
            code,
            ExecutionState {
                gas: 1_000_000,
                initial_gas: 1_000_000,
                ..Default::default()
            },
        );
        detector.detect(&[state])
    };
    // CALL 0x1234 (64-byte return), MLOAD reserve0/reserve1, DIV, SSTORE slot 0.
    let positive = [
        0x60, 0x40, 0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x61, 0x12, 0x34, 0x61, 0xff,
        0xff, 0xf1, 0x50, 0x60, 0x00, 0x51, 0x60, 0x20, 0x51, 0x04, 0x60, 0x00, 0x55, 0x00,
    ];
    let found = detect(&positive);
    assert_eq!(
        found.len(),
        1,
        "an unguarded spot-price ratio reaching a write must be flagged"
    );
    assert_eq!(found[0].pc, 24);
    assert_eq!(found[0].severity, vulnerabilities::Severity::Critical);
    assert_eq!(found[0].swc_id, None);

    // A JUMPI guard on the price before the write suppresses the finding.
    let guarded = [
        0x60, 0x40, 0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x61, 0x12, 0x34, 0x61, 0xff,
        0xff, 0xf1, 0x50, 0x60, 0x00, 0x51, 0x60, 0x20, 0x51, 0x04, 0x80, 0x60, 0x1d, 0x57, 0x5b,
        0x60, 0x00, 0x55, 0x00,
    ];
    assert!(detect(&guarded).is_empty());

    // A concrete ratio with no external call is not a price-manipulation signal.
    let concrete = [0x60, 0x04, 0x60, 0x02, 0x04, 0x60, 0x00, 0x55, 0x00];
    assert!(detect(&concrete).is_empty());
}

#[test]
fn flash_loan_analyzer_proves_price_move_within_budget() {
    let query = ManipulationQuery {
        pool: ConstantProductPool::new(U256::from(1000u64), U256::from(1000u64)),
        reference_price: U256::ONE,
        price_scale: U256::ONE,
        threshold: PriceThreshold::basis_points(5000),
        max_trade: U256::from(100_000u64),
    };
    assert!(matches!(
        analyze_price_manipulation(&query, 20_000),
        ManipulationVerdict::Feasible { .. }
    ));
    let underfunded = ManipulationQuery {
        max_trade: U256::from(10u64),
        ..query
    };
    assert!(matches!(
        analyze_price_manipulation(&underfunded, 20_000),
        ManipulationVerdict::Infeasible { .. }
    ));
}

fn run_with_summaries(code: &[u8], registry: SummaryRegistry) -> ExecutionState {
    let mut executor = SymbolicExecutor::new(ParsedBytecode::parse(code).unwrap());
    executor.set_summaries(registry);
    let mut state = ExecutionState {
        symbolic_calldata: true,
        gas: 1_000_000,
        initial_gas: 1_000_000,
        ..Default::default()
    };
    for _ in 0..1024 {
        if state.status != ExecutionStatus::Running {
            break;
        }
        executor.step(&mut state).unwrap();
    }
    state
}

fn word_from_bytes(bytes: &[SymbolicValue]) -> SymbolicValue {
    let mut word = SymbolicValue::concrete(0);
    for (index, byte) in bytes.iter().enumerate() {
        let shifted: SymbolicValue = SymExpr::Shl(
            byte.clone(),
            SymbolicValue::concrete(((31 - index) * 8) as u64),
        )
        .into();
        word = SymExpr::Or(word, shifted).into();
    }
    word
}

fn path_from_state(state: &ExecutionState) -> PathConstraint {
    let mut path = PathConstraint::new();
    for condition in &state.constraints {
        path.add_condition(condition.clone());
    }
    path
}

#[test]
fn erc20_summary_forces_transfer_return_true() {
    // CALL 0x1234 with a 32-byte return, then RETURN that word.
    let code = [
        0x60, 0x20, 0x5f, 0x5f, 0x5f, 0x5f, 0x61, 0x12, 0x34, 0x61, 0xff, 0xff, 0xf1, 0x50, 0x5f,
        0x51, 0x60, 0x20, 0x5f, 0xf3,
    ];
    let solver = SmtSolver::new(Default::default());
    let mut registry = SummaryRegistry::new();
    registry.register(U256::from(0x1234u64), InterfaceKind::Erc20);

    let state = run_with_summaries(&code, registry);
    assert_eq!(state.status, ExecutionStatus::Halted);
    assert_eq!(state.returndata.len(), 32);
    let word = word_from_bytes(&state.returndata);
    assert!(matches!(
        solver.check_sat(&path_from_state(&state)),
        SmtResult::Sat(_)
    ));
    // The summary forces the return word to 1: asserting != 1 is UNSAT.
    let mut forced = path_from_state(&state);
    let equals_one: SymbolicValue = SymExpr::Eq(word, SymbolicValue::concrete(1)).into();
    forced.add_condition(equals_one.is_zero());
    assert!(matches!(solver.check_sat(&forced), SmtResult::Unsat));

    // Negative control: without the summary the return word may be 0.
    let opaque = run_with_summaries(&code, SummaryRegistry::new());
    let opaque_word = word_from_bytes(&opaque.returndata);
    let mut zero = path_from_state(&opaque);
    zero.add_condition(SymExpr::Eq(opaque_word, SymbolicValue::concrete(0)).into());
    assert!(matches!(solver.check_sat(&zero), SmtResult::Sat(_)));
}

#[test]
fn chainlink_summary_forces_positive_answer() {
    // STATICCALL 0x2000 with a 160-byte (5-word) latestRoundData return.
    let code = [
        0x60, 0xa0, 0x5f, 0x5f, 0x5f, 0x61, 0x20, 0x00, 0x61, 0xff, 0xff, 0xfa, 0x50, 0x00,
    ];
    let solver = SmtSolver::new(Default::default());
    let mut registry = SummaryRegistry::new();
    registry.register(U256::from(0x2000u64), InterfaceKind::ChainlinkOracle);

    let state = run_with_summaries(&code, registry);
    assert_eq!(state.status, ExecutionStatus::Halted);
    let answer_bytes: Vec<SymbolicValue> = (32..64)
        .map(|i| {
            state
                .memory
                .get(&i)
                .cloned()
                .unwrap_or(SymbolicValue::concrete(0))
        })
        .collect();
    let answer = word_from_bytes(&answer_bytes);
    assert!(matches!(
        solver.check_sat(&path_from_state(&state)),
        SmtResult::Sat(_)
    ));
    // Freshness requires answer > 0: asserting answer == 0 is UNSAT.
    let mut zero_answer = path_from_state(&state);
    zero_answer.add_condition(SymExpr::Eq(answer, SymbolicValue::concrete(0)).into());
    assert!(matches!(solver.check_sat(&zero_answer), SmtResult::Unsat));

    // Negative control: without the summary a zero answer is feasible.
    let opaque = run_with_summaries(&code, SummaryRegistry::new());
    let opaque_answer = word_from_bytes(
        &(32..64)
            .map(|i| {
                opaque
                    .memory
                    .get(&i)
                    .cloned()
                    .unwrap_or(SymbolicValue::concrete(0))
            })
            .collect::<Vec<_>>(),
    );
    let mut opaque_zero = path_from_state(&opaque);
    opaque_zero.add_condition(SymExpr::Eq(opaque_answer, SymbolicValue::concrete(0)).into());
    assert!(matches!(solver.check_sat(&opaque_zero), SmtResult::Sat(_)));
}

#[test]
fn summary_constrained_witness_replays_verified() {
    // CALL 0x1234 (summarized ERC-20), POP the unchecked success, RETURN the word.
    let code = [
        0x60, 0x20, 0x5f, 0x5f, 0x5f, 0x5f, 0x61, 0x12, 0x34, 0x61, 0xff, 0xff, 0xf1, 0x50, 0x5f,
        0x51, 0x60, 0x20, 0x5f, 0xf3,
    ];
    let mut config = AnalysisConfig {
        calldata_size: 4,
        ..Default::default()
    };
    config
        .explorer_config
        .summaries
        .register(U256::from(0x1234u64), InterfaceKind::Erc20);
    let report = AnalysisEngine::with_config(config.clone()).analyze_bytecode(&code);
    let finding = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == "Unchecked Call Return")
        .expect("the unchecked call must be flagged with a model");

    let replay = testgen::replay_witness_with_summaries(
        &code,
        finding,
        4,
        30_000_000,
        &config.explorer_config.summaries,
    );
    assert_eq!(
        replay.status,
        testgen::ReplayStatus::Verified,
        "summary-constrained witness must replay: {:?}",
        replay.error
    );
}

#[test]
fn inductive_engine_proves_accumulator_and_refutes_weak_invariant() {
    let solver = assert_native();
    let i = SymbolicValue::fresh(SymVarId(70_000));
    let n = SymbolicValue::fresh(SymVarId(70_001));
    let s = SymbolicValue::fresh(SymVarId(70_002));
    let three = SymbolicValue::concrete(3);
    let le = |a: SymbolicValue, b: SymbolicValue| -> SymbolicValue {
        let gt: SymbolicValue = SymExpr::Gt(a, b).into();
        gt.is_zero()
    };
    let sum_eq: SymbolicValue =
        SymExpr::Eq(s.clone(), SymExpr::Mul(i.clone(), three.clone()).into()).into();
    let bound = le(i.clone(), n.clone());
    let invariant: SymbolicValue = SymExpr::And(sum_eq.clone(), bound.clone()).into();
    let problem = InductionProblem {
        name: "accumulator".to_string(),
        init: vec![
            SymExpr::Eq(i.clone(), SymbolicValue::concrete(0)).into(),
            SymExpr::Eq(s.clone(), SymbolicValue::concrete(0)).into(),
        ],
        invariant: invariant.clone(),
        guard: SymExpr::Lt(i.clone(), n.clone()).into(),
        transitions: vec![
            Transition {
                variable: SymVarId(70_000),
                next: SymExpr::Add(i.clone(), SymbolicValue::concrete(1)).into(),
            },
            Transition {
                variable: SymVarId(70_002),
                next: SymExpr::Add(s.clone(), three.clone()).into(),
            },
        ],
        goal: SymExpr::Eq(s.clone(), SymExpr::Mul(n.clone(), three).into()).into(),
        severity: InvariantSeverity::High,
    };
    let proof = prove_inductive(&solver, &problem);
    assert_eq!(
        proof.result,
        VerificationResult::Proven,
        "accumulator invariant must be inductively proven: {:?}",
        proof.obligations
    );

    let mut weak = problem.clone();
    weak.name = "weak_accumulator".to_string();
    weak.invariant = sum_eq;
    let refutation = prove_inductive(&solver, &weak);
    assert!(matches!(
        refutation.result,
        VerificationResult::Violated { .. }
    ));
    let safety = refutation
        .obligations
        .iter()
        .find(|report| report.obligation == verification::Obligation::Safety)
        .unwrap();
    assert_eq!(
        safety.status,
        verification::ObligationStatus::Counterexample
    );
}

fn strided_counter_loop(symbolic: bool, bound: u8, stride: u8) -> Vec<u8> {
    let mut code = if symbolic {
        vec![0x5f, 0x35, 0x5f]
    } else {
        vec![0x60, bound, 0x5f]
    };
    code.extend([
        0x5b, 0x81, 0x81, 0x10, 0x15, 0x60, 17, 0x57, 0x60, stride, 0x01, 0x60, 3, 0x56, 0x5b, 0,
    ]);
    code
}

#[test]
fn strided_counter_loop_is_recognized_and_proven() {
    assert_native();
    let report = AnalysisEngine::new().analyze_bytecode(&strided_counter_loop(true, 0, 3));
    let assessment = report
        .loop_assessments
        .iter()
        .find(|l| l.proof.starts_with("UNSAT"))
        .expect("stride-3 counter loop must be recognized beyond the unit-stride schema");
    assert!(assessment.gas_exhaustion);
    assert!(report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "GasExhaustionDoS"));
}

#[test]
fn small_strided_loop_does_not_exhaust_gas() {
    let report = analyze(&strided_counter_loop(false, 4, 2));
    assert!(!report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "GasExhaustionDoS"));
}

#[test]
fn side_effecting_loop_body_is_inconclusive() {
    // counter loop whose body also SSTOREs: not a pure counter, must stay inconclusive
    let code = vec![
        0x60, 0x05, 0x5f, 0x5b, 0x81, 0x81, 0x10, 0x15, 0x60, 22, 0x57, 0x60, 0x01, 0x01, 0x60,
        0x00, 0x60, 0x00, 0x55, 0x60, 0x03, 0x56, 0x5b, 0x00,
    ];
    let report = analyze(&code);
    assert!(
        report
            .loop_assessments
            .iter()
            .any(|l| l.proof.starts_with("Inconclusive")),
        "{:#?}",
        report.loop_assessments
    );
    assert!(!report.loop_assessments.iter().any(|l| l.gas_exhaustion));
}

#[test]
fn natural_loops_detected_from_bytecode_cfg() {
    let ir = build_ir(&counter_loop(true, 0));
    let loops = natural_loops(&ir.cfg);
    assert!(
        loops.iter().any(|region| region.blocks.len() >= 2),
        "SCC/dominator analysis must find the counter loop header: {:#?}",
        loops
    );
}

// A monotonic counter held in concrete storage slot 0 rather than on the stack:
// the bound stays on the stack, each iteration SLOADs slot 0, guards
// `counter < bound`, and SSTOREs `counter + stride` back to slot 0.
fn storage_counter_loop(symbolic: bool, bound: u8, stride: u8) -> Vec<u8> {
    let mut code = if symbolic {
        vec![0x5f, 0x35]
    } else {
        vec![0x60, bound]
    };
    code.extend([
        0x5b, 0x60, 0x00, 0x54, 0x81, 0x81, 0x10, 0x15, 0x60, 22, 0x57, 0x60, stride, 0x01, 0x60,
        0x00, 0x55, 0x60, 0x02, 0x56, 0x5b, 0x00,
    ]);
    code
}

#[test]
fn storage_counter_loop_is_recognized_and_proven() {
    assert_native();
    let report = AnalysisEngine::new().analyze_bytecode(&storage_counter_loop(true, 0, 1));
    let assessment = report
        .loop_assessments
        .iter()
        .find(|l| l.proof.starts_with("UNSAT"))
        .expect("concrete-slot storage counter must be recognized and proven");
    assert!(assessment.gas_exhaustion);
    assert!(report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "GasExhaustionDoS"));
}

#[test]
fn small_storage_counter_loop_does_not_exhaust_gas() {
    let report = analyze(&storage_counter_loop(false, 4, 2));
    assert!(!report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .any(|v| v.name == "GasExhaustionDoS"));
}

#[test]
fn storage_counter_with_call_body_is_inconclusive() {
    // Storage slot-0 counter whose body also performs an external CALL (seven
    // zero args, then POP to stay stack-neutral). The side effect puts it outside
    // the supported schema, so it must stay inconclusive with no exhaustion.
    let code = vec![
        0x60, 0x05, 0x5b, 0x60, 0x00, 0x54, 0x81, 0x81, 0x10, 0x15, 0x60, 31, 0x57, 0x60, 0x01,
        0x01, 0x60, 0x00, 0x55, 0x5f, 0x5f, 0x5f, 0x5f, 0x5f, 0x5f, 0x5f, 0xf1, 0x50, 0x60, 0x02,
        0x56, 0x5b, 0x00,
    ];
    let report = analyze(&code);
    assert!(
        report
            .loop_assessments
            .iter()
            .any(|l| l.proof.starts_with("Inconclusive")),
        "{:#?}",
        report.loop_assessments
    );
    assert!(!report.loop_assessments.iter().any(|l| l.gas_exhaustion));
}

fn execute_symbolic_calldata(code: &[u8], size: usize) -> ExecutionState {
    let mut executor = SymbolicExecutor::new(ParsedBytecode::parse(code).unwrap());
    let mut state = ExecutionState {
        symbolic_calldata: true,
        calldata: (0..size)
            .map(|i| SymbolicValue::fresh(SymVarId(i as u64)))
            .collect(),
        gas: 1_000_000,
        initial_gas: 1_000_000,
        ..Default::default()
    };
    for _ in 0..1024 {
        if state.status != ExecutionStatus::Running {
            break;
        }
        executor.step(&mut state).unwrap();
    }
    state
}

#[test]
fn symbolic_mapping_slots_at_distinct_bases_are_disjoint() {
    let solver = assert_native();
    // Read mappingA[key] (base slot 0) then mappingB[key] (base slot 1) for a
    // symbolic calldata key, through the real MSTORE / SHA3(64) / SLOAD path.
    let code = vec![
        0x60, 0x00, 0x35, // PUSH1 0; CALLDATALOAD -> symbolic key
        0x60, 0x00, 0x52, // PUSH1 0; MSTORE -> mem[0:32] = key
        0x60, 0x00, 0x60, 0x20, 0x52, // PUSH1 0; PUSH1 32; MSTORE -> mem[32:64] = base 0
        0x60, 0x40, 0x60, 0x00, 0x20, // PUSH1 64; PUSH1 0; SHA3 -> MappingSlot(key, 0)
        0x54, 0x50, // SLOAD; POP
        0x60, 0x01, 0x60, 0x20, 0x52, // PUSH1 1; PUSH1 32; MSTORE -> mem[32:64] = base 1
        0x60, 0x40, 0x60, 0x00, 0x20, // SHA3 -> MappingSlot(key, 1)
        0x54, 0x50, // SLOAD; POP
        0x00, // STOP
    ];
    let state = execute_symbolic_calldata(&code, 32);
    assert_eq!(state.status, ExecutionStatus::Halted);
    // The 64-byte symbolic Keccak executed (no Unsupported), modeled as a UF.
    assert!(state
        .limitations
        .iter()
        .any(|l| l.contains("uninterpreted function")));
    // Distinct concrete bases are provably disjoint, so the aliasing limitation
    // is reduced away.
    assert!(
        !state
            .limitations
            .iter()
            .any(|l| l.contains("symbolic storage aliasing")),
        "{:#?}",
        state.limitations
    );
    assert_eq!(state.storage.len(), 2);
    let a = &state.storage[0].0;
    let b = &state.storage[1].0;
    assert_eq!(structural_relation(a, b), SlotRelation::Disjoint);
    assert!(provably_disjoint(&solver, &state.constraints, a, b));
}

#[test]
fn symbolic_mapping_slots_at_shared_base_may_alias() {
    // Two distinct symbolic keys (calldata words 0 and 1) into the SAME base slot:
    // injectivity cannot separate them, so aliasing is possible and the limitation
    // stands.
    let code = vec![
        0x60, 0x00, 0x35, // key1 = calldata[0:32]
        0x60, 0x00, 0x52, // mem[0:32] = key1
        0x60, 0x00, 0x60, 0x20, 0x52, // mem[32:64] = base 0
        0x60, 0x40, 0x60, 0x00, 0x20, // slotA = MappingSlot(key1, 0)
        0x54, 0x50, // SLOAD; POP
        0x60, 0x20, 0x35, // key2 = calldata[32:64]
        0x60, 0x00, 0x52, // mem[0:32] = key2
        0x60, 0x40, 0x60, 0x00, 0x20, // slotB = MappingSlot(key2, 0)
        0x54, 0x50, // SLOAD; POP
        0x00, // STOP
    ];
    let state = execute_symbolic_calldata(&code, 64);
    assert_eq!(state.status, ExecutionStatus::Halted);
    assert_eq!(state.storage.len(), 2);
    let a = &state.storage[0].0;
    let b = &state.storage[1].0;
    assert_eq!(structural_relation(a, b), SlotRelation::MayAlias);
    assert!(
        state
            .limitations
            .iter()
            .any(|l| l.contains("symbolic storage aliasing")),
        "{:#?}",
        state.limitations
    );
}

#[test]
fn foundry_fixture_yields_a_verified_harness() {
    assert_native();
    // The checked-in fixture used by scripts/verify-foundry.sh and the
    // foundry-verify CI job must produce a verified witness and a harness, so the
    // forge-test path always has something concrete to compile and run.
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/reentrancy.hex"
    );
    let text = std::fs::read_to_string(path).expect("reentrancy fixture must exist");
    let code = hex::decode(text.trim()).expect("fixture must be valid hex");
    let report = analyze(&code);
    let finding = report
        .vulnerabilities
        .vulnerabilities
        .iter()
        .find(|v| v.name == "Reentrancy")
        .expect("fixture must flag call/write ordering");
    let replay = testgen::replay_witness(&code, finding, 4, 30_000_000);
    assert_eq!(
        replay.status,
        testgen::ReplayStatus::Verified,
        "{:?}",
        replay.error
    );
    let harness = testgen::foundry::generate(&code, &[replay]).unwrap();
    assert!(harness.contains("contract SymExWitnessTest"));
    assert!(harness.contains("function testWitness0()"));
    assert!(harness.contains("require(ok"));
}
