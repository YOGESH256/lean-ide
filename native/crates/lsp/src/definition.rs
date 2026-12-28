//! Where a name is defined: a server's answer to `textDocument/definition`.

use crate::completion::read_place;
use crate::{Place, uri_to_path};
use serde_json::Value;
use std::path::PathBuf;

/// The place where a name is defined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    /// The start of the name.
    pub place: Place,
}

/// Reads the answer: one place, a list of places, or a list of links (which name both the
/// whole definition and, in `targetSelectionRange`, the name in it). Not found is an empty
/// list. A place that is not in a file on this computer is left out.
pub fn read_definition(answer: &Value) -> Vec<Target> {
    match answer {
        Value::Array(places) => places.iter().filter_map(read_one).collect(),
        one => read_one(one).into_iter().collect(),
    }
}

fn read_one(place: &Value) -> Option<Target> {
    let (uri, range) = match place["targetUri"].as_str() {
        Some(uri) => (uri, place.get("targetSelectionRange").or_else(|| place.get("targetRange"))?),
        None => (place["uri"].as_str()?, place.get("range")?),
    };
    Some(Target { path: uri_to_path(uri)?, place: read_place(&range["start"])? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn range(line: usize, character: usize) -> Value {
        json!({ "start": { "line": line, "character": character }, "end": { "line": line, "character": character + 3 } })
    }

    #[test]
    fn all_three_forms_of_an_answer_give_the_start_of_the_name() {
        let place = json!({ "uri": "file:///p/my%20shop.py", "range": range(4, 8) });
        let expected = Target { path: "/p/my shop.py".into(), place: (4, 8) };
        assert_eq!(read_definition(&place), [expected.clone()]);
        assert_eq!(read_definition(&json!([place])), [expected.clone()]);
        // A link: the name itself, not the whole definition around it.
        let link = json!([{ "targetUri": "file:///p/my%20shop.py", "targetRange": range(3, 0), "targetSelectionRange": range(4, 8) }]);
        assert_eq!(read_definition(&link), [expected]);
        let link = json!([{ "targetUri": "file:///p/a.py", "targetRange": range(3, 0) }]);
        assert_eq!(read_definition(&link)[0].place, (3, 0));
    }

    #[test]
    fn nothing_found_and_places_outside_the_disk_are_no_places() {
        assert!(read_definition(&Value::Null).is_empty());
        assert!(read_definition(&json!([])).is_empty());
        assert!(read_definition(&json!([{ "uri": "deno:/lib.d.ts", "range": range(1, 1) }])).is_empty());
        assert!(read_definition(&json!({ "uri": "file:///p/a.py" })).is_empty());
    }
}
