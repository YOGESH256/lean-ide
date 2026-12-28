//! The suggestions for one word: which are shown, in which order, and which one is marked.

use crate::take::{Change, replaced, take};
use crate::Spot;
use lsp::{Suggestion, Suggestions};
use text::{Buffer, Pos};

/// How many rows of the list can be seen at once.
pub const MOST_ROWS: usize = 10;

/// The suggestions a helper gave for one word.
#[derive(Debug)]
pub struct List {
    /// The place they are for.
    pub(crate) spot: Spot,
    /// They are what the helper said after a sign was typed, before the first letter of the
    /// word. For a word it may have other names.
    pub(crate) after_sign: bool,
    items: Vec<Suggestion>,
    /// The helper has more: it wants to be asked again when the word grows.
    pub(crate) incomplete: bool,
    /// The ones that fit the typed letters, the best first, as places in `items`.
    fitting: Vec<usize>,
    /// The marked one, as a place in `fitting`.
    marked: usize,
    /// The first one in view, as a place in `fitting`. It moves only when the marked one
    /// would be out of view.
    top: usize,
    /// The person moved the mark (otherwise it is on the best one).
    moved: bool,
}

/// One row to draw.
#[derive(Debug)]
pub struct Row<'a> {
    pub suggestion: &'a Suggestion,
    pub marked: bool,
    /// What `mark` wants, to mark this row.
    pub index: usize,
}

impl List {
    pub(crate) fn new(spot: Spot, after_sign: bool, found: Suggestions, buffer: &Buffer, cursor: Pos) -> Self {
        let mut list = Self { spot, after_sign, items: found.items, incomplete: found.incomplete, fitting: Vec::new(), marked: 0, top: 0, moved: false };
        list.narrow(buffer, cursor);
        list
    }

    /// Keeps what fits the letters typed so far, the best first, and marks the best.
    pub(crate) fn narrow(&mut self, buffer: &Buffer, cursor: Pos) {
        let mut fitting: Vec<(Fit, usize)> = Vec::new();
        for (index, item) in self.items.iter().enumerate() {
            let typed = buffer.slice(replaced(item, &self.spot, buffer, cursor).start..cursor);
            if let Some(fit) = fit(&item.filter, &typed) {
                fitting.push((fit, index));
            }
        }
        // How well it fits comes first, then what the helper prefers, then the helper's order.
        fitting.sort_by(|(fit_a, a), (fit_b, b)| {
            let (one, other) = (&self.items[*a], &self.items[*b]);
            fit_a.cmp(fit_b).then(other.preselect.cmp(&one.preselect)).then_with(|| one.sort.cmp(&other.sort)).then_with(|| one.label.cmp(&other.label))
        });
        self.fitting = fitting.into_iter().map(|(_, index)| index).collect();
        self.marked = 0;
        self.top = 0;
        self.moved = false;
    }

    /// Whether no suggestion fits the typed letters.
    pub fn is_empty(&self) -> bool {
        self.fitting.is_empty()
    }

    /// How many fit.
    pub fn len(&self) -> usize {
        self.fitting.len()
    }

    /// Where the word begins that the list is for: it is drawn under that place.
    pub fn word(&self) -> Pos {
        self.spot.word
    }

    /// Moves the mark down (`by` 1) or up (-1). Past the last comes the first again.
    pub fn step(&mut self, by: isize) {
        if !self.is_empty() {
            self.mark((self.marked as isize + by).rem_euclid(self.len() as isize) as usize);
        }
    }

    /// Marks a row, by its `index`.
    pub fn mark(&mut self, index: usize) {
        if index < self.len() {
            self.marked = index;
            self.top = self.first_in_view(MOST_ROWS);
            self.moved = true;
        }
    }

    /// The first row to draw when `most` fit on the screen, so that the marked one is seen.
    fn first_in_view(&self, most: usize) -> usize {
        self.top.max((self.marked + 1).saturating_sub(most)).min(self.marked)
    }

    /// The rows to draw when `most` fit on the screen: the marked one is always among them.
    pub fn rows(&self, most: usize) -> Vec<Row<'_>> {
        let first = self.first_in_view(most);
        let row = |(index, item): (usize, &usize)| Row { suggestion: &self.items[*item], marked: index == self.marked, index };
        self.fitting.iter().enumerate().skip(first).take(most).map(row).collect()
    }

    /// A newer answer took the place of `old` while the person had moved the mark: the mark
    /// stays on the same suggestion, if that is still there.
    pub(crate) fn keep_mark_of(&mut self, old: &List) {
        let Some(chosen) = old.fitting.get(old.marked).filter(|_| old.moved).map(|index| &old.items[*index]) else { return };
        let same = |index: &usize| self.items[*index].label == chosen.label && self.items[*index].detail == chosen.detail;
        if let Some(place) = self.fitting.iter().position(same) {
            self.mark(place);
        }
    }

    /// What taking the marked suggestion does to the text. None when nothing fits.
    pub fn taken(&self, buffer: &Buffer, cursor: Pos) -> Option<Change> {
        Some(take(&self.items[*self.fitting.get(self.marked)?], &self.spot, buffer, cursor))
    }
}

/// How well a name fits the typed letters, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// It is what was typed.
    Same,
    /// It begins with it.
    Begins,
    /// It begins with it when capital letters do not count.
    BeginsAnyCase,
    /// It has it further on.
    Holds,
    /// It has the letters in that order, with others between them ("sbt" in "subtotal").
    Scattered,
}

/// How well `name` fits what was typed, or None when it does not. Before the first letter
/// everything fits equally well.
fn fit(name: &str, typed: &str) -> Option<Fit> {
    if typed.is_empty() {
        return Some(Fit::Begins);
    }
    if name == typed {
        return Some(Fit::Same);
    }
    if name.starts_with(typed) {
        return Some(Fit::Begins);
    }
    let (name, typed) = (name.to_lowercase(), typed.to_lowercase());
    if name.starts_with(&typed) {
        return Some(Fit::BeginsAnyCase);
    }
    if name.contains(&typed) {
        return Some(Fit::Holds);
    }
    // The first letter must be the same, or nearly every long name would fit.
    let mut letters = name.chars();
    let same_first = letters.clone().next() == typed.chars().next();
    (same_first && typed.chars().all(|wanted| letters.any(|letter| letter == wanted))).then_some(Fit::Scattered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_from_exactly_to_loosely_or_not_at_all() {
        assert_eq!(fit("total", ""), Some(Fit::Begins));
        assert_eq!(fit("total", "total"), Some(Fit::Same));
        assert_eq!(fit("total", "tot"), Some(Fit::Begins));
        assert_eq!(fit("Total", "tot"), Some(Fit::BeginsAnyCase));
        assert_eq!(fit("subtotal", "tot"), Some(Fit::Holds));
        assert_eq!(fit("subtotal", "sbt"), Some(Fit::Scattered));
        assert_eq!(fit("subtotal", "btl"), None);
        assert_eq!(fit("subtotal", "subtotals"), None);
        assert_eq!(fit("Été", "ét"), Some(Fit::BeginsAnyCase));
    }
}
