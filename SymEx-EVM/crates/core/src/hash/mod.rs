//! Symbolic Hash Table — Keccak Optimization
//!
//! ## The Problem
//!
//! In EVM storage, mapping keys are computed as:
//! ```text
//! storage_slot = keccak256(key . slot)
//! ```
//! When `key` is symbolic, `keccak256(key . slot)` becomes an opaque symbolic
//! expression. Expanding full 256-bit Keccak-256 bit-vector constraints in Z3
//! is intractable — the circuit has tens of thousands of gates.
//!
//! ## The Solution
//!
//! Instead of bit-blasting Keccak, we model it as an **uninterpreted function**
//! with an explicit **symbolic hash table** (SMT array). This gives us:
//!
//! - **Injective mapping**: `keccak256(a) = keccak256(b) ⇒ a = b` (sound for Keccak)
//! - **Explicit overwrites**: `store(m, keccak256(k1), v1); store(m, keccak256(k2), v2)`
//! - **Query support**: `select(m, keccak256(sym_var))` resolves to known entries
//! - **No bit-blasting**: Z3 treats Keccak as an opaque function, avoiding
//!   exponential explosion
//!
//! ## Implementation
//!
//! The `SymbolicHashTable` maintains a mapping from concrete Keccak outputs
//! back to their inputs, and a set of symbolic hash constraints. When the
//! solver encounters `keccak256(sym)`, it checks the table for known matches
//! before generating new constraints.

use crate::path_constraints::PathConstraint;
use crate::smt::{SmtResult, SmtSolver};
use crate::types::{SymExpr, SymbolicValue, U256};
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;

/// A mapping from a 32-byte Keccak-256 hash back to its preimage.
#[derive(Debug, Clone)]
pub struct HashEntry {
    /// The preimage bytes that produced this hash.
    pub preimage: Vec<u8>,
    /// The hash output (32 bytes).
    pub hash: [u8; 32],
    /// Whether the preimage contained symbolic variables.
    pub is_symbolic: bool,
    /// The Keccak-256 output as a U256 storage key.
    pub hash_u256: U256,
}

/// The symbolic hash table tracks all Keccak-256 operations encountered
/// during symbolic execution.
#[derive(Debug, Clone)]
pub struct SymbolicHashTable {
    /// Map from 32-byte hash → preimage entries.
    entries: BTreeMap<[u8; 32], HashEntry>,
    /// Map from symbolic variable ID → known hash values.
    /// When a symbolic variable is constrained to equal a specific hash,
    /// we record it here for fast lookup.
    symbolic_hashes: BTreeMap<u64, [u8; 32]>,
    /// Counter for generating fresh symbolic hash variables.
    fresh_counter: u64,
}

impl SymbolicHashTable {
    /// Create a new empty hash table.
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            symbolic_hashes: BTreeMap::new(),
            fresh_counter: 0,
        }
    }

    /// Compute a concrete Keccak-256 hash and record it.
    pub fn hash_concrete(&mut self, preimage: &[u8]) -> [u8; 32] {
        let hash: [u8; 32] = Keccak256::digest(preimage).into();
        let entry = HashEntry {
            preimage: preimage.to_vec(),
            hash,
            is_symbolic: false,
            hash_u256: U256::from_be_bytes(&hash),
        };
        self.entries.entry(hash).or_insert(entry);
        hash
    }

    /// Record a symbolic Keccak-256 computation.
    /// The preimage contains symbolic variables; returns a fresh identifier
    /// representing the opaque hash result.
    pub fn hash_symbolic(&mut self, _preimage: &SymbolicValue) -> u64 {
        let id = self.fresh_counter;
        self.fresh_counter += 1;
        id
    }

    /// Try to resolve a Keccak-256 of a concrete preimage to its storage key.
    pub fn lookup_preimage(&self, hash: &[u8; 32]) -> Option<&HashEntry> {
        self.entries.get(hash)
    }

    /// Given a known symbolic variable, check if its hash value has been constrained.
    pub fn get_symbolic_hash(&self, var_id: u64) -> Option<&[u8; 32]> {
        self.symbolic_hashes.get(&var_id)
    }

    /// Record that a symbolic variable has been constrained to equal a specific hash.
    pub fn constrain_symbolic(&mut self, var_id: u64, hash: [u8; 32]) {
        self.symbolic_hashes.insert(var_id, hash);
    }

    /// Generate a storage slot from (key, slot) using the standard Solidity layout:
    /// `slot = keccak256(key . slot)` where key is left-padded to 32 bytes.
    ///
    /// A concrete key folds to the real Keccak-256 output (and is recorded in the
    /// table). A symbolic key yields a structured `MappingSlot(key, base)` term —
    /// deterministic, so the same `(key, base)` always resolves to the same slot
    /// (aliasing) and distinct base slots are provably disjoint by injectivity.
    pub fn generate_storage_slot(&mut self, key: &SymbolicValue, slot: u64) -> SymbolicValue {
        if let Some(key_val) = key.as_concrete() {
            let mut preimage = Vec::with_capacity(64);
            preimage.extend_from_slice(&key_val.to_be_bytes());
            preimage.extend_from_slice(&U256::from(slot).to_be_bytes());
            let hash_bytes = self.hash_concrete(&preimage);
            return SymbolicValue::Concrete(U256::from_be_bytes(&hash_bytes));
        }
        SymExpr::MappingSlot(key.clone(), SymbolicValue::concrete(slot)).into()
    }

    /// Number of stored hash entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Default for SymbolicHashTable {
    fn default() -> Self {
        Self::new()
    }
}

/// The aliasing relation between two symbolic storage slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotRelation {
    /// Necessarily the same slot (identical key and base slot).
    Alias,
    /// Provably distinct slots (injective Keccak over distinct preimages).
    Disjoint,
    /// Aliasing is possible but not proven (symbolic keys that may collide).
    MayAlias,
}

/// Build the symbolic mapping slot `keccak256(key ‖ base_slot)`.
pub fn mapping_slot(key: &SymbolicValue, base_slot: u64) -> SymbolicValue {
    SymExpr::MappingSlot(key.clone(), SymbolicValue::concrete(base_slot)).into()
}

/// Extract `(key, base)` from a mapping-slot term, if present.
fn mapping_parts(value: &SymbolicValue) -> Option<(&SymbolicValue, &SymbolicValue)> {
    match value {
        SymbolicValue::Expression(expr) => match expr.as_ref() {
            SymExpr::MappingSlot(key, base) => Some((key, base)),
            _ => None,
        },
        _ => None,
    }
}

/// Compare two slots structurally, without a solver. Identical terms alias;
/// distinct concrete slots are disjoint; mapping slots with distinct concrete
/// base slots (or a shared base and distinct concrete keys) are disjoint by
/// Keccak injectivity. Everything else is `MayAlias` — including a plain
/// concrete slot versus a mapping slot, whose non-collision is a Solidity layout
/// convention, not a proof.
pub fn structural_relation(a: &SymbolicValue, b: &SymbolicValue) -> SlotRelation {
    if a == b {
        return SlotRelation::Alias;
    }
    if let (Some(x), Some(y)) = (a.as_concrete(), b.as_concrete()) {
        if x != y {
            return SlotRelation::Disjoint;
        }
    }
    if let (Some((ka, ba)), Some((kb, bb))) = (mapping_parts(a), mapping_parts(b)) {
        if let (Some(x), Some(y)) = (ba.as_concrete(), bb.as_concrete()) {
            if x != y {
                return SlotRelation::Disjoint;
            }
        }
        if ba == bb {
            if let (Some(x), Some(y)) = (ka.as_concrete(), kb.as_concrete()) {
                if x != y {
                    return SlotRelation::Disjoint;
                }
            }
        }
    }
    SlotRelation::MayAlias
}

fn query(solver: &SmtSolver, constraints: &[SymbolicValue], claim: SymbolicValue) -> SmtResult {
    let mut conditions = constraints.to_vec();
    conditions.push(claim);
    solver.check_sat(&PathConstraint {
        conditions,
        feasible: true,
    })
}

/// Compare two slots under path constraints using native Z3. Keccak injectivity
/// is applied soundly at this layer: two mapping slots are equal exactly when
/// their preimages `(key, base)` are equal, so the slot question reduces to
/// plain bitvector (dis)equality of keys and bases — no quantified hash axioms
/// and no bit-blasting. The structural fast path is tried first.
pub fn slot_relation(
    solver: &SmtSolver,
    constraints: &[SymbolicValue],
    a: &SymbolicValue,
    b: &SymbolicValue,
) -> SlotRelation {
    let structural = structural_relation(a, b);
    if structural != SlotRelation::MayAlias {
        return structural;
    }
    let preimage_eq: SymbolicValue = match (mapping_parts(a), mapping_parts(b)) {
        (Some((ka, ba)), Some((kb, bb))) => {
            let key_eq: SymbolicValue = SymExpr::Eq(ka.clone(), kb.clone()).into();
            let base_eq: SymbolicValue = SymExpr::Eq(ba.clone(), bb.clone()).into();
            SymExpr::And(key_eq, base_eq).into()
        }
        _ => SymExpr::Eq(a.clone(), b.clone()).into(),
    };
    // Alias forced: the negation of preimage equality is unsatisfiable.
    if matches!(
        query(solver, constraints, preimage_eq.is_zero()),
        SmtResult::Unsat
    ) {
        return SlotRelation::Alias;
    }
    // Disjoint: preimage equality itself is unsatisfiable.
    if matches!(query(solver, constraints, preimage_eq), SmtResult::Unsat) {
        return SlotRelation::Disjoint;
    }
    SlotRelation::MayAlias
}

/// Whether two slots are provably disjoint under the given constraints.
pub fn provably_disjoint(
    solver: &SmtSolver,
    constraints: &[SymbolicValue],
    a: &SymbolicValue,
    b: &SymbolicValue,
) -> bool {
    slot_relation(solver, constraints, a, b) == SlotRelation::Disjoint
}

/// In the SMT-LIB encoding, Keccak256 is represented as an uninterpreted
/// function to avoid bit-blasting the full Keccak circuit:
///
/// ```smt
/// (declare-fun keccak256 (Word) Word)
/// ```
///
/// The injectivity property can be asserted as-needed:
/// ```smt
/// (assert (forall ((a Word) (b Word)) (=> (= (keccak256 a) (keccak256 b)) (= a b))))
/// ```
///
/// This gives Z3 enough information to reason about storage layout without
/// exploding the constraint graph.
pub fn smt_declare_keccak() -> &'static str {
    "(declare-fun keccak256 (Word) Word)\n"
}

pub fn smt_keccak_injectivity() -> &'static str {
    "(assert (forall ((a Word) (b Word)) (=> (= (keccak256 a) (keccak256 b)) (= a b))))\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smt::SmtConfig;
    use crate::types::SymVarId;

    fn solver() -> SmtSolver {
        SmtSolver::new(SmtConfig {
            timeout_ms: 20_000,
            ..SmtConfig::default()
        })
    }

    #[test]
    fn test_concrete_hash() {
        let mut table = SymbolicHashTable::new();
        let hash = table.hash_concrete(b"hello");
        assert_eq!(hash.len(), 32);
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn test_hash_empty() {
        let table = SymbolicHashTable::new();
        assert!(table.is_empty());
    }

    #[test]
    fn test_concrete_storage_slot() {
        let mut table = SymbolicHashTable::new();
        let key = SymbolicValue::concrete(42);
        let slot = table.generate_storage_slot(&key, 0);
        assert!(matches!(slot, SymbolicValue::Concrete(_)));
    }

    #[test]
    fn test_symbolic_storage_slot() {
        let mut table = SymbolicHashTable::new();
        let key = SymbolicValue::fresh(SymVarId(0));
        let slot = table.generate_storage_slot(&key, 1);
        assert_eq!(slot, mapping_slot(&key, 1));
        assert!(matches!(
            slot,
            SymbolicValue::Expression(expr) if matches!(expr.as_ref(), SymExpr::MappingSlot(_, _))
        ));
    }

    #[test]
    fn symbolic_slot_is_deterministic_and_base_sensitive() {
        let mut table = SymbolicHashTable::new();
        let key = SymbolicValue::fresh(SymVarId(7));
        // Same (key, base) resolves to the same slot term on repeated calls.
        assert_eq!(
            table.generate_storage_slot(&key, 3),
            table.generate_storage_slot(&key, 3)
        );
        // Distinct base slots are structurally disjoint.
        let a = table.generate_storage_slot(&key, 3);
        let b = table.generate_storage_slot(&key, 4);
        assert_eq!(structural_relation(&a, &b), SlotRelation::Disjoint);
    }

    #[test]
    fn structural_alias_and_disjoint_keys() {
        let k1 = SymbolicValue::concrete(1);
        let k2 = SymbolicValue::concrete(2);
        let a = mapping_slot(&k1, 0);
        let b = mapping_slot(&k2, 0);
        // Concrete keys fold to concrete hashes; distinct concrete slots are disjoint.
        assert_eq!(structural_relation(&a, &b), SlotRelation::Disjoint);
        // Identical terms alias.
        assert_eq!(
            structural_relation(&a, &mapping_slot(&k1, 0)),
            SlotRelation::Alias
        );
        // Symbolic keys at a shared base may collide.
        let s1 = mapping_slot(&SymbolicValue::fresh(SymVarId(1)), 0);
        let s2 = mapping_slot(&SymbolicValue::fresh(SymVarId(2)), 0);
        assert_eq!(structural_relation(&s1, &s2), SlotRelation::MayAlias);
        // A shared symbolic base with distinct concrete keys stays a mapping term
        // (no folding) and is disjoint by injectivity over the keys.
        let base = SymbolicValue::fresh(SymVarId(3));
        let m1: SymbolicValue = SymExpr::MappingSlot(k1.clone(), base.clone()).into();
        let m2: SymbolicValue = SymExpr::MappingSlot(k2.clone(), base).into();
        assert_eq!(structural_relation(&m1, &m2), SlotRelation::Disjoint);
    }

    #[test]
    fn solver_proves_disjoint_and_colliding_symbolic_keys() {
        let solver = solver();
        let k1 = SymbolicValue::fresh(SymVarId(11));
        let k2 = SymbolicValue::fresh(SymVarId(12));
        let a = mapping_slot(&k1, 0);
        let b = mapping_slot(&k2, 0);
        // Unconstrained symbolic keys may alias.
        assert_eq!(slot_relation(&solver, &[], &a, &b), SlotRelation::MayAlias);
        // Constraining the keys distinct makes the slots provably disjoint.
        let distinct: SymbolicValue = SymExpr::Eq(k1.clone(), k2.clone()).into();
        let constraints = vec![distinct.is_zero()];
        assert_eq!(
            slot_relation(&solver, &constraints, &a, &b),
            SlotRelation::Disjoint
        );
        assert!(provably_disjoint(&solver, &constraints, &a, &b));
        // Constraining the keys equal makes the slots alias.
        let equal: SymbolicValue = SymExpr::Eq(k1, k2).into();
        assert_eq!(
            slot_relation(&solver, &[equal], &a, &b),
            SlotRelation::Alias
        );
    }

    #[test]
    fn solver_proves_distinct_bases_disjoint_for_symbolic_keys() {
        let solver = solver();
        let key = SymbolicValue::fresh(SymVarId(13));
        let a = mapping_slot(&key, 0);
        let b = mapping_slot(&key, 1);
        assert!(provably_disjoint(&solver, &[], &a, &b));
    }

    #[test]
    fn concrete_slot_folds_to_real_keccak() {
        let key = SymbolicValue::concrete(42);
        let folded = mapping_slot(&key, 0);
        let mut table = SymbolicHashTable::new();
        assert_eq!(folded, table.generate_storage_slot(&key, 0));
        assert!(folded.as_concrete().is_some());
    }

    #[test]
    fn test_smt_declarations() {
        let decl = smt_declare_keccak();
        assert!(decl.contains("declare-fun keccak256"));
    }
}
