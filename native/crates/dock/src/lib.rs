//! The arrangement of blocks in the window. No screen code here.
//!
//! The arrangement is a tree. A leaf is a *group*: one or more blocks stacked as tabs, one of
//! them showing. A branch is a *split*: parts side by side (a row) or one above the other (a
//! column). Dragging a block somewhere else is one operation on this tree, `move_block`.

/// Which way a split lays its parts out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

/// Where a dragged block is dropped, relative to the group it is dropped on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    /// Onto the group itself: the block becomes one more tab there.
    Center,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Width (in a row) or height (in a column) in pixels. None: share what is left over.
    pub size: Option<f32>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Split { axis: Axis, parts: Vec<Node> },
    /// A group of blocks shown as tabs; `active` is the one showing.
    Tabs { blocks: Vec<String>, active: usize },
}

impl Node {
    pub fn tabs(blocks: &[&str]) -> Node {
        Node { size: None, kind: Kind::Tabs { blocks: blocks.iter().map(|b| b.to_string()).collect(), active: 0 } }
    }

    pub fn split(axis: Axis, parts: Vec<Node>) -> Node {
        Node { size: None, kind: Kind::Split { axis, parts } }
    }

    pub fn sized(mut self, size: f32) -> Node {
        self.size = Some(size);
        self
    }
}

/// The whole arrangement. Empty when there are no blocks at all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub root: Option<Node>,
}

impl Layout {
    pub fn new(root: Node) -> Layout {
        let mut layout = Layout { root: Some(root) };
        layout.tidy();
        layout
    }

    /// Every block in the arrangement, in reading order.
    pub fn blocks(&self) -> Vec<&str> {
        fn walk<'a>(node: &'a Node, out: &mut Vec<&'a str>) {
            match &node.kind {
                Kind::Split { parts, .. } => parts.iter().for_each(|p| walk(p, out)),
                Kind::Tabs { blocks, .. } => out.extend(blocks.iter().map(String::as_str)),
            }
        }
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            walk(root, &mut out);
        }
        out
    }

    pub fn contains(&self, block: &str) -> bool {
        self.blocks().contains(&block)
    }

    /// Takes a block out. Groups and splits left empty disappear.
    pub fn remove(&mut self, block: &str) {
        fn walk(node: &mut Node, block: &str) {
            match &mut node.kind {
                Kind::Split { parts, .. } => parts.iter_mut().for_each(|p| walk(p, block)),
                Kind::Tabs { blocks, active } => {
                    if let Some(at) = blocks.iter().position(|b| b == block) {
                        blocks.remove(at);
                        // Keep showing the same tab where possible.
                        if at < *active || *active >= blocks.len() {
                            *active = active.saturating_sub(1);
                        }
                    }
                }
            }
        }
        if let Some(root) = &mut self.root {
            walk(root, block);
        }
        self.tidy();
    }

    /// Keeps only the blocks for which `keep` says yes (drops blocks that are not installed).
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let gone: Vec<String> = self.blocks().into_iter().filter(|b| !keep(b)).map(String::from).collect();
        for block in gone {
            self.remove(&block);
        }
    }

    /// Makes `block` the showing tab of its group.
    pub fn show(&mut self, block: &str) {
        fn walk(node: &mut Node, block: &str) {
            match &mut node.kind {
                Kind::Split { parts, .. } => parts.iter_mut().for_each(|p| walk(p, block)),
                Kind::Tabs { blocks, active } => {
                    if let Some(at) = blocks.iter().position(|b| b == block) {
                        *active = at;
                    }
                }
            }
        }
        if let Some(root) = &mut self.root {
            walk(root, block);
        }
    }

    /// Moves `block` next to (or onto) the group that holds `target`.
    ///
    /// - `Side::Center`: `block` joins that group as its last tab and shows.
    /// - Any other side: the group's place is split and `block` gets the half on that side.
    ///
    /// Dropping a block on itself, or beside itself when it is alone in its group, changes
    /// nothing. Returns whether anything changed.
    pub fn move_block(&mut self, block: &str, target: &str, side: Side) -> bool {
        if !self.contains(block) || !self.contains(target) {
            return false;
        }
        if block == target && (side == Side::Center || self.group_len(target) == 1) {
            return false;
        }
        let before = self.clone();
        // When a block is dropped beside its own group, the rest of the group is the target.
        let anchor = if block == target { self.neighbour_in_group(block) } else { Some(target.to_string()) };
        let Some(anchor) = anchor else { return false };
        // A block that had a place of its own keeps its size there (a 240 wide file tree stays
        // 240 wide on the other side). As a tab it takes the size of the group it joins.
        let size = if self.group_len(block) == 1 && side != Side::Center { self.group_size(block) } else { None };

        self.take_out(block);
        if let Some(root) = &mut self.root {
            place(root, block, &anchor, side, size);
        }
        self.tidy();
        *self != before
    }

    /// Sets the size of the part that directly holds `block`'s group (after a divider drag).
    pub fn resize_group(&mut self, block: &str, size: f32) {
        fn walk(node: &mut Node, block: &str, size: f32) {
            match &mut node.kind {
                Kind::Split { parts, .. } => parts.iter_mut().for_each(|p| walk(p, block, size)),
                Kind::Tabs { blocks, .. } => {
                    if blocks.iter().any(|b| b == block) {
                        node.size = Some(size.max(80.0));
                    }
                }
            }
        }
        if let Some(root) = &mut self.root {
            walk(root, block, size);
        }
    }

    /// The size of the group that holds `block`, if it has one.
    fn group_size(&self, block: &str) -> Option<f32> {
        fn walk(node: &Node, block: &str) -> Option<f32> {
            match &node.kind {
                Kind::Split { parts, .. } => parts.iter().find_map(|p| walk(p, block)),
                Kind::Tabs { blocks, .. } => {
                    if blocks.iter().any(|b| b == block) { node.size } else { None }
                }
            }
        }
        self.root.as_ref().and_then(|root| walk(root, block))
    }

    fn group_len(&self, block: &str) -> usize {
        fn walk(node: &Node, block: &str) -> usize {
            match &node.kind {
                Kind::Split { parts, .. } => parts.iter().map(|p| walk(p, block)).sum(),
                Kind::Tabs { blocks, .. } => {
                    if blocks.iter().any(|b| b == block) { blocks.len() } else { 0 }
                }
            }
        }
        self.root.as_ref().map_or(0, |root| walk(root, block))
    }

    /// Another block of the group that holds `block`.
    fn neighbour_in_group(&self, block: &str) -> Option<String> {
        fn walk(node: &Node, block: &str) -> Option<String> {
            match &node.kind {
                Kind::Split { parts, .. } => parts.iter().find_map(|p| walk(p, block)),
                Kind::Tabs { blocks, .. } => {
                    if blocks.iter().any(|b| b == block) { blocks.iter().find(|b| *b != block).cloned() } else { None }
                }
            }
        }
        self.root.as_ref().and_then(|root| walk(root, block))
    }

    /// Removes `block` from its group without tidying, so the target keeps its place.
    fn take_out(&mut self, block: &str) {
        fn walk(node: &mut Node, block: &str) {
            match &mut node.kind {
                Kind::Split { parts, .. } => parts.iter_mut().for_each(|p| walk(p, block)),
                Kind::Tabs { blocks, active } => {
                    if let Some(at) = blocks.iter().position(|b| b == block) {
                        blocks.remove(at);
                        if at < *active || *active >= blocks.len() {
                            *active = active.saturating_sub(1);
                        }
                    }
                }
            }
        }
        if let Some(root) = &mut self.root {
            walk(root, block);
        }
    }

    /// Puts the tree back into its simplest form: no empty groups, no split with a single part,
    /// no split directly inside a split of the same direction.
    fn tidy(&mut self) {
        fn tidy_node(node: Node) -> Option<Node> {
            let Node { size, kind } = node;
            match kind {
                Kind::Tabs { blocks, active } => {
                    if blocks.is_empty() {
                        return None;
                    }
                    let active = active.min(blocks.len() - 1);
                    Some(Node { size, kind: Kind::Tabs { blocks, active } })
                }
                Kind::Split { axis, parts } => {
                    let mut flat = Vec::new();
                    for part in parts.into_iter().filter_map(tidy_node) {
                        match part.kind {
                            // A row inside a row is just more parts of the outer row.
                            Kind::Split { axis: inner, parts: inner_parts } if inner == axis => flat.extend(inner_parts),
                            kind => flat.push(Node { size: part.size, kind }),
                        }
                    }
                    match flat.len() {
                        0 => None,
                        // A split of one part is that part, in the split's place.
                        1 => {
                            let only = flat.remove(0);
                            Some(Node { size, kind: only.kind })
                        }
                        _ => Some(Node { size, kind: Kind::Split { axis, parts: flat } }),
                    }
                }
            }
        }
        self.root = self.root.take().and_then(tidy_node);
        // The outermost node fills the window; a size means nothing there.
        if let Some(root) = &mut self.root {
            root.size = None;
        }
    }
}

/// Finds the group holding `anchor` and puts `block` on the given side of it. Returns true
/// once done.
fn place(node: &mut Node, block: &str, anchor: &str, side: Side, size: Option<f32>) -> bool {
    let holds_anchor = matches!(&node.kind, Kind::Tabs { blocks, .. } if blocks.iter().any(|b| b == anchor));
    if holds_anchor {
        if side == Side::Center {
            if let Kind::Tabs { blocks, active } = &mut node.kind {
                blocks.push(block.to_string());
                *active = blocks.len() - 1;
            }
            return true;
        }
        // The group's place becomes a split of two: the group, and the block beside it. The
        // split takes over the group's size; inside, the two share the space.
        let axis = if matches!(side, Side::Left | Side::Right) { Axis::Row } else { Axis::Column };
        let old = Node { size: None, kind: node.kind.clone() };
        let new = Node { size, kind: Kind::Tabs { blocks: vec![block.to_string()], active: 0 } };
        let parts = if matches!(side, Side::Left | Side::Top) { vec![new, old] } else { vec![old, new] };
        node.kind = Kind::Split { axis, parts };
        return true;
    }
    match &mut node.kind {
        Kind::Split { parts, .. } => parts.iter_mut().any(|part| place(part, block, anchor, side, size)),
        Kind::Tabs { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// files | editor, the default arrangement.
    fn default_layout() -> Layout {
        Layout::new(Node::split(Axis::Row, vec![Node::tabs(&["files"]).sized(240.0), Node::tabs(&["editor"])]))
    }

    /// The tree written out: `row[files:240 editor]`, `tabs(a b*)` where * marks the showing tab.
    fn show(layout: &Layout) -> String {
        fn node(n: &Node) -> String {
            let size = n.size.map(|s| format!(":{s}")).unwrap_or_default();
            match &n.kind {
                Kind::Split { axis, parts } => {
                    let name = if *axis == Axis::Row { "row" } else { "col" };
                    format!("{name}[{}]{size}", parts.iter().map(node).collect::<Vec<_>>().join(" "))
                }
                Kind::Tabs { blocks, active } if blocks.len() == 1 => {
                    let _ = active;
                    format!("{}{size}", blocks[0])
                }
                Kind::Tabs { blocks, active } => {
                    let names: Vec<String> = blocks.iter().enumerate().map(|(i, b)| if i == *active { format!("{b}*") } else { b.clone() }).collect();
                    format!("tabs({}){size}", names.join(" "))
                }
            }
        }
        layout.root.as_ref().map(node).unwrap_or_else(|| "empty".into())
    }

    #[test]
    fn the_default_is_files_beside_the_editor() {
        let layout = default_layout();
        assert_eq!(show(&layout), "row[files:240 editor]");
        assert_eq!(layout.blocks(), vec!["files", "editor"]);
    }

    #[test]
    fn moving_the_tree_to_the_other_side() {
        let mut layout = default_layout();
        assert!(layout.move_block("files", "editor", Side::Right));
        assert_eq!(show(&layout), "row[editor files:240]");
    }

    #[test]
    fn moving_a_block_below_another_makes_a_column() {
        let mut layout = default_layout();
        assert!(layout.move_block("files", "editor", Side::Bottom));
        assert_eq!(show(&layout), "col[editor files:240]");
        assert!(layout.move_block("files", "editor", Side::Top));
        assert_eq!(show(&layout), "col[files:240 editor]");
    }

    #[test]
    fn dropping_onto_a_group_makes_tabs_and_shows_the_new_one() {
        let mut layout = default_layout();
        assert!(layout.move_block("files", "editor", Side::Center));
        assert_eq!(show(&layout), "tabs(editor files*)");
        layout.show("editor");
        assert_eq!(show(&layout), "tabs(editor* files)");
    }

    #[test]
    fn pulling_a_tab_out_beside_its_own_group() {
        let mut layout = Layout::new(Node::tabs(&["editor", "files", "output"]));
        assert!(layout.move_block("files", "files", Side::Left));
        assert_eq!(show(&layout), "row[files tabs(editor* output)]");
    }

    #[test]
    fn drops_that_change_nothing_say_so() {
        let mut layout = default_layout();
        assert!(!layout.move_block("files", "files", Side::Center));
        assert!(!layout.move_block("files", "files", Side::Left), "alone in its group");
        assert!(!layout.move_block("files", "nowhere", Side::Left));
        assert!(!layout.move_block("ghost", "editor", Side::Left));
        assert_eq!(show(&layout), "row[files:240 editor]");
    }

    #[test]
    fn three_blocks_nest_and_flatten() {
        let mut layout = Layout::new(Node::split(Axis::Row, vec![Node::tabs(&["files"]).sized(240.0), Node::tabs(&["editor"]), Node::tabs(&["output"])]));
        // Output under the editor: the editor's place becomes a column.
        assert!(layout.move_block("output", "editor", Side::Bottom));
        assert_eq!(show(&layout), "row[files:240 col[editor output]]");
        // Output to the right of the editor again: a row inside the row flattens.
        assert!(layout.move_block("output", "editor", Side::Right));
        assert_eq!(show(&layout), "row[files:240 editor output]");
        // Files under the output.
        assert!(layout.move_block("files", "output", Side::Bottom));
        assert_eq!(show(&layout), "row[editor col[output files:240]]");
    }

    #[test]
    fn removing_blocks_closes_the_gaps() {
        let mut layout = Layout::new(Node::split(
            Axis::Row,
            vec![Node::tabs(&["files"]).sized(240.0), Node::split(Axis::Column, vec![Node::tabs(&["editor"]), Node::tabs(&["terminal", "output"]).sized(200.0)])],
        ));
        assert_eq!(show(&layout), "row[files:240 col[editor tabs(terminal* output):200]]");
        layout.remove("terminal");
        assert_eq!(show(&layout), "row[files:240 col[editor output:200]]");
        layout.remove("output");
        assert_eq!(show(&layout), "row[files:240 editor]");
        layout.remove("files");
        assert_eq!(show(&layout), "editor");
        layout.remove("editor");
        assert_eq!(show(&layout), "empty");
        assert!(layout.blocks().is_empty());
    }

    #[test]
    fn blocks_that_are_not_installed_are_dropped() {
        let mut layout = Layout::new(Node::split(Axis::Row, vec![Node::tabs(&["files"]), Node::tabs(&["editor", "ghost"]), Node::tabs(&["phantom"])]));
        layout.retain(|b| b == "files" || b == "editor");
        assert_eq!(show(&layout), "row[files editor]");
    }

    #[test]
    fn the_showing_tab_stays_sensible_when_tabs_leave() {
        let mut layout = Layout::new(Node { size: None, kind: Kind::Tabs { blocks: vec!["a".into(), "b".into(), "c".into()], active: 2 } });
        layout.remove("a");
        assert_eq!(show(&layout), "tabs(b c*)");
        layout.remove("c");
        assert_eq!(show(&layout), "b");
    }

    #[test]
    fn resizing_sets_the_group_size_with_a_floor() {
        let mut layout = default_layout();
        layout.resize_group("files", 300.0);
        assert_eq!(show(&layout), "row[files:300 editor]");
        layout.resize_group("files", 5.0);
        assert_eq!(show(&layout), "row[files:80 editor]");
    }
}
