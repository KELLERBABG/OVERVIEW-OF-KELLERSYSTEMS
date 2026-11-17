pub mod loops;
use crate::evm::parser::ParsedBytecode;
use crate::types::U256;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BasicBlock {
    pub id: BlockId,
    pub start_offset: usize,
    pub end_offset: usize,
    pub successors: Vec<BlockId>,
    pub is_function_entry: bool,
}
pub type BlockId = usize;
#[derive(Debug, Clone)]
pub struct ControlFlowGraph {
    pub blocks: BTreeMap<BlockId, BasicBlock>,
    pub entry_block: BlockId,
    pub reachable: BTreeSet<BlockId>,
    pub terminal_blocks: BTreeSet<BlockId>,
}
impl ControlFlowGraph {
    pub fn from_jump_dests(code_size: usize, jump_dests: &[usize]) -> Self {
        let mut starts = BTreeSet::from([0]);
        starts.extend(
            jump_dests
                .iter()
                .copied()
                .filter(|offset| *offset < code_size),
        );
        let offsets: Vec<_> = starts.into_iter().collect();
        let mut blocks = BTreeMap::new();
        for (id, start) in offsets.iter().enumerate() {
            blocks.insert(
                id,
                BasicBlock {
                    id,
                    start_offset: *start,
                    end_offset: offsets.get(id + 1).copied().unwrap_or(code_size),
                    successors: Vec::new(),
                    is_function_entry: false,
                },
            );
        }
        Self {
            blocks,
            entry_block: 0,
            reachable: BTreeSet::new(),
            terminal_blocks: BTreeSet::new(),
        }
    }
}
#[derive(Debug, Clone)]
pub struct ContractIR {
    pub bytecode: Vec<u8>,
    pub cfg: ControlFlowGraph,
    pub function_selectors: Vec<[u8; 4]>,
    pub metadata: ContractMetadata,
}
#[derive(Debug, Clone, Default)]
pub struct ContractMetadata {
    pub compiler_version: Option<String>,
    pub has_payable_fallback: bool,
    pub has_receive: bool,
}
pub fn build_ir(bytecode: &[u8]) -> ContractIR {
    let parsed = ParsedBytecode::parse(bytecode).unwrap();
    let mut starts = BTreeSet::from([0usize]);
    for instr in &parsed.instructions {
        if instr.instruction.is_jumpdest {
            starts.insert(instr.offset);
        }
        if instr.instruction.is_terminal || matches!(instr.instruction.opcode, 0x56 | 0x57) {
            let next = instr.offset + 1;
            if next < bytecode.len() {
                starts.insert(next);
            }
        }
    }
    let mut cfg =
        ControlFlowGraph::from_jump_dests(bytecode.len(), &starts.into_iter().collect::<Vec<_>>());
    let destinations: BTreeMap<_, _> = cfg
        .blocks
        .values()
        .map(|b| (b.start_offset, b.id))
        .collect();
    for block in cfg.blocks.values_mut() {
        let instructions: Vec<_> = parsed
            .instructions
            .iter()
            .filter(|i| i.offset >= block.start_offset && i.offset < block.end_offset)
            .collect();
        if let Some(last) = instructions.last() {
            let op = last.instruction.opcode;
            if last.instruction.is_terminal {
                cfg.terminal_blocks.insert(block.id);
            }
            if matches!(op, 0x56 | 0x57) {
                let target = instructions
                    .iter()
                    .rev()
                    .nth(1)
                    .and_then(|i| i.push_data.as_ref())
                    .and_then(|data| {
                        let mut bytes = [0; 32];
                        bytes[32 - data.len()..].copy_from_slice(data);
                        U256::from_be_bytes(&bytes).as_usize()
                    });
                if let Some(target) = target {
                    if parsed.is_valid_jumpdest(target) {
                        if let Some(id) = destinations.get(&target) {
                            block.successors.push(*id);
                        }
                    }
                } else {
                    block.successors.extend(
                        parsed
                            .jump_dests
                            .iter()
                            .filter_map(|d| destinations.get(d))
                            .copied(),
                    );
                }
            }
            if !last.instruction.is_terminal && op != 0x56 {
                if let Some(next) = destinations.get(&block.end_offset) {
                    block.successors.push(*next);
                }
            }
            block.successors.sort();
            block.successors.dedup();
        }
    }
    let mut pending = vec![0];
    while let Some(id) = pending.pop() {
        if cfg.reachable.insert(id) {
            pending.extend(&cfg.blocks[&id].successors);
        }
    }
    let mut selectors = Vec::new();
    for window in parsed.instructions.windows(2) {
        if window[0].instruction.opcode == 0x63 && window[1].instruction.opcode == 0x14 {
            selectors.push(
                window[0]
                    .push_data
                    .as_ref()
                    .unwrap()
                    .as_slice()
                    .try_into()
                    .unwrap(),
            );
        }
    }
    selectors.sort();
    selectors.dedup();
    ContractIR {
        bytecode: bytecode.to_vec(),
        cfg,
        function_selectors: selectors,
        metadata: Default::default(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_ir() {
        assert_eq!(build_ir(&[]).cfg.blocks.len(), 1);
    }
    #[test]
    fn selectors_only_from_instructions() {
        assert!(build_ir(&[0x63, 0xa9, 0x05, 0x9c, 0xbb])
            .function_selectors
            .is_empty());
        assert_eq!(
            build_ir(&[0x63, 0xa9, 0x05, 0x9c, 0xbb, 0x14]).function_selectors,
            vec![[0xa9, 0x05, 0x9c, 0xbb]]
        );
    }
}
