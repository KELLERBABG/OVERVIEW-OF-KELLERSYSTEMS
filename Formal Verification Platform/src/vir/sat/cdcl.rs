use super::{
    cnf::CnfFormula,
    drat::verify_rup_proof,
    preprocess::{preprocess, PreprocessReport},
    SolveResult, SolveStatus,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

pub struct CdclSolver {
    record_proof: bool,
    /// Level-0 preprocessing (subsumption / SSR / BVE / pure literals).
    /// It rewrites the clause set, so it stays off whenever a RUP proof of the
    /// *original* formula is required; `without_proof()` turns it on.
    preprocess: bool,
    /// Reported name, so the proof and fast variants stay distinguishable.
    label: &'static str,
}

impl Default for CdclSolver {
    fn default() -> Self {
        Self::new()
    }
}

impl CdclSolver {
    /// Proof mode: records a RUP refutation of the original clause set, which
    /// means the clause-rewriting preprocessor must stay off.
    pub fn new() -> Self {
        Self {
            record_proof: true,
            preprocess: false,
            label: "keller-sat (CDCL+Heap+LBD+RUP)",
        }
    }

    /// Fast mode: no RUP proof is recorded, so the Level-0 preprocessor is on.
    pub fn without_proof() -> Self {
        Self {
            record_proof: false,
            preprocess: true,
            label: "keller-sat (CDCL+Preprocess)",
        }
    }

    pub fn name(&self) -> &'static str {
        self.label
    }
}

struct Clause {
    lits: Vec<usize>,
    learnt: bool,
    lbd: usize,
    deleted: bool,
}

/// Binary max-heap indexed by variable ID for O(log n) VSIDS selection & bumps.
/// Shared with the Tier 9 experimental engine, which grows it when fresh
/// Extended-Resolution variables are allocated.
pub(crate) struct VsidsHeap {
    heap: Vec<usize>,
    pos: Vec<Option<usize>>,
}

impl VsidsHeap {
    pub(crate) fn new(n: usize) -> Self {
        let mut h = Self {
            heap: Vec::with_capacity(n),
            pos: vec![None; n],
        };
        for v in 0..n {
            h.pos[v] = Some(v);
            h.heap.push(v);
        }
        h
    }

    #[inline]
    fn sift_up(&mut self, mut idx: usize, activity: &[f64]) {
        let v = self.heap[idx];
        let act = activity[v];
        while idx > 0 {
            let parent = (idx - 1) >> 1;
            let pv = self.heap[parent];
            if act > activity[pv] {
                self.heap[idx] = pv;
                self.pos[pv] = Some(idx);
                idx = parent;
            } else {
                break;
            }
        }
        self.heap[idx] = v;
        self.pos[v] = Some(idx);
    }

    #[inline]
    fn sift_down(&mut self, mut idx: usize, activity: &[f64]) {
        let len = self.heap.len();
        let v = self.heap[idx];
        let act = activity[v];
        loop {
            let left = (idx << 1) + 1;
            if left >= len {
                break;
            }
            let right = left + 1;
            let best_child = if right < len && activity[self.heap[right]] > activity[self.heap[left]]
            {
                right
            } else {
                left
            };
            let cv = self.heap[best_child];
            if activity[cv] > act {
                self.heap[idx] = cv;
                self.pos[cv] = Some(idx);
                idx = best_child;
            } else {
                break;
            }
        }
        self.heap[idx] = v;
        self.pos[v] = Some(idx);
    }

    /// Grow the heap so that variables `0..new_n` are addressable.
    /// Fresh Extended-Resolution variables are pushed live in O(log n).
    #[allow(dead_code)]
    pub(crate) fn grow(&mut self, new_n: usize, activity: &[f64]) {
        if new_n <= self.pos.len() {
            return;
        }
        let old = self.pos.len();
        self.pos.resize(new_n, None);
        self.heap.reserve(new_n - old);
        for v in old..new_n {
            self.insert(v, activity);
        }
    }

    #[inline]
    pub(crate) fn insert(&mut self, v: usize, activity: &[f64]) {
        if self.pos[v].is_some() {
            return;
        }
        let idx = self.heap.len();
        self.heap.push(v);
        self.pos[v] = Some(idx);
        self.sift_up(idx, activity);
    }

    #[inline]
    pub(crate) fn bump(&mut self, v: usize, activity: &[f64]) {
        if let Some(idx) = self.pos[v] {
            self.sift_up(idx, activity);
        }
    }

    #[inline]
    pub(crate) fn pop_max(&mut self, activity: &[f64]) -> Option<usize> {
        if self.heap.is_empty() {
            return None;
        }
        let top = self.heap[0];
        self.pos[top] = None;
        let last = self.heap.pop().unwrap();
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.pos[last] = Some(0);
            self.sift_down(0, activity);
        }
        Some(top)
    }

    pub(crate) fn rebuild(&mut self, activity: &[f64]) {
        let len = self.heap.len();
        for i in (0..len / 2).rev() {
            self.sift_down(i, activity);
        }
    }
}

pub(crate) fn luby(y: u64, x: u64) -> u64 {
    let mut size: u64 = 1;
    let mut seq: u64 = 0;
    while size < x + 1 {
        seq += 1;
        size = 2 * size + 1;
    }
    let mut cur_x = x;
    let mut cur_size = size;
    let mut cur_seq = seq;
    while cur_size - 1 != cur_x {
        cur_size = (cur_size - 1) >> 1;
        cur_seq -= 1;
        cur_x %= cur_size;
    }
    y.saturating_pow(cur_seq as u32)
}

#[inline]
fn lit_to_dimacs(lit: usize) -> i32 {
    let v = (lit >> 1) as i32 + 1;
    if (lit & 1) == 1 {
        -v
    } else {
        v
    }
}

impl CdclSolver {
    pub fn solve(&mut self, formula: &CnfFormula, cancel: Arc<AtomicBool>) -> SolveResult {
        let res = self.solve_inner(formula, cancel.clone(), self.preprocess);
        // A model of the reduced formula is extended back to the original one by
        // `PreprocessReport::reconstruct`. If that extension ever fails we re-solve
        // the untouched clause set, so the reported answer can never be wrong.
        if self.preprocess && matches!(res.status, SolveStatus::Sat(_)) && !res.verified {
            return self.solve_inner(formula, cancel, false);
        }
        res
    }

    fn solve_inner(
        &mut self,
        formula: &CnfFormula,
        cancel: Arc<AtomicBool>,
        use_preprocess: bool,
    ) -> SolveResult {
        let start = Instant::now();
        let original = formula;
        let (mut work, pre) = if use_preprocess {
            preprocess(formula, true)
        } else {
            (formula.clone(), PreprocessReport::default())
        };
        if pre.unsat {
            let elapsed_ns = start.elapsed().as_nanos();
            return SolveResult {
                solver_name: self.name().to_string(),
                status: SolveStatus::Unsat,
                elapsed_ns,
                decisions: 0,
                propagations: pre.unit_assignments as u64,
                conflicts: 1,
                learned_clauses: 0,
                verified: false,
            };
        }
        // Re-inject the level-0 assignments as units so the model stays correct.
        for (v, b) in &pre.assignments {
            work.clauses
                .push(vec![if *b { (*v + 1) as i32 } else { -((*v + 1) as i32) }]);
        }
        let formula = &work;
        let n = formula.num_vars;

        let mut assign: Vec<Option<bool>> = vec![None; n];
        let mut level: Vec<usize> = vec![0; n];
        let mut reason: Vec<Option<usize>> = vec![None; n];
        let mut saved_phase: Vec<bool> = vec![false; n];

        let mut trail: Vec<usize> = Vec::with_capacity(n);
        let mut trail_lim: Vec<usize> = Vec::new();
        let mut qhead: usize = 0;

        let mut clauses: Vec<Clause> = Vec::with_capacity(formula.clauses.len() + 256);
        let mut watches: Vec<Vec<usize>> = vec![Vec::new(); n * 2];
        let mut activity: Vec<f64> = vec![0.0; n];
        let mut var_inc: f64 = 1.0;
        let mut heap = VsidsHeap::new(n);

        let mut proof_trace: Vec<Vec<i32>> = Vec::new();

        let mut decisions: u64 = 0;
        let mut propagations: u64 = 0;
        let mut conflicts: u64 = 0;
        let mut learned_clauses: u64 = 0;
        let mut active_learnt: usize = 0;
        let mut learnt_limit: usize = (formula.clauses.len() / 2).max(2000);

        let lit_val = |assign: &[Option<bool>], lit: usize| -> Option<bool> {
            let v = lit >> 1;
            let is_neg = (lit & 1) == 1;
            assign[v].map(|b| b ^ is_neg)
        };

        let enqueue = |assign: &mut [Option<bool>],
                       level: &mut [usize],
                       reason: &mut [Option<usize>],
                       trail: &mut Vec<usize>,
                       lit: usize,
                       lvl: usize,
                       rsn: Option<usize>|
         -> bool {
            let v = lit >> 1;
            let val = (lit & 1) == 0;
            match assign[v] {
                Some(cur) => cur == val,
                None => {
                    assign[v] = Some(val);
                    level[v] = lvl;
                    reason[v] = rsn;
                    trail.push(lit);
                    true
                }
            }
        };

        // Copied out so the closure never borrows `self` while the search holds
        // mutable state.
        let label = self.label;
        let finalize_unsat = |formula: &CnfFormula,
                              record_proof: bool,
                              proof_trace: &mut Vec<Vec<i32>>,
                              start: Instant,
                              decisions: u64,
                              propagations: u64,
                              conflicts: u64,
                              learned_clauses: u64|
         -> SolveResult {
            let verified = if record_proof {
                proof_trace.push(Vec::new());
                verify_rup_proof(formula, proof_trace, &cancel)
            } else {
                false
            };
            let elapsed_ns = start.elapsed().as_nanos();
            SolveResult {
                solver_name: label.to_string(),
                status: SolveStatus::Unsat,
                elapsed_ns,
                decisions,
                propagations,
                conflicts,
                learned_clauses,
                verified,
            }
        };

        // Load original clauses
        for raw_cl in &formula.clauses {
            let mut lits: Vec<usize> = Vec::with_capacity(raw_cl.len());
            let mut tautology = false;
            for &raw in raw_cl {
                if raw == 0 {
                    continue;
                }
                let v = (raw.unsigned_abs() as usize) - 1;
                let lit = 2 * v + if raw < 0 { 1 } else { 0 };
                if lits.contains(&(lit ^ 1)) {
                    tautology = true;
                    break;
                }
                if !lits.contains(&lit) {
                    lits.push(lit);
                }
            }
            if tautology {
                continue;
            }
            if lits.is_empty() {
                return finalize_unsat(
                    formula,
                    self.record_proof,
                    &mut proof_trace,
                    start,
                    0,
                    0,
                    1,
                    0,
                );
            }
            if lits.len() == 1 {
                if !enqueue(
                    &mut assign,
                    &mut level,
                    &mut reason,
                    &mut trail,
                    lits[0],
                    0,
                    None,
                ) {
                    return finalize_unsat(
                        formula,
                        self.record_proof,
                        &mut proof_trace,
                        start,
                        0,
                        propagations,
                        1,
                        0,
                    );
                }
                propagations += 1;
                continue;
            }
            let cid = clauses.len();
            watches[lits[0]].push(cid);
            watches[lits[1]].push(cid);
            for &l in &lits {
                activity[l >> 1] += 1.0;
            }
            clauses.push(Clause {
                lits,
                learnt: false,
                lbd: 0,
                deleted: false,
            });
        }
        heap.rebuild(&activity);

        let propagate = |assign: &mut [Option<bool>],
                         level: &mut [usize],
                         reason: &mut [Option<usize>],
                         trail: &mut Vec<usize>,
                         qhead: &mut usize,
                         clauses: &mut [Clause],
                         watches: &mut [Vec<usize>],
                         cur_level: usize,
                         propagations: &mut u64|
         -> Option<usize> {
            while *qhead < trail.len() {
                let p = trail[*qhead];
                *qhead += 1;
                let false_lit = p ^ 1;

                let mut i = 0;
                while i < watches[false_lit].len() {
                    let cid = watches[false_lit][i];
                    if clauses[cid].deleted {
                        watches[false_lit].swap_remove(i);
                        continue;
                    }
                    let cl = &mut clauses[cid].lits;
                    if cl[0] == false_lit {
                        cl.swap(0, 1);
                    }
                    let first = cl[0];
                    if lit_val(assign, first) == Some(true) {
                        i += 1;
                        continue;
                    }

                    let mut found_replacement = false;
                    for k in 2..cl.len() {
                        if lit_val(assign, cl[k]) != Some(false) {
                            cl.swap(1, k);
                            let new_watch = cl[1];
                            watches[false_lit].swap_remove(i);
                            watches[new_watch].push(cid);
                            found_replacement = true;
                            break;
                        }
                    }
                    if found_replacement {
                        continue;
                    }

                    i += 1;
                    if lit_val(assign, first) == Some(false) {
                        return Some(cid);
                    } else if enqueue(assign, level, reason, trail, first, cur_level, Some(cid)) {
                        *propagations += 1;
                    }
                }
            }
            None
        };

        let backjump = |target_level: usize,
                        trail_lim: &mut Vec<usize>,
                        trail: &mut Vec<usize>,
                        assign: &mut [Option<bool>],
                        reason: &mut [Option<usize>],
                        saved_phase: &mut [bool],
                        heap: &mut VsidsHeap,
                        activity: &[f64],
                        qhead: &mut usize| {
            if trail_lim.len() > target_level {
                let target_len = trail_lim[target_level];
                while trail.len() > target_len {
                    let l = trail.pop().unwrap();
                    let v = l >> 1;
                    if let Some(b) = assign[v] {
                        saved_phase[v] = b;
                    }
                    assign[v] = None;
                    reason[v] = None;
                    heap.insert(v, activity);
                }
                trail_lim.truncate(target_level);
                *qhead = trail.len();
            }
        };

        let mut restart_idx: u64 = 0;
        let mut conflicts_since_restart: u64 = 0;
        let mut restart_limit: u64 = luby(2, restart_idx) * 100;
        let mut seen = vec![false; n];

        let mut lbd_stamp = vec![0u64; n + 2];
        let mut stamp_id = 0u64;

        loop {
            if cancel.load(Ordering::Relaxed) {
                let elapsed_ns = start.elapsed().as_nanos();
                return SolveResult {
                    solver_name: self.name().to_string(),
                    status: SolveStatus::Cancelled,
                    elapsed_ns,
                    decisions,
                    propagations,
                    conflicts,
                    learned_clauses,
                    verified: false,
                };
            }

            let cur_level = trail_lim.len();
            if let Some(conflict_cid) = propagate(
                &mut assign,
                &mut level,
                &mut reason,
                &mut trail,
                &mut qhead,
                &mut clauses,
                &mut watches,
                cur_level,
                &mut propagations,
            ) {
                conflicts += 1;
                conflicts_since_restart += 1;

                if cur_level == 0 {
                    return finalize_unsat(
                        formula,
                        self.record_proof,
                        &mut proof_trace,
                        start,
                        decisions,
                        propagations,
                        conflicts,
                        learned_clauses,
                    );
                }

                // 1-UIP Conflict Analysis
                seen.fill(false);
                let mut learnt: Vec<usize> = vec![0];
                let mut counter: usize = 0;
                let mut p: Option<usize> = None;
                let mut idx = trail.len();
                let mut cl_idx = conflict_cid;

                loop {
                    for &q in &clauses[cl_idx].lits {
                        if p.is_some() && q == p.unwrap() {
                            continue;
                        }
                        let v = q >> 1;
                        if !seen[v] && level[v] > 0 {
                            seen[v] = true;
                            activity[v] += var_inc;
                            if activity[v] > 1e100 {
                                for a in &mut activity {
                                    *a *= 1e-100;
                                }
                                var_inc *= 1e-100;
                            }
                            heap.bump(v, &activity);
                            if level[v] >= cur_level {
                                counter += 1;
                            } else {
                                learnt.push(q);
                            }
                        }
                    }

                    loop {
                        idx -= 1;
                        let candidate = trail[idx];
                        if seen[candidate >> 1] {
                            p = Some(candidate);
                            break;
                        }
                    }
                    let uip_lit = p.unwrap();
                    seen[uip_lit >> 1] = false;
                    counter -= 1;
                    if counter == 0 {
                        break;
                    }
                    cl_idx = reason[uip_lit >> 1].expect("Decision literal reached before 1-UIP");
                }

                let asserting_lit = p.unwrap() ^ 1;
                learnt[0] = asserting_lit;
                var_inc /= 0.95;

                // 1-step Learned-Clause Minimization (self-subsuming resolution).
                // A literal may only be dropped when its whole reason clause is
                // covered by the *final* learnt clause (`seen` plus the asserting
                // literal) or by level-0 facts. Testing every variable visited
                // during the resolution instead would delete literals that are
                // not implied, which breaks the RUP proof.
                let uip_var = learnt[0] >> 1;
                let mut write = 1usize;
                for read in 1..learnt.len() {
                    let lit = learnt[read];
                    let v = lit >> 1;
                    let mut redundant = false;
                    if let Some(rcid) = reason[v] {
                        redundant = clauses[rcid].lits.iter().all(|&r| {
                            let rv = r >> 1;
                            rv == v || level[rv] == 0 || seen[rv] || rv == uip_var
                        });
                    }
                    if !redundant {
                        learnt[write] = lit;
                        write += 1;
                    }
                }
                learnt.truncate(write);

                // Compute LBD (Literal Block Distance)
                stamp_id += 1;
                let mut lbd = 1usize; // asserting lit level
                for &lit in &learnt[1..] {
                    let lvl = level[lit >> 1];
                    if lbd_stamp[lvl] != stamp_id {
                        lbd_stamp[lvl] = stamp_id;
                        lbd += 1;
                    }
                }

                // Log RUP proof step
                if self.record_proof {
                    proof_trace.push(learnt.iter().map(|&l| lit_to_dimacs(l)).collect());
                }

                // Non-chronological backjump level
                let bj_level = if learnt.len() == 1 {
                    0
                } else {
                    let mut max_i = 1;
                    let mut max_lvl = level[learnt[1] >> 1];
                    for i in 2..learnt.len() {
                        let l = level[learnt[i] >> 1];
                        if l > max_lvl {
                            max_lvl = l;
                            max_i = i;
                        }
                    }
                    learnt.swap(1, max_i);
                    max_lvl
                };

                backjump(
                    bj_level,
                    &mut trail_lim,
                    &mut trail,
                    &mut assign,
                    &mut reason,
                    &mut saved_phase,
                    &mut heap,
                    &activity,
                    &mut qhead,
                );

                learned_clauses += 1;
                if learnt.len() == 1 {
                    enqueue(
                        &mut assign,
                        &mut level,
                        &mut reason,
                        &mut trail,
                        asserting_lit,
                        0,
                        None,
                    );
                } else {
                    let new_cid = clauses.len();
                    watches[learnt[0]].push(new_cid);
                    watches[learnt[1]].push(new_cid);
                    clauses.push(Clause {
                        lits: learnt,
                        learnt: true,
                        lbd,
                        deleted: false,
                    });
                    active_learnt += 1;
                    enqueue(
                        &mut assign,
                        &mut level,
                        &mut reason,
                        &mut trail,
                        asserting_lit,
                        bj_level,
                        Some(new_cid),
                    );
                }
                propagations += 1;

                // LBD Learned Clause DB Reduction
                if active_learnt > learnt_limit {
                    let mut locked = vec![false; clauses.len()];
                    for &rsn in &reason {
                        if let Some(cid) = rsn {
                            locked[cid] = true;
                        }
                    }
                    let mut candidates: Vec<(usize, usize, usize)> = clauses
                        .iter()
                        .enumerate()
                        .filter(|&(cid, c)| c.learnt && !c.deleted && !locked[cid] && c.lbd > 2)
                        .map(|(cid, c)| (c.lbd, c.lits.len(), cid))
                        .collect();
                    // Delete worst half (highest LBD, longest length)
                    candidates.sort_unstable_by(|a, b| b.cmp(a));
                    let remove_count = candidates.len() / 2;
                    for &(_, _, cid) in candidates.iter().take(remove_count) {
                        clauses[cid].deleted = true;
                        clauses[cid].lits.clear();
                        active_learnt = active_learnt.saturating_sub(1);
                    }
                    learnt_limit = ((learnt_limit as f64) * 1.15) as usize;
                }

                // Luby Restart
                if conflicts_since_restart >= restart_limit {
                    conflicts_since_restart = 0;
                    restart_idx += 1;
                    restart_limit = luby(2, restart_idx) * 100;
                    backjump(
                        0,
                        &mut trail_lim,
                        &mut trail,
                        &mut assign,
                        &mut reason,
                        &mut saved_phase,
                        &mut heap,
                        &activity,
                        &mut qhead,
                    );
                }
            } else {
                // Pick next unassigned variable from VSIDS binary heap
                let mut chosen = None;
                while let Some(v) = heap.pop_max(&activity) {
                    if assign[v].is_none() {
                        chosen = Some(v);
                        break;
                    }
                }

                let Some(var) = chosen else {
                    let mut final_assign: Vec<bool> = assign.iter().map(|x| x.unwrap_or(false)).collect();
                    pre.reconstruct(&mut final_assign);
                    let verified = original.verify(&final_assign);
                    let elapsed_ns = start.elapsed().as_nanos();
                    return SolveResult {
                        solver_name: self.name().to_string(),
                        status: SolveStatus::Sat(final_assign),
                        elapsed_ns,
                        decisions,
                        propagations,
                        conflicts,
                        learned_clauses,
                        verified,
                    };
                };

                trail_lim.push(trail.len());
                decisions += 1;
                let lit = 2 * var + if saved_phase[var] { 0 } else { 1 };
                enqueue(
                    &mut assign,
                    &mut level,
                    &mut reason,
                    &mut trail,
                    lit,
                    trail_lim.len(),
                    None,
                );
            }
        }
    }
}
