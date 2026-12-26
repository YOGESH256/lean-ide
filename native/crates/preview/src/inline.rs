//! Reading what is inside a line of Markdown: bold, italic, code, links and pictures.
//!
//! The rule for everything here: a sign that has no partner (a `**` that is still open, a link
//! without its closing bracket) is ordinary text. So a line that is being typed always shows
//! every character it has, and changes its look when the partner arrives.

/// How a piece of text looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub struck: bool,
}

/// A piece of text that looks the same from its start to its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    /// The address a click opens, as it is written in the file (see `address_to_open`).
    pub link: Option<String>,
    /// The span stands for a picture with this address; `text` is what to show instead of it.
    pub picture: Option<String>,
}

/// Reads one paragraph, heading or cell. Line breaks in `text` are kept.
pub fn read(text: &str) -> Vec<Span> {
    let mut parts = Vec::new();
    take_apart(text, None, &mut parts);
    pair_up(&mut parts);
    put_together(parts)
}

/// The text of spans without their looks.
pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// The address to hand to the system when a link is clicked; None when the link is of a kind
/// that is not opened. A file may come from anywhere, and an address can start programs
/// (`file:`, or a kind of its own that some app listens to), so only web pages and mail are
/// opened. What an address may not contain is written the way browsers write it (`%20`).
pub fn address_to_open(link: &str) -> Option<String> {
    let (scheme, rest) = link.split_once(':')?;
    let is_web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let is_known = if is_web { rest.strip_prefix("//").is_some_and(|rest| !rest.is_empty()) } else { scheme.eq_ignore_ascii_case("mailto") && !rest.is_empty() };
    if !is_known {
        return None;
    }
    let mut address = String::new();
    for c in link.chars() {
        if c.is_ascii_graphic() && !"\"<>\\^`{|}".contains(c) {
            address.push(c);
        } else {
            let mut bytes = [0; 4];
            c.encode_utf8(&mut bytes).bytes().for_each(|byte| address.push_str(&format!("%{byte:02X}")));
        }
    }
    Some(address)
}

/// Where a picture lies as seen from the Markdown file; None when its address is not that of a
/// file beside it (an address on the internet is never fetched).
///
/// The name may still lead upwards (`../logo.png` from a file in `docs/` is common). Whether
/// the file it comes to may be shown is decided where it is read, by `inside`: a text must
/// not be able to show a picture from anywhere on the disk.
pub fn picture_file(address: &str) -> Option<String> {
    // What follows "?" or "#" is for a web server, not part of the file's name.
    let path = address.split(['?', '#']).next().unwrap_or_default();
    // "%20" stands for a blank. Something that is no such sign stays as it is.
    let bytes = path.as_bytes();
    let mut name = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let sign = (bytes[at] == b'%').then(|| path.get(at + 1..at + 3)).flatten().and_then(|digits| u8::from_str_radix(digits, 16).ok());
        name.push(sign.unwrap_or(bytes[at]));
        at += if sign.is_some() { 3 } else { 1 };
    }
    let name = String::from_utf8(name).ok()?;
    // Judged as it is AFTER the signs were read: "%2F" at the front is a "/" like any other.
    // "https:", "data:", "C:" and the like; paths that start at the top of the disk or in
    // the home folder; and nothing at all.
    if name.is_empty() || name.starts_with(['/', '\\', '~']) || name.contains(':') || name.contains('\0') {
        return None;
    }
    Some(name)
}

/// Whether the file `path` really lies inside the folder `within`, as the disk is: `..` is
/// worked out and links are followed first, so that neither leads out unseen. False when the
/// file or the folder is not there.
pub fn inside(path: &std::path::Path, within: &std::path::Path) -> bool {
    match (std::fs::canonicalize(path), std::fs::canonicalize(within)) {
        (Ok(path), Ok(within)) => path.starts_with(within),
        _ => false,
    }
}

/// An address in angle brackets is looked for this far. Without an end to it, a text full of
/// `<` would be searched to its end for each of them.
const MOST_ADDRESS: usize = 2000;

/// A line on its way: either a piece that is finished, or a run of signs (`**`) that may turn
/// out to begin or end something.
#[derive(Debug)]
enum Part {
    Done(Span),
    Signs(Signs),
}

#[derive(Debug)]
struct Signs {
    sign: char,
    /// How many are left, and how many there were.
    left: usize,
    were: usize,
    can_open: bool,
    can_close: bool,
    link: Option<String>,
    /// What begins right after these signs, and what ends right before them.
    begins: Marks,
    ends: Marks,
}

#[derive(Clone, Copy, Debug, Default)]
struct Marks {
    bold: usize,
    italic: usize,
    struck: usize,
}

/// First step: finds code, links and pictures, and cuts the rest into words and runs of signs.
/// `link` is the address of the link this text is inside of.
fn take_apart(text: &str, link: Option<&str>, parts: &mut Vec<Part>) {
    let brackets = matching_brackets(text);
    let mut words = String::new();
    let mut at = 0;
    // Lengths of runs of backticks that are known to have no partner further on. Without this,
    // a text full of lonely backticks would be searched to its end again for each of them.
    let mut lonely: Vec<usize> = Vec::new();
    let span = |text: String, style: Style| Part::Done(Span { text, style, link: link.map(String::from), picture: None });
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let mut found: Option<(Vec<Part>, usize)> = None;
        match c {
            // A backslash takes the meaning from the sign after it.
            '\\' => {
                if let Some(next) = rest[1..].chars().next().filter(char::is_ascii_punctuation) {
                    words.push(next);
                    at += 2;
                    continue;
                }
            }
            '`' => {
                let run = run_length(rest, '`');
                let end = if lonely.contains(&run) { None } else { closing_backticks(&rest[run..], run) };
                match end {
                    Some(end) => {
                        let mut code = &rest[run..run + end];
                        // One blank at each side is there to keep a backtick apart from the signs.
                        if code.len() > 2 && code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty() {
                            code = &code[1..code.len() - 1];
                        }
                        found = Some((vec![span(code.to_string(), Style { code: true, ..Style::default() })], run + end + run));
                    }
                    None => {
                        lonely.push(run);
                        words.push_str(&rest[..run]);
                        at += run;
                        continue;
                    }
                }
            }
            '!' if rest[1..].starts_with('[') => {
                if let Some((alt, address, length)) = link_at(text, at + 1, &brackets) {
                    // A picture without words is named by its address: something must show that
                    // it is there.
                    let words = if alt.trim().is_empty() { address.clone() } else { alt.to_string() };
                    found = Some((vec![Part::Done(Span { text: words, link: link.map(String::from), picture: Some(address), ..Span::default() })], 1 + length));
                }
            }
            // A link cannot be inside a link.
            '[' if link.is_none() => {
                if let Some((label, address, length)) = link_at(text, at, &brackets) {
                    let mut inside = Vec::new();
                    if label.trim().is_empty() {
                        inside.push(Part::Done(Span { text: address.clone(), link: Some(address), ..Span::default() }));
                    } else {
                        take_apart(label, Some(&address), &mut inside);
                        // Signs inside the link find their partners inside the link.
                        pair_up(&mut inside);
                        inside = put_together(inside).into_iter().map(Part::Done).collect();
                    }
                    found = Some((inside, length));
                }
            }
            '<' if link.is_none() => {
                // An address in angle brackets: <https://example.org> or <ada@example.org>.
                let end = rest.char_indices().take(MOST_ADDRESS).find(|(_, c)| *c == '>' || c.is_whitespace());
                if let Some((end, '>')) = end {
                    let address = &rest[1..end];
                    let is_mail = address.contains('@') && !address.contains(['/', ':']) && !address.starts_with('@') && !address.ends_with('@');
                    let link = if is_mail { format!("mailto:{address}") } else { address.to_string() };
                    if address_to_open(&link).is_some() {
                        found = Some((vec![Part::Done(Span { text: address.to_string(), link: Some(link), ..Span::default() })], end + 1));
                    }
                }
            }
            'h' if link.is_none() && !text[..at].ends_with(char::is_alphanumeric) => {
                if let Some(length) = bare_address(rest) {
                    let address = rest[..length].to_string();
                    found = Some((vec![Part::Done(Span { text: address.clone(), link: Some(address), ..Span::default() })], length));
                }
            }
            '*' | '_' | '~' => {
                let run = run_length(rest, c);
                // Only two of these strike a text through; one or three are just signs.
                if c != '~' || run == 2 {
                    let (can_open, can_close) = direction(c, text[..at].chars().next_back(), rest[run..].chars().next());
                    let signs = Signs { sign: c, left: run, were: run, can_open, can_close, link: link.map(String::from), begins: Marks::default(), ends: Marks::default() };
                    found = Some((vec![Part::Signs(signs)], run));
                } else {
                    words.push_str(&rest[..run]);
                    at += run;
                    continue;
                }
            }
            // The few names for signs that ordinary files use because the sign itself means
            // something in Markdown or HTML.
            '&' => {
                const NAMES: [(&str, char); 5] = [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&nbsp;", '\u{a0}')];
                if let Some((name, sign)) = NAMES.iter().find(|(name, _)| rest.starts_with(name)) {
                    words.push(*sign);
                    at += name.len();
                    continue;
                }
            }
            _ => {}
        }
        match found {
            Some((new, length)) => {
                if !words.is_empty() {
                    parts.push(span(std::mem::take(&mut words), Style::default()));
                }
                parts.extend(new);
                at += length;
            }
            None => {
                words.push(c);
                at += c.len_utf8();
            }
        }
    }
    if !words.is_empty() {
        parts.push(span(words, Style::default()));
    }
}

fn run_length(text: &str, sign: char) -> usize {
    text.chars().take_while(|c| *c == sign).count()
}

/// Where the next run of exactly `run` backticks begins.
fn closing_backticks(text: &str, run: usize) -> Option<usize> {
    let mut at = 0;
    loop {
        at += text[at..].find('`')?;
        let length = run_length(&text[at..], '`');
        if length == run {
            return Some(at);
        }
        at += length;
    }
}

/// For every `[` the place of its `]`, in the order of the `[`. Worked out once for the whole
/// text: looking for each partner separately would take very long in a text full of brackets.
fn matching_brackets(text: &str) -> Vec<(usize, usize)> {
    let mut open = Vec::new();
    let mut pairs = Vec::new();
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'[' => open.push(at),
            b']' => pairs.extend(open.pop().map(|start| (start, at))),
            _ => {}
        }
    }
    pairs.sort_unstable();
    pairs
}

/// Reads `[label](address "title")` at `at`. Gives the label, the address and the length of
/// the whole. The title is what a browser shows under a resting pointer; it is not kept.
fn link_at<'a>(text: &'a str, at: usize, brackets: &[(usize, usize)]) -> Option<(&'a str, String, usize)> {
    let end = brackets[brackets.binary_search_by_key(&at, |(start, _)| *start).ok()?].1;
    let inside = text[end + 1..].strip_prefix('(')?;
    let start = inside.trim_start();
    let (address, after) = if let Some(quoted) = start.strip_prefix('<') {
        let close = quoted.find(['>', '\n']).filter(|close| quoted[*close..].starts_with('>'))?;
        (&quoted[..close], &quoted[close + 1..])
    } else {
        // An address may hold round brackets of its own, as long as they come in pairs.
        let mut depth = 0;
        let mut close = None;
        let mut escaped = false;
        for (at, c) in start.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '(' if depth == 32 => return None,
                '(' => depth += 1,
                ')' if depth > 0 => depth -= 1,
                ')' => close = Some(at),
                c if c.is_whitespace() => close = Some(at),
                _ => {}
            }
            if close.is_some() {
                break;
            }
        }
        start.split_at(close?)
    };
    let mut after = after.trim_start();
    if let Some(quote) = after.chars().next().filter(|c| "\"'(".contains(*c)) {
        let closing = if quote == '(' { ')' } else { quote };
        let title = &after[1..];
        after = title[title.find(closing)? + 1..].trim_start();
    }
    let after = after.strip_prefix(')')?;
    let mut unescaped = String::new();
    let mut chars = address.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(next) if c == '\\' && next.is_ascii_punctuation() => unescaped.extend(chars.next()),
            _ => unescaped.push(c),
        }
    }
    Some((&text[at + 1..end], unescaped, text.len() - after.len() - at))
}

/// The length of a web address that stands in the text just like that.
fn bare_address(text: &str) -> Option<usize> {
    let start = ["https://", "http://"].into_iter().find(|start| text.starts_with(start))?.len();
    let mut end = text.find(|c: char| c.is_whitespace() || "<>`|*".contains(c)).unwrap_or(text.len());
    // A full stop or a bracket after an address belongs to the sentence around it.
    while let Some(last) = text[..end].chars().next_back() {
        let of_the_sentence = match last {
            ')' => text[..end].matches(')').count() > text[..end].matches('(').count(),
            _ => ".,;:!?'\"]_~".contains(last),
        };
        if !of_the_sentence {
            break;
        }
        end -= last.len_utf8();
    }
    (end > start).then_some(end)
}

/// Whether a run of signs can begin something and whether it can end something, by what stands
/// on its two sides: `**` begins bold when a word follows it, and ends it when a word is before.
fn direction(sign: char, before: Option<char>, after: Option<char>) -> (bool, bool) {
    let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let mark = |c: Option<char>| c.is_some_and(|c| !c.is_alphanumeric() && !c.is_whitespace());
    let left = !blank(after) && (!mark(after) || blank(before) || mark(before));
    let right = !blank(before) && (!mark(before) || blank(after) || mark(after));
    if sign == '_' {
        // An underscore inside a word (snake_case) is part of the word.
        (left && (!right || mark(before)), right && (!left || mark(after)))
    } else {
        (left, right)
    }
}

/// Second step: finds a partner for every run of signs that has one, and notes what begins and
/// ends there. This is the usual way for Markdown: from left to right, each run that can end
/// something is paired with the nearest one before it that can begin it.
fn pair_up(parts: &mut [Part]) {
    let signs_at = |parts: &[Part], at: usize| match &parts[at] {
        Part::Signs(signs) => (signs.sign, signs.left, signs.were, signs.can_open, signs.can_close),
        Part::Done(_) => (' ', 0, 0, false, false),
    };
    // Runs that may still begin something.
    let mut open: Vec<usize> = Vec::new();
    // For a kind of run: up to where there is known to be no partner. Keeps the search short.
    let mut nothing_before: Vec<((char, bool, usize), usize)> = Vec::new();
    for at in 0..parts.len() {
        let (sign, _, were, can_open, can_close) = signs_at(parts, at);
        if were == 0 {
            continue;
        }
        if can_close {
            let kind = (sign, can_open, were % 3);
            while signs_at(parts, at).1 > 0 {
                let floor = nothing_before.iter().find(|(known, _)| *known == kind).map_or(0, |(_, floor)| *floor);
                let partner = (0..open.len()).rev().take_while(|place| open[*place] >= floor).find(|place| {
                    let (other, left, other_were, _, other_closes) = signs_at(parts, open[*place]);
                    // `**a*b**`: a run that could go both ways must not be split oddly.
                    let odd = (other_closes || can_open) && (other_were + were) % 3 == 0 && !(other_were % 3 == 0 && were % 3 == 0);
                    other == sign && left > 0 && (sign == '~' || !odd)
                });
                let Some(partner) = partner else {
                    nothing_before.retain(|(known, _)| *known != kind);
                    nothing_before.push((kind, at));
                    break;
                };
                let start = open[partner];
                // What was opened in between and never closed is ordinary text.
                open.truncate(partner + 1);
                let both = signs_at(parts, start).1.min(signs_at(parts, at).1);
                let used = if both >= 2 { 2 } else { 1 };
                let mark = |marks: &mut Marks| match (sign, used) {
                    ('~', _) => marks.struck += 1,
                    (_, 2) => marks.bold += 1,
                    _ => marks.italic += 1,
                };
                if let Part::Signs(signs) = &mut parts[start] {
                    signs.left -= used;
                    mark(&mut signs.begins);
                    if signs.left == 0 {
                        open.pop();
                    }
                }
                if let Part::Signs(signs) = &mut parts[at] {
                    signs.left -= used;
                    mark(&mut signs.ends);
                }
            }
        }
        if can_open && signs_at(parts, at).1 > 0 {
            open.push(at);
        }
    }
}

/// Last step: gives every piece the looks that are open where it stands, and joins neighbours
/// that look the same. Signs without a partner become text.
fn put_together(parts: Vec<Part>) -> Vec<Span> {
    let mut now = Marks::default();
    let mut spans: Vec<Span> = Vec::new();
    for part in parts {
        let mut begins = Marks::default();
        let mut span = match part {
            Part::Done(span) => span,
            Part::Signs(signs) => {
                now = Marks { bold: now.bold - signs.ends.bold, italic: now.italic - signs.ends.italic, struck: now.struck - signs.ends.struck };
                begins = signs.begins;
                Span { text: signs.sign.to_string().repeat(signs.left), link: signs.link, ..Span::default() }
            }
        };
        span.style = Style { bold: span.style.bold || now.bold > 0, italic: span.style.italic || now.italic > 0, struck: span.style.struck || now.struck > 0, ..span.style };
        now = Marks { bold: now.bold + begins.bold, italic: now.italic + begins.italic, struck: now.struck + begins.struck };
        match spans.last_mut() {
            _ if span.text.is_empty() => {}
            Some(last) if last.style == span.style && last.link == span.link && last.picture.is_none() && span.picture.is_none() => last.text.push_str(&span.text),
            _ => spans.push(span),
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spans as text with plain signs around them, easy to compare: b( ) bold, i( ) italic,
    /// c( ) code, s( ) struck through, l(text|address) a link, p(text|address) a picture.
    fn shown(text: &str) -> String {
        read(text)
            .iter()
            .map(|span| {
                let mut shown = span.text.clone();
                for (on, sign) in [(span.style.code, 'c'), (span.style.struck, 's'), (span.style.italic, 'i'), (span.style.bold, 'b')] {
                    if on {
                        shown = format!("{sign}({shown})");
                    }
                }
                if let Some(address) = &span.picture {
                    shown = format!("p({shown}|{address})");
                }
                if let Some(address) = &span.link {
                    shown = format!("l({shown}|{address})");
                }
                shown
            })
            .collect()
    }

    #[test]
    fn bold_italic_code_and_struck_through_text_is_known() {
        assert_eq!(shown("a **b** c"), "a b(b) c");
        assert_eq!(shown("__b__ *i* _i_"), "b(b) i(i) i(i)");
        assert_eq!(shown("a `let x = 1;` b"), "a c(let x = 1;) b");
        assert_eq!(shown("~~gone~~"), "s(gone)");
        assert_eq!(shown("***both***"), "b(i(both))");
        assert_eq!(shown("**bold with *italic* in it**"), "b(bold with )b(i(italic))b( in it)");
        assert_eq!(shown("*italic with **bold** in it*"), "i(italic with )b(i(bold))i( in it)");
        assert_eq!(shown("**a**, **b**"), "b(a), b(b)");
        assert_eq!(shown("**`code`**"), "b(c(code))");
    }

    #[test]
    fn a_sign_without_its_partner_is_ordinary_text() {
        for text in ["**half", "a ** b", "*", "**", "****", "a * b * c", "`half", "``a`", "[half", "[half](", "![", "![a](", "a]b", "\\", "~one~", "5 * 3", "<b", "&", "a_b_c", "snake_case_name", "* *", "~~half"] {
            assert_eq!(shown(text), text, "{text}");
        }
        assert_eq!(shown("[half](https://x"), "[half](l(https://x|https://x)");
        assert_eq!(shown("**bold** and **half"), "b(bold) and **half");
        // The signs that are left over stay to be seen.
        assert_eq!(shown("**a *b**"), "*i(a b)");
        assert_eq!(shown("**a*"), "*i(a)");
    }

    #[test]
    fn no_character_is_lost_however_a_text_is_cut_off() {
        let text = "é **b *i* `c` ~~s~~** [l **x**](https://a.b \"t\") ![p](q.png) <https://c.d> _u_ \\* e";
        for (end, _) in text.char_indices() {
            let cut = &text[..end];
            let shown = plain(&read(cut));
            // Every word that is there before the first bracket is there after reading, too.
            for word in cut.split('[').next().unwrap().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
                assert!(shown.contains(word), "{word} of {cut}");
            }
        }
    }

    #[test]
    fn nothing_inside_code_has_a_meaning() {
        assert_eq!(shown("`**a** [b](c) \\`"), "c(**a** [b](c) \\)");
        assert_eq!(shown("`` a ` b ``"), "c(a ` b)");
        assert_eq!(shown("**a `**` b**"), "b(a )b(c(**))b( b)");
    }

    #[test]
    fn a_backslash_takes_the_meaning_from_a_sign() {
        assert_eq!(shown("\\*a\\* \\[b](c) \\` 1\\. C:\\dir"), "*a* [b](c) ` 1. C:\\dir");
        assert_eq!(shown("a &amp; b &lt;c&gt; &copy;"), "a & b <c> &copy;");
    }

    #[test]
    fn links_have_a_text_and_an_address() {
        assert_eq!(shown("see [the page](https://a.b/c) now"), "see l(the page|https://a.b/c) now");
        assert_eq!(shown("[a **b**](x \"title\")"), "l(a |x)l(b(b)|x)");
        assert_eq!(shown("**[a](x)**"), "l(b(a)|x)");
        assert_eq!(shown("[a](<x y>)"), "l(a|x y)");
        assert_eq!(shown("[wiki](https://a.b/c_(d))."), "l(wiki|https://a.b/c_(d)).");
        assert_eq!(shown("[a [b] c](x)"), "l(a [b] c|x)");
        assert_eq!(shown("[](x)"), "l(x|x)");
        // A link to somewhere further down names no address: it stays as it was typed.
        assert_eq!(shown("[a][b] [c]"), "[a][b] [c]");
    }

    #[test]
    fn addresses_in_the_text_are_links_without_the_full_stop_after_them() {
        assert_eq!(shown("go to https://a.b/c."), "go to l(https://a.b/c|https://a.b/c).");
        assert_eq!(shown("(http://a.b/x_(y))"), "(l(http://a.b/x_(y)|http://a.b/x_(y)))");
        assert_eq!(shown("**https://a.b**"), "l(b(https://a.b)|https://a.b)");
        assert_eq!(shown("<https://a.b> <a@b.c> <div>"), "l(https://a.b|https://a.b) l(a@b.c|mailto:a@b.c) <div>");
        assert_eq!(shown("https:// xhttp://a"), "https:// xhttp://a");
    }

    #[test]
    fn pictures_have_words_to_show_instead_of_them() {
        assert_eq!(shown("a ![a cat](img/cat.png) b"), "a p(a cat|img/cat.png) b");
        assert_eq!(shown("![](cat.png)"), "p(cat.png|cat.png)");
        assert_eq!(shown("[![build](https://a.b/c.svg)](https://d.e)"), "l(p(build|https://a.b/c.svg)|https://d.e)");
    }

    #[test]
    fn only_web_pages_and_mail_are_opened() {
        assert_eq!(address_to_open("https://a.b/c?d=e&f=%20#g").as_deref(), Some("https://a.b/c?d=e&f=%20#g"));
        assert_eq!(address_to_open("HTTP://a.b").as_deref(), Some("HTTP://a.b"));
        assert_eq!(address_to_open("mailto:a@b.c").as_deref(), Some("mailto:a@b.c"));
        assert_eq!(address_to_open("https://a.b/é f").as_deref(), Some("https://a.b/%C3%A9%20f"));
        for no in ["file:///etc/passwd", "javascript:alert(1)", "ssh://a", "other.md", "#part", "/a", "https:", "https://", "https:a", "mailto:", "", " https://a.b", "vscode://file/x"] {
            assert_eq!(address_to_open(no), None, "{no}");
        }
    }

    #[test]
    fn only_a_picture_beside_the_file_is_a_file_to_show() {
        assert_eq!(picture_file("img/a%20cat.png").as_deref(), Some("img/a cat.png"));
        assert_eq!(picture_file("../cat.png?raw=true").as_deref(), Some("../cat.png"));
        assert_eq!(picture_file("100%.png").as_deref(), Some("100%.png"));
        // A name is judged after its "%xx" signs were read: these all start at the top of
        // the disk, name another place, or hide a sign that ends a name.
        for no in ["%2FUsers%2Fme%2Fprivate.png", "%2fetc/passwd", "%5Cserver%5Cshare.png", "~/Pictures/a.png", "%7E/Pictures/a.png", "file%3A///etc/passwd", "a%00.png"] {
            assert_eq!(picture_file(no), None, "{no}");
        }
        for no in ["https://a.b/c.png", "//a.b/c.png", "data:image/png;base64,AAAA", "/etc/x.png", "file:///x.png", "C:\\x.png", "\\\\server\\x.png", "", "a%00b"] {
            assert_eq!(picture_file(no), None, "{no}");
        }
    }

    #[test]
    fn a_long_text_full_of_signs_takes_no_time() {
        let began = std::time::Instant::now();
        for piece in ["*a ", "a* ", "**a _b ", "[", "[a](", "`a ``b ", "![", "~~a ", "<a", "\\"] {
            read(&piece.repeat(20_000));
        }
        // Far more than it needs, so that a busy computer does not fail the test.
        assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    }

    #[test]
    fn a_picture_is_shown_only_when_it_really_lies_inside_the_folder() {
        let top = std::env::temp_dir().join(format!("lean-preview-inside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let (project, docs, outside) = (top.join("project"), top.join("project/docs"), top.join("outside"));
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(project.join("logo.png"), "x").unwrap();
        std::fs::write(docs.join("shot.png"), "x").unwrap();
        std::fs::write(outside.join("private.png"), "x").unwrap();
        // Beside the text, below it, and upwards while still in the project.
        assert!(inside(&docs.join("shot.png"), &project));
        assert!(inside(&docs.join("../logo.png"), &project));
        // Upwards out of the project: not shown, however it is written.
        assert!(!inside(&docs.join("../../outside/private.png"), &project));
        assert!(!inside(&outside.join("private.png"), &project));
        // A link inside the project that leads out of it is followed, and found out.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, project.join("pics")).unwrap();
            assert!(!inside(&project.join("pics/private.png"), &project));
        }
        // What is not there is not inside anything.
        assert!(!inside(&docs.join("missing.png"), &project));
        assert!(!inside(&docs.join("shot.png"), &top.join("no-such-folder")));
        std::fs::remove_dir_all(&top).unwrap();
    }
}
