//! Audit baselines for strict regression gating (Pillar 5: symex-ci).
//!
//! A baseline records findings a team has explicitly accepted. The audit gate
//! fails when a analysis produces a finding that is not in the baseline. Passing
//! the gate means "no new finding relative to the baseline", never a proof of
//! global safety.

use crate::vulnerabilities::{Severity, Vulnerability};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Keccak256};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BaselineEntry {
    pub fingerprint: String,
    pub name: String,
    pub pc: usize,
    pub severity: Severity,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Baseline {
    pub version: u32,
    pub contract_hash: String,
    pub accepted: Vec<BaselineEntry>,
}

/// Stable per-rule, per-location identity used to match findings across runs.
pub fn fingerprint(vulnerability: &Vulnerability) -> String {
    format!("{}:pc{}", vulnerability.name, vulnerability.pc)
}

pub fn contract_hash(bytecode: &[u8]) -> String {
    let mut hasher = Keccak256::new();
    hasher.update(bytecode);
    hex::encode(hasher.finalize())
}

impl Baseline {
    pub fn from_findings(bytecode: &[u8], findings: &[Vulnerability]) -> Self {
        let mut accepted: Vec<BaselineEntry> = findings
            .iter()
            .map(|v| BaselineEntry {
                fingerprint: fingerprint(v),
                name: v.name.clone(),
                pc: v.pc,
                severity: v.severity,
            })
            .collect();
        accepted.sort_by(|a, b| a.fingerprint.cmp(&b.fingerprint));
        accepted.dedup_by(|a, b| a.fingerprint == b.fingerprint);
        Self {
            version: 1,
            contract_hash: contract_hash(bytecode),
            accepted,
        }
    }
    pub fn accepts(&self, vulnerability: &Vulnerability) -> bool {
        let target = fingerprint(vulnerability);
        self.accepted.iter().any(|e| e.fingerprint == target)
    }
    pub fn new_findings<'a>(&self, findings: &'a [Vulnerability]) -> Vec<&'a Vulnerability> {
        findings.iter().filter(|v| !self.accepts(v)).collect()
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let baseline: Self =
            serde_json::from_str(text).map_err(|e| format!("Invalid baseline: {e}"))?;
        if baseline.version != 1 {
            return Err(format!("Unsupported baseline version {}", baseline.version));
        }
        Ok(baseline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vulnerabilities::Vulnerability;

    fn finding(name: &str, pc: usize) -> Vulnerability {
        Vulnerability {
            name: name.into(),
            severity: Severity::High,
            description: String::new(),
            location: format!("pc {pc}"),
            swc_id: None,
            remediation: None,
            pc,
            evidence: String::new(),
            model: Vec::new(),
            trace: Vec::new(),
            call_results: Vec::new(),
            observation: None,
            max_steps: 1,
        }
    }

    #[test]
    fn fingerprint_is_stable_and_location_sensitive() {
        assert_eq!(fingerprint(&finding("Reentrancy", 11)), "Reentrancy:pc11");
        assert_ne!(
            fingerprint(&finding("Reentrancy", 11)),
            fingerprint(&finding("Reentrancy", 12))
        );
    }

    #[test]
    fn baseline_accepts_recorded_and_rejects_new() {
        let findings = vec![
            finding("Reentrancy", 11),
            finding("Unchecked Call Return", 11),
        ];
        let baseline = Baseline::from_findings(&[0x00], &findings);
        assert!(baseline.new_findings(&findings).is_empty());
        let mut extended = findings.clone();
        extended.push(finding("Read-Only Reentrancy", 26));
        let new = baseline.new_findings(&extended);
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].name, "Read-Only Reentrancy");
    }

    #[test]
    fn baseline_deduplicates_and_round_trips() {
        let findings = vec![finding("Reentrancy", 11), finding("Reentrancy", 11)];
        let baseline = Baseline::from_findings(&[0x60, 0x00], &findings);
        assert_eq!(baseline.accepted.len(), 1);
        let text = serde_json::to_string(&baseline).unwrap();
        let parsed = Baseline::parse(&text).unwrap();
        assert_eq!(parsed.accepted, baseline.accepted);
        assert_eq!(parsed.contract_hash, contract_hash(&[0x60, 0x00]));
    }

    #[test]
    fn parse_rejects_unknown_version_and_garbage() {
        assert!(Baseline::parse("{\"version\":2,\"contract_hash\":\"\",\"accepted\":[]}").is_err());
        assert!(Baseline::parse("not json").is_err());
    }
}
