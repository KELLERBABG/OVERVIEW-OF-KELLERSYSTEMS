use crate::evm::parser::ParsedBytecode;
use crate::path_constraints::PathConstraint;
use crate::smt::{SmtModelValue, SmtResult, SmtSolver};
use crate::state_explorer::{ExplorerConfig, StateExplorer};
use crate::types::{ExecutionState, ExecutionStatus, SymExpr, SymbolicValue, TraceEvent};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
    Info,
}
impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self)
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Vulnerability {
    pub name: String,
    pub severity: Severity,
    pub description: String,
    pub location: String,
    pub swc_id: Option<u32>,
    pub remediation: Option<String>,
    pub pc: usize,
    pub evidence: String,
    pub model: Vec<SmtModelValue>,
    pub trace: Vec<usize>,
    pub call_results: Vec<(u64, u64)>,
    #[serde(skip)]
    pub observation: Option<ExecutionState>,
    pub max_steps: usize,
}
#[derive(Debug, Clone, Serialize)]
pub struct ScanResult {
    pub vulnerabilities: Vec<Vulnerability>,
    pub detectors_run: usize,
    pub scan_time_ms: u64,
    pub limitations: Vec<String>,
}
impl ScanResult {
    pub fn empty() -> Self {
        Self {
            vulnerabilities: Vec::new(),
            detectors_run: 0,
            scan_time_ms: 0,
            limitations: Vec::new(),
        }
    }
    pub fn by_severity(&self, severity: Severity) -> Vec<&Vulnerability> {
        self.vulnerabilities
            .iter()
            .filter(|v| v.severity == severity)
            .collect()
    }
    pub fn highest_severity(&self) -> Option<Severity> {
        self.vulnerabilities.iter().map(|v| v.severity).min()
    }
}
pub trait VulnerabilityDetector: std::fmt::Debug {
    fn name(&self) -> &'static str;
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability>;
}
fn finding(
    state: &ExecutionState,
    event: &TraceEvent,
    name: &str,
    severity: Severity,
    swc: Option<u32>,
    description: &str,
) -> Vulnerability {
    Vulnerability {
        name: name.into(),
        severity,
        description: description.into(),
        location: format!("pc {}", event.pc),
        swc_id: swc,
        remediation: None,
        pc: event.pc,
        evidence: "potential; path and external-world assumptions require validation".into(),
        model: Vec::new(),
        trace: state.trace.iter().map(|e| e.pc).collect(),
        call_results: state
            .trace
            .iter()
            .filter_map(|e| match &e.output {
                Some(SymbolicValue::Symbolic(id))
                    if matches!(e.opcode, 0xf1 | 0xf2 | 0xf4 | 0xfa) =>
                {
                    Some((id.0, 0))
                }
                _ => None,
            })
            .collect(),
        observation: None,
        max_steps: state.trace.len() + 1,
    }
}
fn successful(states: &[ExecutionState]) -> impl Iterator<Item = &ExecutionState> {
    states
        .iter()
        .filter(|s| s.status == ExecutionStatus::Halted)
}
fn can_callback(event: &TraceEvent) -> bool {
    if !matches!(event.opcode, 0xf1 | 0xf4) {
        return false;
    }
    if event.forwarded_gas == Some(0) {
        return false;
    }
    if event
        .inputs
        .get(1)
        .and_then(SymbolicValue::as_concrete)
        .and_then(|v| v.as_usize())
        .is_some_and(|address| address <= 10)
    {
        return false;
    }
    true
}
#[derive(Debug)]
pub struct ReentrancyDetector;
impl VulnerabilityDetector for ReentrancyDetector {
    fn name(&self) -> &'static str {
        "Reentrancy"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for (index, call) in state
                .trace
                .iter()
                .enumerate()
                .filter(|(_, e)| can_callback(e))
            {
                if let Some(write) = state.trace[index + 1..]
                    .iter()
                    .find(|e| matches!(e.opcode, 0x55 | 0x5d))
                {
                    results.push(finding(state,call,"Reentrancy",Severity::Critical,Some(107),&format!("External control transfer precedes state write at pc {}; callback feasibility must be checked",write.pc)));
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct ReadOnlyReentrancyDetector;
impl VulnerabilityDetector for ReadOnlyReentrancyDetector {
    fn name(&self) -> &'static str {
        "Read-Only Reentrancy"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut live_slots: Vec<(SymbolicValue, usize)> = Vec::new();
        for state in successful(states) {
            for (index, call) in state
                .trace
                .iter()
                .enumerate()
                .filter(|(_, e)| can_callback(e))
            {
                for write in state.trace[..index]
                    .iter()
                    .filter(|e| matches!(e.opcode, 0x55 | 0x5d))
                {
                    if let Some(slot) = write.inputs.first() {
                        live_slots.push((slot.clone(), call.pc));
                    }
                }
            }
        }
        if live_slots.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        for state in successful(states) {
            if state.trace.iter().any(|e| matches!(e.opcode, 0x55 | 0x5d)) {
                continue;
            }
            if !state.trace.iter().any(|e| e.opcode == 0xf3) {
                continue;
            }
            for load in state.trace.iter().filter(|e| e.opcode == 0x54) {
                let (Some(slot), Some(output)) = (load.inputs.first(), &load.output) else {
                    continue;
                };
                if !state.returndata.iter().any(|byte| byte.contains(output)) {
                    continue;
                }
                if let Some((_, call_pc)) = live_slots.iter().find(|(live, _)| live == slot) {
                    let mut result = finding(
                        state,
                        load,
                        "Read-Only Reentrancy",
                        Severity::High,
                        None,
                        &format!(
                            "Read-only path returns a storage slot updated before a re-enterable call at pc {call_pc}; a view call during the callback can observe intermediate state"
                        ),
                    );
                    result.evidence =
                        "potential; requires an external view call during the callback window, not a confirmed exploit"
                            .into();
                    results.push(result);
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct IntegerOverflowDetector;
impl VulnerabilityDetector for IntegerOverflowDetector {
    fn name(&self) -> &'static str {
        "Integer Overflow/Underflow"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let solver = SmtSolver::new(Default::default());
        let mut results = Vec::new();
        for state in successful(states) {
            for event in &state.trace {
                if !matches!(event.opcode, 0x01..=0x03) {
                    continue;
                }
                let a = event.inputs[0].clone();
                let b = event.inputs[1].clone();
                let output = event.output.as_ref().unwrap().clone();
                let defect: SymbolicValue = match event.opcode {
                    0x01 => SymExpr::Lt(output, a).into(),
                    0x03 => SymExpr::Lt(a, b).into(),
                    0x02 => {
                        let nonzero = a.is_zero().is_zero();
                        let recovered: SymbolicValue = SymExpr::Div(output, a).into();
                        let differs: SymbolicValue = SymExpr::Eq(recovered, b).into();
                        SymExpr::And(nonzero, differs.is_zero()).into()
                    }
                    _ => unreachable!(),
                };
                let mut path = PathConstraint {
                    conditions: state.constraints.clone(),
                    feasible: true,
                };
                path.add_condition(defect);
                if let SmtResult::Sat(model) = solver.check_sat(&path) {
                    let mut result=finding(state,event,"Integer Overflow/Underflow",Severity::High,Some(101),"Arithmetic wraparound is feasible on a successful path; confirm whether modular arithmetic is intentional");
                    result.model = model;
                    result.evidence =
                        "SAT arithmetic wraparound witness (not a proof of exploitability)".into();
                    results.push(result);
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct TxOriginDetector;
impl VulnerabilityDetector for TxOriginDetector {
    fn name(&self) -> &'static str {
        "Tx.Origin Authentication"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for origin in state.trace.iter().filter(|e| e.opcode == 0x32) {
                if let Some(value) = &origin.output {
                    if state.trace.iter().filter(|e| e.opcode == 0x57).any(|e| {
                        e.inputs
                            .get(1)
                            .is_some_and(|condition| condition.contains(value))
                    }) {
                        results.push(finding(state,origin,"Tx.Origin Authentication",Severity::High,Some(115),"A branch depends on tx.origin; inspect whether it authorizes a sensitive operation"));
                    }
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct UncheckedCallDetector;
impl VulnerabilityDetector for UncheckedCallDetector {
    fn name(&self) -> &'static str {
        "Unchecked Call Return"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for (index, call) in state
                .trace
                .iter()
                .enumerate()
                .filter(|(_, e)| matches!(e.opcode, 0xf1 | 0xf2 | 0xf4 | 0xfa))
            {
                if let Some(value) = &call.output {
                    if !state.trace[index + 1..]
                        .iter()
                        .filter(|e| e.opcode == 0x57)
                        .any(|e| {
                            e.inputs
                                .get(1)
                                .is_some_and(|condition| condition.contains(value))
                        })
                    {
                        results.push(finding(
                            state,
                            call,
                            "Unchecked Call Return",
                            Severity::Medium,
                            Some(104),
                            "External call success is not checked by a later branch on this path",
                        ));
                    }
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct AccessControlDetector;
impl VulnerabilityDetector for AccessControlDetector {
    fn name(&self) -> &'static str {
        "Access Control"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for call in state.trace.iter().filter(|e| e.opcode == 0xf4) {
                if call
                    .inputs
                    .get(1)
                    .is_some_and(|target| state.calldata.iter().any(|byte| target.contains(byte)))
                {
                    results.push(finding(state,call,"Arbitrary Delegatecall",Severity::Critical,Some(112),"Delegatecall target depends on calldata; authorization and target restrictions require inspection"));
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct TimestampDependencyDetector;
impl VulnerabilityDetector for TimestampDependencyDetector {
    fn name(&self) -> &'static str {
        "Timestamp Dependency"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for timestamp in state.trace.iter().filter(|e| e.opcode == 0x42) {
                if let Some(value) = &timestamp.output {
                    if state
                        .trace
                        .iter()
                        .filter(|e| matches!(e.opcode, 0x55 | 0xf1 | 0x57))
                        .any(|e| e.inputs.iter().any(|input| input.contains(value)))
                    {
                        results.push(finding(state,timestamp,"Timestamp Dependency",Severity::Low,Some(116),"Timestamp influences state, calls, or branching; assess sensitivity to block timing"));
                    }
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct StrictEtherBalanceDetector;
impl VulnerabilityDetector for StrictEtherBalanceDetector {
    fn name(&self) -> &'static str {
        "Strict Ether Balance Equality"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            let balances: Vec<SymbolicValue> = state
                .trace
                .iter()
                .filter(|e| matches!(e.opcode, 0x31 | 0x47))
                .filter_map(|e| e.output.clone())
                .collect();
            if balances.is_empty() {
                continue;
            }
            for eq in state.trace.iter().filter(|e| e.opcode == 0x14) {
                let Some(output) = &eq.output else { continue };
                if !eq
                    .inputs
                    .iter()
                    .any(|input| balances.iter().any(|balance| input.contains(balance)))
                {
                    continue;
                }
                if state.trace.iter().filter(|e| e.opcode == 0x57).any(|e| {
                    e.inputs
                        .get(1)
                        .is_some_and(|condition| condition.contains(output))
                }) {
                    results.push(finding(state,eq,"Strict Ether Balance Equality",Severity::Medium,Some(132),"A branch tests exact equality of an ether balance; force-feeding ether via selfdestruct or coinbase rewards can break the assumed invariant"));
                }
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct AccessControlBypassDetector;
impl VulnerabilityDetector for AccessControlBypassDetector {
    fn name(&self) -> &'static str {
        "Access Control Bypass"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            let callers: Vec<SymbolicValue> = state
                .trace
                .iter()
                .filter(|e| e.opcode == 0x33)
                .filter_map(|e| e.output.clone())
                .collect();
            let guarded = state.trace.iter().filter(|e| e.opcode == 0x57).any(|e| {
                e.inputs.get(1).is_some_and(|condition| {
                    callers.iter().any(|caller| condition.contains(caller))
                })
            });
            if guarded {
                continue;
            }
            if let Some(event) = state
                .trace
                .iter()
                .find(|e| matches!(e.opcode, 0x55 | 0x5d | 0xf4))
            {
                results.push(finding(state,event,"Access Control Bypass",Severity::High,Some(105),"A sensitive state change or delegatecall is reachable on a path with no caller-based branch; authorization may be missing (confirm modifiers and other paths)"));
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct SignatureReplayDetector;
impl VulnerabilityDetector for SignatureReplayDetector {
    fn name(&self) -> &'static str {
        "Signature Replay"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for (index, call) in state
                .trace
                .iter()
                .enumerate()
                .filter(|(_, e)| matches!(e.opcode, 0xf1 | 0xfa))
            {
                let ecrecover = call
                    .inputs
                    .get(1)
                    .and_then(SymbolicValue::as_concrete)
                    .and_then(|v| v.as_usize())
                    == Some(1);
                if !ecrecover {
                    continue;
                }
                if !state.trace[index + 1..].iter().any(|e| e.opcode == 0x57) {
                    continue;
                }
                let bound = state.trace[..index]
                    .iter()
                    .any(|e| matches!(e.opcode, 0x54 | 0x46));
                if bound {
                    continue;
                }
                results.push(finding(state,call,"Signature Replay",Severity::High,Some(121),"The ecrecover precompile is used before an authorization branch with no observed nonce (SLOAD) or chain ID binding; the signed digest may be replayable across calls or chains"));
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct UninitializedStoragePointerDetector;
impl VulnerabilityDetector for UninitializedStoragePointerDetector {
    fn name(&self) -> &'static str {
        "Uninitialized Storage Pointer"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for (index, store) in state
                .trace
                .iter()
                .enumerate()
                .filter(|(_, e)| e.opcode == 0x55)
            {
                let slot = store.inputs.first();
                if slot
                    .and_then(SymbolicValue::as_concrete)
                    .and_then(|v| v.as_usize())
                    != Some(0)
                {
                    continue;
                }
                let Some(value) = store.inputs.get(1) else {
                    continue;
                };
                if !state.calldata.iter().any(|byte| value.contains(byte)) {
                    continue;
                }
                let read_before = state.trace[..index].iter().any(|e| {
                    e.opcode == 0x54
                        && e.inputs
                            .first()
                            .and_then(SymbolicValue::as_concrete)
                            .and_then(|v| v.as_usize())
                            == Some(0)
                });
                if read_before {
                    continue;
                }
                results.push(finding(state,store,"Uninitialized Storage Pointer",Severity::Medium,Some(109),"Calldata is written to storage slot 0 without a prior read, matching an uninitialized storage pointer defaulting to slot 0; bytecode alone cannot confirm the Solidity-level defect (low-confidence signal)"));
                break;
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct FlashLoanPriceManipulationDetector;
impl VulnerabilityDetector for FlashLoanPriceManipulationDetector {
    fn name(&self) -> &'static str {
        "Flash Loan Price Manipulation"
    }
    fn detect(&self, states: &[ExecutionState]) -> Vec<Vulnerability> {
        let mut results = Vec::new();
        for state in successful(states) {
            for (index, div) in state
                .trace
                .iter()
                .enumerate()
                .filter(|(_, e)| e.opcode == 0x04)
            {
                let Some(output) = &div.output else { continue };
                // A price ratio of two unknown (symbolic) words, consistent with
                // reserve1/reserve0 read from an external AMM call.
                let symbolic_ratio = div
                    .inputs
                    .iter()
                    .take(2)
                    .all(|input| input.as_concrete().is_none());
                if !symbolic_ratio {
                    continue;
                }
                let external_call_before = state.trace[..index].iter().any(|e| {
                    matches!(e.opcode, 0xf1 | 0xf2 | 0xf4 | 0xfa)
                        && e.inputs
                            .get(1)
                            .and_then(SymbolicValue::as_concrete)
                            .and_then(|v| v.as_usize())
                            .is_some_and(|address| address > 10)
                });
                if !external_call_before {
                    continue;
                }
                // The ratio reaches a sensitive sink (storage write or value call)
                // with no intervening branch guarding the price.
                let mut guarded = false;
                let mut sink = None;
                for event in &state.trace[index + 1..] {
                    if event.opcode == 0x57
                        && event
                            .inputs
                            .get(1)
                            .is_some_and(|condition| condition.contains(output))
                    {
                        guarded = true;
                        break;
                    }
                    let sensitive = match event.opcode {
                        0x55 | 0x5d => event
                            .inputs
                            .get(1)
                            .is_some_and(|value| value.contains(output)),
                        0xf1 => event
                            .inputs
                            .iter()
                            .skip(1)
                            .any(|input| input.contains(output)),
                        _ => false,
                    };
                    if sensitive {
                        sink = Some(event);
                        break;
                    }
                }
                if guarded {
                    continue;
                }
                let Some(sink) = sink else { continue };
                let mut result = finding(state,div,"Flash Loan Price Manipulation",Severity::Critical,None,&format!("A spot-price ratio of two symbolic external words at pc {} reaches a sensitive sink at pc {} with no observed price guard; if the words are AMM reserves, a flash loan can manipulate the price within one transaction (confirm the call reads reserves and the sink is price-sensitive)",div.pc,sink.pc));
                result.evidence = "potential; low-confidence bytecode heuristic — use the flash-loan analyzer to prove the price move under a constant-product model".into();
                result.remediation = Some("Use a TWAP or decentralized oracle (e.g. Chainlink) instead of a single-block AMM spot price; guard price-sensitive operations against deviation".into());
                results.push(result);
            }
        }
        results
    }
}
#[derive(Debug)]
pub struct VulnerabilityScanner {
    pub detectors: Vec<Box<dyn VulnerabilityDetector>>,
}
impl VulnerabilityScanner {
    pub fn new() -> Self {
        Self {
            detectors: vec![
                Box::new(ReentrancyDetector),
                Box::new(ReadOnlyReentrancyDetector),
                Box::new(IntegerOverflowDetector),
                Box::new(TxOriginDetector),
                Box::new(UncheckedCallDetector),
                Box::new(AccessControlDetector),
                Box::new(TimestampDependencyDetector),
                Box::new(StrictEtherBalanceDetector),
                Box::new(AccessControlBypassDetector),
                Box::new(SignatureReplayDetector),
                Box::new(UninitializedStoragePointerDetector),
                Box::new(FlashLoanPriceManipulationDetector),
            ],
        }
    }
    pub fn register_detector(&mut self, detector: Box<dyn VulnerabilityDetector>) {
        self.detectors.push(detector);
    }
    pub fn scan(&self, states: &[ExecutionState]) -> ScanResult {
        let start = std::time::Instant::now();
        let mut result = ScanResult::empty();
        for detector in &self.detectors {
            result.vulnerabilities.extend(detector.detect(states));
        }
        result.detectors_run = self.detectors.len();
        result.scan_time_ms = start.elapsed().as_millis() as u64;
        result
    }
    pub fn scan_bytecode(
        &self,
        states: &[ExecutionState],
        bytecode: &ParsedBytecode,
        config: &ExplorerConfig,
        solver: &SmtSolver,
    ) -> ScanResult {
        let mut result = self.scan(states);
        let mut accepted = BTreeSet::new();
        for state in successful(states) {
            for (index, call) in state
                .trace
                .iter()
                .enumerate()
                .filter(|(_, e)| can_callback(e))
            {
                let writes: Vec<_> = state.trace[index + 1..]
                    .iter()
                    .filter(|e| matches!(e.opcode, 0x55 | 0x5d))
                    .collect();
                if writes.is_empty() {
                    continue;
                }
                let mut initial = ExecutionState {
                    symbolic_calldata: true,
                    symbol_namespace: 1_000_000,
                    storage: call.storage_at_call.clone(),
                    original_storage: call.storage_at_call.clone(),
                    transient_storage: call.transient_at_call.clone(),
                    constraints: state.constraints.clone(),
                    gas: call.forwarded_gas.unwrap_or(30_000_000),
                    initial_gas: call.forwarded_gas.unwrap_or(30_000_000),
                    ..Default::default()
                };
                initial.callvalue = SymbolicValue::fresh(crate::types::SymVarId(1_020_000));
                initial.calldata = (0..state.calldata.len())
                    .map(|i| SymbolicValue::fresh(crate::types::SymVarId(1_000_000 + i as u64)))
                    .collect();
                for byte in &initial.calldata {
                    initial
                        .constraints
                        .push(SymExpr::Gt(byte.clone(), SymbolicValue::concrete(255)).into());
                    let last = initial.constraints.pop().unwrap();
                    initial.constraints.push(last.is_zero());
                }
                let mut explorer = StateExplorer::new(ExplorerConfig {
                    max_depth: config.max_depth.min(256),
                    max_paths: config.max_paths.min(64),
                    max_unroll: 1,
                    timeout_secs: config.timeout_secs.min(10),
                    ..config.clone()
                });
                let callback = explorer.explore_bytecode(bytecode.clone(), initial, solver);
                let reachable = callback.terminal_states.iter().any(|snapshot| {
                    snapshot.state.status == ExecutionStatus::Halted
                        && snapshot.state.trace.iter().any(|event| {
                            matches!(event.opcode, 0x55 | 0x5d)
                                && writes.iter().any(|write| {
                                    write.opcode == event.opcode
                                        && write.inputs.first() == event.inputs.first()
                                })
                        })
                        && matches!(
                            solver.check_sat(&PathConstraint {
                                conditions: snapshot.state.constraints.clone(),
                                feasible: true
                            }),
                            SmtResult::Sat(_)
                        )
                });
                if reachable {
                    accepted.insert(call.pc);
                } else if callback.terminated_early
                    || callback.terminal_states.iter().any(|s| {
                        s.state
                            .limitations
                            .iter()
                            .any(|limitation| !limitation.starts_with("calldata length "))
                    })
                {
                    accepted.insert(call.pc);
                    result.limitations.push(format!(
                        "callback analysis at pc {} is inconclusive",
                        call.pc
                    ));
                }
            }
        }
        result
            .vulnerabilities
            .retain(|v| v.name != "Reentrancy" || accepted.contains(&v.pc));
        for vulnerability in &mut result.vulnerabilities {
            if let Some(state) = states
                .iter()
                .find(|s| s.trace.iter().map(|e| e.pc).collect::<Vec<_>>() == vulnerability.trace)
            {
                if vulnerability.model.is_empty() {
                    if let SmtResult::Sat(model) = solver.check_sat(&PathConstraint {
                        conditions: state.constraints.clone(),
                        feasible: true,
                    }) {
                        if let Ok(concrete) = crate::counter_examples::ConcreteModel::parse(&model)
                        {
                            for (id, value) in &mut vulnerability.call_results {
                                *value = concrete
                                    .variables
                                    .get(id)
                                    .and_then(|v| v.as_usize())
                                    .unwrap_or(0) as u64;
                            }
                        }
                        vulnerability.model = model;
                        vulnerability.evidence="SAT path witness; external contract behavior and exploitability remain assumptions".into();
                    }
                }
            }
        }
        let mut seen = BTreeSet::new();
        result
            .vulnerabilities
            .retain(|v| seen.insert((v.name.clone(), v.pc)));
        result
    }
}
impl Default for VulnerabilityScanner {
    fn default() -> Self {
        Self::new()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_scan() {
        let result = VulnerabilityScanner::new().scan(&[]);
        assert_eq!(result.detectors_run, 12);
        assert!(result.vulnerabilities.is_empty());
    }
    #[test]
    fn severity_order() {
        assert!(Severity::Critical < Severity::High);
    }
}
