//! Axiomatic interface summaries for common DeFi/ERC external calls (Pillar 3).
//!
//! Exploring the bytecode of every external token, oracle, or AMM explodes the
//! state space, while returning fully unconstrained values invents false
//! positives. These summaries encode the *mathematical* interface contracts as
//! 256-bit SMT constraints so the solver reasons about them without simulating
//! the external bytecode.
//!
//! Two layers are provided:
//! * Relational generators ([`erc20_transfer_postconditions`],
//!   [`chainlink_freshness`], [`uniswap_constant_product`]) express the full
//!   pre/post contracts and are consumed by interprocedural reasoning.
//! * [`InterfaceKind::return_constraints`] expresses the per-call return-value
//!   bounds the symbolic executor applies when a call targets a registered
//!   address (see [`SummaryRegistry`]).
//!
//! These are axiomatic models, not the deployed bytecode. A summary constrains
//! what a *conforming* external contract may return; it does not prove the
//! counterparty actually conforms, and cross-call relational invariants (balance
//! deltas, `x*y=k` across a swap) require the interprocedural layer to supply the
//! before/after symbols.

use crate::types::{SymExpr, SymbolicValue, U256};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A recognized external interface whose canonical function is summarized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InterfaceKind {
    Erc20,
    Erc721,
    ChainlinkOracle,
    UniswapV2Pair,
}

impl InterfaceKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Erc20 => "ERC-20",
            Self::Erc721 => "ERC-721",
            Self::ChainlinkOracle => "Chainlink oracle",
            Self::UniswapV2Pair => "Uniswap V2 pair",
        }
    }

    /// Number of 32-byte return words the canonical modeled function produces.
    pub fn return_words(self) -> usize {
        match self {
            Self::Erc20 | Self::Erc721 => 1,
            Self::ChainlinkOracle => 5,
            Self::UniswapV2Pair => 3,
        }
    }

    /// Per-call return-value postconditions over reconstructed returndata words.
    ///
    /// `words` are the big-endian 32-byte return words; `timestamp` models
    /// `block.timestamp` for oracle freshness. Constraints are asserted nonzero
    /// by the SMT encoder, so a comparison encodes the intended bound directly
    /// and `.is_zero()` encodes its negation.
    pub fn return_constraints(
        self,
        words: &[SymbolicValue],
        timestamp: &SymbolicValue,
    ) -> Vec<SymbolicValue> {
        match self {
            // transfer/transferFrom return true on success.
            Self::Erc20 | Self::Erc721 => words
                .first()
                .map(
                    |success| vec![SymExpr::Eq(success.clone(), SymbolicValue::concrete(1)).into()],
                )
                .unwrap_or_default(),
            // latestRoundData() -> (roundId, answer, startedAt, updatedAt, answeredInRound).
            Self::ChainlinkOracle => {
                if words.len() >= 5 {
                    chainlink_freshness(&words[0], &words[1], &words[3], &words[4], timestamp)
                } else {
                    Vec::new()
                }
            }
            // getReserves() -> (reserve0, reserve1, blockTimestampLast); reserves are positive.
            Self::UniswapV2Pair => {
                let mut constraints = Vec::new();
                if let Some(reserve0) = words.first() {
                    constraints
                        .push(SymExpr::Gt(reserve0.clone(), SymbolicValue::concrete(0)).into());
                }
                if let Some(reserve1) = words.get(1) {
                    constraints
                        .push(SymExpr::Gt(reserve1.clone(), SymbolicValue::concrete(0)).into());
                }
                constraints
            }
        }
    }
}

/// ERC-20 `transfer(to, amount)` balance-delta postconditions.
///
/// Enforces `sender_after = sender_before - amount` and
/// `recipient_after = recipient_before + amount` with `success = true`, guarded
/// by sufficient sender balance. The caller supplies the external balance
/// symbols; this generator does not track them.
pub fn erc20_transfer_postconditions(
    sender_before: &SymbolicValue,
    recipient_before: &SymbolicValue,
    amount: &SymbolicValue,
    sender_after: &SymbolicValue,
    recipient_after: &SymbolicValue,
    success: &SymbolicValue,
) -> Vec<SymbolicValue> {
    // Precondition: sender_before >= amount (no underflow on a successful transfer).
    let underflow: SymbolicValue = SymExpr::Lt(sender_before.clone(), amount.clone()).into();
    vec![
        SymExpr::Eq(success.clone(), SymbolicValue::concrete(1)).into(),
        SymExpr::Eq(
            sender_after.clone(),
            SymExpr::Sub(sender_before.clone(), amount.clone()).into(),
        )
        .into(),
        SymExpr::Eq(
            recipient_after.clone(),
            SymExpr::Add(recipient_before.clone(), amount.clone()).into(),
        )
        .into(),
        underflow.is_zero(),
    ]
}

/// Chainlink `latestRoundData` freshness bounds.
///
/// `answer > 0`, `updatedAt <= block.timestamp`, and `answeredInRound >= roundId`.
pub fn chainlink_freshness(
    round_id: &SymbolicValue,
    answer: &SymbolicValue,
    updated_at: &SymbolicValue,
    answered_in_round: &SymbolicValue,
    timestamp: &SymbolicValue,
) -> Vec<SymbolicValue> {
    let stale: SymbolicValue = SymExpr::Gt(updated_at.clone(), timestamp.clone()).into();
    let stale_round: SymbolicValue =
        SymExpr::Lt(answered_in_round.clone(), round_id.clone()).into();
    vec![
        SymExpr::Gt(answer.clone(), SymbolicValue::concrete(0)).into(),
        stale.is_zero(),
        stale_round.is_zero(),
    ]
}

/// Uniswap V2 constant-product invariant `x*y = k` (idealized, fee-free).
///
/// Relates the reserves before and after a swap; with fees `k` is non-decreasing,
/// which this idealized model does not capture.
pub fn uniswap_constant_product(
    reserve0_before: &SymbolicValue,
    reserve1_before: &SymbolicValue,
    reserve0_after: &SymbolicValue,
    reserve1_after: &SymbolicValue,
) -> Vec<SymbolicValue> {
    let k_before: SymbolicValue =
        SymExpr::Mul(reserve0_before.clone(), reserve1_before.clone()).into();
    let k_after: SymbolicValue =
        SymExpr::Mul(reserve0_after.clone(), reserve1_after.clone()).into();
    vec![SymExpr::Eq(k_before, k_after).into()]
}

/// Maps concrete external call targets to a summarized interface.
///
/// Only concrete targets are matched; a symbolic target stays opaque because the
/// counterparty identity is unknown. Registration is an explicit analyst
/// assertion that the address implements the interface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryRegistry {
    entries: BTreeMap<[u8; 32], InterfaceKind>,
}

impl SummaryRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, target: U256, kind: InterfaceKind) {
        self.entries.insert(target.to_be_bytes(), kind);
    }

    pub fn lookup(&self, target: &SymbolicValue) -> Option<InterfaceKind> {
        let bytes = target.as_concrete()?.to_be_bytes();
        self.entries.get(&bytes).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_constraints::PathConstraint;
    use crate::smt::{SmtResult, SmtSolver};
    use crate::types::SymVarId;

    fn solver() -> SmtSolver {
        SmtSolver::new(Default::default())
    }

    fn path(conditions: Vec<SymbolicValue>) -> PathConstraint {
        let mut constraint = PathConstraint::new();
        for condition in conditions {
            constraint.add_condition(condition);
        }
        constraint
    }

    fn fresh(id: u64) -> SymbolicValue {
        SymbolicValue::fresh(SymVarId(id))
    }

    #[test]
    fn registry_matches_concrete_targets_only() {
        let mut registry = SummaryRegistry::new();
        assert!(registry.is_empty());
        registry.register(U256::from(0x1234u64), InterfaceKind::Erc20);
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.lookup(&SymbolicValue::concrete(0x1234)),
            Some(InterfaceKind::Erc20)
        );
        assert_eq!(registry.lookup(&SymbolicValue::concrete(0x9999)), None);
        assert_eq!(registry.lookup(&fresh(7)), None);
    }

    #[test]
    fn erc20_transfer_enforces_balance_deltas() {
        let (sb, rb, amount, sa, ra, success) =
            (fresh(1), fresh(2), fresh(3), fresh(4), fresh(5), fresh(6));
        let post = erc20_transfer_postconditions(&sb, &rb, &amount, &sa, &ra, &success);
        assert!(matches!(
            solver().check_sat(&path(post.clone())),
            SmtResult::Sat(_)
        ));

        // Total balance is conserved: sender_after + recipient_after == sender_before + recipient_before.
        let total_after: SymbolicValue = SymExpr::Add(sa.clone(), ra.clone()).into();
        let total_before: SymbolicValue = SymExpr::Add(sb.clone(), rb.clone()).into();
        let conserved: SymbolicValue = SymExpr::Eq(total_after, total_before).into();
        let mut negated = post;
        negated.push(conserved.is_zero());
        assert!(matches!(
            solver().check_sat(&path(negated)),
            SmtResult::Unsat
        ));
    }

    #[test]
    fn erc20_transfer_requires_sufficient_balance() {
        let (sb, rb, amount, sa, ra, success) =
            (fresh(1), fresh(2), fresh(3), fresh(4), fresh(5), fresh(6));
        let mut conditions = erc20_transfer_postconditions(&sb, &rb, &amount, &sa, &ra, &success);
        // sender_before < amount contradicts the sufficiency precondition.
        conditions.push(SymExpr::Lt(sb.clone(), amount.clone()).into());
        assert!(matches!(
            solver().check_sat(&path(conditions)),
            SmtResult::Unsat
        ));
    }

    #[test]
    fn chainlink_freshness_bounds_the_answer() {
        let (round, answer, updated, answered, timestamp) =
            (fresh(1), fresh(2), fresh(3), fresh(4), fresh(5));
        let post = chainlink_freshness(&round, &answer, &updated, &answered, &timestamp);
        assert!(matches!(
            solver().check_sat(&path(post.clone())),
            SmtResult::Sat(_)
        ));

        let mut zero_answer = post.clone();
        zero_answer.push(SymExpr::Eq(answer.clone(), SymbolicValue::concrete(0)).into());
        assert!(matches!(
            solver().check_sat(&path(zero_answer)),
            SmtResult::Unsat
        ));

        let mut stale = post;
        stale.push(SymExpr::Gt(updated.clone(), timestamp.clone()).into());
        assert!(matches!(solver().check_sat(&path(stale)), SmtResult::Unsat));
    }

    #[test]
    fn uniswap_constant_product_preserves_k() {
        let (r0, r1, r0_after, r1_after) = (fresh(1), fresh(2), fresh(3), fresh(4));
        let invariant = uniswap_constant_product(&r0, &r1, &r0_after, &r1_after);

        // 100 * 200 == 50 * 400 == 20000.
        let mut concrete = invariant.clone();
        concrete.push(SymExpr::Eq(r0.clone(), SymbolicValue::concrete(100)).into());
        concrete.push(SymExpr::Eq(r1.clone(), SymbolicValue::concrete(200)).into());
        concrete.push(SymExpr::Eq(r0_after.clone(), SymbolicValue::concrete(50)).into());
        concrete.push(SymExpr::Eq(r1_after.clone(), SymbolicValue::concrete(400)).into());
        assert!(matches!(
            solver().check_sat(&path(concrete)),
            SmtResult::Sat(_)
        ));

        // 50 * 401 != 20000 violates the invariant.
        let mut broken = invariant.clone();
        broken.push(SymExpr::Eq(r0.clone(), SymbolicValue::concrete(100)).into());
        broken.push(SymExpr::Eq(r1.clone(), SymbolicValue::concrete(200)).into());
        broken.push(SymExpr::Eq(r0_after.clone(), SymbolicValue::concrete(50)).into());
        broken.push(SymExpr::Eq(r1_after.clone(), SymbolicValue::concrete(401)).into());
        assert!(matches!(
            solver().check_sat(&path(broken)),
            SmtResult::Unsat
        ));

        // k cannot grow under the idealized invariant.
        let k_before: SymbolicValue = SymExpr::Mul(r0.clone(), r1.clone()).into();
        let k_after: SymbolicValue = SymExpr::Mul(r0_after.clone(), r1_after.clone()).into();
        let mut grown = invariant;
        grown.push(SymExpr::Gt(k_after, k_before).into());
        assert!(matches!(solver().check_sat(&path(grown)), SmtResult::Unsat));
    }

    #[test]
    fn return_constraints_model_canonical_shapes() {
        let timestamp = fresh(99);
        let word = || fresh(50);
        let erc20 = InterfaceKind::Erc20.return_constraints(&[word()], &timestamp);
        assert_eq!(erc20.len(), 1);

        let oracle_words: Vec<_> = (0..5).map(|_| word()).collect();
        let oracle = InterfaceKind::ChainlinkOracle.return_constraints(&oracle_words, &timestamp);
        assert_eq!(oracle.len(), 3);
        // Too few return words yields no oracle constraints rather than a panic.
        assert!(InterfaceKind::ChainlinkOracle
            .return_constraints(&[word()], &timestamp)
            .is_empty());

        let reserves =
            InterfaceKind::UniswapV2Pair.return_constraints(&[word(), word()], &timestamp);
        assert_eq!(reserves.len(), 2);
    }
}
