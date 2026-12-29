//! Serialized syntax stream and clone matching (port of `syntax/syntax.go`).

use std::rc::Rc;

use sha1::{Digest, Sha1};

use crate::suffixtree::{SuffixMatch, Token};

/// To avoid stack overflow with gigantic composite literals.
const MAX_CHILDREN_SERIAL: usize = 10_000;

/// Uniform syntax tree node used for clone detection.
#[derive(Debug, Clone)]
pub struct SyntaxNode {
    pub node_type: i32,
    /// Shared by every node of a file (one allocation per file, not per node).
    pub filename: Rc<str>,
    pub pos: i32,
    pub end: i32,
    pub children: Vec<SyntaxNode>,
    /// Number of nodes below this one in the stream, set by [`serialize`].
    pub owns: i32,
}

impl SyntaxNode {
    pub fn new(node_type: i32, filename: Rc<str>, pos: i32, end: i32) -> Self {
        Self {
            node_type,
            filename,
            pos,
            end,
            children: Vec::new(),
            owns: 0,
        }
    }
}

impl Token for SyntaxNode {
    fn val(&self) -> i32 {
        self.node_type
    }
}

#[derive(Debug, Clone)]
pub struct SyntaxMatch {
    pub hash: Vec<u8>,
    /// Per occurrence, the stream indexes of the first and the last unit's
    /// node. Upstream keeps every unit's; nothing reads the ones between.
    pub frags: Vec<(usize, usize)>,
}

/// Append a syntax tree to `stream` in preorder and set the `owns` counts.
///
/// As upstream, a node's children past the cap are in neither the stream nor
/// the counts. The nodes in the stream carry no `children`: nothing reads them
/// once `owns` is set.
pub fn serialize(mut node: SyntaxNode, stream: &mut Vec<SyntaxNode>) -> i32 {
    let children = std::mem::take(&mut node.children);
    let idx = stream.len();
    stream.push(node);
    let mut count = 0;
    // Upstream breaks at `i > maxChildrenSerial`, one child past the cap.
    for child in children.into_iter().take(MAX_CHILDREN_SERIAL + 1) {
        count += serialize(child, stream);
    }
    stream[idx].owns = count;
    count + 1
}

/// Find complete syntax units in a suffix-tree match group.
pub fn find_syntax_units(
    data: &[SyntaxNode],
    m: &SuffixMatch,
    threshold: i32,
) -> Option<SyntaxMatch> {
    let first_start = *m.ps.first()? as usize;
    let first_seq = &data[first_start..first_start + m.len as usize];
    let mut indexes = get_units_indexes(first_seq, threshold);

    if let Some(&last) = indexes.last() {
        let owns = first_seq[last].owns;
        if m.ps[1..].iter().any(|&p| data[p as usize + last].owns != owns) {
            indexes.pop();
        }
    }
    let (&first, &last) = (indexes.first()?, indexes.last()?);
    if is_cyclic(&indexes, first_seq) || spans_multiple_files(&indexes, first_seq) {
        return None;
    }

    let frags = m
        .ps
        .iter()
        .map(|&p| (p as usize + first, p as usize + last))
        .collect();
    // Upstream's slice stops one short: the last unit has `owns + 1` nodes, and
    // its last one is not hashed. Clones that differ only there share a group.
    let hash = hash_seq(&first_seq[first..last + first_seq[last].owns as usize]);
    Some(SyntaxMatch { hash, frags })
}

fn get_units_indexes(node_seq: &[SyntaxNode], threshold: i32) -> Vec<usize> {
    let mut indexes = Vec::new();
    let mut split = false;
    let mut i = 0;
    while i < node_seq.len() {
        let n = &node_seq[i];
        // Match mibk/dupl: incomplete if owns >= remaining length (needs owns+1 slots).
        if n.owns >= (node_seq.len() - i) as i32 {
            i += 1;
            split = true;
            continue;
        }
        if n.owns + 1 < threshold {
            split = true;
        } else {
            if split {
                indexes.clear();
                split = false;
            }
            indexes.push(i);
        }
        i += n.owns as usize + 1;
    }
    indexes
}

fn is_cyclic(indexes: &[usize], nodes: &[SyntaxNode]) -> bool {
    let cnt = indexes.len();
    if cnt <= 1 {
        return false;
    }

    let mut alts: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for i in 1..=cnt / 2 {
        if cnt % i == 0 {
            alts.insert(i);
        }
    }

    for i in 0..indexes[cnt / 2] {
        let nstart = &nodes[i + indexes[0]];
        let mut to_remove = Vec::new();
        for &alt in &alts {
            let mut ok = true;
            let mut j = alt;
            while j < cnt {
                let index = i + indexes[j];
                if index < nodes.len() {
                    let nalt = &nodes[index];
                    if nstart.owns == nalt.owns && nstart.node_type == nalt.node_type {
                        j += alt;
                        continue;
                    }
                } else if i >= indexes[alt] {
                    return true;
                }
                ok = false;
                break;
            }
            if !ok {
                to_remove.push(alt);
            }
        }
        for r in to_remove {
            alts.remove(&r);
        }
        if alts.is_empty() {
            return false;
        }
    }
    true
}

fn spans_multiple_files(indexes: &[usize], nodes: &[SyntaxNode]) -> bool {
    if indexes.len() < 2 {
        return false;
    }
    let f = &nodes[indexes[0]].filename;
    for i in 1..indexes.len() {
        if &nodes[indexes[i]].filename != f {
            return true;
        }
    }
    false
}

fn hash_seq(nodes: &[SyntaxNode]) -> Vec<u8> {
    let mut h = Sha1::new();
    let bytes: Vec<u8> = nodes.iter().map(|n| n.node_type as u8).collect();
    h.update(bytes);
    h.finalize().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_type::{FILE, IDENT};

    #[test]
    fn serialize_sets_owns() {
        let mut root = SyntaxNode::new(FILE, "a.go".into(), 0, 100);
        root.children.push(SyntaxNode::new(IDENT, "a.go".into(), 1, 5));
        root.children.push(SyntaxNode::new(IDENT, "a.go".into(), 6, 10));
        let mut stream = Vec::new();
        assert_eq!(serialize(root, &mut stream), 3);
        assert_eq!(stream.iter().map(|n| n.owns).collect::<Vec<_>>(), [2, 0, 0]);
    }
}
