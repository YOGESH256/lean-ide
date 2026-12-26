//! Dragging the line between two parts of a split, to make one larger and the other smaller.
//!
//! No screen code here: given how long the split is on screen and where the pointer is, this
//! says what size each part gets. The window draws the parts from those sizes.

use crate::{Kind, Layout, Node};

/// The least a part can be dragged down to, in pixels: enough to still see it and to grab the
/// line again.
pub const LEAST: f32 = 80.0;

/// How long each part of a split is on screen, in pixels. `sizes` is what the arrangement
/// says about each part: `Some(pixels)` is that long, `None` shares what is left over equally
/// with the other such parts. When every part has a size, the last one takes what is left
/// over instead (or the split would not fill its place). `length` is how long the split is,
/// and `between` how much room lies between two parts (a line, or the room between pieces).
pub fn lengths(sizes: &[Option<f32>], length: f32, between: f32) -> Vec<f32> {
    let fixed = fixed(sizes);
    let room = length - between * sizes.len().saturating_sub(1) as f32;
    let taken: f32 = fixed.iter().flatten().sum();
    let sharing = fixed.iter().filter(|size| size.is_none()).count();
    let share = if sharing == 0 { 0.0 } else { ((room - taken) / sharing as f32).max(0.0) };
    fixed.iter().map(|size| size.unwrap_or(share)).collect()
}

/// The sizes as they count on screen: when no part shares what is left over, the last one
/// does, whatever size it was given.
fn fixed(sizes: &[Option<f32>]) -> Vec<Option<f32>> {
    let mut fixed = sizes.to_vec();
    if !fixed.is_empty() && fixed.iter().all(Option::is_some) {
        *fixed.last_mut().unwrap() = None;
    }
    fixed
}

/// The sizes after the line between part `index` and the part after it was dragged to
/// `pointer` (pixels from the start of the split). Only those two parts change: what one
/// gains the other loses, and every other part keeps its length on screen. Neither goes
/// below `LEAST` (or below half of what the two have together, when that is less).
///
/// Which parts are written down with a size matters for later, when the window is made
/// larger or smaller: parts with a size keep it, the others share the change. So a part that
/// had a size gets its new one, and a part that shared keeps sharing, if it can: when other
/// parts share too, it must get a size, or it would hand part of what it gained to them.
pub fn drag_line(sizes: &[Option<f32>], index: usize, pointer: f32, length: f32, between: f32) -> Vec<Option<f32>> {
    if index + 1 >= sizes.len() {
        return sizes.to_vec();
    }
    let now = lengths(sizes, length, between);
    let start: f32 = now[..index].iter().sum::<f32>() + between * index as f32;
    let both = now[index] + now[index + 1];
    // Two parts that have (next to) no room between them cannot be shared out: a window
    // squeezed so small that both are gone. Dragging must then change nothing; a size of 0
    // written into the template would be a file that cannot be read back.
    if both < 2.0 {
        return sizes.to_vec();
    }
    let least = LEAST.min(both / 2.0);
    // The pointer holds the middle of the room between the two parts.
    let first = (pointer - start - between / 2.0).clamp(least, both - least).round();
    let second = both - first;

    let shares = |part: usize| fixed(sizes)[part].is_none();
    let others_share = (0..sizes.len()).any(|part| part != index && part != index + 1 && shares(part));
    let mut after = sizes.to_vec();
    match (shares(index), shares(index + 1)) {
        (false, false) => {
            after[index] = Some(first);
            after[index + 1] = Some(second);
        }
        (false, true) => {
            after[index] = Some(first);
            if others_share {
                after[index + 1] = Some(second);
            }
        }
        (true, false) => {
            after[index + 1] = Some(second);
            if others_share {
                after[index] = Some(first);
            }
        }
        (true, true) => {
            if others_share {
                after[index] = Some(first);
                after[index + 1] = Some(second);
            } else if first <= second {
                // One of the two has to keep sharing, or nothing would follow the window's
                // size: the larger one, which is the one a person thinks of as "the rest".
                after[index] = Some(first);
            } else {
                after[index + 1] = Some(second);
            }
        }
    }
    after
}

impl Layout {
    /// The sizes of the parts of the split at `path`: which part to take at each split on the
    /// way down from the top. None when there is no split there.
    pub fn sizes_at(&self, path: &[usize]) -> Option<Vec<Option<f32>>> {
        let mut node = self.root.as_ref()?;
        for &part in path {
            let Kind::Split { parts, .. } = &node.kind else { return None };
            node = parts.get(part)?;
        }
        match &node.kind {
            Kind::Split { parts, .. } => Some(parts.iter().map(|part| part.size).collect()),
            Kind::Tabs { .. } => None,
        }
    }

    /// Gives the parts of the split at `path` these sizes. Nothing happens, and false is
    /// returned, when there is no split there or it has another number of parts.
    pub fn set_sizes_at(&mut self, path: &[usize], sizes: &[Option<f32>]) -> bool {
        fn find<'a>(node: &'a mut Node, path: &[usize]) -> Option<&'a mut Node> {
            let Some((&part, rest)) = path.split_first() else { return Some(node) };
            let Kind::Split { parts, .. } = &mut node.kind else { return None };
            find(parts.get_mut(part)?, rest)
        }
        let Some(node) = self.root.as_mut().and_then(|root| find(root, path)) else { return false };
        let Kind::Split { parts, .. } = &mut node.kind else { return false };
        if parts.len() != sizes.len() {
            return false;
        }
        for (part, size) in parts.iter_mut().zip(sizes) {
            part.size = *size;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis;

    #[test]
    fn parts_with_a_size_have_it_and_the_others_share_what_is_left() {
        // 1000 long, a line of 1 between: 240 | the rest | 300.
        assert_eq!(lengths(&[Some(240.0), None, Some(300.0)], 1000.0, 1.0), [240.0, 458.0, 300.0]);
        // Two that share get half each.
        assert_eq!(lengths(&[Some(200.0), None, None], 1000.0, 0.0), [200.0, 400.0, 400.0]);
        // Every part has a size: the last one takes what is left over instead.
        assert_eq!(lengths(&[Some(200.0), Some(300.0)], 1000.0, 0.0), [200.0, 800.0]);
        // Room between pieces counts too.
        assert_eq!(lengths(&[None, None], 1012.0, 12.0), [500.0, 500.0]);
        // More asked for than there is: the sharing part has nothing, never less.
        assert_eq!(lengths(&[Some(700.0), None, Some(700.0)], 1000.0, 0.0), [700.0, 0.0, 700.0]);
        assert_eq!(lengths(&[], 1000.0, 1.0), Vec::<f32>::new());
    }

    #[test]
    fn dragging_a_line_moves_only_the_two_parts_beside_it() {
        // Files 240 | editor (the rest) | right 300, in a window 1000 wide. The line between
        // files and editor is at 240; drag it to 300.
        let sizes = [Some(240.0), None, Some(300.0)];
        let after = drag_line(&sizes, 0, 300.0, 1000.0, 0.0);
        assert_eq!(after, [Some(300.0), None, Some(300.0)]);
        assert_eq!(lengths(&after, 1000.0, 0.0), [300.0, 400.0, 300.0]);
        // The line between editor and right is at 700; drag it to 600: right grows to 400.
        let after = drag_line(&sizes, 1, 600.0, 1000.0, 0.0);
        assert_eq!(after, [Some(240.0), None, Some(400.0)]);
        assert_eq!(lengths(&after, 1000.0, 0.0), [240.0, 360.0, 400.0]);
    }

    #[test]
    fn the_pointer_holds_the_middle_of_the_room_between_two_pieces() {
        // Two pieces of 494 with 12 between them: the room is from 494 to 506, its middle at
        // 500. Holding it there changes nothing; moving it 50 to the right moves 50.
        let sizes = [None, None];
        assert_eq!(lengths(&drag_line(&sizes, 0, 500.0, 1000.0, 12.0), 1000.0, 12.0), [494.0, 494.0]);
        assert_eq!(lengths(&drag_line(&sizes, 0, 550.0, 1000.0, 12.0), 1000.0, 12.0), [544.0, 444.0]);
    }

    #[test]
    fn no_part_is_dragged_away_to_nothing() {
        let sizes = [Some(240.0), None];
        // Far to the left: the first part stops at the least.
        assert_eq!(drag_line(&sizes, 0, -500.0, 1000.0, 0.0), [Some(LEAST), None]);
        // Far to the right: the second part keeps the least.
        assert_eq!(lengths(&drag_line(&sizes, 0, 5000.0, 1000.0, 0.0), 1000.0, 0.0), [1000.0 - LEAST, LEAST]);
        // Two parts with less room than twice the least between them: half each at the worst.
        assert_eq!(lengths(&drag_line(&[None, None], 0, 0.0, 100.0, 0.0), 100.0, 0.0), [50.0, 50.0]);
    }

    #[test]
    fn parts_squeezed_to_nothing_are_left_alone_and_no_size_of_nothing_is_written() {
        // Editor and problems share what a fixed terminal leaves, and it leaves nothing.
        let sizes = [None, None, Some(300.0)];
        assert_eq!(lengths(&sizes, 300.0, 0.0), [0.0, 0.0, 300.0]);
        assert_eq!(drag_line(&sizes, 0, 10.0, 300.0, 0.0), sizes);
        // With a pixel or two to share, whatever is written is a real size.
        for length in [301.0, 302.0, 303.0, 310.0] {
            for pointer in [-50.0, 0.0, 1.0, 5.0, 500.0] {
                for size in drag_line(&sizes, 0, pointer, length, 0.0).into_iter().flatten() {
                    assert!(size >= 1.0, "a size of {size} for a split {length} long, pointer at {pointer}");
                }
            }
        }
    }

    #[test]
    fn a_part_that_shared_what_is_left_keeps_sharing_when_it_can() {
        // Two parts that both share: the smaller one gets a size, the larger keeps following
        // the window.
        assert_eq!(drag_line(&[None, None], 0, 300.0, 1000.0, 0.0), [Some(300.0), None]);
        assert_eq!(drag_line(&[None, None], 0, 700.0, 1000.0, 0.0), [None, Some(300.0)]);
        // Three that share: the two beside the line get sizes, so that the third is not
        // handed part of what was dragged.
        let after = drag_line(&[None, None, None], 0, 200.0, 900.0, 0.0);
        assert_eq!(after, [Some(200.0), Some(400.0), None]);
        assert_eq!(lengths(&after, 900.0, 0.0), [200.0, 400.0, 300.0]);
        // Every part has a size (the last takes what is left): dragging the last line gives
        // both their new sizes, and the lengths on screen are what was dragged.
        let after = drag_line(&[Some(200.0), Some(300.0)], 0, 350.0, 1000.0, 0.0);
        assert_eq!(lengths(&after, 1000.0, 0.0), [350.0, 650.0]);
    }

    #[test]
    fn a_line_that_is_not_there_changes_nothing() {
        let sizes = [Some(240.0), None];
        assert_eq!(drag_line(&sizes, 1, 500.0, 1000.0, 0.0), sizes);
        assert_eq!(drag_line(&sizes, 7, 500.0, 1000.0, 0.0), sizes);
        assert_eq!(drag_line(&[], 0, 500.0, 1000.0, 0.0), Vec::<Option<f32>>::new());
    }

    #[test]
    fn the_sizes_of_a_split_are_read_and_set_by_the_way_down_to_it() {
        let right = Node::split(Axis::Column, vec![Node::tabs(&["changes"]), Node::tabs(&["terminal"]).sized(220.0)]).sized(300.0);
        let mut layout = Layout::new(Node::split(Axis::Row, vec![Node::tabs(&["files"]).sized(210.0), Node::tabs(&["editor"]), right]));
        assert_eq!(layout.sizes_at(&[]), Some(vec![Some(210.0), None, Some(300.0)]));
        assert_eq!(layout.sizes_at(&[2]), Some(vec![None, Some(220.0)]));
        // A group of blocks is not a split, and neither is a way that leads nowhere.
        assert_eq!(layout.sizes_at(&[0]), None);
        assert_eq!(layout.sizes_at(&[5]), None);
        assert_eq!(layout.sizes_at(&[2, 0, 0]), None);

        assert!(layout.set_sizes_at(&[2], &[None, Some(180.0)]));
        assert_eq!(layout.sizes_at(&[2]), Some(vec![None, Some(180.0)]));
        // The other split is untouched.
        assert_eq!(layout.sizes_at(&[]), Some(vec![Some(210.0), None, Some(300.0)]));
        // The wrong number of sizes, or no split there: nothing changes.
        let before = layout.clone();
        assert!(!layout.set_sizes_at(&[2], &[None]));
        assert!(!layout.set_sizes_at(&[0], &[None, None]));
        assert!(!layout.set_sizes_at(&[9], &[None, None]));
        assert_eq!(layout, before);
        assert_eq!(Layout::default().sizes_at(&[]), None);
    }
}
