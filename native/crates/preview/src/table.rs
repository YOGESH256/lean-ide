//! Reading CSV and TSV files: rows of fields with a comma or a tab between them.

/// How many rows are kept to be shown, besides the headings.
pub const KEEP_ROWS: usize = 2000;
/// How many columns are kept. A file can have a line with hundreds of thousands of fields
/// (a matrix, or simply a line full of commas); every column kept has to be measured and
/// drawn, so without a limit such a file would freeze the window.
pub const KEEP_COLUMNS: usize = 200;
/// How often a quote that is never closed may send the reader back (see `read`).
const MOST_RETURNS: usize = 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// The first row of the file.
    pub headings: Vec<String>,
    /// The rows under it, `KEEP_ROWS` at most. A row can be shorter than others.
    pub rows: Vec<Vec<String>>,
    /// How many rows the file has under the headings, shown or not.
    pub total: usize,
    /// How many fields the longest row of the file has (its headings count as a row), kept
    /// or not.
    pub widest: usize,
    pub columns: Vec<Column>,
}

/// What there is to know about a column before it is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    /// Everything in it (besides the heading) is a number.
    pub numbers: bool,
    /// The longest text in it, by characters. With it, whoever draws the table can work out
    /// how wide the column has to be without measuring every field.
    pub longest: String,
}

/// Reads a table. A field in quotes may hold the separator, line ends, and quotes written
/// twice.
///
/// While someone types a field in quotes, its closing quote is not there yet, and read
/// strictly the rest of the file would all be that one field. So when the end of the file is
/// reached inside quotes, the reader goes back and takes that quote as an ordinary character.
pub fn read(text: &str, separator: char) -> Table {
    let text = crate::without_mark(text);
    let mut reader = Reader { table: Table::default(), seen_headings: false, row: Vec::new(), fields: 0 };
    let mut returns = 0;
    let mut at = 0;
    let mut field = String::new();
    // Whether the row has anything in it yet: an empty line is no row.
    let mut begun = false;
    loop {
        // At the start of a field.
        field.clear();
        if text[at..].starts_with('"') && returns < MOST_RETURNS {
            match quoted(&text[at + 1..], &mut field) {
                Some(length) => {
                    at += 1 + length;
                    begun = true;
                }
                None => {
                    returns += 1;
                    field.clear();
                }
            }
        }
        // The plain rest of the field, up to the separator or the end of the line.
        let rest = &text[at..];
        let length = rest.find([separator, '\n', '\r']).unwrap_or(rest.len());
        field.push_str(&rest[..length]);
        begun |= length > 0;
        at += length;
        // Fields past the last column that is kept are counted, not kept.
        reader.fields += 1;
        if reader.row.len() < KEEP_COLUMNS {
            reader.row.push(field.clone());
        }
        match text[at..].chars().next() {
            Some(sign) if sign == separator => {
                at += sign.len_utf8();
                begun = true;
            }
            Some(sign) => {
                // A line ends with "\n", with "\r\n", or (very old files) with "\r".
                at += if sign == '\r' && text[at + 1..].starts_with('\n') { 2 } else { 1 };
                reader.end_row(begun);
                begun = false;
            }
            None => {
                reader.end_row(begun);
                break;
            }
        }
    }
    reader.table.look_at_columns();
    reader.table
}

/// Reads a quoted field after its first quote into `field`. Gives how far it reached, with the
/// closing quote; None when there is no closing quote.
fn quoted(text: &str, field: &mut String) -> Option<usize> {
    let mut at = 0;
    loop {
        let quote = at + text[at..].find('"')?;
        field.push_str(&text[at..quote]);
        at = quote + 1;
        // Two quotes stand for one; a single one ends the field.
        if !text[at..].starts_with('"') {
            return Some(at);
        }
        field.push('"');
        at += 1;
    }
}

struct Reader {
    table: Table,
    seen_headings: bool,
    row: Vec<String>,
    /// How many fields the row being read has so far, kept or not.
    fields: usize,
}

impl Reader {
    fn end_row(&mut self, begun: bool) {
        let row = std::mem::take(&mut self.row);
        let fields = std::mem::take(&mut self.fields);
        if !begun {
            return;
        }
        self.table.widest = self.table.widest.max(fields);
        if !self.seen_headings {
            self.seen_headings = true;
            self.table.headings = row;
            return;
        }
        self.table.total += 1;
        if self.table.rows.len() < KEEP_ROWS {
            self.table.rows.push(row);
        }
    }
}

impl Table {
    /// Whether the file has more rows than are kept.
    pub fn is_cut(&self) -> bool {
        self.total > self.rows.len()
    }

    /// Whether the file has more columns than are kept.
    pub fn is_cut_sideways(&self) -> bool {
        self.widest > KEEP_COLUMNS
    }

    fn look_at_columns(&mut self) {
        let count = self.rows.iter().map(Vec::len).max().unwrap_or(0).max(self.headings.len());
        self.columns = (0..count)
            .map(|column| {
                let fields = || self.rows.iter().filter_map(move |row| row.get(column)).filter(|field| !field.trim().is_empty());
                let numbers = fields().next().is_some() && fields().all(|field| is_number(field));
                // Of two texts of the same length either will do.
                let longest = fields().chain(self.headings.get(column)).max_by_key(|field| field.chars().count()).cloned().unwrap_or_default();
                Column { numbers, longest }
            })
            .collect();
    }
}

/// Whether a field reads as a number: 12, -3.5, 1e6, 1,250,000 or 12%.
fn is_number(field: &str) -> bool {
    let field = field.trim();
    let field = field.strip_suffix('%').unwrap_or(field).trim_end();
    // "inf" and "nan" would pass as numbers too, but in a table they are more likely words.
    if !field.chars().all(|c| c.is_ascii_digit() || "+-.,eE".contains(c)) || !field.contains(|c: char| c.is_ascii_digit()) {
        return false;
    }
    if !field.contains(',') {
        return field.parse::<f64>().is_ok();
    }
    // Commas between groups of three digits.
    let (whole, part) = field.split_once('.').unwrap_or((field, "0"));
    let mut groups = whole.trim_start_matches(['+', '-']).split(',');
    let first = groups.next().unwrap_or_default();
    let digits = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    digits(first) && first.len() <= 3 && groups.all(|group| digits(group) && group.len() == 3) && digits(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<Vec<String>> {
        read(text, ',').rows
    }

    #[test]
    fn the_first_row_is_the_headings_and_the_others_follow() {
        let table = read("name,age\nAda,36\nAlan,41\n", ',');
        assert_eq!(table.headings, ["name", "age"]);
        assert_eq!(table.rows, [["Ada", "36"], ["Alan", "41"]]);
        assert_eq!(table.total, 2);
        assert!(!table.is_cut());
    }

    #[test]
    fn a_field_in_quotes_may_hold_commas_line_ends_and_quotes() {
        assert_eq!(rows("a,b\n\"one, two\",\"first\nsecond\"\n\"he said \"\"no\"\"\",x"), [["one, two", "first\nsecond"], ["he said \"no\"", "x"]]);
        // An empty field in quotes is a field like any other.
        assert_eq!(rows("a,b\n\"\",\"\"\n"), [["", ""]]);
    }

    #[test]
    fn tabs_separate_the_fields_of_a_tsv_file_and_commas_do_not() {
        let table = read("a\tb\n1,5\tx\n", '\t');
        assert_eq!(table.headings, ["a", "b"]);
        assert_eq!(table.rows, [["1,5", "x"]]);
    }

    #[test]
    fn every_kind_of_line_end_is_known_and_empty_lines_are_no_rows() {
        assert_eq!(rows("a,b\r\n1,2\r\n\r\n3,4\r5,6\n\n"), [["1", "2"], ["3", "4"], ["5", "6"]]);
    }

    #[test]
    fn a_quote_that_is_not_closed_yet_does_not_swallow_the_rows_below_it() {
        assert_eq!(rows("a,b\n\"one,2\n3,4\n"), [["\"one", "2"], ["3", "4"]]);
        // At the very end of the file, where a new row is being typed.
        assert_eq!(rows("a,b\n1,2\n3,\"fo"), [["1", "2"], ["3", "\"fo"]]);
    }

    #[test]
    fn text_after_a_closing_quote_is_kept() {
        assert_eq!(rows("a,b\n\"one\" more,2"), [["one more", "2"]]);
    }

    #[test]
    fn rows_may_have_fewer_or_more_fields_than_the_headings() {
        let table = read("a,b\n1\n1,2,3\n,\n", ',');
        assert_eq!(table.rows, [vec!["1"], vec!["1", "2", "3"], vec!["", ""]]);
        assert_eq!(table.columns.len(), 3);
    }

    #[test]
    fn an_empty_file_is_an_empty_table() {
        assert_eq!(read("", ','), Table::default());
        assert_eq!(read("\n\n", ','), Table::default());
        assert_eq!(read("\u{feff}a", ',').headings, ["a"]);
    }

    #[test]
    fn only_so_many_rows_are_kept_but_all_are_counted() {
        let table = read(&format!("n\n{}", "1\n".repeat(KEEP_ROWS + 5)), ',');
        assert_eq!(table.rows.len(), KEEP_ROWS);
        assert_eq!(table.total, KEEP_ROWS + 5);
        assert!(table.is_cut());
    }

    #[test]
    fn a_column_of_numbers_is_known_even_with_gaps_in_it() {
        let table = read("name,n,mixed,none\na,1,1,\nb,,x,\nc,-2.5e3,2,\nd,\"1,250\",3,\ne,12%,4,\n", ',');
        assert_eq!(table.columns.iter().map(|column| column.numbers).collect::<Vec<_>>(), [false, true, false, false]);
        assert_eq!(table.columns[1].longest, "-2.5e3");
        // The heading counts for the width, though not for being a number.
        assert_eq!(table.columns[2].longest, "mixed");
    }

    #[test]
    fn dates_and_words_are_no_numbers() {
        for no in ["2026-12-26", "1,2", "nan", "inf", "-", "e", "1.2.3", "12 apples", ",123", "1,234,"] {
            assert!(!is_number(no), "{no}");
        }
        for yes in ["0", "+4", ".5", "1,234,567.89", " 7 ", "3 %"] {
            assert!(is_number(yes), "{yes}");
        }
    }

    #[test]
    fn a_file_with_very_many_columns_keeps_the_first_ones_and_says_how_many_there_are() {
        // One line full of commas, and a row as wide under it.
        let wide = KEEP_COLUMNS * 50;
        let line: String = (0..wide).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
        let table = read(&format!("{line}\n{line}\nshort,row\n"), ',');
        assert_eq!(table.headings.len(), KEEP_COLUMNS);
        assert_eq!(table.rows[0].len(), KEEP_COLUMNS);
        assert_eq!(table.columns.len(), KEEP_COLUMNS);
        assert_eq!(table.rows[0][KEEP_COLUMNS - 1], (KEEP_COLUMNS - 1).to_string());
        assert_eq!(table.widest, wide);
        assert!(table.is_cut_sideways());
        // A short row after a wide one is still short, and rows are counted as before.
        assert_eq!(table.rows[1], ["short", "row"]);
        assert_eq!(table.total, 2);
        // An ordinary table is not cut.
        let small = read("a,b\n1,2\n", ',');
        assert_eq!((small.widest, small.is_cut_sideways()), (2, false));
    }
}
