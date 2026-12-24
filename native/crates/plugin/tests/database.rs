//! The database explorer's plugin, run for real against SQLite databases it makes itself.
//! The plugin is a Python program. Where there is no `python3`, these tests say so and pass.

mod common;

use common::{Session, folder, has, opened, shown, status};
use plugin::{Id, ToPlugin};
use std::path::PathBuf;

fn plugin_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kits/database/plugins/db")
}

fn click_row(session: &mut Session, row: usize) {
    session.tell(&ToPlugin::Click { id: Id::text("rows"), row: Some(row), at: None, inputs: vec![] });
}

#[test]
fn a_database_is_made_filled_looked_at_and_asked() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("db", "whole"), folder("db", "whole-data"));
    let mut session = Session::start(&plugin_folder(), &project, &data);

    // An empty folder: the explorer offers to make a database, and waits to be told.
    session.until_shown("tables", "No database in this folder yet.");
    session.until_shown("result", "There is no database here yet.");
    session.click("make");
    session.until_shown("tables", "data.sqlite");
    assert!(project.join("data.sqlite").is_file());

    // A query is a .sql file. Saving it in the editor makes it the one Run runs.
    let setup = project.join("setup.sql");
    std::fs::write(&setup, "-- make the tables\nCREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, note TEXT);\nINSERT INTO users (name, note)\n  VALUES ('Ravi', 'first; with a semicolon'), ('Meera', NULL);\nCREATE VIEW names AS SELECT name FROM users;\n\nSELECT id, name, note FROM users ORDER BY id;\n").unwrap();
    session.save(&setup);
    session.until_shown("result", "setup.sql  on  data.sqlite");
    assert_eq!(shown(&session.said, "result"), ["[Run]", "setup.sql  on  data.sqlite", "Not run yet. Save the file, then press Run."]);

    session.click("run");
    session.until_shown("result", "4 statements");
    let result = shown(&session.said, "result");
    assert_eq!(&result[..3], ["[Run]", "setup.sql  on  data.sqlite", "setup.sql on data.sqlite"]);
    assert!(result[3].starts_with("2 rows  ·  2 rows changed  ·  4 statements  ·  "), "{}", result[3]);
    assert_eq!(&result[4..], ["id | name | note", "1 | Ravi | first; with a semicolon", "2 | Meera | NULL"]);
    // The run made a table and a view: the list has them, and the status bar counts them.
    assert_eq!(&shown(&session.said, "tables")[..6], ["[New]", "data.sqlite", "names  (view)", "users", "Queries", "setup.sql"]);
    session.until("the count of tables in the status bar", |said| status(said) == "2 tables");

    // A click on a table shows its rows, and its columns under its name.
    session.click("t-0-1");
    session.until_shown("result", "users in data.sqlite");
    session.until_shown("tables", "        id   integer   key");
    let result = shown(&session.said, "result");
    assert!(result[3].starts_with("2 rows  ·  "), "{}", result[3]);
    assert_eq!(&result[4..], ["id | name | note", "1 | Ravi | first; with a semicolon", "2 | Meera | NULL"]);
    assert_eq!(&shown(&session.said, "tables")[3..7], ["users", "        id   integer   key", "        name   text", "        note   text"]);

    // A click on a row shows that row field by field.
    click_row(&mut session, 0);
    session.until_shown("result", "Row 1");
    assert_eq!(&shown(&session.said, "result")[3..], ["[Back to the rows]", "Row 1", "id", "1", "name", "Ravi", "note", "first; with a semicolon"]);
    session.click("back");
    session.until_shown("result", "2 | Meera | NULL");

    // A new query starts from the table that is being looked at, and is opened in the editor.
    session.tell(&ToPlugin::Input { id: Id::text("new"), text: "All users".into() });
    session.until("the new query to be opened", |said| opened(said).len() == 1);
    let said = session.finish();
    let made = project.join("All-users.sql");
    assert_eq!(opened(&said), [(made.to_string_lossy().into_owned(), Some(2))]);
    assert_eq!(std::fs::read_to_string(&made).unwrap(), "-- All users\nSELECT * FROM \"users\" LIMIT 100;\n");
    assert_eq!(shown(&said, "result")[1], "All-users.sql  on  data.sqlite");
}

#[test]
fn a_mistake_names_its_line_and_says_how_far_the_run_got() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("db", "mistake"), folder("db", "mistake-data"));
    // One database in the folder: there is no doubt which one is meant.
    std::fs::write(project.join("shop.db"), "").unwrap();
    let bad = project.join("bad.sql");
    std::fs::write(&bad, "CREATE TABLE a (x);\nINSERT INTO a VALUES (1);\n\nSELECT * FROM nowhere;\nINSERT INTO a VALUES (2);\n").unwrap();
    let mut session = Session::start(&plugin_folder(), &project, &data);
    session.save(&bad);
    session.until_shown("result", "bad.sql  on  shop.db");
    session.click("run");
    session.until_shown("result", "Line 4");
    assert_eq!(shown(&session.said, "result")[3], "Line 4: No such table: nowhere 2 statements before it were done.");

    // What ran before the mistake counts; what stands after it was not run.
    let count = project.join("count.sql");
    std::fs::write(&count, "SELECT count(*) AS rows, max(x) AS largest FROM a\n").unwrap();
    session.save(&count);
    session.click("run");
    session.until_shown("result", "rows | largest");
    assert_eq!(&shown(&session.said, "result")[4..], ["rows | largest", "1 | 1"]);

    // An empty file is said plainly. Two statements on one line are two statements, and a
    // semicolon inside a text or a note ends nothing.
    std::fs::write(&count, "-- nothing yet\n\n").unwrap();
    session.click("run");
    session.until_shown("result", "There is no statement in this file yet.");
    std::fs::write(&count, "SELECT 1 AS one; SELECT 'a; b' AS two; -- the end; really\n").unwrap();
    session.click("run");
    session.until_shown("result", "2 statements");
    assert_eq!(&shown(&session.said, "result")[4..], ["two", "a; b"]);
    session.finish();
}

#[test]
fn with_two_databases_none_is_picked_unasked() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("db", "two"), folder("db", "two-data"));
    for name in ["a.sqlite", "b.sqlite"] {
        std::fs::write(project.join(name), "").unwrap();
    }
    // A file that only has a database's name is not listed as one.
    std::fs::write(project.join("notes.db"), "these are my notes, not a database").unwrap();
    let query = project.join("make.sql");
    std::fs::write(&query, "CREATE TABLE made (x);\n").unwrap();

    let mut session = Session::start(&plugin_folder(), &project, &data);
    session.save(&query);
    session.until_shown("tables", "make.sql");
    // Run changes what is in a database: which one is never a guess.
    session.until_shown("result", "Pick a database on the left: a click on its name.");
    assert_eq!(shown(&session.said, "result").len(), 1);
    assert_eq!(&shown(&session.said, "tables")[1..7], ["a.sqlite", "    No tables yet.", "b.sqlite", "    No tables yet.", "Queries", "make.sql"]);
    session.click("run");
    session.click("db-1");
    session.until_shown("result", "make.sql  on  b.sqlite");
    session.click("run");
    session.until_shown("tables", "made");
    let said = session.finish();
    // The table was made in the database that was picked, and only there.
    assert_eq!(&shown(&said, "tables")[1..5], ["a.sqlite", "    No tables yet.", "b.sqlite", "made"]);
    assert_eq!(std::fs::metadata(project.join("a.sqlite")).unwrap().len(), 0);
}

#[test]
fn a_wide_or_long_result_is_shown_in_part_and_says_so() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("db", "big"), folder("db", "big-data"));
    std::fs::write(project.join("big.sqlite"), "").unwrap();
    let fill = project.join("fill.sql");
    // A thousand rows, each with a long text with a face in it where the text is cut.
    std::fs::write(&fill, "CREATE TABLE big (n INTEGER, t TEXT);\nWITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 1000)\n  INSERT INTO big SELECT n, printf('%.*c', 198, '文') || '😀' || printf('%.*c', 500, 'x') FROM c;\nSELECT * FROM big ORDER BY n;\n").unwrap();
    let mut session = Session::start(&plugin_folder(), &project, &data);
    session.save(&fill);
    session.click("run");
    session.until_shown("result", "there are more");
    let result = shown(&session.said, "result");
    assert!(result[3].starts_with("The first 200 rows; there are more  ·  1,000 rows changed  ·  3 statements  ·  "), "{}", result[3]);
    assert_eq!(result.len(), 4 + 1 + 200);
    assert!(result[5].starts_with("1 | 文文文") && result[5].ends_with("…") && result[5].chars().count() == 4 + 200, "{}", result[5]);

    // A click on a row shows the whole value.
    click_row(&mut session, 2);
    session.until_shown("result", "Row 3");
    let said = session.finish();
    let whole = shown(&said, "result").last().unwrap().clone();
    assert_eq!(whole.chars().count(), 198 + 1 + 500);
    assert!(whole.contains("文😀x"));
}

#[test]
fn stop_ends_the_whole_file_and_a_file_too_large_is_not_run_in_part() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("db", "stop"), folder("db", "stop-data"));
    std::fs::write(project.join("big.sqlite"), "").unwrap();
    // A hundred thousand short statements. Each is over long before it could be interrupted:
    // Stop has to end the file between two of them.
    let many = project.join("many.sql");
    let mut text = String::from("CREATE TABLE t (n INTEGER);\n");
    for n in 0..100_000 {
        text.push_str(&format!("INSERT INTO t VALUES ({n});\n"));
    }
    std::fs::write(&many, &text).unwrap();
    let mut session = Session::start(&plugin_folder(), &project, &data);
    session.save(&many);
    session.until_shown("result", "many.sql  on  big.sqlite");
    session.click("run");
    session.until_shown("result", "The database is working");
    // A moment, so that Stop comes while statements are being done and not before the first.
    std::thread::sleep(std::time::Duration::from_millis(250));
    session.click("run");
    session.until_shown("result", "Stopped.");
    let stopped = shown(&session.said, "result").into_iter().find(|line| line.starts_with("Stopped.")).unwrap();
    // It says how far it got, and it got nowhere near the end.
    let done: usize = stopped.trim_start_matches("Stopped. ").split(' ').next().unwrap().replace(',', "").parse().unwrap_or_else(|_| panic!("{stopped}"));
    assert!(stopped.ends_with("before that were done.") && done > 0 && done < 100_000, "{stopped}");
    // What ran before Stop counts, and nothing after it ran: one row for each statement done
    // but the first, which made the table.
    let count = project.join("count.sql");
    std::fs::write(&count, "SELECT count(*) AS rows FROM t;\n").unwrap();
    session.save(&count);
    session.click("run");
    session.until_shown("result", "rows");
    assert_eq!(shown(&session.said, "result").last().unwrap(), &format!("{}", done - 1));

    // A file of more than 5 MB is not begun: its first part would be done and the rest left out.
    let huge = project.join("huge.sql");
    std::fs::write(&huge, format!("DROP TABLE t;\n{}", "-- padding\n".repeat(500_000))).unwrap();
    session.save(&huge);
    session.click("run");
    session.until_shown("result", "This file is larger than 5 MB, which is more than is run from here. Nothing was done.");
    std::fs::write(&count, "SELECT count(*) AS still_there FROM t;\n").unwrap();
    session.click("q-0");
    session.click("run");
    session.until_shown("result", "still_there");
    session.finish();
}

#[test]
fn one_statement_over_very_many_lines_runs_at_once() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("db", "long"), folder("db", "long-data"));
    std::fs::write(project.join("big.sqlite"), "").unwrap();
    // Fifty thousand rows in one statement, a row a line, the semicolon at the very end; and
    // semicolons inside the text, which end nothing.
    let seed = project.join("seed.sql");
    let rows: Vec<String> = (0..50_000).map(|n| format!("  ({n}, 'row {n}; with a semicolon')")).collect();
    std::fs::write(&seed, format!("CREATE TABLE t (n INTEGER, note TEXT); -- made first\nINSERT INTO t VALUES\n{};\nSELECT count(*) AS rows, max(note) AS last FROM t;\n", rows.join(",\n"))).unwrap();
    let mut session = Session::start(&plugin_folder(), &project, &data);
    session.save(&seed);
    session.until_shown("result", "seed.sql  on  big.sqlite");
    let began = std::time::Instant::now();
    session.click("run");
    session.until_shown("result", "rows | last");
    // Read once per line it would take minutes; it takes a moment.
    assert!(began.elapsed() < std::time::Duration::from_secs(15), "took {:?}", began.elapsed());
    let result = shown(&session.said, "result");
    assert!(result[3].starts_with("1 row  ·  50,000 rows changed  ·  3 statements  ·  "), "{}", result[3]);
    assert_eq!(result.last().unwrap(), "50000 | row 9; with a semicolon");
    session.finish();
}
