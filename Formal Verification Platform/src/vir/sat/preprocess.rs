//! Dependency-free Level-0 CNF preprocessing.
//!
//! Pipeline (repeated for a few rounds until a fixpoint):
//!   1. unit propagation,
//!   2. pure literal elimination,
//!   3. subsumption,
//!   4. self-subsuming resolution (SSR),
//!   5. bounded variable elimination (BVE) with non-increasing resolvent count.
//!
//! Every step is satisfiability preserving, and BVE records the removed clauses
//! so a model of the reduced formula can be extended back to the original one
//! (`PreprocessReport::reconstruct`). The whole pass can be switched off, which
//! is what keeps Tier 3 RUP proofs valid on the *original* clause set.

use super::cnf::CnfFormula;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_ROUNDS: usize = 6;
/// Never eliminate a variable whose resolution product exceeds this.
const BVE_MAX_PRODUCT: usize = 64;
/// Skip BVE for a variable if any resolvent is longer than this.
const BVE_MAX_RESOLVENT_LEN: usize = 14;
/// Hard cap on the number of eliminated variables.
const BVE_MAX_ELIMS: usize = 600;
/// Work budget for one pass. Pathological CNFs (dense ARX carries, XOR chains)
/// must never turn a cancellable solver into an unresponsive one.
const MAX_STEPS: u64 = 4_000_000;

#[derive(Debug, Clone, Default, Serialize)]
pub struct PreprocessReport {
    pub unit_assignments: usize,
    pub pure_literals: usize,
    pub subsumed: usize,
    pub self_subsumed_literals: usize,
    pub bve_eliminated: usize,
    pub clauses_before: usize,
    pub clauses_after: usize,
    pub vars_before: usize,
    pub vars_after: usize,
    pub unsat: bool,
    /// The pass stopped on its budget/cancel before reaching a fixpoint: the
    /// returned formula is still equisatisfiable, just less reduced.
    pub truncated: bool,
    /// Level-0 assignments produced by unit propagation / pure literal cleanup.
    #[serde(skip)]
    pub assignments: Vec<(usize, bool)>,
    /// `(var_index, removed_clauses)` in elimination order.
    #[serde(skip)]
    pub reconstruction: Vec<(usize, Vec<Vec<i32>>)>,
}

impl PreprocessReport {
    pub fn summary(&self) -> String {
        format!(
            "pre: {}->{} clauses, {}->{} vars | units {} pure {} subsumed {} ssr-lits {} bve {}",
            self.clauses_before,
            self.clauses_after,
            self.vars_before,
            self.vars_after,
            self.unit_assignments,
            self.pure_literals,
            self.subsumed,
            self.self_subsumed_literals,
            self.bve_eliminated
        )
    }

    /// Extend a model of the reduced formula to the eliminated variables.
    pub fn reconstruct(&self, model: &mut [bool]) {
        for (v, removed) in self.reconstruction.iter().rev() {
            let vi = *v;
            let ok_true = removed
                .iter()
                .all(|cl| clause_satisfied_with(cl, vi, true, model));
            let ok_false = removed
                .iter()
                .all(|cl| clause_satisfied_with(cl, vi, false, model));
            if ok_false {
                model[vi] = false;
            } else if ok_true {
                model[vi] = true;
            }
        }
    }
}

#[inline]
fn clause_satisfied_with(cl: &[i32], vi: usize, val: bool, model: &[bool]) -> bool {
    cl.iter().any(|&l| {
        let v = (l.unsigned_abs() as usize) - 1;
        let lit_val = if v == vi {
            val
        } else {
            model.get(v).copied().unwrap_or(false)
        };
        if l > 0 {
            lit_val
        } else {
            !lit_val
        }
    })
}

/// `a` subset of `b` (both sorted ascending).
fn is_subset(a: &[i32], b: &[i32]) -> bool {
    if a.len() > b.len() {
        return false;
    }
    let mut j = 0usize;
    for &x in a {
        while j < b.len() && b[j] < x {
            j += 1;
        }
        if j >= b.len() || b[j] != x {
            return false;
        }
        j += 1;
    }
    true
}

/// `d \ {skip_d}` subset of `c \ {skip_c}` (both sorted ascending).
fn is_subset_skipping(d: &[i32], skip_d: i32, c: &[i32], skip_c: i32) -> bool {
    let mut j = 0usize;
    for &x in d {
        if x == skip_d {
            continue;
        }
        while j < c.len() && (c[j] < x || c[j] == skip_c) {
            j += 1;
        }
        if j >= c.len() || c[j] != x {
            return false;
        }
        j += 1;
    }
    true
}

fn propagate_units(clauses: &mut Vec<Vec<i32>>, assign: &mut [Option<bool>], units: &mut usize) -> bool {
    loop {
        let mut found: Option<i32> = None;
        for cl in clauses.iter() {
            if cl.len() == 1 {
                found = Some(cl[0]);
                break;
            }
            if cl.is_empty() {
                return false;
            }
        }
        let Some(lit) = found else { return true };
        let v = (lit.unsigned_abs() as usize) - 1;
        let val = lit > 0;
        if let Some(cur) = assign.get(v).copied().flatten() {
            if cur != val {
                return false;
            }
        }
        if let Some(slot) = assign.get_mut(v) {
            *slot = Some(val);
        }
        *units += 1;

        let mut next: Vec<Vec<i32>> = Vec::with_capacity(clauses.len());
        for cl in clauses.drain(..) {
            if cl.contains(&lit) {
                continue; // satisfied
            }
            if cl.contains(&-lit) {
                let mut c: Vec<i32> = cl.into_iter().filter(|&l| l != -lit).collect();
                if c.is_empty() {
                    return false;
                }
                c.sort_unstable();
                next.push(c);
            } else {
                next.push(cl);
            }
        }
        *clauses = next;
    }
}

fn eliminate_pure(clauses: &mut Vec<Vec<i32>>, assign: &mut [Option<bool>], n: usize) -> usize {
    let mut pos = vec![false; n];
    let mut neg = vec![false; n];
    for cl in clauses.iter() {
        for &l in cl {
            let v = (l.unsigned_abs() as usize) - 1;
            if v >= n {
                continue;
            }
            if l > 0 {
                pos[v] = true;
            } else {
                neg[v] = true;
            }
        }
    }
    let mut pure: Vec<(usize, bool)> = Vec::new();
    for v in 0..n {
        if !pos[v] && !neg[v] {
            continue;
        }
        if pos[v] && !neg[v] {
            pure.push((v, true));
        } else if neg[v] && !pos[v] {
            pure.push((v, false));
        }
    }
    if pure.is_empty() {
        return 0;
    }
    for &(v, val) in &pure {
        assign[v] = Some(val);
    }
    clauses.retain(|cl| {
        !cl.iter().any(|&l| {
            let v = (l.unsigned_abs() as usize) - 1;
            pure.iter()
                .any(|&(pv, val)| pv == v && (l > 0) == val)
        })
    });
    pure.len()
}

/// Stop test shared by every stage: budget exhausted or the caller cancelled.
#[inline]
fn stop(steps: u64, cancel: Option<&AtomicBool>) -> bool {
    steps > MAX_STEPS || cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false)
}

fn subsume(clauses: &mut Vec<Vec<i32>>, cancel: Option<&AtomicBool>, steps: &mut u64) -> usize {
    if clauses.len() > 60_000 {
        return 0;
    }
    let mut order: Vec<usize> = (0..clauses.len()).collect();
    order.sort_by_key(|&i| clauses[i].len());

    let mut buckets: HashMap<i32, Vec<usize>> = HashMap::new();
    let mut keep = vec![true; clauses.len()];
    let mut removed = 0usize;

    for &ci in &order {
        *steps += 1;
        if (*steps & 0x3f) == 0 && stop(*steps, cancel) {
            break;
        }
        if clauses[ci].is_empty() {
            continue;
        }
        let mut subsumed = false;
        'outer: for &l in clauses[ci].iter() {
            if let Some(cands) = buckets.get(&l) {
                for &di in cands {
                    if is_subset(&clauses[di], &clauses[ci]) {
                        subsumed = true;
                        break 'outer;
                    }
                }
            }
        }
        if subsumed {
            keep[ci] = false;
            removed += 1;
        } else if let Some(&min_lit) = clauses[ci].first() {
            buckets.entry(min_lit).or_default().push(ci);
        }
    }

    if removed > 0 {
        let mut idx = 0usize;
        clauses.retain(|_| {
            let k = keep[idx];
            idx += 1;
            k
        });
    }
    removed
}

fn self_subsume(
    clauses: &mut Vec<Vec<i32>>,
    cancel: Option<&AtomicBool>,
    steps: &mut u64,
) -> usize {
    let mut occ: HashMap<i32, Vec<usize>> = HashMap::new();
    for (i, cl) in clauses.iter().enumerate() {
        for &l in cl {
            occ.entry(l).or_default().push(i);
        }
    }

    let mut removed_lits = 0usize;
    for i in 0..clauses.len() {
        *steps += 1;
        if (*steps & 0x3f) == 0 && stop(*steps, cancel) {
            break;
        }
        if clauses[i].len() <= 1 {
            continue;
        }
        let cur = clauses[i].clone();
        let mut drop_lit: Option<i32> = None;
        'outer: for &l in cur.iter() {
            if let Some(cands) = occ.get(&-l) {
                for &j in cands {
                    if j == i {
                        continue;
                    }
                    if is_subset_skipping(&clauses[j], -l, &cur, l) {
                        drop_lit = Some(l);
                        break 'outer;
                    }
                }
            }
        }
        if let Some(l) = drop_lit {
            let nl: Vec<i32> = cur.into_iter().filter(|&x| x != l).collect();
            if nl.is_empty() {
                clauses[i] = nl;
                return removed_lits + 1;
            }
            removed_lits += 1;
            clauses[i] = nl;
        }
    }
    removed_lits
}

fn bounded_variable_elimination(
    clauses: &mut Vec<Vec<i32>>,
    report: &mut PreprocessReport,
    n: usize,
    cancel: Option<&AtomicBool>,
    steps: &mut u64,
) -> bool {
    let mut eliminated = vec![false; n];
    let mut changed = false;
    let mut elims = 0usize;

    'vars: for v in 0..n {
        if elims >= BVE_MAX_ELIMS {
            break;
        }
        *steps += clauses.len() as u64 + 1;
        if stop(*steps, cancel) {
            break;
        }
        let pos: Vec<usize> = clauses
            .iter()
            .enumerate()
            .filter(|(_, cl)| cl.contains(&((v + 1) as i32)))
            .map(|(i, _)| i)
            .collect();
        let neg: Vec<usize> = clauses
            .iter()
            .enumerate()
            .filter(|(_, cl)| cl.contains(&(-((v + 1) as i32))))
            .map(|(i, _)| i)
            .collect();
        let (p, q) = (pos.len(), neg.len());
        if p == 0 || q == 0 || p * q > BVE_MAX_PRODUCT || p * q > p + q {
            continue;
        }
        // Never touch clauses that carry a unit literal: those are shared state
        // for the unit-propagation pass.
        if pos
            .iter()
            .chain(neg.iter())
            .any(|&i| clauses[i].len() <= 1)
        {
            continue;
        }

        let mut resolvents: Vec<Vec<i32>> = Vec::with_capacity(p * q);
        for &pi in &pos {
            for &ni in &neg {
                let mut res: Vec<i32> = Vec::with_capacity(clauses[pi].len() + clauses[ni].len());
                let mut tautology = false;
                for &l in clauses[pi].iter().chain(clauses[ni].iter()) {
                    if l == (v + 1) as i32 || l == -((v + 1) as i32) {
                        continue;
                    }
                    if res.contains(&-l) {
                        tautology = true;
                        break;
                    }
                    if !res.contains(&l) {
                        res.push(l);
                    }
                }
                if tautology {
                    continue;
                }
                if res.len() > BVE_MAX_RESOLVENT_LEN {
                    continue 'vars;
                }
                res.sort_unstable();
                resolvents.push(res);
            }
        }
        if resolvents.len() > p + q {
            continue;
        }

        let mut removed: Vec<Vec<i32>> = Vec::with_capacity(p + q);
        let mut keep = vec![true; clauses.len()];
        for &i in pos.iter().chain(neg.iter()) {
            keep[i] = false;
            removed.push(clauses[i].clone());
        }
        let mut idx = 0usize;
        clauses.retain(|_| {
            let k = keep[idx];
            idx += 1;
            k
        });
        for r in resolvents {
            if !clauses.contains(&r) {
                clauses.push(r);
            }
        }

        eliminated[v] = true;
        report.bve_eliminated += 1;
        report.reconstruction.push((v, removed));
        elims += 1;
        changed = true;
    }

    changed
}

/// Run the Level-0 preprocessing pipeline.
pub fn preprocess(formula: &CnfFormula, allow_bve: bool) -> (CnfFormula, PreprocessReport) {
    preprocess_with(formula, allow_bve, None)
}

/// Same pipeline, but stoppable: every stage checks the cancel flag and a work
/// budget, so a solver that must answer a Cancel request stays responsive even
/// on adversarial instances.
pub fn preprocess_with(
    formula: &CnfFormula,
    allow_bve: bool,
    cancel: Option<&AtomicBool>,
) -> (CnfFormula, PreprocessReport) {
    let n = formula.num_vars;
    let mut report = PreprocessReport {
        clauses_before: formula.clauses.len(),
        vars_before: n,
        ..Default::default()
    };
    let mut assign: Vec<Option<bool>> = vec![None; n];

    let mut clauses: Vec<Vec<i32>> = Vec::with_capacity(formula.clauses.len());
    for raw in &formula.clauses {
        let mut lits: Vec<i32> = Vec::with_capacity(raw.len());
        let mut tautology = false;
        for &l in raw {
            if l == 0 {
                continue;
            }
            if lits.contains(&-l) {
                tautology = true;
                break;
            }
            if !lits.contains(&l) {
                lits.push(l);
            }
        }
        if tautology {
            continue;
        }
        lits.sort_unstable();
        clauses.push(lits);
    }

    if clauses.iter().any(|c| c.is_empty()) {
        report.unsat = true;
        report.clauses_after = 0;
        report.vars_after = 0;
        return (
            CnfFormula {
                num_vars: n,
                clauses: vec![Vec::new()],
            },
            report,
        );
    }

    let mut steps: u64 = 0;
    for _ in 0..MAX_ROUNDS {
        if stop(steps, cancel) {
            report.truncated = true;
            break;
        }
        if !propagate_units(&mut clauses, &mut assign, &mut report.unit_assignments) {
            report.unsat = true;
            clauses.clear();
            break;
        }
        let pure = eliminate_pure(&mut clauses, &mut assign, n);
        report.pure_literals += pure;
        let sub = subsume(&mut clauses, cancel, &mut steps);
        report.subsumed += sub;
        let ssr = self_subsume(&mut clauses, cancel, &mut steps);
        report.self_subsumed_literals += ssr;
        let mut bve_changed = false;
        if allow_bve {
            bve_changed =
                bounded_variable_elimination(&mut clauses, &mut report, n, cancel, &mut steps);
        }
        if stop(steps, cancel) {
            report.truncated = true;
            break;
        }
        if pure == 0 && sub == 0 && ssr == 0 && !bve_changed {
            break;
        }
    }

    if !report.unsat && !propagate_units(&mut clauses, &mut assign, &mut report.unit_assignments) {
        report.unsat = true;
        clauses.clear();
    }

    // Sanity guard: an empty clause vector with no unsat flag means every clause
    // was satisfied, which is fine (the CDCL core will extend the model).
    let mut used = vec![false; n];
    for cl in &clauses {
        for &l in cl {
            let v = (l.unsigned_abs() as usize) - 1;
            if v < n {
                used[v] = true;
            }
        }
    }
    report.assignments = assign
        .iter()
        .enumerate()
        .filter_map(|(v, b)| b.map(|val| (v, val)))
        .collect();
    report.vars_after = used.iter().filter(|&&u| u).count();
    report.clauses_after = clauses.len();
    if report.unsat {
        report.clauses_after = 0;
    }

    (
        CnfFormula {
            num_vars: n,
            clauses,
        },
        report,
    )
}
