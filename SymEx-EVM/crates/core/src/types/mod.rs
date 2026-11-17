use serde::{Deserialize, Serialize};
use sha3::{Digest, Keccak256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Address([u8; 20]);

impl Address {
    pub const fn new(bytes: [u8; 20]) -> Self {
        Self(bytes)
    }
    pub const fn zero() -> Self {
        Self([0; 20])
    }
    pub fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }
}
impl From<[u8; 20]> for Address {
    fn from(bytes: [u8; 20]) -> Self {
        Self(bytes)
    }
}
impl fmt::LowerHex for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct U256([u64; 4]);
impl Ord for U256 {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.iter().rev().cmp(other.0.iter().rev())
    }
}
impl PartialOrd for U256 {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl From<u64> for U256 {
    fn from(value: u64) -> Self {
        Self([value, 0, 0, 0])
    }
}
impl fmt::LowerHex for U256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.to_be_bytes() {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
impl U256 {
    pub const ZERO: Self = Self([0; 4]);
    pub const ONE: Self = Self([1, 0, 0, 0]);
    pub const MAX: Self = Self([u64::MAX; 4]);
    pub fn from_limbs(limbs: [u64; 4]) -> Self {
        Self(limbs)
    }
    pub fn limbs(&self) -> &[u64; 4] {
        &self.0
    }
    pub fn to_be_bytes(&self) -> [u8; 32] {
        let mut result = [0; 32];
        for i in 0..4 {
            result[24 - i * 8..32 - i * 8].copy_from_slice(&self.0[i].to_be_bytes());
        }
        result
    }
    pub fn from_be_bytes(bytes: &[u8; 32]) -> Self {
        let mut limbs = [0; 4];
        for (i, limb) in limbs.iter_mut().enumerate() {
            *limb = u64::from_be_bytes(bytes[24 - i * 8..32 - i * 8].try_into().unwrap());
        }
        Self(limbs)
    }
    pub fn as_usize(&self) -> Option<usize> {
        if self.0[1..].iter().any(|x| *x != 0) {
            return None;
        }
        self.0[0].try_into().ok()
    }
    pub fn wrapping_add(self, rhs: Self) -> Self {
        let mut result = [0; 4];
        let mut carry = 0u128;
        for (i, limb) in result.iter_mut().enumerate() {
            let sum = self.0[i] as u128 + rhs.0[i] as u128 + carry;
            *limb = sum as u64;
            carry = sum >> 64;
        }
        Self(result)
    }
    pub fn wrapping_sub(self, rhs: Self) -> Self {
        let mut result = [0; 4];
        let mut borrow = false;
        for (i, limb) in result.iter_mut().enumerate() {
            let (value, b1) = self.0[i].overflowing_sub(rhs.0[i]);
            let (value, b2) = value.overflowing_sub(u64::from(borrow));
            *limb = value;
            borrow = b1 || b2;
        }
        Self(result)
    }
    pub fn wrapping_mul(self, rhs: Self) -> Self {
        let mut result = [0; 4];
        for i in 0..4 {
            let mut carry = 0u128;
            for j in 0..4 - i {
                let sum = self.0[i] as u128 * rhs.0[j] as u128 + result[i + j] as u128 + carry;
                result[i + j] = sum as u64;
                carry = sum >> 64;
            }
        }
        Self(result)
    }
    pub fn shl_word(self, shift: usize) -> Self {
        if shift >= 256 {
            return Self::ZERO;
        }
        let mut result = [0; 4];
        for (i, limb) in result.iter_mut().enumerate().skip(shift / 64) {
            *limb = self.0[i - shift / 64] << (shift % 64);
            if !shift.is_multiple_of(64) && i > shift / 64 {
                *limb |= self.0[i - shift / 64 - 1] >> (64 - shift % 64);
            }
        }
        Self(result)
    }
    pub fn shr_word(self, shift: usize) -> Self {
        if shift >= 256 {
            return Self::ZERO;
        }
        let mut result = [0; 4];
        for (i, limb) in result.iter_mut().enumerate().take(4 - shift / 64) {
            *limb = self.0[i + shift / 64] >> (shift % 64);
            if !shift.is_multiple_of(64) && i + shift / 64 + 1 < 4 {
                *limb |= self.0[i + shift / 64 + 1] << (64 - shift % 64);
            }
        }
        Self(result)
    }
    pub fn div_mod(self, rhs: Self) -> (Self, Self) {
        if rhs == Self::ZERO {
            return (Self::ZERO, Self::ZERO);
        }
        let mut quotient = Self::ZERO;
        let mut remainder = Self::ZERO;
        for bit in (0..256).rev() {
            let carry = remainder.0[3] >> 63 != 0;
            remainder = remainder.shl_word(1);
            remainder.0[0] |= (self.0[bit / 64] >> (bit % 64)) & 1;
            if carry || remainder >= rhs {
                remainder = remainder.wrapping_sub(rhs);
                quotient.0[bit / 64] |= 1 << (bit % 64);
            }
        }
        (quotient, remainder)
    }
    pub fn bitwise(self, rhs: Self, op: impl Fn(u64, u64) -> u64) -> Self {
        let mut result = [0; 4];
        for (i, limb) in result.iter_mut().enumerate() {
            *limb = op(self.0[i], rhs.0[i]);
        }
        Self(result)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SymVarId(pub u64);
impl fmt::Display for SymVarId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sym_{}", self.0)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SymbolicValue {
    Concrete(U256),
    Symbolic(SymVarId),
    Expression(Box<SymExpr>),
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SymExpr {
    Add(SymbolicValue, SymbolicValue),
    Sub(SymbolicValue, SymbolicValue),
    Mul(SymbolicValue, SymbolicValue),
    Div(SymbolicValue, SymbolicValue),
    Mod(SymbolicValue, SymbolicValue),
    And(SymbolicValue, SymbolicValue),
    Or(SymbolicValue, SymbolicValue),
    Xor(SymbolicValue, SymbolicValue),
    Not(SymbolicValue),
    Shl(SymbolicValue, SymbolicValue),
    Shr(SymbolicValue, SymbolicValue),
    Byte(u8, SymbolicValue),
    Keccak256(SymbolicValue),
    /// Solidity mapping slot `keccak256(key ‖ base_slot)`, modeled as an
    /// injective uninterpreted function of the key and base slot words.
    MappingSlot(SymbolicValue, SymbolicValue),
    Eq(SymbolicValue, SymbolicValue),
    Lt(SymbolicValue, SymbolicValue),
    Gt(SymbolicValue, SymbolicValue),
    Sload(SymbolicValue),
    CalldataLoad(SymbolicValue),
    Ite(SymbolicValue, SymbolicValue, SymbolicValue),
}
impl SymbolicValue {
    pub fn concrete(value: u64) -> Self {
        Self::Concrete(U256::from(value))
    }
    pub fn fresh(id: SymVarId) -> Self {
        Self::Symbolic(id)
    }
    pub fn as_concrete(&self) -> Option<U256> {
        match self {
            Self::Concrete(value) => Some(*value),
            _ => None,
        }
    }
    pub fn is_zero(&self) -> Self {
        SymExpr::Eq(self.clone(), Self::concrete(0)).into()
    }
    pub fn operands(&self) -> Vec<&Self> {
        match self {
            Self::Expression(expr) => match expr.as_ref() {
                SymExpr::Not(a)
                | SymExpr::Byte(_, a)
                | SymExpr::Keccak256(a)
                | SymExpr::Sload(a)
                | SymExpr::CalldataLoad(a) => vec![a],
                SymExpr::Ite(a, b, c) => vec![a, b, c],
                SymExpr::Add(a, b)
                | SymExpr::Sub(a, b)
                | SymExpr::Mul(a, b)
                | SymExpr::Div(a, b)
                | SymExpr::Mod(a, b)
                | SymExpr::And(a, b)
                | SymExpr::Or(a, b)
                | SymExpr::Xor(a, b)
                | SymExpr::Shl(a, b)
                | SymExpr::Shr(a, b)
                | SymExpr::Eq(a, b)
                | SymExpr::Lt(a, b)
                | SymExpr::Gt(a, b)
                | SymExpr::MappingSlot(a, b) => vec![a, b],
            },
            _ => Vec::new(),
        }
    }
    pub fn contains(&self, value: &Self) -> bool {
        self == value
            || self
                .operands()
                .iter()
                .any(|operand| operand.contains(value))
    }
}
impl From<SymExpr> for SymbolicValue {
    fn from(expr: SymExpr) -> Self {
        let binary = match &expr {
            SymExpr::Add(a, b)
            | SymExpr::Sub(a, b)
            | SymExpr::Mul(a, b)
            | SymExpr::Div(a, b)
            | SymExpr::Mod(a, b)
            | SymExpr::And(a, b)
            | SymExpr::Or(a, b)
            | SymExpr::Xor(a, b)
            | SymExpr::Shl(a, b)
            | SymExpr::Shr(a, b)
            | SymExpr::Eq(a, b)
            | SymExpr::Lt(a, b)
            | SymExpr::Gt(a, b) => a.as_concrete().zip(b.as_concrete()),
            _ => None,
        };
        if let Some((a, b)) = binary {
            let value = match expr {
                SymExpr::Add(_, _) => a.wrapping_add(b),
                SymExpr::Sub(_, _) => a.wrapping_sub(b),
                SymExpr::Mul(_, _) => a.wrapping_mul(b),
                SymExpr::Div(_, _) => a.div_mod(b).0,
                SymExpr::Mod(_, _) => a.div_mod(b).1,
                SymExpr::And(_, _) => a.bitwise(b, |x, y| x & y),
                SymExpr::Or(_, _) => a.bitwise(b, |x, y| x | y),
                SymExpr::Xor(_, _) => a.bitwise(b, |x, y| x ^ y),
                SymExpr::Shl(_, _) => a.shl_word(b.as_usize().unwrap_or(256)),
                SymExpr::Shr(_, _) => a.shr_word(b.as_usize().unwrap_or(256)),
                SymExpr::Eq(_, _) => U256::from(u64::from(a == b)),
                SymExpr::Lt(_, _) => U256::from(u64::from(a < b)),
                SymExpr::Gt(_, _) => U256::from(u64::from(a > b)),
                _ => unreachable!(),
            };
            return Self::Concrete(value);
        }
        match &expr {
            SymExpr::Not(a) => {
                if let Some(a) = a.as_concrete() {
                    return Self::Concrete(a.bitwise(U256::ZERO, |x, _| !x));
                }
            }
            SymExpr::Byte(n, a) => {
                if let Some(a) = a.as_concrete() {
                    return Self::concrete(
                        a.to_be_bytes().get(*n as usize).copied().unwrap_or(0) as u64
                    );
                }
            }
            SymExpr::MappingSlot(key, base) => {
                if let (Some(key), Some(base)) = (key.as_concrete(), base.as_concrete()) {
                    let mut preimage = Vec::with_capacity(64);
                    preimage.extend_from_slice(&key.to_be_bytes());
                    preimage.extend_from_slice(&base.to_be_bytes());
                    let hash: [u8; 32] = Keccak256::digest(preimage).into();
                    return Self::Concrete(U256::from_be_bytes(&hash));
                }
            }
            SymExpr::Ite(c, a, b) => {
                if a == b {
                    return a.clone();
                }
                if let Some(c) = c.as_concrete() {
                    return if c == U256::ZERO {
                        b.clone()
                    } else {
                        a.clone()
                    };
                }
            }
            _ => {}
        }
        Self::Expression(Box::new(expr))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceEvent {
    pub pc: usize,
    pub opcode: u8,
    pub inputs: Vec<SymbolicValue>,
    pub output: Option<SymbolicValue>,
    pub gas_cost: u64,
    pub forwarded_gas: Option<u64>,
    pub storage_at_call: Vec<(SymbolicValue, SymbolicValue)>,
    pub transient_at_call: Vec<(SymbolicValue, SymbolicValue)>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct FrameSnapshot {
    storage: Vec<(SymbolicValue, SymbolicValue)>,
    transient_storage: Vec<(SymbolicValue, SymbolicValue)>,
    warm_storage: BTreeSet<SymbolicKey>,
    warm_accounts: BTreeSet<SymbolicKey>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionState {
    pub stack: Vec<SymbolicValue>,
    pub memory: BTreeMap<usize, SymbolicValue>,
    pub memory_size: usize,
    pub storage: Vec<(SymbolicValue, SymbolicValue)>,
    pub original_storage: Vec<(SymbolicValue, SymbolicValue)>,
    pub transient_storage: Vec<(SymbolicValue, SymbolicValue)>,
    pub pc: usize,
    pub calldata: Vec<SymbolicValue>,
    pub symbolic_calldata: bool,
    pub symbol_namespace: u64,
    pub callvalue: SymbolicValue,
    pub returndata: Vec<SymbolicValue>,
    pub gas: u64,
    pub initial_gas: u64,
    pub status: ExecutionStatus,
    pub call_depth: usize,
    pub warm_storage: BTreeSet<SymbolicKey>,
    pub warm_accounts: BTreeSet<SymbolicKey>,
    pub trace: Vec<TraceEvent>,
    pub constraints: Vec<SymbolicValue>,
    pub limitations: BTreeSet<String>,
    pub frame_snapshot: Option<FrameSnapshot>,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SymbolicKey(pub String);
impl From<&SymbolicValue> for SymbolicKey {
    fn from(value: &SymbolicValue) -> Self {
        Self(format!("{value:?}"))
    }
}
impl Default for ExecutionState {
    fn default() -> Self {
        Self {
            stack: Vec::new(),
            memory: BTreeMap::new(),
            memory_size: 0,
            storage: Vec::new(),
            original_storage: Vec::new(),
            transient_storage: Vec::new(),
            pc: 0,
            calldata: Vec::new(),
            symbolic_calldata: false,
            symbol_namespace: 0,
            callvalue: SymbolicValue::concrete(0),
            returndata: Vec::new(),
            gas: u64::MAX,
            initial_gas: u64::MAX,
            status: ExecutionStatus::Running,
            call_depth: 0,
            warm_storage: BTreeSet::new(),
            warm_accounts: BTreeSet::new(),
            trace: Vec::new(),
            constraints: Vec::new(),
            limitations: BTreeSet::new(),
            frame_snapshot: None,
        }
    }
}
impl ExecutionState {
    pub(crate) fn begin_frame(&mut self) {
        if self.frame_snapshot.is_none() {
            self.frame_snapshot = Some(FrameSnapshot {
                storage: self.storage.clone(),
                transient_storage: self.transient_storage.clone(),
                warm_storage: self.warm_storage.clone(),
                warm_accounts: self.warm_accounts.clone(),
            });
        }
    }
    pub(crate) fn rollback_frame(&mut self) {
        if let Some(snapshot) = &self.frame_snapshot {
            self.storage = snapshot.storage.clone();
            self.transient_storage = snapshot.transient_storage.clone();
            self.warm_storage = snapshot.warm_storage.clone();
            self.warm_accounts = snapshot.warm_accounts.clone();
        }
    }
    pub(crate) fn symbolic_storage(
        pairs: &[([u8; 32], [u8; 32])],
    ) -> Vec<(SymbolicValue, SymbolicValue)> {
        pairs
            .iter()
            .map(|(key, value)| {
                (
                    SymbolicValue::Concrete(U256::from_be_bytes(key)),
                    SymbolicValue::Concrete(U256::from_be_bytes(value)),
                )
            })
            .collect()
    }
    pub fn begin_transaction(&mut self) {
        self.frame_snapshot = None;
        self.transient_storage.clear();
        self.warm_accounts.clear();
        self.warm_storage.clear();
        self.original_storage = self.storage.clone();
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExecutionStatus {
    Running,
    Halted,
    Reverted,
    OutOfGas,
    InvalidInstruction,
    AssertionFailure,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionError {
    StackUnderflow,
    StackOverflow,
    InvalidOpcode(u8),
    OutOfGas,
    InvalidJumpDestination(usize),
    MemoryOutOfBounds(usize),
    SolverError(String),
    Internal(String),
    Unsupported(String),
}
impl fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ExecutionError {}
