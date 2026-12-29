//! The dependency graph of a plan: columns, lines and chains (P-153).
//! Doc: docs/gui/agents/plan-progress.md

use std::collections::HashMap;

use crate::plan::{DraftItem, PlanProgress};

/// The graph of the cards of a plan. All indexes point to the card list of the plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanGraph {
    /// The column of each card, from 1. `None`: the card has no node (deleted card).
    pub columns: Vec<Option<usize>>,
    /// The lines (origin, destination): the destination waits for the origin. No redundant lines.
    pub lines: Vec<(usize, usize)>,
}

impl PlanGraph {
    /// Builds the graph from the current dependencies of an approved plan.
    /// A deleted card has no node. A reference outside the plan has no line.
    pub fn from_progress(progress: &PlanProgress) -> Self {
        let present: Vec<bool> = progress.cards.iter().map(Option::is_some).collect();
        let index: HashMap<&str, usize> = progress
            .cards
            .iter()
            .enumerate()
            .filter_map(|(i, card)| card.as_ref().map(|task| (task.reference.as_str(), i)))
            .collect();
        let deps: Vec<Vec<usize>> = progress
            .cards
            .iter()
            .map(|card| {
                card.as_ref().map_or_else(Vec::new, |task| {
                    task.waits_on.iter().filter_map(|reference| index.get(reference.as_str()).copied()).collect()
                })
            })
            .collect();
        Self::build(&deps, &deps, &present)
    }

    /// Builds the graph from the draft on the screen.
    /// A card with `skip` has a node, but no line.
    pub fn from_draft(items: &[DraftItem]) -> Self {
        let present = vec![true; items.len()];
        let deps = draft_deps(items);
        let lines: Vec<Vec<usize>> =
            deps.iter().enumerate().map(|(i, list)| if items[i].skip { Vec::new() } else { list.clone() }).collect();
        Self::build(&deps, &lines, &present)
    }

    /// The cards before and after `node`: the full dependency chain. Each list is sorted.
    pub fn chain(&self, node: usize) -> (Vec<usize>, Vec<usize>) {
        if node >= self.columns.len() {
            return (Vec::new(), Vec::new());
        }
        let mut forward = vec![Vec::new(); self.columns.len()];
        let mut reverse = vec![Vec::new(); self.columns.len()];
        for &(from, to) in &self.lines {
            forward[from].push(to);
            reverse[to].push(from);
        }
        (reachable(&reverse, node), reachable(&forward, node))
    }

    fn build(deps: &[Vec<usize>], lines_deps: &[Vec<usize>], present: &[bool]) -> Self {
        let stages = columns(deps);
        let columns = stages
            .into_iter()
            .enumerate()
            .map(|(i, stage)| present.get(i).copied().unwrap_or(false).then(|| stage.max(1)))
            .collect();
        let mut lines = Vec::new();
        for (to, list) in lines_deps.iter().enumerate() {
            if !present.get(to).copied().unwrap_or(false) {
                continue;
            }
            for &from in list {
                if from < deps.len() && present.get(from).copied().unwrap_or(false) {
                    lines.push((from, to));
                }
            }
        }
        lines.sort_unstable();
        lines.dedup();
        let lines = reduce(&lines, deps.len());
        Self { columns, lines }
    }
}

/// The cards that hold `start` or that `start` holds. The result does not contain `start`.
fn reachable(adj: &[Vec<usize>], start: usize) -> Vec<usize> {
    let mut seen = vec![false; adj.len()];
    seen[start] = true;
    let mut stack = adj[start].clone();
    while let Some(node) = stack.pop() {
        if node < adj.len() && !seen[node] {
            seen[node] = true;
            stack.extend(adj[node].iter().copied());
        }
    }
    seen[start] = false;
    (0..seen.len()).filter(|&i| seen[i]).collect()
}

/// The stage of each card, from 1. A card of stage 1 waits for no card. Another card is one stage
/// after the last card that it waits for. A card that is left out holds no card. 0: a cycle.
pub(crate) fn columns(deps: &[Vec<usize>]) -> Vec<usize> {
    let mut stages = vec![0; deps.len()];
    // Each pass finds at least one card, or the rest is a cycle.
    loop {
        let mut found = false;
        for i in 0..deps.len() {
            if stages[i] > 0 {
                continue;
            }
            let last = deps[i]
                .iter()
                .filter(|n| **n < stages.len())
                .try_fold(0, |max, &n| (stages[n] > 0).then(|| stages[n].max(max)));
            if let Some(last) = last {
                stages[i] = last + 1;
                found = true;
            }
        }
        if !found {
            return stages;
        }
    }
}

/// The dependencies of a draft card, without the cards that it leaves out or positions outside the
/// draft.
pub(crate) fn draft_deps(items: &[DraftItem]) -> Vec<Vec<usize>> {
    items
        .iter()
        .map(|item| {
            item.item
                .waits_on
                .iter()
                .filter_map(|n| n.checked_sub(1))
                .filter(|&n| items.get(n).is_some_and(|d| !d.skip))
                .collect()
        })
        .collect()
}

/// Removes the lines that another path makes redundant. A cycle is safe: the search visits each
/// node one time.
fn reduce(lines: &[(usize, usize)], count: usize) -> Vec<(usize, usize)> {
    let mut out = vec![Vec::new(); count];
    for &(from, to) in lines {
        if from < count && to < count {
            out[from].push(to);
        }
    }
    lines.iter().copied().filter(|&(from, to)| !has_path(&out, from, to)).collect()
}

/// `true` when a path from `from` to `to` has two lines or more, without the line `from -> to`.
fn has_path(out: &[Vec<usize>], from: usize, to: usize) -> bool {
    let mut seen = vec![false; out.len()];
    let mut stack: Vec<usize> = out[from].iter().copied().filter(|&n| n != to).collect();
    while let Some(node) = stack.pop() {
        if node == to {
            return true;
        }
        if node >= out.len() || seen[node] {
            continue;
        }
        seen[node] = true;
        stack.extend(out[node].iter().copied().filter(|&next| !(node == from && next == to)));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{DraftItem, PlanItem};

    fn item(waits_on: &[usize]) -> DraftItem {
        DraftItem {
            item: PlanItem { title: "x".into(), waits_on: waits_on.to_vec(), ..Default::default() },
            ..Default::default()
        }
    }

    fn draft(deps: &[&[usize]]) -> Vec<DraftItem> {
        deps.iter().map(|list| item(list)).collect()
    }

    #[test]
    fn a_chain_has_columns_and_a_full_chain() {
        let graph = PlanGraph::from_draft(&draft(&[&[], &[1], &[2], &[]]));
        assert_eq!(graph.columns, [Some(1), Some(2), Some(3), Some(1)]);
        assert_eq!(graph.lines, [(0, 1), (1, 2)]);
        assert_eq!(graph.chain(0), (vec![], vec![1, 2]));
        assert_eq!(graph.chain(1), (vec![0], vec![2]));
        assert_eq!(graph.chain(2), (vec![0, 1], vec![]));
        assert_eq!(graph.chain(3), (vec![], vec![]));
        assert_eq!(graph.chain(9), (vec![], vec![]));
    }

    #[test]
    fn a_diamond_keeps_all_lines() {
        // 1, 2 -> 3, 4 -> 5.
        let graph = PlanGraph::from_draft(&draft(&[&[], &[], &[1, 2], &[1, 2], &[3, 4]]));
        assert_eq!(graph.columns, [Some(1), Some(1), Some(2), Some(2), Some(3)]);
        assert_eq!(graph.lines, [(0, 2), (0, 3), (1, 2), (1, 3), (2, 4), (3, 4)]);
    }

    #[test]
    fn a_redundant_line_has_no_line() {
        // 3 waits for 1 and 2. 2 waits for 1. The line 1 -> 3 is redundant.
        let graph = PlanGraph::from_draft(&draft(&[&[], &[1], &[1, 2]]));
        assert_eq!(graph.columns, [Some(1), Some(2), Some(3)]);
        assert_eq!(graph.lines, [(0, 1), (1, 2)]);
    }

    #[test]
    fn a_long_redundant_line_has_no_line() {
        // A chain 1 -> 2 -> 3 -> 4 and a line 1 -> 4.
        let graph = PlanGraph::from_draft(&draft(&[&[], &[1], &[2], &[1, 3]]));
        assert_eq!(graph.columns, [Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(graph.lines, [(0, 1), (1, 2), (2, 3)]);
        assert_eq!(graph.chain(0), (vec![], vec![1, 2, 3]));
        assert_eq!(graph.chain(3), (vec![0, 1, 2], vec![]));
    }

    #[test]
    fn a_line_that_is_not_redundant_stays() {
        // 4 waits for 1 and 3. There is no path from 1 to 4.
        let graph = PlanGraph::from_draft(&draft(&[&[], &[], &[], &[1, 3]]));
        assert_eq!(graph.lines, [(0, 3), (2, 3)]);
    }

    #[test]
    fn a_cycle_is_safe_and_uses_the_first_column() {
        let graph = PlanGraph::from_draft(&draft(&[&[2], &[1], &[]]));
        assert_eq!(graph.columns, [Some(1), Some(1), Some(1)]);
        assert_eq!(graph.lines, [(0, 1), (1, 0)]);
        let first = graph.chain(0);
        assert_eq!(first, (vec![1], vec![1]));
        // A longer cycle, a self line and an edge that hits the cycle.
        let graph = PlanGraph::from_draft(&draft(&[&[2], &[3], &[1], &[1], &[4]]));
        assert_eq!(graph.lines, [(0, 2), (0, 3), (1, 0), (2, 1), (3, 4)]);
        assert_eq!(graph.chain(3), (vec![0, 1, 2], vec![4]));
    }

    #[test]
    fn a_skipped_card_has_a_node_and_no_line() {
        let mut items = draft(&[&[], &[1], &[1, 2]]);
        assert_eq!(PlanGraph::from_draft(&items).columns, [Some(1), Some(2), Some(3)]);
        items[0].skip = true;
        let graph = PlanGraph::from_draft(&items);
        // The columns match stages(): the skipped card holds no card.
        assert_eq!(graph.columns, [Some(1), Some(1), Some(2)]);
        assert_eq!(graph.lines, [(1, 2)]);
        items[0].skip = false;
        items[1].skip = true;
        let graph = PlanGraph::from_draft(&items);
        assert_eq!(graph.columns, [Some(1), Some(2), Some(2)]);
        assert_eq!(graph.lines, [(0, 2)]);
    }

    #[test]
    fn an_out_of_range_dependency_is_ignored() {
        let graph = PlanGraph::from_draft(&draft(&[&[], &[1, 9], &[0]]));
        assert_eq!(graph.columns, [Some(1), Some(2), Some(1)]);
        assert_eq!(graph.lines, [(0, 1)]);
    }

    #[test]
    fn columns_have_no_cycle_loop() {
        assert_eq!(columns(&[vec![1], vec![0], vec![]]), [0, 0, 1]);
        assert_eq!(columns(&[vec![99]]), [1]);
    }
}
