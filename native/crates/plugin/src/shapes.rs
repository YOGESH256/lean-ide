//! The shapes a plugin can ask the shell to draw.
//!
//! Each shape is a small JSON object whose first word says what it is:
//!
//! ```json
//! { "text": "3 tasks left", "quiet": true }
//! { "button": "Add", "id": "add" }
//! { "checkbox": "Buy milk", "id": 1, "done": false }
//! { "input": "Add a task...", "id": "new" }          add "value": "" to empty it
//! { "item": "calc.py", "icon": "file", "id": 7 }
//! { "list": [ ...shapes... ] }
//! { "table": { "columns": ["Name", "Size"], "rows": [["a.py", "2 kB"]] }, "id": "files" }
//! { "row": [ ...shapes... ] }      side by side
//! { "column": [ ...shapes... ] }   one under the other
//! { "draw": [ ...marks... ], "width": 400, "height": 200, "id": "chart" }   see drawing.rs
//! ```

use crate::drawing::Drawing;
use serde_json::Value;
use std::sync::Arc;

/// How deep shapes may sit inside each other.
const DEEPEST: usize = 16;
/// The longest one text may be, in letters. What is beyond is cut off.
const LONGEST_TEXT: usize = 10_000;

/// A text as it will be drawn: cut to the longest allowed, with a mark that something is missing.
pub(crate) fn cut(text: &str) -> String {
    match text.char_indices().nth(LONGEST_TEXT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Takes `shapes` off what a message may still use, or says that it asks for too many.
pub(crate) fn spend(budget: &mut usize, shapes: usize) -> Result<(), String> {
    *budget = budget.checked_sub(shapes).ok_or_else(|| format!("too many shapes in one message (more than {})", crate::MOST_SHAPES))?;
    Ok(())
}

/// The name a plugin gives a shape, so that it can tell which one was clicked. A number or a
/// short text; it is handed back unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Id(Value);

impl Id {
    pub fn number(n: i64) -> Id {
        Id(Value::from(n))
    }

    pub fn text(text: &str) -> Id {
        Id(Value::from(text))
    }

    /// The id as the plugin wrote it.
    pub fn as_value(&self) -> &Value {
        &self.0
    }
}

/// The id as plain text: `new`, `7`.
impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Value::String(text) => f.write_str(text),
            other => write!(f, "{other}"),
        }
    }
}

impl Id {

    fn from(value: &Value) -> Option<Id> {
        match value {
            Value::Number(n) if n.is_i64() || n.is_u64() => Some(Id(value.clone())),
            Value::String(text) if !text.is_empty() && text.len() <= 200 => Some(Id(value.clone())),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A line of text. `quiet` text is drawn fainter (a hint, a count).
    Text { text: String, quiet: bool },
    /// Something to press.
    Button { label: String, id: Id },
    /// A box to tick, with its label.
    Checkbox { label: String, id: Id, done: bool },
    /// A line to type in. `hint` shows while it is empty. `value`, when given, replaces what
    /// the line holds; left out, whatever the person has typed stays.
    Input { hint: String, id: Id, value: Option<String> },
    /// A line that can be clicked, with a small picture in front: a file, a table, a song.
    Item { text: String, icon: Option<String>, id: Option<Id> },
    /// Shapes one under the other, in an area that scrolls.
    List { items: Vec<Shape> },
    /// Columns with a heading each, and rows of text. With an id, a click on a row is reported
    /// as that id with the row's number.
    Table { columns: Vec<String>, rows: Vec<Vec<String>>, id: Option<Id> },
    /// Shapes side by side (`across`) or one under the other.
    Group { across: bool, items: Vec<Shape> },
    /// A surface on which the plugin places marks freely: a chart, a diagram. With an id, a
    /// click is reported as that id with the place it hit, in the drawing's own coordinates.
    /// The drawing is shared, not copied: the window paints it anew for every frame.
    Draw { drawing: Arc<Drawing>, id: Option<Id> },
}

impl Shape {
    /// Reads one shape. `budget` is how many shapes the whole message may still use; `depth`
    /// is how many shapes this one sits inside.
    pub(crate) fn parse(value: &Value, budget: &mut usize, depth: usize) -> Result<Shape, String> {
        spend(budget, 1)?;
        if depth > DEEPEST {
            return Err(format!("shapes sit more than {DEEPEST} deep inside each other"));
        }
        let Some(fields) = value.as_object() else {
            return Err("a shape must be a JSON object: { \"text\": \"hello\" }".into());
        };
        let text = |field: &str| -> Result<String, String> {
            match fields.get(field) {
                Some(Value::String(text)) => Ok(cut(text)),
                // A number is taken as the text it reads as: { "text": 42 }.
                Some(Value::Number(n)) => Ok(n.to_string()),
                _ => Err(format!("\"{field}\" must be text in quotes")),
            }
        };
        let flag = |field: &str| -> Result<bool, String> {
            match fields.get(field) {
                None | Some(Value::Null) => Ok(false),
                Some(Value::Bool(on)) => Ok(*on),
                Some(_) => Err(format!("\"{field}\" must be true or false")),
            }
        };
        let id = |kind: &str| -> Result<Id, String> {
            fields.get("id").and_then(Id::from).ok_or_else(|| format!("a {kind} needs an \"id\" (a number or a short text), so that the plugin hears which one was used"))
        };
        let optional_id = || -> Result<Option<Id>, String> {
            match fields.get("id") {
                None | Some(Value::Null) => Ok(None),
                Some(value) => Id::from(value).map(Some).ok_or_else(|| "\"id\" must be a number or a short text".to_string()),
            }
        };
        let mut inside = |field: &str| -> Result<Vec<Shape>, String> {
            let Some(items) = fields.get(field).and_then(Value::as_array) else {
                return Err(format!("\"{field}\" must be a list of shapes: [ ... ]"));
            };
            items.iter().map(|item| Shape::parse(item, budget, depth + 1)).collect()
        };

        if fields.contains_key("text") {
            Ok(Shape::Text { text: text("text")?, quiet: flag("quiet")? })
        } else if fields.contains_key("button") {
            Ok(Shape::Button { label: text("button")?, id: id("button")? })
        } else if fields.contains_key("checkbox") {
            Ok(Shape::Checkbox { label: text("checkbox")?, id: id("checkbox")?, done: flag("done")? })
        } else if fields.contains_key("input") {
            let value = if fields.get("value").is_some_and(|value| !value.is_null()) { Some(text("value")?) } else { None };
            Ok(Shape::Input { hint: text("input")?, id: id("input")?, value })
        } else if fields.contains_key("item") {
            let icon = if fields.get("icon").is_some_and(|icon| !icon.is_null()) { Some(text("icon")?) } else { None };
            Ok(Shape::Item { text: text("item")?, icon, id: optional_id()? })
        } else if fields.contains_key("list") {
            Ok(Shape::List { items: inside("list")? })
        } else if fields.contains_key("row") {
            Ok(Shape::Group { across: true, items: inside("row")? })
        } else if fields.contains_key("column") {
            Ok(Shape::Group { across: false, items: inside("column")? })
        } else if let Some(table) = fields.get("table") {
            let (columns, rows) = table_from(table, budget)?;
            Ok(Shape::Table { columns, rows, id: optional_id()? })
        } else if fields.contains_key("draw") {
            Ok(Shape::Draw { drawing: Arc::new(Drawing::parse(fields, budget)?), id: optional_id()? })
        } else {
            let first = fields.keys().next().map(String::as_str).unwrap_or("");
            Err(format!("unknown shape {{ \"{first}\": ... }}: use text, button, checkbox, input, item, list, table, row, column or draw"))
        }
    }
}

/// The inside of a table: `{ "columns": ["Name", "Size"], "rows": [["a.py", "2 kB"]] }`. Every
/// row must have as many cells as there are columns. Every cell counts as one shape: each is
/// drawn, so a table is as heavy as its cells, not as its rows.
fn table_from(table: &Value, budget: &mut usize) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    const HOW: &str = "\"table\" must be { \"columns\": [\"Name\"], \"rows\": [[\"a.py\"]] }";
    let cell = |value: &Value| match value {
        Value::String(text) => Some(cut(text)),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(on) => Some(on.to_string()),
        Value::Null => Some(String::new()),
        _ => None,
    };
    let named = table.get("columns").and_then(Value::as_array).ok_or(HOW)?;
    spend(budget, named.len())?;
    let columns: Vec<String> = named.iter().map(cell).collect::<Option<_>>().ok_or(HOW)?;
    if columns.is_empty() {
        return Err("a table needs at least one column".into());
    }
    let mut rows = Vec::new();
    for (number, row) in table.get("rows").and_then(Value::as_array).ok_or(HOW)?.iter().enumerate() {
        let row = row.as_array().ok_or(HOW)?;
        spend(budget, row.len())?;
        let cells: Vec<String> = row.iter().map(cell).collect::<Option<_>>().ok_or(HOW)?;
        if cells.len() != columns.len() {
            return Err(format!("row {} of the table has {} cells, but there are {} columns", number + 1, cells.len(), columns.len()));
        }
        rows.push(cells);
    }
    Ok((columns, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shape(value: Value) -> Result<Shape, String> {
        Shape::parse(&value, &mut 1000, 0)
    }

    #[test]
    fn every_kind_of_shape_is_read() {
        assert_eq!(shape(json!({ "text": "3 tasks left", "quiet": true })).unwrap(), Shape::Text { text: "3 tasks left".into(), quiet: true });
        assert_eq!(shape(json!({ "text": 42 })).unwrap(), Shape::Text { text: "42".into(), quiet: false });
        assert_eq!(shape(json!({ "button": "Add", "id": "add" })).unwrap(), Shape::Button { label: "Add".into(), id: Id::text("add") });
        assert_eq!(shape(json!({ "checkbox": "Buy milk", "id": 1, "done": true })).unwrap(), Shape::Checkbox { label: "Buy milk".into(), id: Id::number(1), done: true });
        assert_eq!(shape(json!({ "input": "Add a task...", "id": "new", "value": "Call" })).unwrap(), Shape::Input { hint: "Add a task...".into(), id: Id::text("new"), value: Some("Call".into()) });
        assert_eq!(shape(json!({ "input": "Add a task...", "id": "new", "value": "" })).unwrap(), Shape::Input { hint: "Add a task...".into(), id: Id::text("new"), value: Some(String::new()) });
        assert_eq!(shape(json!({ "item": "calc.py", "icon": "file", "id": 7 })).unwrap(), Shape::Item { text: "calc.py".into(), icon: Some("file".into()), id: Some(Id::number(7)) });
        assert_eq!(shape(json!({ "item": "a heading" })).unwrap(), Shape::Item { text: "a heading".into(), icon: None, id: None });
    }

    #[test]
    fn shapes_sit_inside_lists_rows_and_columns() {
        let read = shape(json!({ "column": [ { "row": [ { "input": "New", "id": "new" }, { "button": "Add", "id": "add" } ] }, { "list": [ { "text": "one" } ] } ] })).unwrap();
        assert_eq!(
            read,
            Shape::Group {
                across: false,
                items: vec![
                    Shape::Group { across: true, items: vec![Shape::Input { hint: "New".into(), id: Id::text("new"), value: None }, Shape::Button { label: "Add".into(), id: Id::text("add") }] },
                    Shape::List { items: vec![Shape::Text { text: "one".into(), quiet: false }] },
                ]
            }
        );
    }

    #[test]
    fn a_table_has_columns_and_rows_of_the_same_width() {
        let read = shape(json!({ "table": { "columns": ["Name", "Rows"], "rows": [["users", 12], ["orders", null]] }, "id": "tables" })).unwrap();
        assert_eq!(
            read,
            Shape::Table { columns: vec!["Name".into(), "Rows".into()], rows: vec![vec!["users".into(), "12".into()], vec!["orders".into(), String::new()]], id: Some(Id::text("tables")) }
        );
        assert_eq!(shape(json!({ "table": { "columns": ["A", "B"], "rows": [["1", "2"], ["3"]] } })).unwrap_err(), "row 2 of the table has 1 cells, but there are 2 columns");
        assert_eq!(shape(json!({ "table": { "columns": [], "rows": [] } })).unwrap_err(), "a table needs at least one column");
        assert!(shape(json!({ "table": [1, 2] })).unwrap_err().starts_with("\"table\" must be"));
    }

    #[test]
    fn a_shape_that_cannot_be_drawn_says_why() {
        assert_eq!(shape(json!("hello")).unwrap_err(), "a shape must be a JSON object: { \"text\": \"hello\" }");
        assert_eq!(shape(json!({ "button": "Add" })).unwrap_err(), "a button needs an \"id\" (a number or a short text), so that the plugin hears which one was used");
        assert_eq!(shape(json!({ "checkbox": "x", "id": 1, "done": "yes" })).unwrap_err(), "\"done\" must be true or false");
        assert_eq!(shape(json!({ "item": "x", "id": [1] })).unwrap_err(), "\"id\" must be a number or a short text");
        assert_eq!(shape(json!({ "list": "x" })).unwrap_err(), "\"list\" must be a list of shapes: [ ... ]");
        assert_eq!(shape(json!({ "text": ["x"] })).unwrap_err(), "\"text\" must be text in quotes");
    }

    #[test]
    fn a_table_counts_by_its_cells_and_a_text_has_a_longest_size() {
        // Twenty rows of three hundred columns are six thousand cells: more than a message may hold.
        let wide = json!({ "table": { "columns": vec!["c"; 300], "rows": vec![vec!["x"; 300]; 20] } });
        assert_eq!(Shape::parse(&wide, &mut crate::MOST_SHAPES.clone(), 0).unwrap_err(), format!("too many shapes in one message (more than {})", crate::MOST_SHAPES));
        // A row with a hundred thousand cells is refused before a single one is read.
        let endless = json!({ "table": { "columns": ["a"], "rows": [vec!["x"; 100_000]] } });
        assert!(Shape::parse(&endless, &mut crate::MOST_SHAPES.clone(), 0).unwrap_err().starts_with("too many shapes"));
        // A text beyond the longest size is cut, and says so with a mark.
        let Shape::Text { text, .. } = shape(json!({ "text": "é".repeat(LONGEST_TEXT + 50) })).unwrap() else { panic!() };
        assert_eq!(text.chars().count(), LONGEST_TEXT + 1);
        assert!(text.ends_with('…'));
        assert_eq!(cut("short"), "short");
    }

    #[test]
    fn a_drawing_is_a_shape_like_any_other() {
        use crate::drawing::{Colour, Mark, Tone};
        let read = shape(json!({ "draw": [{ "circle": [200, 80, 6], "fill": "accent" }], "width": 400, "height": 200, "id": "chart" })).unwrap();
        let Shape::Draw { drawing, id } = read else { panic!("not read as a drawing") };
        assert_eq!(id, Some(Id::text("chart")));
        assert_eq!((drawing.width, drawing.height), (400.0, 200.0));
        assert_eq!(drawing.marks, [Mark::Circle { centre: [200.0, 80.0], radius: 6.0, fill: Some(Colour { tone: Tone::Accent, opacity: 1.0 }), stroke: None }]);
        // Without an id it is a picture and nothing else: a click on it is not reported.
        assert!(matches!(shape(json!({ "draw": [], "width": 400, "height": 200 })).unwrap(), Shape::Draw { id: None, .. }));
        assert_eq!(shape(json!({ "draw": [], "width": 400, "height": 200, "id": [1] })).unwrap_err(), "\"id\" must be a number or a short text");
        // It sits inside rows, columns and lists, and its mistakes are told from there too.
        assert!(shape(json!({ "row": [{ "button": "New", "id": "new" }, { "draw": [], "width": 4, "height": 3 }] })).is_ok());
        assert_eq!(shape(json!({ "list": [{ "draw": [{ "dot": 1 }], "width": 4, "height": 3 }] })).unwrap_err(), "mark 1 of the drawing: unknown mark { \"dot\": ... }: use rect, line, path, circle or text");
    }

    #[test]
    fn a_drawing_counts_by_its_marks_and_the_points_of_its_paths() {
        let too_many = format!("too many shapes in one message (more than {})", crate::MOST_SHAPES);
        // The drawing itself is one shape, each mark is one, and each point of a path is one.
        let mut budget = 100;
        Shape::parse(&json!({ "draw": [{ "rect": [0, 0, 1, 1] }, { "path": [[0, 0], [1, 1], [2, 0]] }], "width": 4, "height": 3 }), &mut budget, 0).unwrap();
        assert_eq!(budget, 100 - 1 - 2 - 3);
        // Six thousand marks are more than a message may hold, in one drawing or in several.
        let dots = json!({ "draw": vec![json!({ "circle": [1, 1, 1] }); 6000], "width": 4, "height": 3 });
        assert_eq!(Shape::parse(&dots, &mut crate::MOST_SHAPES.clone(), 0).unwrap_err(), too_many);
        let half = json!({ "draw": vec![json!({ "circle": [1, 1, 1] }); 3000], "width": 4, "height": 3 });
        assert_eq!(Shape::parse(&json!({ "column": [half, half] }), &mut crate::MOST_SHAPES.clone(), 0).unwrap_err(), too_many);
        // So is one path of six thousand points.
        let long = json!({ "draw": [{ "path": vec![json!([1, 1]); 6000] }], "width": 4, "height": 3 });
        assert_eq!(Shape::parse(&long, &mut crate::MOST_SHAPES.clone(), 0).unwrap_err(), format!("mark 1 of the drawing: {too_many}"));
        // A path of four thousand points is a line chart with more points than a screen is wide.
        let chart = json!({ "draw": [{ "path": vec![json!([1, 1]); 4000] }], "width": 4, "height": 3 });
        assert!(Shape::parse(&chart, &mut crate::MOST_SHAPES.clone(), 0).is_ok());
    }

    #[test]
    fn shapes_cannot_sit_inside_each_other_without_end() {
        let mut deep = json!({ "text": "bottom" });
        for _ in 0..40 {
            deep = json!({ "column": [deep] });
        }
        assert_eq!(shape(deep).unwrap_err(), "shapes sit more than 16 deep inside each other");
    }
}
