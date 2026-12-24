//! Where a window of its own goes on the screen. No screen code here.
//!
//! A block that is pulled out of the arrangement lives in a window of its own, and the template
//! remembers where that window was. Displays come and go (a laptop leaves its desk), so a
//! remembered place is checked against the displays that are there now before it is used: a
//! window must never open where nobody can see it or take hold of it.

/// A rectangle on a display: where a window is and how large. The numbers are in the units,
/// and counted from the corner, that the windowing system uses for the windows of that display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect { x, y, width, height }
    }

    fn right(&self) -> f32 {
        self.x + self.width
    }

    fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// Whether any part of this rectangle lies over `other`. Touching edges do not count.
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.shared_with(other) > 0.0
    }

    /// How much of this rectangle lies inside `other`, as an area. Nothing in common gives 0.
    fn shared_with(&self, other: &Rect) -> f32 {
        let across = self.right().min(other.right()) - self.x.max(other.x);
        let down = self.bottom().min(other.bottom()) - self.y.max(other.y);
        across.max(0.0) * down.max(0.0)
    }
}

/// A display a window can be on: the name the system knows it by (one that stays the same when
/// the display is unplugged and plugged in again), and the part of it that windows can use
/// (without a menu bar or a dock), counted the same way as the places of its windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub name: String,
    pub area: Rect,
}

/// What a window needs to stay usable, whatever a template says about its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// The smallest a window may be: width, then height.
    pub least: (f32, f32),
    /// How much of the window's top bar has to be on the display, across and down, for the
    /// window to count as within reach: enough to take hold of it and drag it back.
    pub hold: (f32, f32),
}

/// Where a window opens now that was remembered at `rect`, on the display called `on` (when the
/// template names one): which of `displays`, by its place in the list, and at which rectangle
/// there. None when there is no display at all.
///
/// The display the template names is taken when it is still there. Without one, the display
/// that holds most of the rectangle is taken; when the rectangle touches none of them, the
/// first, which is the main one. The rectangle is then kept within reach on that display (see
/// `keep_within_reach`).
pub fn settle(rect: Rect, on: Option<&str>, displays: &[Display], limits: Limits) -> Option<(usize, Rect)> {
    let named = on.and_then(|name| displays.iter().position(|display| display.name == name));
    let index = match named {
        Some(index) => index,
        None => {
            let mut best = (0, 0.0);
            for (index, display) in displays.iter().enumerate() {
                let shared = rect.shared_with(&display.area);
                if shared > best.1 {
                    best = (index, shared);
                }
            }
            best.0
        }
    };
    let display = displays.get(index)?;
    Some((index, keep_within_reach(rect, display.area, limits)))
}

/// Makes sure a window at `rect` can be seen and taken hold of on a display whose usable part
/// is `area`.
///
/// The size is brought between the least a window may be and what the display has room for.
/// The place is left exactly as it was while enough of the window's top bar is on the display,
/// even if the rest hangs over an edge: people park windows that way on purpose. A window whose
/// bar is out of reach is moved wholly onto the display, by the shortest way.
pub fn keep_within_reach(rect: Rect, area: Rect, limits: Limits) -> Rect {
    let width = rect.width.max(limits.least.0).min(area.width);
    let height = rect.height.max(limits.least.1).min(area.height);
    let sized = Rect { width, height, ..rect };

    let (across, down) = (limits.hold.0.min(width), limits.hold.1.min(height));
    let bar_across = sized.right().min(area.right()) - sized.x.max(area.x);
    let top_on_display = sized.y >= area.y && sized.y + down <= area.bottom();
    if top_on_display && bar_across >= across {
        return sized;
    }
    // `max` after `min`: on a display too small for the window, its top left corner wins.
    let x = sized.x.min(area.right() - width).max(area.x);
    let y = sized.y.min(area.bottom() - height).max(area.y);
    Rect { x, y, width, height }
}

/// Where a window opens that has no remembered place: over the middle of the main window, at
/// half its width and height. When a window is there already (two blocks pulled out one after
/// the other), the new one is set `step` further down and to the right, as often as it takes,
/// so that no window hides another one exactly.
pub fn first_place(main_window: Rect, taken: &[Rect], step: f32) -> Rect {
    let (width, height) = (main_window.width / 2.0, main_window.height / 2.0);
    let mut place = Rect { x: main_window.x + width / 2.0, y: main_window.y + height / 2.0, width, height };
    // A step of nothing would never get away from a place that is taken.
    let same_corner = |a: &Rect, b: &Rect| (a.x - b.x).abs() < 1.0 && (a.y - b.y).abs() < 1.0;
    while step > 0.0 && taken.iter().any(|other| same_corner(other, &place)) {
        place.x += step;
        place.y += step;
    }
    place
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits { least: (240.0, 140.0), hold: (80.0, 26.0) };

    /// A laptop's own display, with a menu bar along the top.
    fn laptop() -> Display {
        Display { name: "laptop".into(), area: Rect::new(0.0, 25.0, 1440.0, 875.0) }
    }

    /// A second display to the right of the laptop, on a system that counts all displays in
    /// one go (the second one starts where the first ends).
    fn beside() -> Display {
        Display { name: "desk".into(), area: Rect::new(1440.0, 0.0, 1920.0, 1080.0) }
    }

    #[test]
    fn rectangles_overlap_when_they_share_any_area_and_not_when_they_only_touch() {
        let main = Rect::new(100.0, 100.0, 800.0, 600.0);
        // A window lying on the main window, wholly or with a corner.
        assert!(Rect::new(200.0, 200.0, 300.0, 200.0).overlaps(&main));
        assert!(Rect::new(50.0, 50.0, 100.0, 100.0).overlaps(&main));
        // Beside it, edge to edge, and far away.
        assert!(!Rect::new(900.0, 100.0, 300.0, 600.0).overlaps(&main));
        assert!(!Rect::new(1200.0, 900.0, 300.0, 200.0).overlaps(&main));
    }

    #[test]
    fn a_window_that_is_on_its_display_stays_where_it_was() {
        let rect = Rect::new(300.0, 200.0, 640.0, 420.0);
        assert_eq!(settle(rect, Some("laptop"), &[laptop()], LIMITS), Some((0, rect)));
        assert_eq!(settle(rect, None, &[laptop()], LIMITS), Some((0, rect)));
    }

    #[test]
    fn a_window_that_is_off_every_display_is_brought_back() {
        // Remembered on a display far to the right that is not there any more.
        let rect = Rect::new(5000.0, 3000.0, 640.0, 420.0);
        let (index, settled) = settle(rect, Some("gone"), &[laptop()], LIMITS).unwrap();
        assert_eq!(index, 0);
        // Wholly on the display, in the corner nearest to where it was, at its old size.
        assert_eq!(settled, Rect::new(1440.0 - 640.0, 900.0 - 420.0, 640.0, 420.0));
        // And one that was up and to the left of everything.
        let settled = settle(Rect::new(-900.0, -700.0, 640.0, 420.0), None, &[laptop()], LIMITS).unwrap().1;
        assert_eq!(settled, Rect::new(0.0, 25.0, 640.0, 420.0));
    }

    #[test]
    fn a_window_whose_display_is_gone_opens_on_the_main_display() {
        // Each display counts from its own corner here, so the numbers alone say nothing about
        // which display was meant: the main one, first in the list, takes the window.
        let main = Display { name: "main".into(), area: Rect::new(0.0, 25.0, 1440.0, 875.0) };
        let other = Display { name: "other".into(), area: Rect::new(0.0, 0.0, 1920.0, 1080.0) };
        let rect = Rect::new(200.0, 100.0, 640.0, 420.0);
        assert_eq!(settle(rect, Some("unplugged"), &[main.clone(), other.clone()], LIMITS), Some((0, rect)));
        // While it is there, the display the template names is the one, wherever it is listed.
        assert_eq!(settle(rect, Some("other"), &[main, other], LIMITS), Some((1, rect)));
    }

    #[test]
    fn without_a_name_the_display_that_holds_most_of_the_window_is_taken() {
        let displays = [laptop(), beside()];
        // Mostly on the second display, a little of it still on the first.
        let rect = Rect::new(1400.0, 100.0, 640.0, 420.0);
        assert_eq!(settle(rect, None, &displays, LIMITS), Some((1, rect)));
        // Mostly on the first.
        let rect = Rect::new(900.0, 100.0, 640.0, 420.0);
        assert_eq!(settle(rect, None, &displays, LIMITS).unwrap().0, 0);
    }

    #[test]
    fn a_named_display_wins_over_where_the_numbers_point() {
        // The displays were put the other way round since: the numbers now point at the
        // laptop, but the window belongs on the desk display and is moved onto it.
        let rect = Rect::new(100.0, 100.0, 640.0, 420.0);
        let (index, settled) = settle(rect, Some("desk"), &[laptop(), beside()], LIMITS).unwrap();
        assert_eq!(index, 1);
        assert_eq!(settled, Rect::new(1440.0, 100.0, 640.0, 420.0));
    }

    #[test]
    fn without_a_display_there_is_nowhere_to_put_a_window() {
        assert_eq!(settle(Rect::new(0.0, 0.0, 640.0, 420.0), None, &[], LIMITS), None);
    }

    #[test]
    fn a_window_larger_than_the_display_is_made_to_fit() {
        let area = laptop().area;
        let settled = keep_within_reach(Rect::new(-200.0, -200.0, 3000.0, 2000.0), area, LIMITS);
        assert_eq!(settled, area);
    }

    #[test]
    fn a_window_too_small_to_use_gets_the_least_size() {
        let settled = keep_within_reach(Rect::new(300.0, 200.0, 3.0, 1.0), laptop().area, LIMITS);
        assert_eq!(settled, Rect::new(300.0, 200.0, 240.0, 140.0));
        // On a display smaller than the least size, the display decides.
        let tiny = Rect::new(0.0, 0.0, 200.0, 100.0);
        assert_eq!(keep_within_reach(Rect::new(0.0, 0.0, 3.0, 1.0), tiny, LIMITS), tiny);
    }

    #[test]
    fn a_window_hanging_over_an_edge_stays_while_its_bar_can_be_reached() {
        let area = laptop().area;
        // Half of it is past the right edge and its lower part is below the display: the bar
        // is still there to drag it by.
        let parked = Rect::new(1440.0 - 320.0, 700.0, 640.0, 420.0);
        assert_eq!(keep_within_reach(parked, area, LIMITS), parked);
        // The same on the left.
        let parked = Rect::new(-500.0, 300.0, 640.0, 420.0);
        assert_eq!(keep_within_reach(parked, area, LIMITS), parked);
    }

    #[test]
    fn a_window_whose_bar_is_out_of_reach_is_moved_wholly_onto_the_display() {
        let area = laptop().area;
        // Only a sliver of the bar is left at the right edge.
        let settled = keep_within_reach(Rect::new(1440.0 - 20.0, 300.0, 640.0, 420.0), area, LIMITS);
        assert_eq!(settled, Rect::new(800.0, 300.0, 640.0, 420.0));
        // The bar is under the menu bar, above the usable part.
        let settled = keep_within_reach(Rect::new(300.0, -10.0, 640.0, 420.0), area, LIMITS);
        assert_eq!(settled, Rect::new(300.0, 25.0, 640.0, 420.0));
        // The bar is below the bottom edge.
        let settled = keep_within_reach(Rect::new(300.0, 895.0, 640.0, 420.0), area, LIMITS);
        assert_eq!(settled, Rect::new(300.0, 480.0, 640.0, 420.0));
    }

    #[test]
    fn settling_twice_changes_nothing_more() {
        let area = laptop().area;
        for rect in [Rect::new(5000.0, 3000.0, 640.0, 420.0), Rect::new(-900.0, -700.0, 9000.0, 1.0), Rect::new(1300.0, 880.0, 300.0, 300.0)] {
            let once = keep_within_reach(rect, area, LIMITS);
            assert_eq!(keep_within_reach(once, area, LIMITS), once, "{rect:?}");
        }
    }

    #[test]
    fn a_window_without_a_place_opens_over_the_middle_of_the_main_window() {
        let main_window = Rect::new(100.0, 50.0, 1100.0, 720.0);
        assert_eq!(first_place(main_window, &[], 26.0), Rect::new(375.0, 230.0, 550.0, 360.0));
    }

    #[test]
    fn two_new_windows_do_not_open_exactly_on_top_of_each_other() {
        let main_window = Rect::new(100.0, 50.0, 1100.0, 720.0);
        let first = first_place(main_window, &[], 26.0);
        let second = first_place(main_window, &[first], 26.0);
        assert_eq!(second, Rect::new(401.0, 256.0, 550.0, 360.0));
        let third = first_place(main_window, &[first, second], 26.0);
        assert_eq!((third.x, third.y), (427.0, 282.0));
        // A window that was moved away leaves its place free again.
        assert_eq!(first_place(main_window, &[second], 26.0), first);
        // Without a step there is no way out of a taken place, and no endless search for one.
        assert_eq!(first_place(main_window, &[first], 0.0), first);
    }
}
