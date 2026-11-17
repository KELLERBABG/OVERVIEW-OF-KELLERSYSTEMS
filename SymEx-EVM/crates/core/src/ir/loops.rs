//! Structural loop detection on the control-flow graph.
//!
//! Implements Tarjan strongly-connected components, iterative dominator
//! dataflow, and natural-loop extraction (masterplan Pillar 1: loop-header
//! recognition). These are general graph algorithms over [`ControlFlowGraph`]
//! successors — independent of any instruction schema — so they recognize loop
//! headers even when trace-based unrolling is bounded or cut off.

use super::{BlockId, ControlFlowGraph};
use std::collections::{BTreeMap, BTreeSet};

/// A natural loop: a header block that dominates a back-edge latch, plus every
/// block that reaches the latch without passing through the header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopRegion {
    /// The loop header (back-edge target that dominates the latch).
    pub header: BlockId,
    /// All blocks belonging to the natural loop (includes the header).
    pub blocks: BTreeSet<BlockId>,
    /// Back-edges `(latch, header)` whose natural loop this is.
    pub back_edges: Vec<(BlockId, BlockId)>,
}

fn predecessors(cfg: &ControlFlowGraph) -> BTreeMap<BlockId, Vec<BlockId>> {
    let mut preds: BTreeMap<BlockId, Vec<BlockId>> = BTreeMap::new();
    for &node in &cfg.reachable {
        preds.entry(node).or_default();
    }
    for &node in &cfg.reachable {
        for &succ in &cfg.blocks[&node].successors {
            if cfg.reachable.contains(&succ) {
                preds.entry(succ).or_default().push(node);
            }
        }
    }
    for list in preds.values_mut() {
        list.sort();
        list.dedup();
    }
    preds
}

/// Tarjan strongly-connected components over reachable blocks (iterative).
///
/// Each component is a maximal set of mutually reachable blocks. A component
/// with more than one block, or a single block with a self-edge, is cyclic.
pub fn strongly_connected_components(cfg: &ControlFlowGraph) -> Vec<BTreeSet<BlockId>> {
    let mut index = 0usize;
    let mut indices: BTreeMap<BlockId, usize> = BTreeMap::new();
    let mut lowlink: BTreeMap<BlockId, usize> = BTreeMap::new();
    let mut on_stack: BTreeSet<BlockId> = BTreeSet::new();
    let mut stack: Vec<BlockId> = Vec::new();
    let mut result: Vec<BTreeSet<BlockId>> = Vec::new();

    for &root in &cfg.reachable {
        if indices.contains_key(&root) {
            continue;
        }
        indices.insert(root, index);
        lowlink.insert(root, index);
        index += 1;
        stack.push(root);
        on_stack.insert(root);
        let mut call: Vec<(BlockId, usize)> = vec![(root, 0)];

        while let Some(&(node, si)) = call.last() {
            let successors = &cfg.blocks[&node].successors;
            if si < successors.len() {
                let next = successors[si];
                call.last_mut().unwrap().1 = si + 1;
                if !cfg.reachable.contains(&next) {
                    continue;
                }
                match indices.entry(next) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(index);
                        lowlink.insert(next, index);
                        index += 1;
                        stack.push(next);
                        on_stack.insert(next);
                        call.push((next, 0));
                    }
                    std::collections::btree_map::Entry::Occupied(slot) => {
                        if on_stack.contains(&next) {
                            let candidate = *slot.get();
                            let current = lowlink[&node];
                            lowlink.insert(node, current.min(candidate));
                        }
                    }
                }
            } else {
                let node_low = lowlink[&node];
                if node_low == indices[&node] {
                    let mut component = BTreeSet::new();
                    while let Some(member) = stack.pop() {
                        on_stack.remove(&member);
                        component.insert(member);
                        if member == node {
                            break;
                        }
                    }
                    result.push(component);
                }
                call.pop();
                if let Some(&(parent, _)) = call.last() {
                    let parent_low = lowlink[&parent];
                    lowlink.insert(parent, parent_low.min(node_low));
                }
            }
        }
    }
    result.sort_by_key(|component| component.iter().next().copied().unwrap_or(0));
    result
}

/// Iterative dominator dataflow: `dom[n]` is the set of blocks on every path
/// from the entry to `n` (including `n` itself).
pub fn dominators(cfg: &ControlFlowGraph) -> BTreeMap<BlockId, BTreeSet<BlockId>> {
    let preds = predecessors(cfg);
    let all: BTreeSet<BlockId> = cfg.reachable.clone();
    let mut dom: BTreeMap<BlockId, BTreeSet<BlockId>> = BTreeMap::new();
    for &node in &cfg.reachable {
        let initial = if node == cfg.entry_block {
            BTreeSet::from([node])
        } else {
            all.clone()
        };
        dom.insert(node, initial);
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &node in &cfg.reachable {
            if node == cfg.entry_block {
                continue;
            }
            let mut intersection = all.clone();
            for pred in &preds[&node] {
                intersection = intersection.intersection(&dom[pred]).copied().collect();
            }
            intersection.insert(node);
            if intersection != dom[&node] {
                dom.insert(node, intersection);
                changed = true;
            }
        }
    }
    dom
}

/// Extract natural loops from back-edges `(latch, header)` where the header
/// dominates the latch. Irreducible SCCs without a dominating header are not
/// reported as natural loops (they remain inconclusive for induction).
pub fn natural_loops(cfg: &ControlFlowGraph) -> Vec<LoopRegion> {
    let dom = dominators(cfg);
    let preds = predecessors(cfg);
    let mut by_header: BTreeMap<BlockId, Vec<(BlockId, BlockId)>> = BTreeMap::new();
    for &latch in &cfg.reachable {
        for &header in &cfg.blocks[&latch].successors {
            if cfg.reachable.contains(&header) && dom[&latch].contains(&header) {
                by_header.entry(header).or_default().push((latch, header));
            }
        }
    }
    let mut regions = Vec::new();
    for (header, back_edges) in by_header {
        let mut blocks = BTreeSet::from([header]);
        let mut pending: Vec<BlockId> = Vec::new();
        for &(latch, _) in &back_edges {
            if latch != header && blocks.insert(latch) {
                pending.push(latch);
            }
        }
        while let Some(member) = pending.pop() {
            for &pred in &preds[&member] {
                if blocks.insert(pred) {
                    pending.push(pred);
                }
            }
        }
        regions.push(LoopRegion {
            header,
            blocks,
            back_edges,
        });
    }
    regions.sort_by_key(|region| region.header);
    regions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::BasicBlock;

    fn cfg(edges: &[(BlockId, BlockId)], entry: BlockId, nodes: &[BlockId]) -> ControlFlowGraph {
        let mut blocks = BTreeMap::new();
        for &id in nodes {
            blocks.insert(
                id,
                BasicBlock {
                    id,
                    start_offset: id,
                    end_offset: id + 1,
                    successors: Vec::new(),
                    is_function_entry: id == entry,
                },
            );
        }
        for &(from, to) in edges {
            blocks.get_mut(&from).unwrap().successors.push(to);
        }
        for block in blocks.values_mut() {
            block.successors.sort();
            block.successors.dedup();
        }
        let reachable: BTreeSet<BlockId> = nodes.iter().copied().collect();
        ControlFlowGraph {
            blocks,
            entry_block: entry,
            reachable,
            terminal_blocks: BTreeSet::new(),
        }
    }

    #[test]
    fn acyclic_graph_has_no_loops() {
        let graph = cfg(&[(0, 1), (1, 2)], 0, &[0, 1, 2]);
        assert!(natural_loops(&graph).is_empty());
        let sccs = strongly_connected_components(&graph);
        assert!(sccs.iter().all(|component| component.len() == 1));
    }

    #[test]
    fn simple_loop_header_and_body() {
        // 0 -> 1 (header) -> 2 (body) -> 1 (back-edge), 1 -> 3 (exit)
        let graph = cfg(&[(0, 1), (1, 2), (2, 1), (1, 3)], 0, &[0, 1, 2, 3]);
        let loops = natural_loops(&graph);
        assert_eq!(loops.len(), 1);
        assert_eq!(loops[0].header, 1);
        assert_eq!(loops[0].blocks, BTreeSet::from([1, 2]));
        assert_eq!(loops[0].back_edges, vec![(2, 1)]);
        let cyclic: Vec<_> = strongly_connected_components(&graph)
            .into_iter()
            .filter(|component| component.len() > 1)
            .collect();
        assert_eq!(cyclic, vec![BTreeSet::from([1, 2])]);
    }

    #[test]
    fn self_loop_is_a_loop() {
        let graph = cfg(&[(0, 1), (1, 1), (1, 2)], 0, &[0, 1, 2]);
        let loops = natural_loops(&graph);
        assert_eq!(loops.len(), 1);
        assert_eq!(loops[0].header, 1);
        assert_eq!(loops[0].blocks, BTreeSet::from([1]));
    }

    #[test]
    fn nested_loops_share_inner_header() {
        // outer header 1, inner header 2
        // 0->1, 1->2, 2->3, 3->2 (inner back-edge), 2->4, 4->1 (outer), 1->5
        let graph = cfg(
            &[(0, 1), (1, 2), (2, 3), (3, 2), (2, 4), (4, 1), (1, 5)],
            0,
            &[0, 1, 2, 3, 4, 5],
        );
        let loops = natural_loops(&graph);
        let headers: Vec<_> = loops.iter().map(|region| region.header).collect();
        assert_eq!(headers, vec![1, 2]);
        let inner = loops.iter().find(|region| region.header == 2).unwrap();
        assert_eq!(inner.blocks, BTreeSet::from([2, 3]));
        let outer = loops.iter().find(|region| region.header == 1).unwrap();
        assert!(outer.blocks.contains(&2));
        assert!(outer.blocks.contains(&4));
    }

    #[test]
    fn dominators_include_self_and_entry() {
        let graph = cfg(&[(0, 1), (1, 2), (2, 1), (1, 3)], 0, &[0, 1, 2, 3]);
        let dom = dominators(&graph);
        assert_eq!(dom[&0], BTreeSet::from([0]));
        assert_eq!(dom[&2], BTreeSet::from([0, 1, 2]));
        assert_eq!(dom[&3], BTreeSet::from([0, 1, 3]));
    }
}
