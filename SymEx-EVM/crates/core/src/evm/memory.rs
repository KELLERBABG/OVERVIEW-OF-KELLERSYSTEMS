use crate::types::{ExecutionError, ExecutionState, SymExpr, SymbolicValue};

pub const MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;

pub fn expand(
    state: &mut ExecutionState,
    offset: usize,
    size: usize,
) -> Result<u64, ExecutionError> {
    if size == 0 {
        return Ok(0);
    }
    let end = offset
        .checked_add(size)
        .ok_or(ExecutionError::MemoryOutOfBounds(offset))?;
    if end > MAX_MEMORY_BYTES {
        return Err(ExecutionError::Unsupported(
            "memory analysis limit exceeded".into(),
        ));
    }
    let target = end.div_ceil(32) * 32;
    let cost = crate::evm::gas::memory_expansion_cost(state.memory_size, target);
    state.memory_size = state.memory_size.max(target);
    Ok(cost)
}
pub fn load_word(state: &ExecutionState, offset: usize) -> SymbolicValue {
    let mut result = SymbolicValue::concrete(0);
    for index in 0..32 {
        let byte = state
            .memory
            .get(&(offset + index))
            .cloned()
            .unwrap_or(SymbolicValue::concrete(0));
        let shifted: SymbolicValue =
            SymExpr::Shl(byte, SymbolicValue::concrete(((31 - index) * 8) as u64)).into();
        result = SymExpr::Or(result, shifted).into();
    }
    result
}
pub fn store_word(state: &mut ExecutionState, offset: usize, value: SymbolicValue) {
    for index in 0..32 {
        state.memory.insert(
            offset + index,
            SymExpr::Byte(index as u8, value.clone()).into(),
        );
    }
}
pub fn calldata_byte(state: &ExecutionState, offset: usize) -> SymbolicValue {
    state
        .calldata
        .get(offset)
        .cloned()
        .unwrap_or(SymbolicValue::concrete(0))
}
pub fn calldata_word(state: &ExecutionState, offset: usize) -> SymbolicValue {
    let mut value = SymbolicValue::concrete(0);
    for index in 0..32 {
        let byte = offset
            .checked_add(index)
            .map(|off| calldata_byte(state, off))
            .unwrap_or(SymbolicValue::concrete(0));
        let shifted: SymbolicValue =
            SymExpr::Shl(byte, SymbolicValue::concrete(((31 - index) * 8) as u64)).into();
        value = SymExpr::Or(value, shifted).into();
    }
    value
}
