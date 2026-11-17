//! Counter-Example Generation
//!
//! Reconstructs concrete inputs from SMT models. A model establishes path
//! feasibility under the engine's assumptions, not exploitability by itself.

use crate::smt::{SmtModelValue, SmtSolver};
use crate::types::U256;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ConcreteModel {
    pub variables: BTreeMap<u64, U256>,
}
impl ConcreteModel {
    pub fn parse(entries: &[SmtModelValue]) -> Result<Self, String> {
        let mut variables = BTreeMap::new();
        for entry in entries {
            let id = entry
                .variable
                .strip_prefix("sym_")
                .and_then(|id| id.parse().ok())
                .ok_or_else(|| format!("Unsupported model symbol {}", entry.variable))?;
            let digits = entry
                .value
                .strip_prefix("#x")
                .ok_or_else(|| format!("Expected hexadecimal value for {}", entry.variable))?;
            if digits.is_empty()
                || digits.len() > 64
                || !digits.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(format!("Invalid 256-bit value for {}", entry.variable));
            }
            let bytes = hex::decode(format!("{digits:0>64}")).map_err(|e| e.to_string())?;
            let value = U256::from_be_bytes(&bytes.try_into().unwrap());
            if variables.insert(id, value).is_some() {
                return Err(format!("Duplicate model assignment {}", entry.variable));
            }
        }
        Ok(Self { variables })
    }
}

/// A synthesized path input, subject to the reported world-state assumptions.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CounterExample {
    /// The calldata (ABI-encoded function call with arguments).
    pub calldata: Vec<u8>,
    /// The value (in wei) to send with the transaction.
    pub callvalue: Vec<u8>,
    /// Human-readable description of the exploit.
    pub description: String,
    /// Gas limit for the exploit transaction.
    pub gas_limit: u64,
}

/// Generates counter-examples from SMT solver models.
#[derive(Debug, Clone)]
pub struct CounterExampleGenerator {
    /// Reference to the SMT solver.
    pub solver: SmtSolver,
}

impl CounterExampleGenerator {
    /// Create a new counter-example generator.
    pub fn new(solver: SmtSolver) -> Self {
        Self { solver }
    }

    /// Generate a counter-example from an SMT model.
    ///
    /// Takes the satisfying assignment from the solver and reconstructs
    /// concrete calldata that triggers the vulnerable path.
    pub fn generate_from_model(
        &self,
        model: &[SmtModelValue],
        function_selector: Option<[u8; 4]>,
    ) -> CounterExample {
        let mut calldata = Vec::new();
        let mut callvalue = vec![0; 32];
        if let Ok(model) = ConcreteModel::parse(model) {
            for (id, value) in model.variables {
                if id < 4096 {
                    let id = id as usize;
                    calldata.resize(calldata.len().max(id + 1), 0);
                    calldata[id] = value.to_be_bytes()[31];
                } else if id == 20_000 {
                    callvalue.copy_from_slice(&value.to_be_bytes());
                }
            }
        }
        if let Some(selector) = function_selector {
            calldata.resize(calldata.len().max(4), 0);
            calldata[..4].copy_from_slice(&selector);
        }

        CounterExample {
            calldata,
            callvalue,
            description:
                "Feasible path input; external-world and storage assumptions require validation"
                    .to_string(),
            gas_limit: 1_000_000,
        }
    }

    /// Format a counter-example as a human-readable report.
    pub fn format_report(&self, example: &CounterExample) -> String {
        format!(
            "Counter-Example Report\n\
             =====================\n\
             Description: {}\n\
             Calldata (hex): 0x{}\n\
             Callvalue (hex): 0x{}\n\
             Gas Limit: {}\n",
            example.description,
            hex::encode(&example.calldata),
            hex::encode(&example.callvalue),
            example.gas_limit,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smt::SmtConfig;

    #[test]
    fn test_generate_from_empty_model() {
        let solver = SmtSolver::new(SmtConfig::default());
        let gen = CounterExampleGenerator::new(solver);
        let example = gen.generate_from_model(&[], Some([0xaa, 0xbb, 0xcc, 0xdd]));
        assert_eq!(example.calldata[..4], [0xaa, 0xbb, 0xcc, 0xdd]);
    }

    #[test]
    fn test_format_report() {
        let solver = SmtSolver::new(SmtConfig::default());
        let gen = CounterExampleGenerator::new(solver);
        let example = CounterExample {
            calldata: vec![0xde, 0xad, 0xbe, 0xef],
            callvalue: vec![0; 32],
            description: "test exploit".to_string(),
            gas_limit: 100_000,
        };
        let report = gen.format_report(&example);
        assert!(report.contains("test exploit"));
        assert!(report.contains("deadbeef"));
    }
}
