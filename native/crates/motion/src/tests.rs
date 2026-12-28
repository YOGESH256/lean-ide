use super::*;

fn p(line: usize, col: usize) -> Pos {
    Pos::new(line, col)
}

/// Every stop reached by repeating `step` from `start` until it stops moving.
fn walk(buf: &Buffer, start: Pos, step: fn(&Buffer, Pos) -> Pos) -> Vec<Pos> {
    let mut out = vec![];
    let mut pos = start;
    loop {
        let next = step(buf, pos);
        if next == pos {
            return out;
        }
        out.push(next);
        pos = next;
    }
}

const HELLO: &str = "héllo wörld"; // é and ö are 2 bytes each
const HINDI: &str = "नमस्ते दुनिया"; // every char 3 bytes; space at byte 18

// left / right

#[test]
fn right_steps_over_multibyte_chars() {
    let buf = Buffer::new(HELLO);
    let stops: Vec<usize> = walk(&buf, p(0, 0), right).iter().map(|q| q.col).collect();
    assert_eq!(stops, vec![1, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13]);
    for col in stops {
        assert!(HELLO.is_char_boundary(col));
    }
}

#[test]
fn left_steps_over_multibyte_chars() {
    let buf = Buffer::new(HELLO);
    let stops: Vec<usize> = walk(&buf, p(0, 13), left).iter().map(|q| q.col).collect();
    assert_eq!(stops, vec![12, 11, 10, 8, 7, 6, 5, 4, 3, 1, 0]);
}

#[test]
fn left_right_devanagari_stay_on_boundaries() {
    let buf = Buffer::new(HINDI);
    let rights = walk(&buf, p(0, 0), right);
    assert_eq!(rights.len(), HINDI.chars().count());
    assert!(rights.iter().all(|q| HINDI.is_char_boundary(q.col)));
    let lefts = walk(&buf, p(0, HINDI.len()), left);
    assert_eq!(lefts.len(), HINDI.chars().count());
    assert!(lefts.iter().all(|q| HINDI.is_char_boundary(q.col)));
}

#[test]
fn left_right_cross_lines_and_stop_at_ends() {
    let buf = Buffer::new("ab\n\ncd");
    assert_eq!(right(&buf, p(0, 2)), p(1, 0));
    assert_eq!(right(&buf, p(1, 0)), p(2, 0));
    assert_eq!(right(&buf, p(2, 2)), p(2, 2));
    assert_eq!(left(&buf, p(2, 0)), p(1, 0));
    assert_eq!(left(&buf, p(1, 0)), p(0, 2));
    assert_eq!(left(&buf, p(0, 0)), p(0, 0));
}

// word_right / word_left

#[test]
fn word_right_punctuation_is_its_own_stop() {
    let buf = Buffer::new("foo.bar(baz)");
    let stops: Vec<usize> = walk(&buf, p(0, 0), word_right).iter().map(|q| q.col).collect();
    assert_eq!(stops, vec![3, 4, 7, 8, 11, 12]);
}

#[test]
fn word_left_punctuation_is_its_own_stop() {
    let buf = Buffer::new("foo.bar(baz)");
    let stops: Vec<usize> = walk(&buf, p(0, 12), word_left).iter().map(|q| q.col).collect();
    assert_eq!(stops, vec![11, 8, 7, 4, 3, 0]);
}

#[test]
fn word_moves_skip_whitespace_and_group_punctuation() {
    let buf = Buffer::new("    x  += my_var2;  ");
    let stops: Vec<usize> = walk(&buf, p(0, 0), word_right).iter().map(|q| q.col).collect();
    assert_eq!(stops, vec![5, 9, 17, 18, 20]);
    let stops: Vec<usize> = walk(&buf, p(0, 20), word_left).iter().map(|q| q.col).collect();
    assert_eq!(stops, vec![17, 10, 7, 4, 0]);
}

#[test]
fn word_moves_cross_lines() {
    let buf = Buffer::new("one two\n\n  three");
    assert_eq!(word_right(&buf, p(0, 7)), p(1, 0));
    assert_eq!(word_right(&buf, p(1, 0)), p(2, 0));
    assert_eq!(word_right(&buf, p(2, 0)), p(2, 7));
    assert_eq!(word_left(&buf, p(2, 2)), p(2, 0));
    assert_eq!(word_left(&buf, p(2, 0)), p(1, 0));
    assert_eq!(word_left(&buf, p(1, 0)), p(0, 7));
    assert_eq!(word_left(&buf, p(0, 7)), p(0, 4));
}

#[test]
fn word_moves_stop_at_document_ends() {
    let buf = Buffer::new("a b");
    assert_eq!(word_left(&buf, p(0, 0)), p(0, 0));
    assert_eq!(word_right(&buf, p(0, 3)), p(0, 3));
    let empty = Buffer::new("");
    assert_eq!(word_left(&empty, p(0, 0)), p(0, 0));
    assert_eq!(word_right(&empty, p(0, 0)), p(0, 0));
}

#[test]
fn word_moves_non_ascii() {
    let buf = Buffer::new(HELLO);
    assert_eq!(word_right(&buf, p(0, 0)), p(0, 6));
    assert_eq!(word_right(&buf, p(0, 6)), p(0, 13));
    assert_eq!(word_left(&buf, p(0, 13)), p(0, 7));
    assert_eq!(word_left(&buf, p(0, 7)), p(0, 0));
    // starting in the middle of a word
    assert_eq!(word_right(&buf, p(0, 3)), p(0, 6));
    assert_eq!(word_left(&buf, p(0, 10)), p(0, 7));
}

#[test]
fn word_moves_devanagari_keep_words_whole() {
    let buf = Buffer::new(HINDI);
    assert_eq!(word_right(&buf, p(0, 0)), p(0, 18));
    assert_eq!(word_right(&buf, p(0, 18)), p(0, 37));
    assert_eq!(word_left(&buf, p(0, 37)), p(0, 19));
    assert_eq!(word_left(&buf, p(0, 19)), p(0, 0));
}

#[test]
fn word_moves_clamp_bad_positions() {
    let buf = Buffer::new("foo bar");
    assert_eq!(word_right(&buf, p(5, 99)), p(0, 7));
    assert_eq!(word_left(&buf, p(0, 99)), p(0, 4));
}

// word_at

#[test]
fn word_at_picks_word_punct_or_space() {
    let buf = Buffer::new("foo.bar(baz)  x");
    assert_eq!(word_at(&buf, p(0, 0)), p(0, 0)..p(0, 3));
    assert_eq!(word_at(&buf, p(0, 2)), p(0, 0)..p(0, 3));
    assert_eq!(word_at(&buf, p(0, 3)), p(0, 3)..p(0, 4));
    assert_eq!(word_at(&buf, p(0, 5)), p(0, 4)..p(0, 7));
    assert_eq!(word_at(&buf, p(0, 11)), p(0, 11)..p(0, 12));
    assert_eq!(word_at(&buf, p(0, 12)), p(0, 12)..p(0, 14));
    // at the line end, the run before
    assert_eq!(word_at(&buf, p(0, 15)), p(0, 14)..p(0, 15));
}

#[test]
fn word_at_groups_punctuation_runs() {
    let buf = Buffer::new("a += b");
    assert_eq!(word_at(&buf, p(0, 2)), p(0, 2)..p(0, 4));
    assert_eq!(word_at(&buf, p(0, 3)), p(0, 2)..p(0, 4));
}

#[test]
fn word_at_non_ascii() {
    let buf = Buffer::new(HELLO);
    assert_eq!(word_at(&buf, p(0, 3)), p(0, 0)..p(0, 6));
    assert_eq!(word_at(&buf, p(0, 8)), p(0, 7)..p(0, 13));
    let buf = Buffer::new(HINDI);
    assert_eq!(word_at(&buf, p(0, 6)), p(0, 0)..p(0, 18));
    assert_eq!(word_at(&buf, p(0, 22)), p(0, 19)..p(0, 37));
    assert_eq!(word_at(&buf, p(0, 18)), p(0, 18)..p(0, 19));
}

#[test]
fn word_at_empty_line_is_empty() {
    let buf = Buffer::new("x\n\ny");
    assert_eq!(word_at(&buf, p(1, 0)), p(1, 0)..p(1, 0));
}

// line_start_smart

#[test]
fn smart_home_toggles_between_indent_and_column_zero() {
    let buf = Buffer::new("    return x");
    assert_eq!(line_start_smart(&buf, p(0, 10)), p(0, 4));
    assert_eq!(line_start_smart(&buf, p(0, 4)), p(0, 0));
    assert_eq!(line_start_smart(&buf, p(0, 0)), p(0, 4));
    assert_eq!(line_start_smart(&buf, p(0, 2)), p(0, 4));
}

#[test]
fn smart_home_edge_lines() {
    let buf = Buffer::new("x\n\n   \n\t héllo");
    assert_eq!(line_start_smart(&buf, p(0, 1)), p(0, 0));
    assert_eq!(line_start_smart(&buf, p(0, 0)), p(0, 0));
    assert_eq!(line_start_smart(&buf, p(1, 0)), p(1, 0));
    // blank line: the "first non-blank" is the line end
    assert_eq!(line_start_smart(&buf, p(2, 1)), p(2, 3));
    assert_eq!(line_start_smart(&buf, p(2, 3)), p(2, 0));
    assert_eq!(line_start_smart(&buf, p(3, 8)), p(3, 2));
}

// col_to_chars / chars_to_col

#[test]
fn col_and_chars_convert_both_ways() {
    assert_eq!(col_to_chars(HELLO, 0), 0);
    assert_eq!(col_to_chars(HELLO, 3), 2);
    assert_eq!(col_to_chars(HELLO, 13), 11);
    assert_eq!(col_to_chars(HELLO, 99), 11);
    assert_eq!(col_to_chars(HELLO, 2), 1); // inside é: rounds down
    assert_eq!(chars_to_col(HELLO, 2), 3);
    assert_eq!(chars_to_col(HELLO, 11), 13);
    assert_eq!(chars_to_col(HELLO, 50), 13);
    assert_eq!(col_to_chars(HINDI, 19), 7);
    assert_eq!(chars_to_col(HINDI, 7), 19);
    assert_eq!(col_to_chars("", 5), 0);
    assert_eq!(chars_to_col("", 5), 0);
    for (i, (col, _)) in HINDI.char_indices().enumerate() {
        assert_eq!(col_to_chars(HINDI, col), i);
        assert_eq!(chars_to_col(HINDI, i), col);
    }
}

// up / down

#[test]
fn up_down_by_bytes_still_work() {
    let buf = Buffer::new("hello\nhi\nworld");
    assert_eq!(down(&buf, p(0, 4), 4), p(1, 2));
    assert_eq!(down(&buf, p(1, 2), 4), p(2, 4));
    assert_eq!(down(&buf, p(2, 4), 4), p(2, 5));
    assert_eq!(up(&buf, p(2, 4), 4), p(1, 2));
    assert_eq!(up(&buf, p(0, 3), 3), p(0, 0));
}

#[test]
fn up_down_by_bytes_never_split_a_char() {
    let buf = Buffer::new("abc\nhéllo");
    // byte goal 2 falls inside é: clamped back to its start
    assert_eq!(down(&buf, p(0, 2), 2), p(1, 1));
}

#[test]
fn up_down_chars_keep_the_visual_column() {
    let buf = Buffer::new(&format!("{HELLO}\nhello world\n{HINDI}\n\nab"));
    // "héllo |wörld": char 6 sits at byte 7 on line 0, byte 6 on line 1, byte 18 on line 2
    assert_eq!(down_chars(&buf, p(0, 7), 6), p(1, 6));
    assert_eq!(down_chars(&buf, p(1, 6), 6), p(2, 18));
    assert_eq!(up_chars(&buf, p(2, 18), 6), p(1, 6));
    assert_eq!(up_chars(&buf, p(1, 6), 6), p(0, 7));
    // through an empty line and onto a short one
    assert_eq!(down_chars(&buf, p(2, 18), 6), p(3, 0));
    assert_eq!(down_chars(&buf, p(3, 0), 6), p(4, 2));
    assert_eq!(up_chars(&buf, p(4, 2), 6), p(3, 0));
}

#[test]
fn up_down_chars_at_document_ends() {
    let buf = Buffer::new("héllo\nwörld");
    assert_eq!(up_chars(&buf, p(0, 3), 2), p(0, 0));
    assert_eq!(down_chars(&buf, p(1, 3), 2), p(1, 6));
    let one = Buffer::new("");
    assert_eq!(up_chars(&one, p(0, 0), 3), p(0, 0));
    assert_eq!(down_chars(&one, p(0, 0), 3), p(0, 0));
}

// line and document ends

#[test]
fn line_and_doc_ends() {
    let buf = Buffer::new("  ab\nhéllo");
    assert_eq!(line_start(&buf, p(1, 3)), p(1, 0));
    assert_eq!(line_end(&buf, p(1, 0)), p(1, 6));
    assert_eq!(doc_start(&buf, p(1, 3)), p(0, 0));
    assert_eq!(doc_end(&buf, p(0, 0)), p(1, 6));
}

#[test]
fn the_word_being_typed_begins_after_the_last_sign() {
    let buf = Buffer::new("order.sub_1(नमस्ते");
    assert_eq!(word_start(&buf, p(0, 9)), p(0, 6));
    assert_eq!(word_start(&buf, p(0, 6)), p(0, 6));
    assert_eq!(word_start(&buf, p(0, 3)), p(0, 0));
    assert_eq!(word_start(&buf, p(0, 99)), p(0, 12));
    assert_eq!(word_start(&Buffer::new(""), p(0, 0)), p(0, 0));
}

#[test]
fn a_name_is_found_from_inside_it_and_from_both_its_ends() {
    let buf = Buffer::new("a = order.total + 42  ");
    for col in 4..=9 {
        assert_eq!(name_at(&buf, p(0, col)), Some(p(0, 4)..p(0, 9)), "{col}");
    }
    assert_eq!(name_at(&buf, p(0, 10)), Some(p(0, 10)..p(0, 15)));
    // On a sign, on a number, between spaces, in an empty line: no name.
    for col in [2, 19, 22] {
        assert_eq!(name_at(&buf, p(0, col)), None, "{col}");
    }
    assert_eq!(name_at(&Buffer::new(""), p(0, 0)), None);
}
