//! DIMACS CNF representation and standalone witness verifier.
//!
//! Extracted from `PeqNP` (`sat_workbench`). Dependency-free (`std` + `serde`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CnfFormula {
    pub num_vars: usize,
    pub clauses: Vec<Vec<i32>>,
}

impl CnfFormula {
    pub fn new(num_vars: usize, clauses: Vec<Vec<i32>>) -> Self {
        Self { num_vars, clauses }
    }

    /// Parse a DIMACS CNF string (`p cnf <vars> <clauses>` followed by 0-terminated clauses).
    pub fn parse_dimacs(input: &str) -> Result<Self, String> {
        let mut num_vars = 0usize;
        let mut clauses: Vec<Vec<i32>> = Vec::new();
        let mut current: Vec<i32> = Vec::new();
        let mut saw_header = false;

        for line in input.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('c') {
                continue;
            }
            if t.starts_with('%') {
                break;
            }
            if t.starts_with("p ") {
                let parts: Vec<&str> = t.split_whitespace().collect();
                if parts.len() < 4 || parts[1] != "cnf" {
                    return Err(format!("invalid DIMACS header: `{t}`"));
                }
                num_vars = parts[2]
                    .parse::<usize>()
                    .map_err(|e| format!("invalid variable count `{}`: {e}", parts[2]))?;
                saw_header = true;
                continue;
            }
            for tok in t.split_whitespace() {
                let lit = tok
                    .parse::<i32>()
                    .map_err(|e| format!("invalid literal `{tok}`: {e}"))?;
                if lit == 0 {
                    clauses.push(std::mem::take(&mut current));
                } else {
                    let v = lit.unsigned_abs() as usize;
                    if !saw_header && v > num_vars {
                        num_vars = v;
                    }
                    if saw_header && v > num_vars {
                        return Err(format!(
                            "literal `{lit}` exceeds declared num_vars {num_vars}"
                        ));
                    }
                    current.push(lit);
                }
            }
        }
        if !current.is_empty() {
            clauses.push(current);
        }
        Ok(Self { num_vars, clauses })
    }

    /// Serialize to DIMACS CNF format.
    pub fn to_dimacs(&self) -> String {
        let mut out = format!("p cnf {} {}\n", self.num_vars, self.clauses.len());
        for cl in &self.clauses {
            for &lit in cl {
                out.push_str(&format!("{lit} "));
            }
            out.push_str("0\n");
        }
        out
    }

    /// Standalone mandatory SAT witness verifier.
    pub fn verify(&self, assignment: &[bool]) -> bool {
        if assignment.len() < self.num_vars {
            return false;
        }
        for cl in &self.clauses {
            let mut satisfied = false;
            for &lit in cl {
                if lit == 0 {
                    continue;
                }
                let var = lit.unsigned_abs() as usize;
                if var == 0 || var > self.num_vars {
                    return false;
                }
                let val = assignment[var - 1];
                if (lit > 0 && val) || (lit < 0 && !val) {
                    satisfied = true;
                    break;
                }
            }
            if !satisfied {
                return false;
            }
        }
        true
    }

    /// Return 0-based indices of clauses falsified by `assignment`.
    pub fn broken_clauses(&self, assignment: &[bool]) -> Vec<usize> {
        let mut broken = Vec::new();
        for (idx, cl) in self.clauses.iter().enumerate() {
            let mut satisfied = false;
            for &lit in cl {
                let var = lit.unsigned_abs() as usize;
                if var > 0 && var <= assignment.len() {
                    let val = assignment[var - 1];
                    if (lit > 0 && val) || (lit < 0 && !val) {
                        satisfied = true;
                        break;
                    }
                }
            }
            if !satisfied {
                broken.push(idx);
            }
        }
        broken
    }
}
