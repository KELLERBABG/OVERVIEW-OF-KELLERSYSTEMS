//! Instruction-aligned EVM disassembly for human-readable witness explanations.
//!
//! Renders bytecode into mnemonic lines with resolved PUSH immediates so a
//! finding's witness path can be shown as the actual instructions executed,
//! rather than raw program-counter numbers.

use crate::evm::parser::ParsedBytecode;
use serde::Serialize;

/// One disassembled instruction at a known program counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DisasmLine {
    pub pc: usize,
    pub mnemonic: String,
    pub operand: Option<String>,
}

impl DisasmLine {
    pub fn render(&self) -> String {
        match &self.operand {
            Some(operand) => format!("{} {operand}", self.mnemonic),
            None => self.mnemonic.clone(),
        }
    }
}

/// Disassemble bytecode into instruction-aligned lines. PUSH immediates are
/// rendered as hex operands and never mistaken for separate instructions.
pub fn disassemble(bytecode: &[u8]) -> Vec<DisasmLine> {
    let parsed = match ParsedBytecode::parse(bytecode) {
        Ok(parsed) => parsed,
        Err(_) => return Vec::new(),
    };
    parsed
        .instructions
        .iter()
        .map(|inst| DisasmLine {
            pc: inst.offset,
            mnemonic: inst.instruction.name.to_string(),
            operand: inst
                .push_data
                .as_ref()
                .map(|data| format!("0x{}", hex::encode(data))),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disassemble_renders_mnemonics_and_push_immediates() {
        let lines = disassemble(&[0x60, 0x42, 0x60, 0x00, 0x52, 0x00]);
        let rendered: Vec<(usize, String)> = lines.iter().map(|l| (l.pc, l.render())).collect();
        assert_eq!(
            rendered,
            vec![
                (0, "PUSH1 0x42".to_string()),
                (2, "PUSH1 0x00".to_string()),
                (4, "MSTORE".to_string()),
                (5, "STOP".to_string()),
            ]
        );
    }

    #[test]
    fn disassemble_aligns_past_push_data_and_marks_invalid() {
        let lines = disassemble(&[0x60, 0x5b, 0xfe]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].pc, 0);
        assert_eq!(lines[0].render(), "PUSH1 0x5b");
        assert_eq!(lines[1].pc, 2);
        assert_eq!(lines[1].mnemonic, "INVALID");
    }
}
