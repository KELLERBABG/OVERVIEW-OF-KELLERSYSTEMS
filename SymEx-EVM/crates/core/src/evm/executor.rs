use crate::evm::{gas, memory, parser::ParsedBytecode};
use crate::types::{
    ExecutionError, ExecutionState, ExecutionStatus, SymExpr, SymbolicKey, SymbolicValue,
    TraceEvent, U256,
};
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct StepResult {
    pub state: ExecutionState,
    pub branch_constraints: Option<BranchConstraints>,
}
#[derive(Debug, Clone)]
pub struct BranchConstraints {
    pub taken: SymbolicValue,
    pub not_taken: SymbolicValue,
    pub pc: usize,
    pub target: SymbolicValue,
    pub fallthrough: usize,
}
pub struct SymbolicExecutor {
    bytecode: ParsedBytecode,
    sym_counter: u64,
    environment: BTreeMap<u8, U256>,
    call_results: BTreeMap<u64, U256>,
    next_call_result: Option<U256>,
    summaries: crate::summaries::SummaryRegistry,
}
impl SymbolicExecutor {
    pub fn new(bytecode: ParsedBytecode) -> Self {
        Self {
            bytecode,
            sym_counter: 100_000,
            environment: BTreeMap::new(),
            call_results: BTreeMap::new(),
            next_call_result: None,
            summaries: crate::summaries::SummaryRegistry::new(),
        }
    }
    pub fn fresh_sym(&mut self) -> SymbolicValue {
        let id = self.sym_counter;
        self.sym_counter += 1;
        SymbolicValue::fresh(crate::types::SymVarId(id))
    }
    fn fresh_in_frame(&mut self, state: &ExecutionState) -> SymbolicValue {
        let id = self.sym_counter + state.symbol_namespace;
        self.sym_counter += 1;
        SymbolicValue::fresh(crate::types::SymVarId(id))
    }
    pub fn set_environment(&mut self, opcode: u8, value: U256) {
        self.environment.insert(opcode, value);
    }
    pub fn set_call_results(&mut self, results: BTreeMap<u64, U256>) {
        self.call_results = results;
    }
    pub fn set_call_result(&mut self, value: U256) {
        self.next_call_result = Some(value);
    }
    pub fn set_summaries(&mut self, summaries: crate::summaries::SummaryRegistry) {
        self.summaries = summaries;
    }
    pub fn trace_event(&self, state: &ExecutionState) -> Option<TraceEvent> {
        let instruction = self.bytecode.instruction_at(state.pc)?;
        Some(TraceEvent {
            pc: state.pc,
            opcode: instruction.instruction.opcode,
            inputs: state
                .stack
                .iter()
                .rev()
                .take(instruction.instruction.pops as usize)
                .cloned()
                .collect(),
            output: None,
            gas_cost: 0,
            forwarded_gas: None,
            storage_at_call: Vec::new(),
            transient_at_call: Vec::new(),
        })
    }
    pub fn parsed_bytecode(&self) -> &ParsedBytecode {
        &self.bytecode
    }
    fn pop(state: &mut ExecutionState) -> Result<SymbolicValue, ExecutionError> {
        state.stack.pop().ok_or(ExecutionError::StackUnderflow)
    }
    fn offset(value: SymbolicValue) -> Result<usize, ExecutionError> {
        value
            .as_concrete()
            .and_then(|v| v.as_usize())
            .ok_or_else(|| {
                ExecutionError::Unsupported("symbolic or oversized memory offset".into())
            })
    }
    fn load_slot(
        state: &mut ExecutionState,
        key: &SymbolicValue,
        transient: bool,
    ) -> SymbolicValue {
        let slots = if transient {
            &mut state.transient_storage
        } else {
            &mut state.storage
        };
        if let Some((_, value)) = slots.iter().rev().find(|(slot, _)| slot == key) {
            return value.clone();
        }
        let value = if transient || !state.symbolic_calldata {
            SymbolicValue::concrete(0)
        } else {
            SymExpr::Sload(key.clone()).into()
        };
        if slots.iter().any(|(slot, _)| {
            (slot.as_concrete().is_none() || key.as_concrete().is_none())
                && crate::hash::structural_relation(slot, key)
                    == crate::hash::SlotRelation::MayAlias
        }) {
            state
                .limitations
                .insert("symbolic storage aliasing requires array reasoning".into());
        }
        slots.push((key.clone(), value.clone()));
        if !transient {
            state.original_storage.push((key.clone(), value.clone()));
        }
        value
    }
    fn store_slot(
        state: &mut ExecutionState,
        key: SymbolicValue,
        value: SymbolicValue,
        transient: bool,
    ) {
        let slots = if transient {
            &mut state.transient_storage
        } else {
            &mut state.storage
        };
        if slots.iter().any(|(slot, _)| {
            slot != &key
                && (slot.as_concrete().is_none() || key.as_concrete().is_none())
                && crate::hash::structural_relation(slot, &key)
                    == crate::hash::SlotRelation::MayAlias
        }) {
            state
                .limitations
                .insert("symbolic storage aliasing requires array reasoning".into());
        }
        if let Some((_, old)) = slots.iter_mut().find(|(slot, _)| slot == &key) {
            *old = value;
        } else {
            slots.push((key, value));
        }
    }
    pub fn step(&mut self, state: &mut ExecutionState) -> Result<StepResult, ExecutionError> {
        state.begin_frame();
        let mut result = self.step_inner(state);
        if matches!(
            result,
            Err(ExecutionError::StackUnderflow
                | ExecutionError::StackOverflow
                | ExecutionError::InvalidJumpDestination(_))
        ) {
            state.status = ExecutionStatus::InvalidInstruction;
        }
        if matches!(
            state.status,
            ExecutionStatus::OutOfGas | ExecutionStatus::InvalidInstruction
        ) {
            state.gas = 0;
        }
        if matches!(
            state.status,
            ExecutionStatus::Reverted
                | ExecutionStatus::OutOfGas
                | ExecutionStatus::InvalidInstruction
        ) {
            state.rollback_frame();
            if let Ok(step) = &mut result {
                step.state = state.clone();
                step.branch_constraints = None;
            }
        }
        result
    }
    fn step_inner(&mut self, state: &mut ExecutionState) -> Result<StepResult, ExecutionError> {
        if state.status != ExecutionStatus::Running {
            return Err(ExecutionError::Internal(
                "cannot step a terminated frame".into(),
            ));
        }
        if state.pc >= self.bytecode.bytecode.len() {
            state.status = ExecutionStatus::Halted;
            return Ok(StepResult {
                state: state.clone(),
                branch_constraints: None,
            });
        }
        let parsed = self
            .bytecode
            .instruction_at(state.pc)
            .ok_or_else(|| ExecutionError::Internal("unaligned program counter".into()))?
            .clone();
        let instruction = parsed.instruction;
        let op = instruction.opcode;
        let required = match op {
            0x80..=0x8f => (op - 0x7f) as usize,
            0x90..=0x9f => (op - 0x8f) as usize + 1,
            _ => instruction.pops as usize,
        };
        if state.stack.len() < required {
            return Err(ExecutionError::StackUnderflow);
        }
        if state.stack.len() - instruction.pops as usize + instruction.pushes as usize > 1024 {
            return Err(ExecutionError::StackOverflow);
        }
        let inputs: Vec<_> = state
            .stack
            .iter()
            .rev()
            .take(instruction.pops as usize)
            .cloned()
            .collect();
        let pc = state.pc;
        state.pc += 1 + parsed.push_data.as_ref().map_or(0, Vec::len);
        let mut cost = instruction.gas_cost;
        let mut branch_constraints = None;
        let mut forwarded_gas = None;
        let mut storage_at_call = Vec::new();
        let mut transient_at_call = Vec::new();
        match op {
            0x00 => state.status = ExecutionStatus::Halted,
            0x01..=0x04 | 0x06 | 0x10 | 0x11 | 0x14 | 0x16..=0x18 | 0x1b | 0x1c => {
                let a = Self::pop(state)?;
                let b = Self::pop(state)?;
                let expr = match op {
                    0x01 => SymExpr::Add(a, b),
                    0x02 => SymExpr::Mul(a, b),
                    0x03 => SymExpr::Sub(a, b),
                    0x04 => SymExpr::Div(a, b),
                    0x06 => SymExpr::Mod(a, b),
                    0x10 => SymExpr::Lt(a, b),
                    0x11 => SymExpr::Gt(a, b),
                    0x14 => SymExpr::Eq(a, b),
                    0x16 => SymExpr::And(a, b),
                    0x17 => SymExpr::Or(a, b),
                    0x18 => SymExpr::Xor(a, b),
                    0x1b => SymExpr::Shl(b, a),
                    0x1c => SymExpr::Shr(b, a),
                    _ => unreachable!(),
                };
                state.stack.push(expr.into());
            }
            0x15 => {
                let a = Self::pop(state)?;
                state.stack.push(a.is_zero());
            }
            0x19 => {
                let a = Self::pop(state)?;
                state.stack.push(SymExpr::Not(a).into());
            }
            0x1a => {
                let index = Self::pop(state)?;
                let value = Self::pop(state)?;
                let index = index
                    .as_concrete()
                    .and_then(|x| x.as_usize())
                    .ok_or_else(|| ExecutionError::Unsupported("symbolic BYTE index".into()))?;
                state.stack.push(if index < 32 {
                    SymExpr::Byte(index as u8, value).into()
                } else {
                    SymbolicValue::concrete(0)
                });
            }
            0x20 => {
                let offset = Self::offset(Self::pop(state)?)?;
                let size = Self::offset(Self::pop(state)?)?;
                cost = gas::keccak256_gas(size as u64) + memory::expand(state, offset, size)?;
                let bytes: Vec<_> = (offset..offset + size)
                    .map(|i| {
                        state
                            .memory
                            .get(&i)
                            .cloned()
                            .unwrap_or(SymbolicValue::concrete(0))
                    })
                    .collect();
                let concrete: Option<Vec<u8>> = bytes
                    .iter()
                    .map(|v| v.as_concrete().map(|v| v.limbs()[0] as u8))
                    .collect();
                let value = if let Some(bytes) = concrete {
                    SymbolicValue::Concrete(U256::from_be_bytes(&Keccak256::digest(bytes).into()))
                } else if size == 32 {
                    state
                        .limitations
                        .insert("Keccak modeled as an uninterpreted function".into());
                    SymExpr::Keccak256(memory::load_word(state, offset)).into()
                } else if size == 64 {
                    // Solidity mapping slot: keccak256(key ‖ base_slot). Model it
                    // as an injective uninterpreted function of the two words so
                    // symbolic keys resolve to structured, comparable slots.
                    state
                        .limitations
                        .insert("Keccak modeled as an uninterpreted function".into());
                    SymExpr::MappingSlot(
                        memory::load_word(state, offset),
                        memory::load_word(state, offset + 32),
                    )
                    .into()
                } else {
                    return Err(ExecutionError::Unsupported(
                        "symbolic Keccak preimage must be 32 or 64 bytes".into(),
                    ));
                };
                state.stack.push(value);
            }
            0x30 | 0x32 | 0x33 | 0x3a | 0x41..=0x48 => {
                let id = 10_000 + op as u64 + state.symbol_namespace;
                let value = self
                    .environment
                    .get(&op)
                    .map(|v| SymbolicValue::Concrete(*v))
                    .unwrap_or_else(|| SymbolicValue::fresh(crate::types::SymVarId(id)));
                if matches!(op, 0x30 | 0x32 | 0x33 | 0x41) {
                    let bound: SymbolicValue =
                        SymExpr::Shr(value.clone(), SymbolicValue::concrete(160)).into();
                    state.constraints.push(bound.is_zero());
                }
                state.stack.push(value);
            }
            0x34 => state.stack.push(state.callvalue.clone()),
            0x35 => {
                let offset = Self::pop(state)?;
                let value = match offset.as_concrete() {
                    Some(value) => value
                        .as_usize()
                        .map(|off| memory::calldata_word(state, off))
                        .unwrap_or(SymbolicValue::concrete(0)),
                    None => {
                        return Err(ExecutionError::Unsupported(
                            "symbolic calldata offset".into(),
                        ))
                    }
                };
                if state.symbolic_calldata {
                    state.limitations.insert(format!(
                        "calldata length bounded to {} bytes",
                        state.calldata.len()
                    ));
                }
                state.stack.push(value);
            }
            0x36 => {
                if state.symbolic_calldata {
                    state.limitations.insert(format!(
                        "calldata length fixed to {} bytes",
                        state.calldata.len()
                    ));
                }
                state
                    .stack
                    .push(SymbolicValue::concrete(state.calldata.len() as u64));
            }
            0x37 | 0x39 => {
                let dest = Self::offset(Self::pop(state)?)?;
                let source = Self::offset(Self::pop(state)?)?;
                let size = Self::offset(Self::pop(state)?)?;
                cost += memory::expand(state, dest, size)? + 3 * (size as u64).div_ceil(32);
                for i in 0..size {
                    let value = if op == 0x37 {
                        source
                            .checked_add(i)
                            .map(|s| memory::calldata_byte(state, s))
                            .unwrap_or(SymbolicValue::concrete(0))
                    } else {
                        SymbolicValue::concrete(
                            source
                                .checked_add(i)
                                .and_then(|s| self.bytecode.bytecode.get(s))
                                .copied()
                                .unwrap_or(0) as u64,
                        )
                    };
                    state.memory.insert(dest + i, value);
                }
            }
            0x38 => state
                .stack
                .push(SymbolicValue::concrete(self.bytecode.bytecode.len() as u64)),
            0x3d => state
                .stack
                .push(SymbolicValue::concrete(state.returndata.len() as u64)),
            0x50 => {
                Self::pop(state)?;
            }
            0x51 => {
                let offset = Self::offset(Self::pop(state)?)?;
                cost += memory::expand(state, offset, 32)?;
                state.stack.push(memory::load_word(state, offset));
            }
            0x52 | 0x53 => {
                let offset = Self::offset(Self::pop(state)?)?;
                let value = Self::pop(state)?;
                cost += memory::expand(state, offset, if op == 0x52 { 32 } else { 1 })?;
                if op == 0x52 {
                    memory::store_word(state, offset, value);
                } else {
                    state.memory.insert(offset, SymExpr::Byte(31, value).into());
                }
            }
            0x54 | 0x5c => {
                let key = Self::pop(state)?;
                if op == 0x54 {
                    cost = if state.warm_storage.insert(SymbolicKey::from(&key)) {
                        2100
                    } else {
                        100
                    };
                }
                let value = Self::load_slot(state, &key, op == 0x5c);
                state.stack.push(value);
            }
            0x55 | 0x5d => {
                let key = Self::pop(state)?;
                let value = Self::pop(state)?;
                if op == 0x55 {
                    if state.gas <= 2300 {
                        state.status = ExecutionStatus::OutOfGas;
                        return Ok(StepResult {
                            state: state.clone(),
                            branch_constraints: None,
                        });
                    }
                    let cold = state.warm_storage.insert(SymbolicKey::from(&key));
                    let current = Self::load_slot(state, &key, false);
                    let original = state
                        .original_storage
                        .iter()
                        .find(|(slot, _)| slot == &key)
                        .map(|(_, v)| v.clone())
                        .unwrap_or(current.clone());
                    cost = match (
                        original.as_concrete(),
                        current.as_concrete(),
                        value.as_concrete(),
                    ) {
                        (Some(original), Some(current), Some(new)) => {
                            gas::sstore_transition_gas(original, current, new, cold)
                        }
                        _ => {
                            state.limitations.insert("SSTORE symbolic transition charged at conservative upper bound; refunds excluded".into());
                            if cold {
                                22100
                            } else {
                                20000
                            }
                        }
                    };
                }
                Self::store_slot(state, key, value, op == 0x5d);
            }
            0x56 => {
                let target = Self::pop(state)?;
                state.pc = self.jump_target(&target)?;
            }
            0x57 => {
                let target = Self::pop(state)?;
                let condition = Self::pop(state)?;
                if let Some(value) = condition.as_concrete() {
                    if value != U256::ZERO {
                        state.pc = self.jump_target(&target)?;
                    }
                } else {
                    branch_constraints = Some(BranchConstraints {
                        taken: condition.clone(),
                        not_taken: condition.is_zero(),
                        pc,
                        target,
                        fallthrough: state.pc,
                    });
                }
            }
            0x58 => state.stack.push(SymbolicValue::concrete(pc as u64)),
            0x59 => state
                .stack
                .push(SymbolicValue::concrete(state.memory_size as u64)),
            0x5a => state
                .stack
                .push(SymbolicValue::concrete(state.gas.saturating_sub(cost))),
            0x5b => {}
            0x5f => state.stack.push(SymbolicValue::concrete(0)),
            0x60..=0x7f => {
                let data = parsed.push_data.as_ref().unwrap();
                let mut bytes = [0; 32];
                bytes[32 - data.len()..].copy_from_slice(data);
                state
                    .stack
                    .push(SymbolicValue::Concrete(U256::from_be_bytes(&bytes)));
            }
            0x80..=0x8f => {
                let index = state.stack.len() - (op - 0x7f) as usize;
                state.stack.push(state.stack[index].clone());
            }
            0x90..=0x9f => {
                let top = state.stack.len() - 1;
                state.stack.swap(top, top - (op - 0x8f) as usize);
            }
            0xa0..=0xa4 => {
                let offset = Self::offset(Self::pop(state)?)?;
                let size = Self::offset(Self::pop(state)?)?;
                cost = gas::log_gas(op - 0xa0, size as u64) + memory::expand(state, offset, size)?;
                for _ in 0..op - 0xa0 {
                    Self::pop(state)?;
                }
            }
            0xf1 | 0xf2 | 0xf4 | 0xfa => {
                let requested = Self::pop(state)?;
                let target = Self::pop(state)?;
                let value = if matches!(op, 0xf1 | 0xf2) {
                    Self::pop(state)?
                } else {
                    SymbolicValue::concrete(0)
                };
                let input_offset = Self::offset(Self::pop(state)?)?;
                let input_size = Self::offset(Self::pop(state)?)?;
                let output_offset = Self::offset(Self::pop(state)?)?;
                let output_size = Self::offset(Self::pop(state)?)?;
                let cold = state.warm_accounts.insert(SymbolicKey::from(&target));
                cost = gas::account_access_gas(cold)
                    + memory::expand(state, input_offset, input_size)?
                    + memory::expand(state, output_offset, output_size)?;
                if value.as_concrete() != Some(U256::ZERO) {
                    cost += 9000;
                    state.limitations.insert(
                        "CALL balance and new-account costs require external world state".into(),
                    );
                }
                let forwarded = requested
                    .as_concrete()
                    .and_then(|v| v.as_usize())
                    .map(|v| v as u64)
                    .unwrap_or(u64::MAX)
                    .min(state.gas.saturating_sub(cost) - state.gas.saturating_sub(cost) / 64);
                let forwarded =
                    forwarded.saturating_add(if value.as_concrete() == Some(U256::ZERO) {
                        0
                    } else {
                        2300
                    });
                forwarded_gas = Some(forwarded);
                state.limitations.insert(format!(
                    "external call at pc {pc} modeled opaquely; forwarded gas up to {forwarded}"
                ));
                storage_at_call = state.storage.clone();
                transient_at_call = state.transient_storage.clone();
                let result = self.fresh_in_frame(state);
                let result_id = match &result {
                    SymbolicValue::Symbolic(id) => Some(id.0),
                    _ => None,
                };
                if let Some(value) = self
                    .next_call_result
                    .take()
                    .or_else(|| result_id.and_then(|id| self.call_results.get(&id).copied()))
                {
                    state.stack.push(SymbolicValue::Concrete(value));
                } else {
                    state
                        .constraints
                        .push(SymExpr::Gt(result.clone(), SymbolicValue::concrete(1)).into());
                    let bound = state.constraints.pop().unwrap().is_zero();
                    state.constraints.push(bound);
                    state.stack.push(result);
                }
                state.returndata.clear();
                for i in 0..output_size {
                    let byte = self.fresh_in_frame(state);
                    state
                        .constraints
                        .push(SymExpr::Gt(byte.clone(), SymbolicValue::concrete(255)).into());
                    let bound = state.constraints.pop().unwrap().is_zero();
                    state.constraints.push(bound);
                    state.memory.insert(output_offset + i, byte);
                }
                if let Some(kind) = self.summaries.lookup(&target) {
                    let word_count = output_size.div_ceil(32);
                    if word_count > 0 {
                        let words: Vec<SymbolicValue> = (0..word_count)
                            .map(|w| memory::load_word(state, output_offset + w * 32))
                            .collect();
                        let timestamp = self
                            .environment
                            .get(&0x42)
                            .map(|v| SymbolicValue::Concrete(*v))
                            .unwrap_or_else(|| {
                                SymbolicValue::fresh(crate::types::SymVarId(
                                    10_000 + 0x42 + state.symbol_namespace,
                                ))
                            });
                        for constraint in kind.return_constraints(&words, &timestamp) {
                            state.constraints.push(constraint);
                        }
                        state.limitations.insert(format!(
                            "external call at pc {pc} summarized as {} interface model (axiomatic, not deployed bytecode)",
                            kind.name()
                        ));
                    }
                }
            }
            0xf3 | 0xfd => {
                let offset = Self::offset(Self::pop(state)?)?;
                let size = Self::offset(Self::pop(state)?)?;
                cost += memory::expand(state, offset, size)?;
                state.returndata = (offset..offset + size)
                    .map(|i| {
                        state
                            .memory
                            .get(&i)
                            .cloned()
                            .unwrap_or(SymbolicValue::concrete(0))
                    })
                    .collect();
                state.status = if op == 0xfd {
                    ExecutionStatus::Reverted
                } else {
                    ExecutionStatus::Halted
                };
            }
            0xfe => state.status = ExecutionStatus::InvalidInstruction,
            _ => {
                if instruction.name == "INVALID" {
                    state.status = ExecutionStatus::InvalidInstruction;
                } else {
                    return Err(ExecutionError::Unsupported(format!(
                        "opcode 0x{op:02x} ({})",
                        instruction.name
                    )));
                }
            }
        }
        if state.gas < cost {
            state.gas = 0;
            state.status = ExecutionStatus::OutOfGas;
        } else {
            state.gas -= cost;
        }
        state.trace.push(TraceEvent {
            pc,
            opcode: op,
            inputs,
            output: if instruction.pushes > 0 {
                state.stack.last().cloned()
            } else {
                None
            },
            gas_cost: cost,
            forwarded_gas,
            storage_at_call,
            transient_at_call,
        });
        Ok(StepResult {
            state: state.clone(),
            branch_constraints,
        })
    }
    pub fn jump_target(&self, target: &SymbolicValue) -> Result<usize, ExecutionError> {
        let offset = target
            .as_concrete()
            .and_then(|v| v.as_usize())
            .ok_or_else(|| ExecutionError::Unsupported("symbolic jump destination".into()))?;
        if !self.bytecode.is_valid_jumpdest(offset) {
            return Err(ExecutionError::InvalidJumpDestination(offset));
        }
        Ok(offset)
    }
}
