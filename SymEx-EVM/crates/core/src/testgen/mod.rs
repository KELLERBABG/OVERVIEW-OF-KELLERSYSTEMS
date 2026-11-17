use crate::counter_examples::ConcreteModel;
use crate::evm::{executor::SymbolicExecutor, parser::ParsedBytecode};
use crate::types::{ExecutionState, ExecutionStatus, SymExpr, SymbolicValue, U256};
use crate::vulnerabilities::Vulnerability;
use serde::Serialize;
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;

pub mod foundry;

type StorageSlots = Vec<([u8; 32], [u8; 32])>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayStatus {
    Verified,
    PathMismatch,
    Unsupported,
    InvalidModel,
}
#[derive(Debug, Clone, Serialize)]
pub struct WitnessReplay {
    pub finding: String,
    pub pc: usize,
    pub status: ReplayStatus,
    pub calldata: Vec<u8>,
    pub callvalue: [u8; 32],
    pub caller: [u8; 20],
    pub storage: StorageSlots,
    pub gas_limit: u64,
    pub observed_gas: Option<u64>,
    pub observed_pcs: Vec<usize>,
    pub assumptions: Vec<String>,
    pub error: Option<String>,
}
impl WitnessReplay {
    pub fn verified(&self) -> bool {
        self.status == ReplayStatus::Verified
    }
}

fn word(model: &ConcreteModel, value: &SymbolicValue) -> Result<U256, String> {
    eval(model, value, false)
}
fn word_free(model: &ConcreteModel, value: &SymbolicValue) -> Result<U256, String> {
    eval(model, value, true)
}
fn eval(model: &ConcreteModel, value: &SymbolicValue, free: bool) -> Result<U256, String> {
    match value {
        SymbolicValue::Concrete(value) => Ok(*value),
        SymbolicValue::Symbolic(id) => match model.variables.get(&id.0).copied() {
            Some(value) => Ok(value),
            None if free => Ok(U256::ZERO),
            None => Err(format!("Missing valuation for {id}")),
        },
        SymbolicValue::Expression(expr) => {
            let binary = |a: &SymbolicValue, b: &SymbolicValue| -> Result<(U256, U256), String> {
                Ok((eval(model, a, free)?, eval(model, b, free)?))
            };
            let boolean = |value: bool| U256::from(u64::from(value));
            Ok(match expr.as_ref() {
                SymExpr::Add(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.wrapping_add(b)
                }
                SymExpr::Sub(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.wrapping_sub(b)
                }
                SymExpr::Mul(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.wrapping_mul(b)
                }
                SymExpr::Div(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.div_mod(b).0
                }
                SymExpr::Mod(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.div_mod(b).1
                }
                SymExpr::And(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.bitwise(b, |a, b| a & b)
                }
                SymExpr::Or(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.bitwise(b, |a, b| a | b)
                }
                SymExpr::Xor(a, b) => {
                    let (a, b) = binary(a, b)?;
                    a.bitwise(b, |a, b| a ^ b)
                }
                SymExpr::Not(a) => eval(model, a, free)?.bitwise(U256::ZERO, |a, _| !a),
                SymExpr::Shl(a, b) => {
                    let (a, b) = binary(a, b)?;
                    if b >= U256::from(256) {
                        U256::ZERO
                    } else {
                        a.shl_word(b.as_usize().unwrap())
                    }
                }
                SymExpr::Shr(a, b) => {
                    let (a, b) = binary(a, b)?;
                    if b >= U256::from(256) {
                        U256::ZERO
                    } else {
                        a.shr_word(b.as_usize().unwrap())
                    }
                }
                SymExpr::Byte(n, a) => {
                    let a = eval(model, a, free)?;
                    if *n < 32 {
                        U256::from(a.to_be_bytes()[*n as usize] as u64)
                    } else {
                        U256::ZERO
                    }
                }
                SymExpr::Eq(a, b) => {
                    let (a, b) = binary(a, b)?;
                    boolean(a == b)
                }
                SymExpr::Lt(a, b) => {
                    let (a, b) = binary(a, b)?;
                    boolean(a < b)
                }
                SymExpr::Gt(a, b) => {
                    let (a, b) = binary(a, b)?;
                    boolean(a > b)
                }
                SymExpr::MappingSlot(k, b) => {
                    let (key, base) = binary(k, b)?;
                    let mut preimage = Vec::with_capacity(64);
                    preimage.extend_from_slice(&key.to_be_bytes());
                    preimage.extend_from_slice(&base.to_be_bytes());
                    let hash: [u8; 32] = Keccak256::digest(preimage).into();
                    U256::from_be_bytes(&hash)
                }
                SymExpr::Ite(c, a, b) => {
                    if eval(model, c, free)? != U256::ZERO {
                        eval(model, a, free)?
                    } else {
                        eval(model, b, free)?
                    }
                }
                _ => {
                    return Err(
                        "Concrete evaluation requires an executable hash/storage interpretation"
                            .into(),
                    )
                }
            })
        }
    }
}
fn storage_pairs(
    model: &ConcreteModel,
    pairs: &[(SymbolicValue, SymbolicValue)],
) -> Result<StorageSlots, String> {
    let mut storage = BTreeMap::new();
    for (key, value) in pairs {
        let key = word_free(model, key)?.to_be_bytes();
        if storage
            .insert(key, word_free(model, value)?.to_be_bytes())
            .is_some()
        {
            return Err(format!(
                "Ambiguous initial storage slot 0x{}",
                hex::encode(key)
            ));
        }
    }
    Ok(storage.into_iter().collect())
}
fn concrete_state(model: &ConcreteModel, state: &ExecutionState) -> Result<ExecutionState, String> {
    let mut state = state.clone();
    for value in state
        .stack
        .iter_mut()
        .chain(state.memory.values_mut())
        .chain(state.calldata.iter_mut())
        .chain(std::iter::once(&mut state.callvalue))
    {
        *value = SymbolicValue::Concrete(word_free(model, value)?);
    }
    state.storage = ExecutionState::symbolic_storage(&storage_pairs(model, &state.storage)?);
    state.transient_storage =
        ExecutionState::symbolic_storage(&storage_pairs(model, &state.transient_storage)?);
    state.original_storage =
        ExecutionState::symbolic_storage(&storage_pairs(model, &state.original_storage)?);
    state.constraints.clear();
    state.frame_snapshot = None;
    Ok(state)
}
fn caller(model: &ConcreteModel, namespace: u64) -> Result<[u8; 20], String> {
    let value = model
        .variables
        .get(&(10_000 + 0x33 + namespace))
        .copied()
        .unwrap_or(U256::ZERO);
    if value.shr_word(160) != U256::ZERO {
        return Err("Caller is not a 160-bit address".into());
    }
    Ok(value.to_be_bytes()[12..].try_into().unwrap())
}
fn environment(model: &ConcreteModel, opcode: u8, namespace: u64) -> Result<U256, String> {
    model
        .variables
        .get(&(10_000 + opcode as u64 + namespace))
        .copied()
        .ok_or_else(|| format!("Missing environment valuation for opcode {opcode:02x}"))
}

/// Concretize the return-data bytes a call wrote, using the model valuations, so
/// later MLOADs of summarized (or otherwise constrained) return data replay
/// concretely instead of staying symbolic. Bytes without a model valuation are
/// left untouched.
fn concretize_returndata(
    model: &ConcreteModel,
    state: &mut ExecutionState,
    opcode: u8,
    inputs: &[SymbolicValue],
) {
    if !matches!(opcode, 0xf1 | 0xf2 | 0xf4 | 0xfa) {
        return;
    }
    let (offset_index, size_index) = if matches!(opcode, 0xf1 | 0xf2) {
        (5, 6)
    } else {
        (4, 5)
    };
    let offset = inputs
        .get(offset_index)
        .and_then(SymbolicValue::as_concrete)
        .and_then(|v| v.as_usize());
    let size = inputs
        .get(size_index)
        .and_then(SymbolicValue::as_concrete)
        .and_then(|v| v.as_usize());
    let (Some(offset), Some(size)) = (offset, size) else {
        return;
    };
    for index in offset..offset.saturating_add(size) {
        let Some(byte) = state.memory.get(&index).cloned() else {
            continue;
        };
        if matches!(byte, SymbolicValue::Concrete(_)) {
            continue;
        }
        if let Ok(value) = word(model, &byte) {
            state.memory.insert(index, SymbolicValue::Concrete(value));
        }
    }
}

pub fn replay_witness(
    bytecode: &[u8],
    finding: &Vulnerability,
    calldata_size: usize,
    gas_limit: u64,
) -> WitnessReplay {
    replay_witness_with_summaries(
        bytecode,
        finding,
        calldata_size,
        gas_limit,
        &crate::summaries::SummaryRegistry::new(),
    )
}

/// Replay a witness with the same interface summaries used during analysis, so
/// summary-constrained return values are reproduced rather than left opaque.
pub fn replay_witness_with_summaries(
    bytecode: &[u8],
    finding: &Vulnerability,
    calldata_size: usize,
    gas_limit: u64,
    summaries: &crate::summaries::SummaryRegistry,
) -> WitnessReplay {
    let mut replay=WitnessReplay {
        finding:finding.name.clone(),pc:finding.pc,status:ReplayStatus::InvalidModel,
        calldata:Vec::new(),callvalue:[0;32],caller:[0;20],storage:Vec::new(),gas_limit,
        observed_gas:None,observed_pcs:Vec::new(),
        assumptions:vec!["External calls use model-selected success values and zero-length return data; this does not prove an exploit against an arbitrary deployed contract".into()],
        error:None,
    };
    let result = (|| -> Result<ExecutionState, String> {
        let model = ConcreteModel::parse(&finding.model)?;
        replay.calldata = (0..calldata_size)
            .map(|i| {
                model
                    .variables
                    .get(&(i as u64))
                    .map(|v| v.to_be_bytes()[31])
                    .unwrap_or(0)
            })
            .collect();
        replay.callvalue = model
            .variables
            .get(&20_000)
            .copied()
            .unwrap_or(U256::ZERO)
            .to_be_bytes();
        let mut state = if finding.name == "GasExhaustionDoS" {
            let observation = finding
                .observation
                .as_ref()
                .ok_or("Loop proof lacks its observed state")?;
            if observation.pc != finding.pc {
                return Err("Loop proof header does not match the observation".into());
            }
            let mut state = concrete_state(&model, observation)?;
            state.gas = gas_limit;
            state.initial_gas = gas_limit;
            state
        } else {
            if finding.trace.is_empty() {
                return Err("Finding has no executable path trace".into());
            }
            ExecutionState {
                calldata: replay
                    .calldata
                    .iter()
                    .map(|b| SymbolicValue::concrete(*b as u64))
                    .collect(),
                callvalue: SymbolicValue::Concrete(U256::from_be_bytes(&replay.callvalue)),
                gas: gas_limit,
                initial_gas: gas_limit,
                ..Default::default()
            }
        };
        replay.caller = caller(&model, state.symbol_namespace)?;
        replay.storage = storage_pairs(&model, &state.original_storage)?;
        if replay.storage.iter().any(|(_, value)| *value != [0; 32]) {
            return Err(
                "Nonzero initial storage requires native state setup; use the Rust replay API"
                    .into(),
            );
        }
        let mut executor =
            SymbolicExecutor::new(ParsedBytecode::parse(bytecode).map_err(|e| e.to_string())?);
        executor.set_call_results(
            finding
                .call_results
                .iter()
                .map(|(id, value)| (*id, U256::from(*value)))
                .collect(),
        );
        executor.set_summaries(summaries.clone());
        let mut index = 0;
        while state.status == ExecutionStatus::Running {
            if finding.name != "GasExhaustionDoS" && finding.trace.get(index) != Some(&state.pc) {
                return Err(format!("Concrete path diverged at pc {}", state.pc));
            }
            if index >= finding.max_steps {
                return Err("Replay step limit exceeded".into());
            }
            let event = executor
                .trace_event(&state)
                .ok_or("Replay reached unaligned code")?;
            let expected_inputs = event
                .inputs
                .iter()
                .map(|v| word(&model, v))
                .collect::<Result<Vec<_>, _>>()?;
            if matches!(event.opcode, 0x30 | 0x32 | 0x33 | 0x3a | 0x41..=0x48) {
                executor.set_environment(
                    event.opcode,
                    environment(&model, event.opcode, state.symbol_namespace)?,
                );
            }
            let step = executor.step(&mut state).map_err(|e| e.to_string())?;
            let event = state.trace.last().ok_or("Missing replay trace")?;
            let call_opcode = event.opcode;
            let call_inputs = event.inputs.clone();
            if event
                .inputs
                .iter()
                .zip(expected_inputs)
                .any(|(actual, expected)| actual.as_concrete() != Some(expected))
            {
                return Err(format!("Concrete operands differ at pc {}", event.pc));
            }
            if let Some(output) = &event.output {
                let expected = word(&model, output)?;
                if output.as_concrete() != Some(expected) {
                    return Err(format!("Concrete output differs at pc {}", event.pc));
                }
            }
            concretize_returndata(&model, &mut state, call_opcode, &call_inputs);
            if let Some(branch) = step.branch_constraints {
                let taken = word(&model, &branch.taken)? != U256::ZERO;
                state.pc = if taken {
                    executor
                        .jump_target(&branch.target)
                        .map_err(|e| e.to_string())?
                } else {
                    branch.fallthrough
                };
            }
            index += 1;
        }
        if finding.name == "GasExhaustionDoS" {
            if state.status != ExecutionStatus::OutOfGas
                || state.trace.iter().filter(|e| e.pc == finding.pc).count() < 2
            {
                return Err("Concrete execution did not exhaust gas in the proved loop".into());
            }
        } else if state.status != ExecutionStatus::Halted || index != finding.trace.len() {
            return Err("Concrete execution did not reproduce the successful path".into());
        }
        Ok(state)
    })();
    match result {
        Ok(state) => {
            replay.status = ReplayStatus::Verified;
            replay.observed_gas = Some(state.initial_gas.saturating_sub(state.gas));
            replay.observed_pcs = state.trace.iter().map(|e| e.pc).collect();
        }
        Err(error) => {
            if error.starts_with("Expected hexadecimal")
                || error.starts_with("Invalid 256-bit")
                || error.starts_with("Unsupported model")
                || error.starts_with("Duplicate model")
            {
                replay.status = ReplayStatus::InvalidModel;
            } else if error.starts_with("Concrete ") {
                replay.status = ReplayStatus::PathMismatch;
            } else {
                replay.status = ReplayStatus::Unsupported;
            }
            replay.error = Some(error);
        }
    }
    replay
}
