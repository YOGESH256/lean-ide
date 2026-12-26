//! Every problem the language servers have reported, for all files: grouping, sorting, counting.

use crate::{Diagnostic, Severity};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One row of the list of problems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProblemRow {
    /// The file whose problems follow, and how many there are.
    File { path: PathBuf, count: usize },
    Problem {
        path: PathBuf,
        /// Counted from 1, as people count lines.
        line: usize,
        /// The first line of the message.
        message: String,
        severity: Severity,
    },
}

/// The problems of all files. A server always reports all problems of a file at once, so a new
/// report takes the place of the one before, and an empty one takes the file off the list.
#[derive(Default)]
pub struct Problems {
    files: BTreeMap<PathBuf, Vec<Diagnostic>>,
}

impl Problems {
    /// Takes a server's report about one file.
    pub fn report(&mut self, path: PathBuf, mut items: Vec<Diagnostic>) {
        if items.is_empty() {
            self.files.remove(&path);
            return;
        }
        // Errors, then warnings, then the rest; in each the order of the file.
        items.sort_by_key(|item| (item.severity as u8, item.start_line, item.start_utf16));
        self.files.insert(path, items);
    }

    /// Forgets the files for which `keep` says no, such as those of a server that is gone:
    /// nobody would ever take their problems back.
    pub fn retain(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        self.files.retain(|path, _| keep(path));
    }

    /// The list as it is drawn: each file, and under it its problems.
    pub fn rows(&self) -> Vec<ProblemRow> {
        let mut rows = Vec::new();
        for (path, items) in &self.files {
            rows.push(ProblemRow::File { path: path.clone(), count: items.len() });
            rows.extend(items.iter().map(|item| ProblemRow::Problem {
                path: path.clone(),
                line: item.start_line.saturating_add(1),
                message: item.message.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("(no message)").to_string(),
                severity: item.severity,
            }));
        }
        rows
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.files.values().flatten().filter(|item| item.severity == severity).count()
    }

    /// The counts in words: "2 errors, 1 warning". Lesser remarks are counted only when there
    /// is nothing worse. None when there is no problem at all.
    pub fn summary(&self) -> Option<String> {
        let say = |count: usize, what: &str| (count > 0).then(|| format!("{count} {what}{}", if count == 1 { "" } else { "s" }));
        let bad: Vec<String> = [say(self.count(Severity::Error), "error"), say(self.count(Severity::Warning), "warning")].into_iter().flatten().collect();
        if bad.is_empty() { say(self.count(Severity::Info) + self.count(Severity::Hint), "remark") } else { Some(bad.join(", ")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(line: usize, severity: Severity, message: &str) -> Diagnostic {
        Diagnostic { start_line: line, start_utf16: 0, end_line: line, end_utf16: 1, message: message.into(), severity }
    }

    #[test]
    fn problems_stand_under_their_file_with_errors_before_warnings() {
        let mut problems = Problems::default();
        problems.report("/p/b.py".into(), vec![item(4, Severity::Error, "late")]);
        problems.report("/p/a.py".into(), vec![item(0, Severity::Warning, "w"), item(9, Severity::Error, "e2"), item(2, Severity::Error, "e1\nand more about it"), item(0, Severity::Hint, "h")]);
        let seen: Vec<String> = problems
            .rows()
            .iter()
            .map(|row| match row {
                ProblemRow::File { path, count } => format!("{} {count}", path.display()),
                ProblemRow::Problem { line, message, .. } => format!("{line}: {message}"),
            })
            .collect();
        assert_eq!(seen, ["/p/a.py 4", "3: e1", "10: e2", "1: w", "1: h", "/p/b.py 1", "5: late"]);
    }

    #[test]
    fn a_new_report_takes_the_place_of_the_one_before() {
        let mut problems = Problems::default();
        problems.report("/a".into(), vec![item(0, Severity::Error, "x"), item(1, Severity::Error, "y")]);
        problems.report("/a".into(), vec![item(1, Severity::Error, "y")]);
        assert_eq!(problems.count(Severity::Error), 1);
        problems.report("/a".into(), Vec::new());
        assert_eq!((problems.rows(), problems.summary()), (Vec::new(), None));
    }

    #[test]
    fn the_counts_are_said_in_words() {
        let mut problems = Problems::default();
        problems.report("/a".into(), vec![item(0, Severity::Hint, "h")]);
        assert_eq!(problems.summary().as_deref(), Some("1 remark"));
        problems.report("/b".into(), vec![item(0, Severity::Warning, "w")]);
        assert_eq!(problems.summary().as_deref(), Some("1 warning"));
        problems.report("/c".into(), vec![item(0, Severity::Error, "e"), item(1, Severity::Error, "e")]);
        assert_eq!(problems.summary().as_deref(), Some("2 errors, 1 warning"));
    }

    #[test]
    fn the_problems_of_a_server_that_is_gone_can_be_forgotten() {
        let mut problems = Problems::default();
        problems.report("/a.py".into(), vec![item(0, Severity::Error, "e")]);
        problems.report("/a.ts".into(), vec![item(0, Severity::Error, "e")]);
        problems.retain(|path| path.extension().is_some_and(|end| end == "ts"));
        assert_eq!(problems.rows().len(), 2);
    }

    #[test]
    fn a_message_that_says_nothing_still_gets_a_row() {
        let mut problems = Problems::default();
        problems.report("/a".into(), vec![item(0, Severity::Error, ""), item(1, Severity::Error, "\n  second line")]);
        let messages: Vec<String> = problems.rows().into_iter().filter_map(|row| if let ProblemRow::Problem { message, .. } = row { Some(message) } else { None }).collect();
        assert_eq!(messages, ["(no message)", "second line"]);
    }
}
