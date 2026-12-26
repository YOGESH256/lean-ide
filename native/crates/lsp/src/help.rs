//! Help for one place in the text: a server's answer to `textDocument/hover`, taken apart into
//! paragraphs and code.

use serde_json::Value;

/// One part of the help, to be shown under the part before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Help {
    /// A paragraph for people to read. A line end in it is meant to be one.
    Text(String),
    /// Code: its line ends and spaces are kept as they came.
    Code(String),
}

/// How much help is shown, in bytes. The help for a large module can be a whole book, and all
/// of it is laid out at once.
const MOST: usize = 40_000;

/// Reads the answer. Servers may put the help in three forms: one text that says whether it is
/// markdown, one marked string, or a list of those; a marked string is markdown, or code as
/// `{ "language": …, "value": … }`. Nothing known is an empty list.
pub fn read_help(answer: &Value) -> Vec<Help> {
    let mut parts = Vec::new();
    match &answer["contents"] {
        Value::Array(items) => items.iter().for_each(|item| read_one(item, &mut parts)),
        one => read_one(one, &mut parts),
    }
    shorten(&mut parts);
    parts
}

fn read_one(item: &Value, parts: &mut Vec<Help>) {
    if let Some(markdown) = item.as_str() {
        return split_markdown(markdown, parts);
    }
    let Some(value) = item["value"].as_str() else { return };
    if item.get("language").is_some() {
        push_code(value, parts);
    } else if item["kind"] == "plaintext" {
        // Not markdown: a star is a star, and every line end is meant.
        for paragraph in value.replace("\r\n", "\n").split("\n\n") {
            push_text(paragraph.to_string(), parts);
        }
    } else {
        split_markdown(value, parts);
    }
}

fn push_code(code: &str, parts: &mut Vec<Help>) {
    let code = code.trim_end().trim_start_matches(['\n', '\r']);
    if !code.is_empty() {
        parts.push(Help::Code(code.to_string()));
    }
}

fn push_text(text: String, parts: &mut Vec<Help>) {
    let text = text.trim_matches('\n').trim_end();
    if !text.trim().is_empty() {
        parts.push(Help::Text(text.to_string()));
    }
}

/// Splits markdown into paragraphs and the code between ``` fences. The marks that only make
/// sense when drawn (`**`, backticks, `#`, a line of dashes) are taken out of the paragraphs.
fn split_markdown(markdown: &str, parts: &mut Vec<Help>) {
    let mut paragraph = String::new();
    // Whether the next line of the paragraph begins a new line on screen too.
    let mut line_ends = false;
    // Inside code: the fence that ends it, and the code so far.
    let mut code: Option<(String, String)> = None;
    for line in markdown.lines() {
        let bare = line.trim();
        if let Some((fence, lines)) = &mut code {
            // The end is a fence of the same sign that is at least as long, and nothing else.
            if bare.starts_with(fence.as_str()) && bare.chars().all(|c| fence.starts_with(c)) {
                push_code(lines, parts);
                code = None;
            } else {
                lines.push_str(line);
                lines.push('\n');
            }
            continue;
        }
        let sign = if bare.starts_with("```") { Some('`') } else if bare.starts_with("~~~") { Some('~') } else { None };
        if let Some(sign) = sign {
            push_text(std::mem::take(&mut paragraph), parts);
            code = Some((bare.chars().take_while(|c| *c == sign).collect(), String::new()));
            continue;
        }
        let is_rule = bare.len() >= 3 && (bare.chars().all(|c| c == '-') || bare.chars().all(|c| c == '*') || bare.chars().all(|c| c == '_'));
        if bare.is_empty() || is_rule {
            push_text(std::mem::take(&mut paragraph), parts);
            continue;
        }
        let title = bare.trim_start_matches('#');
        let is_title = title.len() < bare.len() && title.starts_with(' ');
        // In markdown a line end inside a paragraph is only a space; the block breaks the
        // lines where its own edge is. Some line ends are meant, though: around titles, before
        // the points of a list or something set in, and after two spaces at a line's end.
        let numbered = bare.trim_start_matches(|c: char| c.is_ascii_digit());
        let is_point = ["- ", "* ", "+ ", "|"].iter().any(|sign| bare.starts_with(sign)) || (numbered.len() < bare.len() && (numbered.starts_with(". ") || numbered.starts_with(") ")));
        let is_set_in = line.starts_with("&nbsp;") || line.starts_with("    ");
        if !paragraph.is_empty() {
            paragraph.push(if line_ends || is_title || is_point || is_set_in { '\n' } else { ' ' });
        }
        paragraph.push_str(&without_marks(if is_title { title.trim_start() } else { bare.strip_suffix('\\').unwrap_or(bare) }));
        line_ends = is_title || line.ends_with("  ") || line.ends_with('\\');
    }
    // A fence that was never closed: what follows it is code to the end.
    if let Some((_, lines)) = code {
        push_code(&lines, parts);
    }
    push_text(paragraph, parts);
}

/// One line of markdown as plain text.
fn without_marks(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    // Whether a `**` was taken out whose partner is still to come.
    let mut bold = false;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            // Between backticks everything is meant as it stands.
            '`' => {
                let ticks = rest.len() - rest.trim_start_matches('`').len();
                let (fence, inside) = rest.split_at(ticks);
                match inside.find(fence) {
                    Some(end) => {
                        out.push_str(&inside[..end]);
                        rest = &inside[end + ticks..];
                    }
                    None => {
                        out.push_str(fence);
                        rest = inside;
                    }
                }
                continue;
            }
            // `\*` is a star that is no mark.
            '\\' if after.starts_with(|next: char| next.is_ascii_punctuation()) => {
                out.push_str(&after[..1]);
                rest = &after[1..];
                continue;
            }
            '&' => {
                let known = [("&nbsp;", '\u{a0}'), ("&lt;", '<'), ("&gt;", '>'), ("&amp;", '&'), ("&quot;", '"'), ("&#39;", '\'')];
                if let Some((name, sign)) = known.iter().find(|(name, _)| rest.starts_with(name)) {
                    out.push(*sign);
                    rest = &rest[name.len()..];
                    continue;
                }
            }
            // `**bold**`, but not the stars of `2 ** 3` or of a lone `**kwargs`.
            '*' if after.starts_with('*') => {
                let inside = &after[1..];
                let closes = bold && !out.ends_with(char::is_whitespace);
                let opens = !bold && !inside.starts_with(char::is_whitespace) && inside.match_indices("**").any(|(at, _)| at > 0 && !inside[..at].ends_with(char::is_whitespace));
                if closes || opens {
                    bold = opens;
                    rest = inside;
                    continue;
                }
                out.push_str("**");
                rest = inside;
                continue;
            }
            // `[the words](where they lead)`: nothing here can be followed, so the words.
            '[' => {
                if let Some((words, tail)) = after.split_once("](")
                    && !words.contains(['[', ']'])
                    && let Some((_, tail)) = tail.split_once(')')
                {
                    out.push_str(&without_marks(words));
                    rest = tail;
                    continue;
                }
            }
            _ => {}
        }
        out.push(c);
        rest = after;
    }
    out
}

/// Cuts what is past `MOST`, and says so.
fn shorten(parts: &mut Vec<Help>) {
    let mut room = MOST;
    for ix in 0..parts.len() {
        let (Help::Text(text) | Help::Code(text)) = &mut parts[ix];
        if text.len() > room {
            let mut end = room;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            parts.truncate(ix + 1);
            parts.push(Help::Text("… there is more, which is not shown".into()));
            return;
        }
        room -= text.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(text: &str) -> Help {
        Help::Text(text.into())
    }
    fn code(code: &str) -> Help {
        Help::Code(code.into())
    }
    fn markdown(value: &str) -> Vec<Help> {
        read_help(&json!({ "contents": { "kind": "markdown", "value": value } }))
    }

    #[test]
    fn code_between_fences_is_told_apart_from_the_words_around_it() {
        // Word for word what pyright answers for a method with a docstring.
        let answer = "```python\n(property) area: (self: Self@Shape) -> float\n```\n---\nReturn the area\nof the shape.\n\nArgs:  \n&nbsp;&nbsp;&nbsp;&nbsp;none: nothing \\*at all\\*, see `x_y`";
        assert_eq!(
            markdown(answer),
            [code("(property) area: (self: Self@Shape) -> float"), text("Return the area of the shape."), text("Args:\n\u{a0}\u{a0}\u{a0}\u{a0}none: nothing *at all*, see x_y")]
        );
    }

    #[test]
    fn code_keeps_its_lines_and_spaces() {
        assert_eq!(markdown("~~~\ndef join(\n    a,\n\n    *b\n)\n~~~"), [code("def join(\n    a,\n\n    *b\n)")]);
        // A longer fence may hold a shorter one.
        assert_eq!(markdown("````\n```\nx\n```\n````\nend"), [code("```\nx\n```"), text("end")]);
        assert_eq!(markdown("words\n```py\nnever closed"), [text("words"), code("never closed")]);
    }

    #[test]
    fn the_older_forms_of_an_answer_are_read_too() {
        let answer = json!({ "contents": [{ "language": "ts", "value": "const a: number" }, "What *it* is.", { "language": "ts", "value": "" }] });
        assert_eq!(read_help(&answer), [code("const a: number"), text("What *it* is.")]);
        assert_eq!(read_help(&json!({ "contents": { "language": "go", "value": "func F()" } })), [code("func F()")]);
        assert_eq!(read_help(&json!({ "contents": "one\n\ntwo" })), [text("one"), text("two")]);
    }

    #[test]
    fn plain_text_is_left_as_it_is() {
        let answer = json!({ "contents": { "kind": "plaintext", "value": "a **b** `c`\n  d\n\n# e" } });
        assert_eq!(read_help(&answer), [text("a **b** `c`\n  d"), text("# e")]);
    }

    #[test]
    fn an_answer_that_says_nothing_is_no_help() {
        for answer in [Value::Null, json!({}), json!({ "contents": [] }), json!({ "contents": "" }), json!({ "contents": { "kind": "markdown", "value": "\n---\n```\n```\n" } }), json!([1])] {
            assert_eq!(read_help(&answer), [], "{answer}");
        }
    }

    #[test]
    fn marks_are_taken_out_and_signs_that_are_no_marks_stay() {
        for (line, plain) in [
            ("**Note** and **more**", "Note and more"),
            ("2 ** 3 and **kwargs", "2 ** 3 and **kwargs"),
            ("*args, **kwargs, **more", "*args, **kwargs, **more"),
            ("__init__ and a_b", "__init__ and a_b"),
            ("see [the page](https://a.b) or a[0](x", "see the page or a[0](x"),
            ("`**kept**` ``a`b`` lone `", "**kept** a`b lone `"),
            ("a &lt; b &amp; c & d", "a < b & c & d"),
            (r"C:\dir \_x\_", r"C:\dir _x_"),
            ("größe **日本**", "größe 日本"),
        ] {
            assert_eq!(without_marks(line), plain);
        }
    }

    #[test]
    fn titles_and_lists_keep_their_lines() {
        assert_eq!(markdown("# Title\nwords\ngo on\n- one\n- two\n1. three\n#no title"), [text("Title\nwords go on\n- one\n- two\n1. three #no title")]);
    }

    #[test]
    fn help_as_long_as_a_book_is_cut_and_says_so() {
        let parts = markdown(&format!("{}\n\nnever seen", "é".repeat(MOST)));
        assert_eq!(parts.len(), 2);
        assert!(matches!(&parts[0], Help::Text(text) if text.len() <= MOST));
        assert!(matches!(&parts[1], Help::Text(text) if text.contains("more")));
    }
}
