use super::cnf::CnfFormula;
use std::sync::atomic::{AtomicBool, Ordering};

/// Standalone, independent RUP (Reverse Unit Propagation / DRAT-add) UNSAT proof verifier.
///
/// Given an original CNF formula `F` and a proof trace `steps` of derived clauses ending
/// in the empty clause `[]`, this checker verifies using independent 2-watched-literal BCP
/// that every clause `C_i` is RUP-implied by `F /\ C_1 /\ ... /\ C_{i-1}`:
///   Assuming `~C_i` leads to a unit-propagation contradiction.
/// If every step passes and the empty clause `[]` is derived, `F` is mathematically guaranteed UNSAT.
pub fn verify_rup_proof(formula: &CnfFormula, proof: &[Vec<i32>], cancel: &AtomicBool) -> bool {
    verify_rup_proof_at(formula, proof, cancel).is_none()
}

/// Like [`verify_rup_proof`], but reports the index of the first proof step that
/// is not RUP-implied (`None` means the whole refutation checks out).
pub fn verify_rup_proof_at(
    formula: &CnfFormula,
    proof: &[Vec<i32>],
    cancel: &AtomicBool,
) -> Option<usize> {
    let n = formula.num_vars;
    let mut assign: Vec<Option<bool>> = vec![None; n];
    let mut trail: Vec<usize> = Vec::with_capacity(n);
    let mut qhead: usize = 0;

    let mut clauses: Vec<Vec<usize>> = Vec::with_capacity(formula.clauses.len() + proof.len());
    let mut watches: Vec<Vec<usize>> = vec![Vec::new(); n * 2];

    let lit_val = |assign: &[Option<bool>], lit: usize| -> Option<bool> {
        let v = lit >> 1;
        let is_neg = (lit & 1) == 1;
        assign[v].map(|b| b ^ is_neg)
    };

    let enqueue = |assign: &mut [Option<bool>], trail: &mut Vec<usize>, lit: usize| -> bool {
        let v = lit >> 1;
        let val = (lit & 1) == 0;
        match assign[v] {
            Some(cur) => cur == val,
            None => {
                assign[v] = Some(val);
                trail.push(lit);
                true
            }
        }
    };

    let propagate = |assign: &mut [Option<bool>],
                     trail: &mut Vec<usize>,
                     qhead: &mut usize,
                     clauses: &mut [Vec<usize>],
                     watches: &mut [Vec<usize>]|
     -> bool {
        while *qhead < trail.len() {
            let p = trail[*qhead];
            *qhead += 1;
            let false_lit = p ^ 1;

            let mut i = 0;
            while i < watches[false_lit].len() {
                let cid = watches[false_lit][i];
                let cl = &mut clauses[cid];
                if cl[0] == false_lit {
                    cl.swap(0, 1);
                }
                let first = cl[0];
                if lit_val(assign, first) == Some(true) {
                    i += 1;
                    continue;
                }
                let mut moved = false;
                for k in 2..cl.len() {
                    if lit_val(assign, cl[k]) != Some(false) {
                        cl.swap(1, k);
                        let new_w = cl[1];
                        watches[false_lit].swap_remove(i);
                        watches[new_w].push(cid);
                        moved = true;
                        break;
                    }
                }
                if moved {
                    continue;
                }
                i += 1;
                if lit_val(assign, first) == Some(false) {
                    return false; // Contradiction found!
                } else {
                    enqueue(assign, trail, first);
                }
            }
        }
        true
    };

    let convert_clause = |raw: &[i32]| -> Option<Vec<usize>> {
        let mut lits = Vec::with_capacity(raw.len());
        for &l in raw {
            if l == 0 {
                continue;
            }
            let v = (l.unsigned_abs() as usize) - 1;
            if v >= n {
                return None;
            }
            let lit = 2 * v + if l < 0 { 1 } else { 0 };
            if lits.contains(&(lit ^ 1)) {
                return None; // Tautology
            }
            if !lits.contains(&lit) {
                lits.push(lit);
            }
        }
        Some(lits)
    };

    // Load original formula F
    let mut level0_conflict = false;
    for raw_cl in &formula.clauses {
        if raw_cl.is_empty() {
            level0_conflict = true;
            break;
        }
        let Some(lits) = convert_clause(raw_cl) else {
            continue;
        };
        if lits.is_empty() {
            level0_conflict = true;
            break;
        }
        if lits.len() == 1 {
            if !enqueue(&mut assign, &mut trail, lits[0]) {
                level0_conflict = true;
                break;
            }
        } else {
            let cid = clauses.len();
            watches[lits[0]].push(cid);
            watches[lits[1]].push(cid);
            clauses.push(lits);
        }
    }

    if !level0_conflict && !propagate(&mut assign, &mut trail, &mut qhead, &mut clauses, &mut watches)
    {
        level0_conflict = true;
    }

    if level0_conflict {
        // Formula F is already UNSAT by pure unit propagation; any proof ending in [] is valid
        return if proof.iter().any(|c| c.is_empty()) {
            None
        } else {
            Some(proof.len())
        };
    }

    let mut derived_empty = false;

    for (step_idx, step) in proof.iter().enumerate() {
        // A huge refutation can take minutes to re-check; honour cancellation so
        // the caller's timeout is not silently exceeded by the verifier.
        if step_idx % 256 == 0 && cancel.load(Ordering::Relaxed) {
            return Some(step_idx);
        }
        if step.is_empty() {
            // Empty clause is RUP iff level-0 propagation already yields contradiction
            if !propagate(&mut assign, &mut trail, &mut qhead, &mut clauses, &mut watches) {
                derived_empty = true;
                break;
            } else {
                return Some(step_idx);
            }
        }

        let Some(lits) = convert_clause(step) else {
            continue;
        };

        // Check RUP: assume negation of all literals in `lits`, propagate, require conflict
        let mark = trail.len();
        let saved_qhead = qhead;
        let mut contradiction = false;

        for &l in &lits {
            if !enqueue(&mut assign, &mut trail, l ^ 1) {
                contradiction = true;
                break;
            }
        }

        if !contradiction
            && !propagate(&mut assign, &mut trail, &mut qhead, &mut clauses, &mut watches)
        {
            contradiction = true;
        }

        // Undo temporary assumptions
        while trail.len() > mark {
            let l = trail.pop().unwrap();
            assign[l >> 1] = None;
        }
        qhead = saved_qhead;

        if !contradiction {
            return Some(step_idx); // Proof step is NOT RUP-implied!
        }

        // Add verified clause to DB
        if lits.len() == 1 {
            if !enqueue(&mut assign, &mut trail, lits[0])
                || !propagate(&mut assign, &mut trail, &mut qhead, &mut clauses, &mut watches)
            {
                // Level-0 contradiction reached! Wait for/accept empty clause
                level0_conflict = true;
                if proof.last().is_some_and(|c| c.is_empty()) {
                    derived_empty = true;
                    break;
                }
            }
        } else {
            // Watch literals that are not already false, otherwise a clause
            // added mid-proof is never re-examined and its implications are
            // lost for every later step.
            let mut lits = lits;
            lits.sort_by_key(|&l| lit_val(&assign, l) == Some(false));
            if lit_val(&assign, lits[0]) == Some(false) {
                // Every literal is already false at level 0: the database is
                // contradictory, so the trailing empty clause is valid.
                level0_conflict = true;
                if proof.last().is_some_and(|c| c.is_empty()) {
                    derived_empty = true;
                    break;
                }
                continue;
            }
            let cid = clauses.len();
            watches[lits[0]].push(cid);
            watches[lits[1]].push(cid);
            clauses.push(lits);
            if lit_val(&assign, clauses[cid][0]).is_none()
                && lit_val(&assign, clauses[cid][1]) == Some(false)
            {
                enqueue(&mut assign, &mut trail, clauses[cid][0]);
                if !propagate(&mut assign, &mut trail, &mut qhead, &mut clauses, &mut watches) {
                    level0_conflict = true;
                    if proof.last().is_some_and(|c| c.is_empty()) {
                        derived_empty = true;
                        break;
                    }
                }
            }
        }
    }

    if derived_empty || (level0_conflict && proof.iter().any(|c| c.is_empty())) {
        None
    } else {
        Some(proof.len())
    }
}
