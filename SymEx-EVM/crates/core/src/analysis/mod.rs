pub mod loop_induction;
use crate::abstract_interpretation::AbstractConfig;
use crate::counter_examples::{CounterExample, CounterExampleGenerator};
use crate::evm::parser::ParsedBytecode;
use crate::gas::{GasAnalyzer, GasAnalyzerConfig};
use crate::ir::{build_ir, ContractIR};
use crate::smt::{SmtConfig, SmtSolver};
use crate::spec_gen::{SpecGenConfig, SpecGenerator};
use crate::state_explorer::{ExplorationResult, ExplorerConfig, StateExplorer};
use crate::taint::TaintAnalyzer;
use crate::types::{ExecutionState, SymExpr, SymVarId, SymbolicValue};
use crate::vulnerabilities::{ScanResult, Severity, Vulnerability, VulnerabilityScanner};
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
pub struct AnalysisConfig {
    pub abstract_config: AbstractConfig,
    pub explorer_config: ExplorerConfig,
    pub smt_config: SmtConfig,
    pub gas_config: GasAnalyzerConfig,
    pub spec_gen_config: SpecGenConfig,
    pub calldata_size: usize,
    pub function_selectors: Vec<[u8; 4]>,
}
impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            abstract_config: Default::default(),
            explorer_config: Default::default(),
            smt_config: Default::default(),
            gas_config: Default::default(),
            spec_gen_config: Default::default(),
            calldata_size: 64,
            function_selectors: Vec::new(),
        }
    }
}
#[derive(Debug, Clone)]
pub struct AnalysisReport {
    pub ir: ContractIR,
    pub exploration: ExplorationResult,
    pub vulnerabilities: ScanResult,
    pub taint_flows: Vec<crate::taint::TaintFlow>,
    pub gas_results: Vec<crate::gas::GasAnalysisResult>,
    pub spec_candidates: Vec<crate::spec_gen::SpecificationCandidate>,
    pub terminal_states: Vec<crate::state_explorer::StateSnapshot>,
    pub loop_assessments: Vec<loop_induction::LoopAssessment>,
    pub witnesses: Vec<CounterExample>,
    pub limitations: Vec<String>,
}
#[derive(Debug)]
pub struct AnalysisEngine {
    pub config: AnalysisConfig,
    pub solver: SmtSolver,
    pub scanner: VulnerabilityScanner,
    pub gas_analyzer: GasAnalyzer,
}
impl AnalysisEngine {
    pub fn new() -> Self {
        Self::with_config(Default::default())
    }
    pub fn with_config(config: AnalysisConfig) -> Self {
        Self {
            solver: SmtSolver::new(config.smt_config.clone()),
            scanner: VulnerabilityScanner::new(),
            gas_analyzer: GasAnalyzer::new(config.gas_config.clone()),
            config,
        }
    }
    pub fn analyze_bytecode(&self, bytecode: &[u8]) -> AnalysisReport {
        let ir = build_ir(bytecode);
        let parsed = ParsedBytecode::parse(bytecode).unwrap();
        let mut initial = ExecutionState {
            symbolic_calldata: true,
            gas: self.config.gas_config.block_gas_limit,
            initial_gas: self.config.gas_config.block_gas_limit,
            ..Default::default()
        };
        initial.calldata = (0..self.config.calldata_size)
            .map(|i| SymbolicValue::fresh(SymVarId(i as u64)))
            .collect();
        initial.callvalue = SymbolicValue::fresh(SymVarId(20_000));
        for byte in &initial.calldata {
            let out_of_range: SymbolicValue =
                SymExpr::Gt(byte.clone(), SymbolicValue::concrete(255)).into();
            initial.constraints.push(out_of_range.is_zero());
        }
        if !self.config.function_selectors.is_empty() {
            let mut selected = SymbolicValue::concrete(0);
            for selector in &self.config.function_selectors {
                let mut matches = SymbolicValue::concrete(1);
                for (byte, expected) in initial.calldata.iter().take(4).zip(selector) {
                    let equal: SymbolicValue =
                        SymExpr::Eq(byte.clone(), SymbolicValue::concrete(*expected as u64)).into();
                    matches = SymExpr::And(matches, equal).into();
                }
                selected = SymExpr::Or(selected, matches).into();
            }
            initial.constraints.push(selected);
        }
        let mut explorer = StateExplorer::new(self.config.explorer_config.clone());
        let exploration = explorer.explore_bytecode(parsed.clone(), initial, &self.solver);
        let terminal_states = exploration.terminal_states.clone();
        let states: Vec<_> = terminal_states.iter().map(|s| s.state.clone()).collect();
        let mut vulnerabilities = self.scanner.scan_bytecode(
            &states,
            &parsed,
            &self.config.explorer_config,
            &self.solver,
        );
        let loops = loop_induction::assess_loops(
            &exploration,
            &self.solver,
            self.config.gas_config.block_gas_limit,
        );
        for assessment in loops.iter().filter(|loop_| loop_.gas_exhaustion) {
            vulnerabilities.vulnerabilities.push(Vulnerability {
                name: "GasExhaustionDoS".into(),
                severity: Severity::Medium,
                description: assessment.proof.clone(),
                location: format!("pc {}", assessment.header),
                swc_id: Some(128),
                remediation: Some("Bound iteration count or paginate work".into()),
                pc: assessment.header,
                evidence: "feasible gas-exhaustion condition for a recognized loop schema".into(),
                model: assessment.model.clone(),
                trace: Vec::new(),
                call_results: Vec::new(),
                observation: assessment.observation.clone(),
                max_steps: (self.config.gas_config.block_gas_limit
                    / assessment.gas_per_iteration.max(1))
                .saturating_mul(
                    assessment
                        .observation
                        .as_ref()
                        .map_or(0, |s| s.trace.len() as u64),
                )
                .saturating_add(1024) as usize,
            });
        }
        let mut taint_analyzer = TaintAnalyzer::new();
        let taint_flows = taint_analyzer.analyze(&states);
        let mut gas_results = self.gas_analyzer.analyze(&states);
        for gas in &mut gas_results {
            gas.has_unbounded_loop = loops.iter().any(|l| l.gas_exhaustion);
        }
        let mut spec_gen = SpecGenerator::new(self.config.spec_gen_config.clone());
        let spec_candidates = spec_gen.generate(&states);
        let generator = CounterExampleGenerator::new(self.solver.clone());
        let witnesses = vulnerabilities
            .vulnerabilities
            .iter()
            .filter(|v| !v.model.is_empty())
            .map(|v| {
                let mut witness = generator.generate_from_model(&v.model, None);
                witness.description = format!("{} at {}: {}", v.name, v.location, v.evidence);
                witness.calldata.resize(self.config.calldata_size, 0);
                witness.gas_limit = self.config.gas_config.block_gas_limit;
                witness
            })
            .collect();
        let mut limitations: BTreeSet<_> = states
            .iter()
            .flat_map(|s| s.limitations.iter().cloned())
            .collect();
        limitations.extend(
            exploration
                .cutoffs
                .iter()
                .flat_map(|s| s.state.limitations.iter().cloned()),
        );
        limitations.extend(exploration.errors.iter().cloned());
        limitations.extend(vulnerabilities.limitations.iter().cloned());
        if exploration.terminated_early {
            limitations.insert("exploration incomplete due to resource or loop bounds".into());
        }
        limitations.insert(
            "detector coverage is partial; no complete smart-contract safety proof is issued"
                .into(),
        );
        AnalysisReport {
            ir,
            exploration,
            vulnerabilities,
            taint_flows,
            gas_results,
            spec_candidates,
            terminal_states,
            loop_assessments: loops,
            witnesses,
            limitations: limitations.into_iter().collect(),
        }
    }
}
impl Default for AnalysisEngine {
    fn default() -> Self {
        Self::new()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_analysis() {
        let report = AnalysisEngine::new().analyze_bytecode(&[]);
        assert_eq!(report.exploration.paths_explored, 1);
        assert!(report.vulnerabilities.vulnerabilities.is_empty());
    }
}
