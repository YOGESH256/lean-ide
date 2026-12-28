use super::*;
use lsp::{Suggestion, TextChange};

fn named(label: &str) -> Suggestion {
    Suggestion { label: label.into(), filter: label.into(), sort: label.into(), text: label.into(), ..Suggestion::default() }
}

fn found(labels: &[&str], incomplete: bool) -> Suggestions {
    Suggestions { items: labels.iter().map(|label| named(label)).collect(), incomplete }
}

/// A text with the cursor where the `|` stands.
fn text(marked: &str) -> (Buffer, Pos) {
    let before = marked.split('|').next().unwrap();
    let line = before.matches('\n').count();
    let col = before.rsplit('\n').next().unwrap().len();
    (Buffer::new(&marked.replacen('|', "", 1)), Pos::new(line, col))
}

/// Asks with the text as in `marked` and gives the answer at once.
fn answered(marked: &str, found: Suggestions) -> Suggesting {
    let (buffer, cursor) = text(marked);
    let mut suggesting = Suggesting::default();
    suggesting.asked(7, Spot::at(&buffer, cursor), &Why::Asked, false);
    suggesting.answer(7, found, &buffer, cursor);
    suggesting
}

/// The names in the list, the marked one in brackets.
fn shown(suggesting: &Suggesting) -> Vec<String> {
    let Some(list) = suggesting.shown() else { return Vec::new() };
    list.rows(MOST_ROWS).iter().map(|row| if row.marked { format!("[{}]", row.suggestion.label) } else { row.suggestion.label.clone() }).collect()
}

/// The text after the marked suggestion was taken, with a `|` at the cursor.
fn after_taking(suggesting: &Suggesting, marked: &str) -> String {
    let (mut buffer, cursor) = text(marked);
    let change = suggesting.shown().unwrap().taken(&buffer, cursor).unwrap();
    change.make(&mut buffer);
    buffer.insert(change.cursor, "|");
    buffer.text()
}

/// Why the helper is asked after `letters` were typed, giving the text `marked`.
fn why(suggesting: &Suggesting, letters: &str, marked: &str) -> Option<Why> {
    let (buffer, cursor) = text(marked);
    suggesting.typed(letters, letters == ".", &buffer, cursor)
}

#[test]
fn the_helper_is_asked_for_a_word_and_after_its_signs() {
    let nothing = Suggesting::default();
    assert_eq!(why(&nothing, "o", "o|"), Some(Why::Asked));
    assert_eq!(why(&nothing, ".", "order.|"), Some(Why::Sign(".".into())));
    // Not for a space, a sign it does not care about, or a number and its dot.
    assert_eq!(why(&nothing, " ", "a |"), None);
    assert_eq!(why(&nothing, "(", "a(|"), None);
    assert_eq!(why(&nothing, "2", "x = 12|"), None);
    assert_eq!(why(&nothing, ".", "x = 12.|"), None);
    // A digit inside a name is part of the name.
    assert_eq!(why(&nothing, "2", "x2|"), Some(Why::Asked));
}

#[test]
fn it_is_not_asked_again_for_the_same_word_unless_it_had_more_to_say() {
    let complete = answered("pr|", found(&["print"], false));
    assert_eq!(why(&complete, "i", "pri|"), None);
    let incomplete = answered("pr|", found(&["print"], true));
    assert_eq!(why(&incomplete, "i", "pri|"), Some(Why::MoreLetters));
    // While a question is open its answer is waited for.
    let (buffer, cursor) = text("p|");
    let mut waiting = Suggesting::default();
    waiting.asked(1, Spot::at(&buffer, cursor), &Why::Asked, false);
    assert_eq!(why(&waiting, "r", "pr|"), None);
}

#[test]
fn the_list_narrows_while_the_word_grows_and_widens_when_it_shrinks() {
    let mut suggesting = answered("order.|", found(&["total", "subtotal", "tax"], false));
    assert_eq!(shown(&suggesting), ["[subtotal]", "tax", "total"]);
    let mut follow = |marked: &str| {
        let (buffer, cursor) = text(marked);
        suggesting.follow(&buffer, cursor);
        shown(&suggesting)
    };
    // What begins with the letters comes before what has them further on.
    assert_eq!(follow("order.t|"), ["[tax]", "total", "subtotal"]);
    assert_eq!(follow("order.to|"), ["[total]", "subtotal"]);
    assert_eq!(follow("order.tox|"), [""; 0]);
    assert_eq!(follow("order.to|"), ["[total]", "subtotal"]);
    // Back to before the first letter: the list was asked for there, so it stays.
    assert_eq!(follow("order.|").len(), 3);
    // Another word, or another line: it goes.
    assert_eq!(follow("order|"), [""; 0]);
    assert_eq!(follow("order.|"), [""; 0]);
}

#[test]
fn a_list_for_a_word_ends_with_its_last_letter() {
    let mut suggesting = answered("x = t|", found(&["total"], false));
    let (buffer, cursor) = text("x = |");
    suggesting.follow(&buffer, cursor);
    assert!(suggesting.shown().is_none());
}

#[test]
fn an_answer_counts_only_for_its_question_and_its_word() {
    let (buffer, cursor) = text("a = t|");
    let mut suggesting = Suggesting::default();
    suggesting.asked(7, Spot::at(&buffer, cursor), &Why::Asked, true);
    assert!(suggesting.waits_for(7) && !suggesting.waits_for(6));
    assert_eq!(suggesting.answer(6, found(&["total"], false), &buffer, cursor), Answered::Dropped);
    // The same word, longer by now: the answer is narrowed to it.
    let (longer, later) = text("a = to|");
    assert_eq!(suggesting.answer(7, found(&["total", "tax"], false), &longer, later), Answered::Taken);
    assert_eq!(shown(&suggesting), ["[total]"]);
    // The cursor is on another line when the answer comes.
    suggesting.asked(8, Spot::at(&buffer, cursor), &Why::Asked, false);
    let (other, elsewhere) = text("a = t\nt|");
    assert_eq!(suggesting.answer(8, found(&["total"], false), &other, elsewhere), Answered::Dropped);
    // The list was closed while the answer was on its way.
    suggesting.asked(9, Spot::at(&buffer, cursor), &Why::Asked, false);
    suggesting.close();
    assert_eq!(suggesting.answer(9, found(&["total"], false), &buffer, cursor), Answered::Dropped);
}

#[test]
fn who_asked_by_hand_is_told_that_there_is_nothing() {
    let (buffer, cursor) = text("zz|");
    let mut suggesting = Suggesting::default();
    for by_hand in [true, false] {
        suggesting.asked(1, Spot::at(&buffer, cursor), &Why::Asked, by_hand);
        assert_eq!(suggesting.answer(1, found(&["total"], false), &buffer, cursor), Answered::Nothing { by_hand });
    }
}

#[test]
fn an_incomplete_answer_about_fewer_letters_is_asked_for_again() {
    let (asked_at, then) = text("p|");
    let (buffer, cursor) = text("pri|");
    let mut suggesting = Suggesting::default();
    suggesting.asked(1, Spot::at(&asked_at, then), &Why::Asked, false);
    // An error counts as an incomplete answer with nothing in it.
    suggesting.answer(1, found(&[], true), &buffer, cursor);
    assert_eq!(suggesting.more_to_ask(&buffer, cursor), Some(Why::MoreLetters));
    suggesting.asked(2, Spot::at(&buffer, cursor), &Why::Asked, false);
    assert_eq!(suggesting.more_to_ask(&buffer, cursor), None);
    // The same letters give the same answer: that ends it.
    suggesting.answer(2, found(&["print"], true), &buffer, cursor);
    assert_eq!(suggesting.more_to_ask(&buffer, cursor), None);
}

#[test]
fn escape_keeps_the_list_away_for_that_word_only() {
    let mut suggesting = answered("to|", found(&["total"], true));
    let (buffer, cursor) = text("to|");
    suggesting.close_for_word(&buffer, cursor);
    assert!(suggesting.shown().is_none());
    assert_eq!(why(&suggesting, "t", "tot|"), None);
    // Asked for by hand, it may come again.
    suggesting.asked_by_hand();
    assert_eq!(why(&suggesting, "t", "tot|"), Some(Why::Asked));
    // And the next word is a new one.
    suggesting.close_for_word(&buffer, cursor);
    let (buffer, cursor) = text("to t|");
    suggesting.follow(&buffer, cursor);
    assert_eq!(why(&suggesting, "t", "to t|"), Some(Why::Asked));
}

#[test]
fn the_best_is_marked_first_and_the_mark_goes_round() {
    let mut items = found(&["b", "a", "c"], false);
    items.items[2].preselect = true;
    let mut suggesting = answered("x.|", items);
    assert_eq!(shown(&suggesting), ["[c]", "a", "b"]);
    let list = suggesting.shown_mut().unwrap();
    list.step(-1);
    assert_eq!(shown(&suggesting), ["c", "a", "[b]"]);
    suggesting.shown_mut().unwrap().step(1);
    assert_eq!(shown(&suggesting), ["[c]", "a", "b"]);
}

#[test]
fn a_mark_that_was_moved_stays_when_a_newer_answer_comes() {
    let mut suggesting = answered("x.|", found(&["a", "b"], true));
    suggesting.shown_mut().unwrap().step(1);
    let (buffer, cursor) = text("x.|");
    suggesting.asked(9, Spot::at(&buffer, cursor), &Why::Asked, false);
    suggesting.answer(9, found(&["a", "aa", "b"], true), &buffer, cursor);
    assert_eq!(shown(&suggesting), ["a", "aa", "[b]"]);
}

#[test]
fn of_a_long_list_ten_rows_are_seen_with_the_marked_one_among_them() {
    let labels: Vec<String> = (10..40).map(|n| format!("n{n}")).collect();
    let mut suggesting = answered("x.|", found(&labels.iter().map(String::as_str).collect::<Vec<_>>(), false));
    let list = suggesting.shown_mut().unwrap();
    assert_eq!((list.len(), list.rows(MOST_ROWS).len()), (30, 10));
    for _ in 0..12 {
        list.step(1);
    }
    let rows = list.rows(MOST_ROWS);
    assert_eq!(rows.last().map(|row| (row.index, row.marked)), Some((12, true)));
    assert_eq!(rows[0].index, 3);
    // Going up again, the rows stand still until the mark reaches the first of them.
    list.step(-1);
    assert_eq!(list.rows(MOST_ROWS)[0].index, 3);
    list.mark(1);
    assert_eq!(list.rows(MOST_ROWS)[0].index, 1);
    list.mark(5);
    assert_eq!(list.rows(3).iter().filter(|row| row.marked).count(), 1);
}

#[test]
fn taking_one_replaces_the_word_up_to_the_cursor() {
    let suggesting = answered("order.sub|", found(&["subtotal"], false));
    assert_eq!(after_taking(&suggesting, "order.sub|"), "order.subtotal|");
    // What stands behind the cursor is left alone.
    assert_eq!(after_taking(&suggesting, "order.sub|(x)"), "order.subtotal|(x)");
    let suggesting = answered("order.|", found(&["subtotal"], false));
    assert_eq!(after_taking(&suggesting, "order.|"), "order.subtotal|");
}

#[test]
fn an_edit_of_the_helper_says_itself_what_it_replaces() {
    // Asked at column 7, after an emoji (two units), with a range from the dot to two letters
    // behind the cursor; two more letters were typed since.
    let mut item = named("?.total");
    item.filter = ".total".into();
    item.replaces = Some(((0, 3), (0, 7)));
    let suggesting = answered("😀o.t|ax;", Suggestions { items: vec![item], incomplete: false });
    assert_eq!(after_taking(&suggesting, "😀o.tot|ax;"), "😀o?.total|;");
}

#[test]
fn a_range_on_another_line_is_not_believed() {
    let mut item = named("total");
    item.replaces = Some(((4, 0), (4, 2)));
    let suggesting = answered("to|", Suggestions { items: vec![item], incomplete: false });
    assert_eq!(after_taking(&suggesting, "to|"), "total|");
}

#[test]
fn a_sign_that_begins_a_name_does_not_stand_there_twice() {
    let suggesting = answered("$to|", found(&["$total"], false));
    assert_eq!(after_taking(&suggesting, "$to|"), "$total|");
    assert_eq!(after_taking(&answered("to|", found(&["$total"], false)), "to|"), "$total|");
}

#[test]
fn the_cursor_goes_where_the_suggestion_wants_it() {
    let mut item = named("area");
    (item.text, item.cursor) = ("area()".into(), Some(5));
    let suggesting = answered("x\nar|", Suggestions { items: vec![item.clone()], incomplete: false });
    assert_eq!(after_taking(&suggesting, "x\nar|"), "x\narea(|)");
    (item.text, item.cursor) = ("if a:\n  b".into(), Some(8));
    let suggesting = answered("  ar|", Suggestions { items: vec![item], incomplete: false });
    assert_eq!(after_taking(&suggesting, "  ar|"), "  if a:\n  |b");
}

#[test]
fn an_import_line_comes_along_and_one_undo_takes_back_both() {
    let mut item = named("OrderedDict");
    item.also = vec![TextChange { start: (1, 0), end: (1, 0), text: "from typing import OrderedDict\n".into() }];
    let before = "import os\nx = 1\ny = Ordered|";
    let suggesting = answered(before, Suggestions { items: vec![item], incomplete: false });
    assert_eq!(after_taking(&suggesting, before), "import os\nfrom typing import OrderedDict\nx = 1\ny = OrderedDict|");
    let (mut buffer, cursor) = text(before);
    let change = suggesting.shown().unwrap().taken(&buffer, cursor).unwrap();
    change.make(&mut buffer);
    assert_eq!(buffer.undo(), Some(cursor));
    assert_eq!(buffer.text(), "import os\nx = 1\ny = Ordered");
}

/// The answer with one suggestion, "total", and these changes elsewhere. Each is a start, an
/// end and a text.
fn total_with(also: &[(lsp::Place, lsp::Place, &str)]) -> Suggestions {
    let mut item = named("total");
    item.also = also.iter().map(|(start, end, text)| TextChange { start: *start, end: *end, text: text.to_string() }).collect();
    Suggestions { items: vec![item], incomplete: false }
}

/// What is left out when the marked suggestion is taken.
fn left_out(suggesting: &Suggesting, marked: &str) -> bool {
    let (buffer, cursor) = text(marked);
    suggesting.shown().unwrap().taken(&buffer, cursor).unwrap().left_out
}

#[test]
fn an_import_below_the_cursor_comes_along_too() {
    let before = "x = to|\nimport os\n\nend";
    let suggesting = answered(before, total_with(&[((2, 0), (2, 0), "import total\n")]));
    assert_eq!(after_taking(&suggesting, before), "x = total|\nimport os\nimport total\n\nend");
    assert!(!left_out(&suggesting, before));
    // One Undo takes back both, with the cursor at the word and not at the import.
    let (mut buffer, cursor) = text(before);
    suggesting.shown().unwrap().taken(&buffer, cursor).unwrap().make(&mut buffer);
    assert_eq!(buffer.undo(), Some(cursor));
    assert_eq!(buffer.text(), "x = to\nimport os\n\nend");
}

#[test]
fn changes_on_both_sides_of_the_word_are_all_made() {
    // The comma behind the word was one letter further left when the helper named its place.
    let also = [((3, 0), (3, 3), "END"), ((0, 0), (0, 0), "top\n"), ((2, 0), (2, 0), "two\nlines\n"), ((1, 1), (1, 2), ";")];
    let suggesting = answered("a\nt|,\nb\nend", total_with(&also));
    assert_eq!(after_taking(&suggesting, "a\nto|,\nb\nend"), "top\na\ntotal|;\ntwo\nlines\nb\nEND");
    // Past the end of the text means its end.
    let suggesting = answered("to|\nend", total_with(&[((9, 0), (9, 0), "!")]));
    assert_eq!(after_taking(&suggesting, "to|\nend"), "total|\nend!");
}

#[test]
fn a_change_that_overlaps_is_left_out_and_that_is_said() {
    // Another change, or the word itself: what does fit is made all the same.
    let before = "abcd\nto|\nend";
    let suggesting = answered(before, total_with(&[((0, 0), (0, 2), "!"), ((0, 1), (0, 3), "?")]));
    assert_eq!(after_taking(&suggesting, before), "!cd\ntotal|\nend");
    assert!(left_out(&suggesting, before));
    let suggesting = answered(before, total_with(&[((0, 4), (1, 1), "?"), ((2, 0), (2, 0), "import\n")]));
    assert_eq!(after_taking(&suggesting, before), "abcd\ntotal|\nimport\nend");
    assert!(left_out(&suggesting, before));
}

#[test]
fn a_word_that_is_there_in_full_changes_nothing() {
    let suggesting = answered("total|", found(&["total", "totals"], false));
    let (buffer, cursor) = text("total|");
    assert!(suggesting.shown().unwrap().taken(&buffer, cursor).unwrap().changes_nothing(&buffer));
    let (buffer, cursor) = text("tot|");
    assert!(!answered("tot|", found(&["total"], false)).shown().unwrap().taken(&buffer, cursor).unwrap().changes_nothing(&buffer));
}

#[test]
fn a_word_right_after_a_sign_is_asked_about_when_the_sign_gave_nothing() {
    // The helper wants to be asked after a space, and has nothing to say there.
    let (sign_text, sign_at) = text("x = |");
    let mut suggesting = Suggesting::default();
    suggesting.asked(1, Spot::at(&sign_text, sign_at), &Why::Sign(" ".into()), false);
    suggesting.answer(1, found(&[], false), &sign_text, sign_at);
    let (buffer, cursor) = text("x = f|");
    suggesting.follow(&buffer, cursor);
    assert_eq!(why(&suggesting, "f", "x = f|"), Some(Why::Asked));
    // The answer about the word counts for the whole word, also when it is empty.
    suggesting.asked(2, Spot::at(&buffer, cursor), &Why::Asked, false);
    suggesting.answer(2, found(&[], false), &buffer, cursor);
    let (longer, later) = text("x = fo|");
    suggesting.follow(&longer, later);
    assert_eq!(why(&suggesting, "o", "x = fo|"), None);
}

#[test]
fn the_same_holds_when_the_letter_came_before_the_answer_about_the_sign() {
    let (sign_text, sign_at) = text("x = |");
    for (typed, again) in [("x = f|", Some(Why::Asked)), ("x = 1|", None), ("x = |", None)] {
        let mut suggesting = Suggesting::default();
        suggesting.asked(1, Spot::at(&sign_text, sign_at), &Why::Sign(" ".into()), false);
        let (buffer, cursor) = text(typed);
        suggesting.follow(&buffer, cursor);
        suggesting.answer(1, found(&[], false), &buffer, cursor);
        assert_eq!(suggesting.more_to_ask(&buffer, cursor), again, "{typed}");
    }
}

#[test]
fn names_that_came_after_a_sign_are_enough_while_one_of_them_fits() {
    let (sign_text, sign_at) = text("order.|");
    let mut suggesting = Suggesting::default();
    suggesting.asked(1, Spot::at(&sign_text, sign_at), &Why::Sign(".".into()), false);
    suggesting.answer(1, found(&["total"], false), &sign_text, sign_at);
    let (buffer, cursor) = text("order.t|");
    suggesting.follow(&buffer, cursor);
    assert_eq!(why(&suggesting, "t", "order.t|"), None);
}

#[test]
fn a_word_that_got_shorter_than_the_question_is_asked_about_again() {
    // pyright picks names for the letters it is given, and calls that complete after a while.
    for incomplete in [true, false] {
        let mut suggesting = answered("x = ord|", found(&["ord", "Order"], incomplete));
        let (buffer, cursor) = text("x = or|");
        suggesting.follow(&buffer, cursor);
        // What is there stays in view until the answer comes.
        assert_eq!(shown(&suggesting), ["[ord]", "Order"]);
        assert_eq!(suggesting.more_to_ask(&buffer, cursor), Some(Why::Asked));
        suggesting.asked(8, Spot::at(&buffer, cursor), &Why::Asked, false);
        assert_eq!(suggesting.more_to_ask(&buffer, cursor), None);
        suggesting.answer(8, found(&["or", "ord", "Order"], incomplete), &buffer, cursor);
        assert_eq!(shown(&suggesting), ["[or]", "ord", "Order"]);
        assert_eq!(suggesting.more_to_ask(&buffer, cursor), None);
    }
    // A complete list for a shorter word still knows everything.
    let mut suggesting = answered("x = o|", found(&["or", "ord"], false));
    for marked in ["x = ord|", "x = or|"] {
        let (buffer, cursor) = text(marked);
        suggesting.follow(&buffer, cursor);
        assert_eq!(suggesting.more_to_ask(&buffer, cursor), None, "{marked}");
    }
}

#[test]
fn the_list_goes_when_the_text_behind_the_cursor_changes() {
    // The helper's range covers the whole word, also what stands behind the cursor.
    let mut item = named("foobar");
    item.replaces = Some(((0, 0), (0, 6)));
    let answer = Suggestions { items: vec![item], incomplete: false };
    assert_eq!(after_taking(&answered("foo|bar baz", answer.clone()), "foo|bar baz"), "foobar| baz");
    // Delete was pressed three times: the range would now reach into the next word.
    let mut suggesting = answered("foo|bar baz", answer.clone());
    let (buffer, cursor) = text("foo|ar baz");
    suggesting.follow(&buffer, cursor);
    assert!(suggesting.shown().is_none());
    // The same for a question that is still open, and at the end of a line, where Delete
    // brings up the next one.
    let (asked_at, then) = text("foo|bar baz");
    suggesting.asked(1, Spot::at(&asked_at, then), &Why::Asked, false);
    assert_eq!(suggesting.answer(1, answer.clone(), &buffer, cursor), Answered::Dropped);
    let mut suggesting = answered("foo|\n\nend", found(&["foobar"], false));
    let (buffer, cursor) = text("foo|\nend");
    suggesting.follow(&buffer, cursor);
    assert!(suggesting.shown().is_none());
}
