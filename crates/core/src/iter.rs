use super::*;
use std::collections::HashSet;

impl Document {
    pub(super) fn collect_siblings(&self, first: Option<NodeId>, bound: usize) -> Vec<NodeId> {
        let mut result = Vec::new();
        let mut next = first;
        while let Some(id) = next {
            if result.len() >= bound {
                break;
            }
            result.push(id);
            next = self.try_node(id).and_then(|node| node.next_sibling);
        }
        result
    }
}

pub struct ChildrenIter {
    pub(super) nodes: std::vec::IntoIter<NodeId>,
}

impl Iterator for ChildrenIter {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        self.nodes.next()
    }
}

pub struct AncestorsIter {
    pub(super) nodes: std::vec::IntoIter<NodeId>,
}

impl Iterator for AncestorsIter {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        self.nodes.next()
    }
}

pub struct DescendantsIter {
    pub(super) nodes: std::vec::IntoIter<NodeId>,
}

impl Iterator for DescendantsIter {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        self.nodes.next()
    }
}

impl Document {
    pub(super) fn collect_descendants(&self, node_id: NodeId) -> Vec<NodeId> {
        let bound = self.len();
        let mut visited = HashSet::new();
        visited.insert(node_id);
        let mut order = Vec::new();
        if let Some(node) = self.try_node(node_id) {
            for child in self.collect_siblings(node.first_child, bound) {
                if visited.insert(child) {
                    order.push(child);
                }
            }
        }
        order.reverse();
        let mut result = Vec::with_capacity(order.len());
        let mut stack = order;
        let mut steps = 0usize;
        while let Some(current) = stack.pop() {
            steps += 1;
            if steps > bound {
                break;
            }
            if self.try_node(current).is_none() {
                continue;
            }
            result.push(current);
            if let Some(node) = self.try_node(current) {
                for child in self
                    .collect_siblings(node.first_child, bound)
                    .into_iter()
                    .rev()
                {
                    if visited.insert(child) {
                        stack.push(child);
                    }
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod owned_tests {
    use super::*;
    use crate::Namespace;

    #[test]
    fn descendant_iter_survives_document_mutation() {
        let mut doc = Document::new();
        let root = doc.root();
        let a = doc.create_element(Namespace::Html, "a".to_owned(), vec![]);
        let b = doc.create_element(Namespace::Html, "b".to_owned(), vec![]);
        doc.append_child(root, a);
        doc.append_child(root, b);

        let iter = doc.descendants(root);
        doc.remove_node(b);
        assert_eq!(iter.collect::<Vec<NodeId>>(), vec![a, b], "owned snapshot");
    }
}
