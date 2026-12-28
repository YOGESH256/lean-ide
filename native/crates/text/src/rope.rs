//! How the text is kept: a rope, that is, a tree with pieces of the text as its leaves.
//!
//! The leaves, read from left to right, are the text. A branch holds no text. It has two sides
//! and knows the totals of what lies under it: how many bytes, and how many line ends ("⏎").
//! This is the text `let a = 1⏎let b = 2⏎print(a)⏎print(b)⏎` in three leaves (real leaves are
//! much longer, up to `LEAF_MAX` bytes):
//!
//! ```text
//!                      38 bytes, 4 line ends
//!                     /                     \
//!        20 bytes, 2 line ends               \
//!           /            \                    \
//!   "let a = 1⏎"   "let b = 2⏎"    "print(a)⏎print(b)⏎"
//! ```
//!
//! **Finding a place.** Where does line 3 start (counted from 0: `print(b)`)? The left side of
//! the top has 2 line ends, so line 3 is on the right side, and there it starts after the
//! first line end (3 - 2 = 1). Two steps instead of reading three lines. A file of a million
//! lines is about 15 steps high.
//!
//! **Making a change.** An `x` is typed after `let b`. The leaf `let b = 2⏎` is not changed;
//! nothing in the tree ever is. A new leaf `let bx = 2⏎` is made, and new branches above it, up
//! to the top. The new top uses the other leaves again just as they are:
//!
//! ```text
//!   the top before ------------ \ ------------------------ \
//!          |                     |                          |
//!       "let a = 1⏎"       "let b = 2⏎"        "print(a)⏎print(b)⏎"
//!          |                                                |
//!   the top now --- "let bx = 2⏎" ------------------------ /
//! ```
//!
//! So a change costs one leaf and one path, however long the text is. And whoever still holds
//! the old top still has the old text, whole and unchanged: that is all a snapshot is, and all
//! that Undo has to keep of a deleted stretch. The old leaf is given back when nobody holds it
//! any more; `Arc` (a shared pointer that counts its holders, also across threads) sees to that.
//!
//! **Two promises about the leaves.**
//! 1. A leaf is cut between letters, never inside one, so each leaf is good text by itself.
//! 2. A line that fits in a leaf is, as good as always, in one leaf. Such a line can be handed
//!    out as it lies there. A longer line (a file packed into one line) goes over many leaves,
//!    so that typing in it copies one leaf and not the whole line.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Arc, LazyLock};

/// The most bytes in one leaf. Larger leaves mean a lower tree and more to copy for each
/// letter typed. This size was chosen by measuring (see `examples/measure.rs`).
const LEAF_MAX: usize = 2048;
/// How full leaves are made when a long text is cut up: there is room left to type.
const LEAF_FILL: usize = LEAF_MAX / 4 * 3;
/// A leaf shorter than this is put together with its neighbour when a change touches the two.
const LEAF_MIN: usize = LEAF_MAX / 4;

/// What is counted in a stretch of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub bytes: usize,
    pub line_ends: usize,
    /// The length in UTF-16 units, the way macOS and language helpers count: most letters are
    /// one unit, an emoji is two.
    pub utf16: usize,
    /// Carriage returns (CR). A file's line ends are kept without them, so these are strays.
    pub returns: usize,
}

impl Totals {
    fn of(text: &str) -> Self {
        let count = |wanted: u8| text.bytes().filter(|byte| *byte == wanted).count();
        let utf16 = if text.is_ascii() { text.len() } else { text.encode_utf16().count() };
        Self { bytes: text.len(), line_ends: count(b'\n'), utf16, returns: count(b'\r') }
    }

    fn plus(self, other: Self) -> Self {
        Self {
            bytes: self.bytes + other.bytes,
            line_ends: self.line_ends + other.line_ends,
            utf16: self.utf16 + other.utf16,
            returns: self.returns + other.returns,
        }
    }
}

/// One place in the tree. A node is never changed once it is made.
enum Node {
    /// A piece of the text. Only the tree of an empty text has an empty leaf.
    Leaf { text: Box<str>, totals: Totals },
    /// Two sides, one after the other in the text.
    Branch { left: Arc<Node>, right: Arc<Node>, totals: Totals, height: usize },
}

impl Node {
    fn leaf(text: &str) -> Arc<Self> {
        Arc::new(Node::Leaf { text: text.into(), totals: Totals::of(text) })
    }

    fn branch(left: Arc<Node>, right: Arc<Node>) -> Arc<Self> {
        let totals = left.totals().plus(right.totals());
        let height = left.height().max(right.height()) + 1;
        Arc::new(Node::Branch { left, right, totals, height })
    }

    fn totals(&self) -> Totals {
        match self {
            Node::Leaf { totals, .. } | Node::Branch { totals, .. } => *totals,
        }
    }

    fn bytes(&self) -> usize {
        self.totals().bytes
    }

    /// How many steps it is down to the deepest leaf.
    fn height(&self) -> usize {
        match self {
            Node::Leaf { .. } => 0,
            Node::Branch { height, .. } => *height,
        }
    }
}

// ---- putting trees together and cutting them, with the tree kept in balance ----
//
// In balance means: the two sides of every branch are equally high, or one is one step higher.
// That keeps a tree of a million leaves about 20 steps high. (It is the rule of the "AVL tree",
// the oldest tree that balances itself.)

/// One tree with the text of `left` and then that of `right`. The leaves stay as they are.
fn link(left: Arc<Node>, right: Arc<Node>) -> Arc<Node> {
    // The lower tree goes to where the higher one is about as low as it is.
    if left.height() > right.height() + 1
        && let Node::Branch { left: outer, right: inner, .. } = &*left
    {
        return balanced(outer.clone(), link(inner.clone(), right));
    }
    if right.height() > left.height() + 1
        && let Node::Branch { left: inner, right: outer, .. } = &*right
    {
        return balanced(link(left, inner.clone()), outer.clone());
    }
    Node::branch(left, right)
}

/// A branch of two sides of which one may be two steps higher than the other: then part of the
/// higher side is moved over to the lower one.
fn balanced(left: Arc<Node>, right: Arc<Node>) -> Arc<Node> {
    if right.height() > left.height() + 1
        && let Node::Branch { left: inner, right: outer, .. } = &*right
    {
        if inner.height() > outer.height()
            && let Node::Branch { left: a, right: b, .. } = &**inner
        {
            return Node::branch(Node::branch(left, a.clone()), Node::branch(b.clone(), outer.clone()));
        }
        return Node::branch(Node::branch(left, inner.clone()), outer.clone());
    }
    if left.height() > right.height() + 1
        && let Node::Branch { left: outer, right: inner, .. } = &*left
    {
        if inner.height() > outer.height()
            && let Node::Branch { left: a, right: b, .. } = &**inner
        {
            return Node::branch(Node::branch(outer.clone(), a.clone()), Node::branch(b.clone(), right));
        }
        return Node::branch(outer.clone(), Node::branch(inner.clone(), right));
    }
    Node::branch(left, right)
}

/// `link` for sides that may be missing.
fn link_any(left: Option<Arc<Node>>, right: Option<Arc<Node>>) -> Option<Arc<Node>> {
    match (left, right) {
        (Some(left), Some(right)) => Some(link(left, right)),
        (one, other) => one.or(other),
    }
}

/// The text before byte `at` and the text from there on, each as a tree. A side without text
/// is None. Only the leaf that is cut is copied.
fn cut_tree(node: &Arc<Node>, at: usize) -> (Option<Arc<Node>>, Option<Arc<Node>>) {
    if at == 0 {
        return (None, Some(node.clone()));
    }
    if at >= node.bytes() {
        return (Some(node.clone()), None);
    }
    match &**node {
        Node::Leaf { text, .. } => (Some(Node::leaf(&text[..at])), Some(Node::leaf(&text[at..]))),
        Node::Branch { left, right, .. } if at <= left.bytes() => {
            let (before, after) = cut_tree(left, at);
            (before, link_any(after, Some(right.clone())))
        }
        Node::Branch { left, right, .. } => {
            let (before, after) = cut_tree(right, at - left.bytes());
            (link_any(Some(left.clone()), before), after)
        }
    }
}

/// A tree of a text of any length.
fn tree_of(text: &str) -> Arc<Node> {
    let mut leaves = Vec::with_capacity(text.len() / LEAF_FILL + 1);
    let mut rest = text;
    while rest.len() > LEAF_MAX {
        let (leaf, after) = rest.split_at(leaf_end(rest));
        leaves.push(Node::leaf(leaf));
        rest = after;
    }
    leaves.push(Node::leaf(rest));
    tree_over(&leaves)
}

/// A tree over these leaves: half of them on each side.
fn tree_over(leaves: &[Arc<Node>]) -> Arc<Node> {
    match leaves {
        [leaf] => leaf.clone(),
        _ => {
            let (left, right) = leaves.split_at(leaves.len() / 2);
            Node::branch(tree_over(left), tree_over(right))
        }
    }
}

/// Where the first leaf of `text` ends, which is too long for one leaf: right after a line end
/// if there is any in reach, otherwise between two letters.
fn leaf_end(text: &str) -> usize {
    // Leaves of about the same length, so that no scrap is left over at the end.
    let ideal = text.len() / text.len().div_ceil(LEAF_FILL);
    let bytes = text.as_bytes();
    let line_end_in = |range: Range<usize>, from_behind: bool| {
        let mut places = range;
        let is_line_end = |at: &usize| bytes[*at] == b'\n';
        if from_behind { places.rfind(is_line_end) } else { places.find(is_line_end) }
    };
    line_end_in(ideal / 2..ideal, true)
        .or_else(|| line_end_in(ideal..LEAF_MAX, false))
        .or_else(|| line_end_in(0..ideal / 2, true))
        .map_or_else(|| text.floor_char_boundary(ideal), |at| at + 1)
}

/// Whether two leaves that have come to stand side by side should be put together (and cut
/// again, if they are too long for one).
fn should_glue(left: &str, right: &str) -> bool {
    if left.len() + right.len() <= LEAF_MAX || left.len().min(right.len()) < LEAF_MIN {
        return true;
    }
    // A line that goes over from one into the other, though it would fit into one leaf.
    let start = left.len() - left.rfind('\n').map_or(0, |at| at + 1);
    start > 0 && start + right.find('\n').unwrap_or(right.len()) < LEAF_MAX
}

// ---- the rope ----

/// A text, kept as the tree described at the top of this file. Making a copy (`clone`) costs
/// nothing to speak of: the copy is a second pointer to the same top.
///
/// Places in it are counted in bytes from the start. They must be between two letters.
#[derive(Clone)]
pub struct Rope {
    top: Arc<Node>,
}

/// The empty text is needed often (most changes take nothing out, or put nothing in), so one
/// is made and shared.
static EMPTY: LazyLock<Rope> = LazyLock::new(|| Rope { top: Node::leaf("") });

impl Default for Rope {
    fn default() -> Self {
        EMPTY.clone()
    }
}

impl From<&str> for Rope {
    fn from(text: &str) -> Self {
        if text.is_empty() { Self::default() } else { Self { top: tree_of(text) } }
    }
}

impl Rope {
    pub fn totals(&self) -> Totals {
        self.top.totals()
    }

    /// The length in bytes.
    pub fn len(&self) -> usize {
        self.top.bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // ---- changing: every change gives a new rope ----

    /// The text before byte `at`, and the text from there on.
    pub fn cut(&self, at: usize) -> (Rope, Rope) {
        let (before, after) = cut_tree(&self.top, at);
        let rope = |tree: Option<Arc<Node>>| tree.map_or_else(Rope::default, |top| Rope { top });
        (rope(before), rope(after))
    }

    /// This text and then `after`. The two leaves that meet are put together where that keeps
    /// the promises about leaves; all others are used as they are.
    pub fn join(&self, after: &Rope) -> Rope {
        if self.is_empty() {
            return after.clone();
        }
        if after.is_empty() {
            return self.clone();
        }
        let (left, right) = (self.leaf_at(self.len()).0, after.leaf_at(0).0);
        if !should_glue(left, right) {
            return Rope { top: link(self.top.clone(), after.top.clone()) };
        }
        let seam = tree_of(&[left, right].concat());
        let (before, _) = cut_tree(&self.top, self.len() - left.len());
        let (_, behind) = cut_tree(&after.top, right.len());
        let start = before.map_or(seam.clone(), |before| link(before, seam));
        Rope { top: behind.map_or(start.clone(), |behind| link(start, behind)) }
    }

    /// The text with the bytes `range` taken out and `with` put in their place; and what was
    /// taken out.
    pub fn replace(&self, range: Range<usize>, with: &Rope) -> (Rope, Rope) {
        let (rest, after) = self.cut(range.end);
        let (before, removed) = rest.cut(range.start);
        (before.join(with).join(&after), removed)
    }

    // ---- finding places: walks from the top down to one leaf ----

    /// The leaf that holds byte `at`, and where that leaf starts. At a seam it is the leaf
    /// behind it; at the end of the text it is the last leaf.
    pub fn leaf_at(&self, at: usize) -> (&str, usize) {
        let (mut node, mut start) = (&*self.top, 0);
        loop {
            match node {
                Node::Leaf { text, .. } => return (text, start),
                Node::Branch { left, right, .. } => {
                    if at < start + left.bytes() {
                        node = left;
                    } else {
                        start += left.bytes();
                        node = right;
                    }
                }
            }
        }
    }

    /// The byte at which line `line` starts (counted from 0). For a line behind the last one:
    /// the end of the text.
    pub fn line_start(&self, line: usize) -> usize {
        let (_, leaf_start, at) = self.leaf_before_line(line);
        leaf_start + at
    }

    /// Where line `line` starts, as the leaf that holds the line end before it, where that leaf
    /// starts, and the place in the leaf. (That can be the very end of the leaf: the line
    /// itself is then in the next one.)
    pub fn leaf_before_line(&self, line: usize) -> (&str, usize, usize) {
        if line == 0 || line > self.totals().line_ends {
            let at = if line == 0 { 0 } else { self.len() };
            let (leaf, start) = self.leaf_at(at);
            return (leaf, start, at - start);
        }
        // The line starts behind this many line ends. Walk to the leaf that holds the last one.
        let (mut node, mut start, mut ends) = (&*self.top, 0, line);
        loop {
            match node {
                Node::Branch { left, right, .. } => {
                    let on_the_left = left.totals();
                    if ends <= on_the_left.line_ends {
                        node = left;
                    } else {
                        ends -= on_the_left.line_ends;
                        start += on_the_left.bytes;
                        node = right;
                    }
                }
                Node::Leaf { text, .. } => {
                    let end = text.match_indices('\n').nth(ends - 1).map_or(text.len(), |(at, _)| at + 1);
                    return (text, start, end);
                }
            }
        }
    }

    /// What is counted in the text before byte `at`: its line ends say which line `at` is on.
    pub fn totals_before(&self, at: usize) -> Totals {
        let (mut node, mut before) = (&*self.top, Totals::default());
        loop {
            match node {
                Node::Leaf { text, .. } => return before.plus(Totals::of(&text[..at - before.bytes])),
                Node::Branch { left, right, .. } => {
                    if at < before.bytes + left.bytes() {
                        node = left;
                    } else {
                        before = before.plus(left.totals());
                        node = right;
                    }
                }
            }
        }
    }

    /// The byte that has `units` UTF-16 units before it. In the middle of an emoji: the byte
    /// after it. Past the end: the end.
    pub fn byte_at_utf16(&self, units: usize) -> usize {
        let (mut node, mut start, mut left_over) = (&*self.top, 0, units);
        loop {
            match node {
                Node::Leaf { text, .. } => {
                    let mut seen = 0;
                    let reached = text.char_indices().find(|(_, letter)| {
                        let here = seen >= left_over;
                        seen += letter.len_utf16();
                        here
                    });
                    return start + reached.map_or(text.len(), |(at, _)| at);
                }
                Node::Branch { left, right, .. } => {
                    let on_the_left = left.totals();
                    if left_over < on_the_left.utf16 {
                        node = left;
                    } else {
                        left_over -= on_the_left.utf16;
                        start += on_the_left.bytes;
                        node = right;
                    }
                }
            }
        }
    }

    // ---- reading ----

    /// The bytes `range` of the text, piece by piece, without copying anything.
    pub fn chunks(&self, range: Range<usize>) -> Chunks<'_> {
        Chunks { waiting: vec![&self.top], skip: range.start, left: range.end.saturating_sub(range.start) }
    }

    /// The lines from line `first` on, without their line ends. There is always at least one:
    /// an empty text is one empty line, and after the last line end comes one more line.
    pub fn lines_from(&self, first: usize) -> Lines<'_> {
        let over = first > self.totals().line_ends;
        Lines { chunks: self.chunks(self.line_start(first)..self.len()), rest: "", over }
    }

    /// The bytes `range` as a string. Copies nothing when they lie in one leaf.
    pub fn read(&self, range: Range<usize>) -> Cow<'_, str> {
        let (leaf, start) = self.leaf_at(range.start);
        if range.end <= start + leaf.len() {
            return Cow::Borrowed(&leaf[range.start - start..range.end - start]);
        }
        let mut text = String::with_capacity(range.len());
        text.extend(self.chunks(range));
        Cow::Owned(text)
    }

    /// The nearest place at `at` or before it that is between two letters.
    pub fn letter_start(&self, at: usize) -> usize {
        // (Leaves are cut between letters, so the start of the leaf is such a place.)
        let (leaf, start) = self.leaf_at(at);
        start + leaf.floor_char_boundary(at - start)
    }

    // ---- comparing ----

    /// Where two texts differ: the stretch of this one, and the stretch of `now` that stands in
    /// its place. Before and behind the stretch they are the same. None when all is the same.
    ///
    /// After a few changes most of the tree is still shared by the two, and what is shared is
    /// passed over without a look. So this costs about as much as the changes did.
    pub fn difference(&self, now: &Rope) -> Option<(Range<usize>, Range<usize>)> {
        let (old_len, new_len) = (self.len(), now.len());
        let mut start = same_length(&self.top, &now.top, Side::Start);
        if start == old_len && start == new_len {
            return None;
        }
        // Two different letters can start with the same byte: back to the start of the letter.
        start = self.letter_start(start).min(now.letter_start(start));
        // What is the same at the end must not reach into what is the same at the start: from
        // "aa" to "aaa" both are "aa".
        let mut end = same_length(&self.top, &now.top, Side::End).min(old_len.min(new_len) - start);
        // They can end with the same byte as well: on to the end of the letter.
        while self.letter_start(old_len - end) != old_len - end || now.letter_start(new_len - end) != new_len - end {
            end -= 1;
        }
        Some((start..old_len - end, start..new_len - end))
    }
}

/// From which side two texts are compared.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Start,
    End,
}

/// How many bytes two texts have in common, counted from one side.
fn same_length(old: &Arc<Node>, new: &Arc<Node>, side: Side) -> usize {
    // What is still to be compared of each text; the next piece is the last of the list. The
    // next pieces of the two always start at the same place, `same` bytes from the side.
    let (mut olds, mut news) = (vec![old], vec![new]);
    let mut same = 0;
    // How much of the next piece has been compared, when that piece is a leaf.
    let (mut old_done, mut new_done) = (0, 0);
    while let (Some(&a), Some(&b)) = (olds.last(), news.last()) {
        // The very same node: the same text, however long.
        if Arc::ptr_eq(a, b) && old_done == 0 && new_done == 0 {
            same += a.bytes();
            olds.pop();
            news.pop();
            continue;
        }
        match (&**a, &**b) {
            (Node::Leaf { text: old_text, .. }, Node::Leaf { text: new_text, .. }) => {
                let (x, y) = (rest_of(old_text, old_done, side), rest_of(new_text, new_done, side));
                let both = x.len().min(y.len());
                let equal = equal_bytes(x, y, side);
                same += equal;
                if equal < both {
                    return same;
                }
                old_done += both;
                new_done += both;
                if old_done == old_text.len() {
                    olds.pop();
                    old_done = 0;
                }
                if new_done == new_text.len() {
                    news.pop();
                    new_done = 0;
                }
            }
            // The higher one is opened, so that shared nodes come to stand side by side.
            _ if a.height() >= b.height() => open_last(&mut olds, side),
            _ => open_last(&mut news, side),
        }
    }
    same
}

/// Puts the two sides of the branch at the end of the list in its place, the one to look at
/// first at the very end.
fn open_last<'a>(list: &mut Vec<&'a Arc<Node>>, side: Side) {
    if let Some(node) = list.pop()
        && let Node::Branch { left, right, .. } = &**node
    {
        list.extend(if side == Side::Start { [right, left] } else { [left, right] });
    }
}

/// What is left of a leaf when `done` bytes of it have been compared.
fn rest_of(leaf: &str, done: usize, side: Side) -> &[u8] {
    if side == Side::Start { &leaf.as_bytes()[done..] } else { &leaf.as_bytes()[..leaf.len() - done] }
}

/// How many bytes are equal, counted from one side.
fn equal_bytes(a: &[u8], b: &[u8], side: Side) -> usize {
    let both = a.len().min(b.len());
    let pairs_are_equal = |(x, y): &(&u8, &u8)| x == y;
    if side == Side::Start {
        // (Nearly always all are equal, and that is quickly seen.)
        if a[..both] == b[..both] { both } else { a.iter().zip(b).take_while(pairs_are_equal).count() }
    } else if a[a.len() - both..] == b[b.len() - both..] {
        both
    } else {
        a.iter().rev().zip(b.iter().rev()).take_while(pairs_are_equal).count()
    }
}

/// The pieces of a stretch of text (see `Rope::chunks`). None of them is empty.
pub struct Chunks<'a> {
    /// The nodes that are still to be read, the next one last.
    waiting: Vec<&'a Node>,
    /// How many bytes are still to be passed over before the stretch starts.
    skip: usize,
    /// How many bytes of the stretch are still to come.
    left: usize,
}

impl<'a> Iterator for Chunks<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        while self.left > 0 {
            let node = self.waiting.pop()?;
            if self.skip >= node.bytes() {
                self.skip -= node.bytes();
                continue;
            }
            match node {
                Node::Leaf { text, .. } => {
                    let from = std::mem::take(&mut self.skip);
                    let chunk = &text[from..text.len().min(from + self.left)];
                    self.left -= chunk.len();
                    return Some(chunk);
                }
                Node::Branch { left, right, .. } => self.waiting.extend([&**right, &**left]),
            }
        }
        None
    }
}

/// The lines of a text, one after the other (see `Rope::lines_from`). A line that lies in one
/// leaf is handed out as it is there; only a longer one is put together, as a new string.
pub struct Lines<'a> {
    chunks: Chunks<'a>,
    /// What is still to be read of the current piece.
    rest: &'a str,
    /// The last line has been handed out.
    over: bool,
}

impl<'a> Iterator for Lines<'a> {
    type Item = Cow<'a, str>;

    fn next(&mut self) -> Option<Cow<'a, str>> {
        if self.over {
            return None;
        }
        // The parts of the line in the pieces before the current one.
        let mut start = String::new();
        loop {
            let (part, line_is_whole) = match self.rest.split_once('\n') {
                Some((part, rest)) => {
                    self.rest = rest;
                    (part, true)
                }
                None => (std::mem::take(&mut self.rest), false),
            };
            if !line_is_whole && let Some(chunk) = self.chunks.next() {
                start.push_str(part);
                self.rest = chunk;
                continue;
            }
            self.over = !line_is_whole;
            return Some(if start.is_empty() { Cow::Borrowed(part) } else { Cow::Owned(start + part) });
        }
    }
}

// ---- the small things every type of text has ----

impl std::fmt::Display for Rope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.chunks(0..self.len()).try_for_each(|chunk| f.write_str(chunk))
    }
}

impl std::fmt::Debug for Rope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.read(0..self.len()))
    }
}

impl PartialEq for Rope {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && same_length(&self.top, &other.top, Side::Start) == self.len()
    }
}

impl Eq for Rope {}

impl PartialEq<&str> for Rope {
    fn eq(&self, other: &&str) -> bool {
        self.len() == other.len() && self.read(0..self.len()) == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dice::Dice;

    /// Checks everything that must be true of a tree, down from this node.
    fn check(node: &Node) {
        match node {
            Node::Leaf { text, totals } => {
                assert_eq!(*totals, Totals::of(text));
                assert!(!text.is_empty() && text.len() <= LEAF_MAX, "a leaf of {} bytes", text.len());
            }
            Node::Branch { left, right, totals, height } => {
                assert_eq!(*totals, left.totals().plus(right.totals()));
                assert_eq!(*height, left.height().max(right.height()) + 1);
                assert!(left.height().abs_diff(right.height()) <= 1, "sides of {} and {} steps", left.height(), right.height());
                check(left);
                check(right);
            }
        }
    }

    /// The rope holds this text, its tree is in order, and every place in it is found.
    fn assert_holds(rope: &Rope, text: &str) {
        assert_eq!(rope.to_string(), text);
        if !text.is_empty() {
            check(&rope.top);
        }
        assert_eq!(rope.totals(), Totals::of(text));
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(rope.lines_from(0).collect::<Vec<_>>(), lines);
        let mut start = 0;
        for (number, line) in lines.iter().enumerate() {
            assert_eq!(rope.line_start(number), start);
            start += line.len() + 1;
        }
        assert_eq!(rope.line_start(lines.len()), text.len());
        assert_eq!(rope.lines_from(lines.len()).count(), 0);
        for at in (0..=text.len()).step_by(text.len() / 50 + 1) {
            let place = rope.letter_start(at);
            assert_eq!(place, text.floor_char_boundary(at));
            let before = rope.totals_before(place);
            assert_eq!(before, Totals::of(&text[..place]));
            assert_eq!(rope.byte_at_utf16(before.utf16), place);
        }
    }

    /// Lines of many lengths: empty ones, usual ones, and one longer than several leaves.
    fn mixed(lines: usize) -> String {
        let line = |i: usize| match i % 50 {
            7 => "x".repeat(LEAF_MAX * 5 / 2),
            i if i % 5 == 0 => String::new(),
            i => format!("{} é日😀 line {i}", "word ".repeat(i % 13)),
        };
        (0..lines).map(line).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_text_of_any_length_is_held_as_it_is() {
        for text in ["", "a", "\n", "a\n", "\n\n", "é日😀\nx"] {
            assert_holds(&Rope::from(text), text);
        }
        assert_holds(&Rope::from(mixed(500).as_str()), &mixed(500));
        // One line without an end, of letters that take several bytes.
        let long = "日😀é".repeat(5000);
        assert_holds(&Rope::from(long.as_str()), &long);
    }

    #[test]
    fn a_line_that_fits_in_a_leaf_is_handed_out_as_it_lies_there() {
        let text = (0..5000).map(|i| "x".repeat(i % 300)).collect::<Vec<_>>().join("\n");
        assert!(Rope::from(text.as_str()).lines_from(0).all(|line| matches!(line, Cow::Borrowed(_))));
    }

    #[test]
    fn changes_anywhere_keep_the_tree_in_order() {
        let mut dice = Dice::new(1);
        for start in ["", "x", &mixed(300)] {
            let (mut rope, mut text) = (Rope::from(start), start.to_string());
            for turn in 0..600 {
                let from = text.floor_char_boundary(dice.below(text.len() + 1));
                let most = if turn % 20 == 0 { text.len() / 2 } else { 30 };
                let to = text.floor_char_boundary((from + dice.below(most + 1)).min(text.len())).max(from);
                let with = match dice.below(8) {
                    0 => String::new(),
                    1 => "\n".to_string(),
                    2 => mixed(dice.below(20)),
                    3 => "日".repeat(dice.below(2000)),
                    _ => "né😀w\n"[..[1, 3, 7, 8, 9][dice.below(5)]].to_string(),
                };
                let old = rope.clone();
                let (new, removed) = rope.replace(from..to, &Rope::from(with.as_str()));
                assert_eq!(removed, &text[from..to]);
                let old_text = text.clone();
                text.replace_range(from..to, &with);
                rope = new;
                if turn % 20 == 0 {
                    assert_holds(&rope, &text);
                }
                // Whoever holds the text from before still has it.
                assert!(old == old_text.as_str());
                // The difference turns the old text into the new one, and is no larger than
                // the change.
                match old.difference(&rope) {
                    None => assert_eq!(old_text, text),
                    Some((was, is)) => {
                        assert!(was.len() <= to - from && is.len() <= with.len());
                        let mut patched = old_text;
                        patched.replace_range(was, &text[is]);
                        assert_eq!(patched, text);
                    }
                }
            }
        }
    }

    #[test]
    fn the_difference_never_cuts_a_letter() {
        // é and è share their first byte; the last bytes of these two signs are the same.
        for (old, new) in [("aéb", "aèb"), ("\u{e9}", "\u{129}"), ("aa", "aaa"), ("aaa", "aa"), ("", "a"), ("日日", "日"), ("a\nb", "a\n\nb")] {
            let (was, is) = Rope::from(old).difference(&Rope::from(new)).unwrap();
            assert_eq!(format!("{}{}{}", &old[..was.start], &new[is], &old[was.end..]), new);
        }
        assert!(Rope::from("same").difference(&Rope::from("same")).is_none());
        assert!(Rope::default().difference(&Rope::default()).is_none());
    }

    #[test]
    fn a_text_taken_away_letter_by_letter_leaves_no_crumbs() {
        // Leaves that get short are put together, so the tree gets lower with its text.
        let mut rope = Rope::from("0123456789\n".repeat(5000).as_str());
        while rope.len() > 3000 {
            let middle = rope.len() / 2;
            rope = rope.replace(middle - 20..middle, &Rope::default()).0;
        }
        check(&rope.top);
        assert!(rope.top.height() <= 2, "{} steps high", rope.top.height());
    }
}
