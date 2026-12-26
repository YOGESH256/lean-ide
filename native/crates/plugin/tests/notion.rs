//! The Notion kit's plugin, run for real against a small server on this machine that answers
//! in the form Notion documents. Nothing here reaches the internet, and the token is made up.
//! The plugin is a Python program. Where there is no `python3`, these tests say so and pass.

mod common;
#[path = "notion/talk.rs"]
mod talk;

use common::{has, status};
use serde_json::json;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use talk::*;

#[test]
fn ids_addresses_and_properties_are_read_as_notion_writes_them() {
    if !has("python3") {
        return;
    }
    // The parts that need no editor have tests of their own, in Python.
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/notion/notion_test.py");
    let output = Command::new("python3").arg(&tests).output().unwrap();
    assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
}

#[test]
fn the_tasks_are_shown_and_the_filter_narrows_them() {
    if !has("python3") {
        return;
    }
    let server = notion(|_| yes(three_tasks()));
    let mut talk = Talk::start("list", &server.address);
    let lines = talk.until_shown("3 tasks");
    assert_eq!(lines, ["[Look again]", "3 tasks in Our tasks", "A tick changes “Done” in Notion.", "[ ]", "Buy milk", "In progress  ·  2026-12-30", "[x]", "Call Ravi", "Finished", "[ ]", "Milk the cow"]);

    // Every request says which version of the API it speaks and carries the token.
    let asked = server.asked();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|asked| asked.head.contains("notion-version: 2026-12-01\n") && asked.head.contains(&format!("authorization: Bearer {TOKEN}\n"))));
    // The rows are asked for with the properties by name: without that, only titles come back.
    assert_eq!((asked[2].method.as_str(), asked[2].path.as_str()), ("POST", format!("/v1/data_sources/{SOURCE}/query?filter_properties=Name&filter_properties=Done&filter_properties=Stage%20%26%20more&filter_properties=Due").as_str()));
    assert_eq!(asked[2].body, json!({ "page_size": 100, "result_type": "page" }));

    talk.filter("MILK");
    let lines = talk.until_shown("2 of them");
    assert!(lines.contains(&"Buy milk".into()) && lines.contains(&"Milk the cow".into()) && !lines.contains(&"Call Ravi".into()), "{lines:?}");
    talk.filter("");
    talk.until_shown("Call Ravi");
    // Filtering is done here; Notion was not asked again.
    assert_eq!(server.asked().len(), 3);
    assert_eq!(status(&talk.finish()), "3 tasks");
}

#[test]
fn a_tick_is_shown_only_after_notion_has_said_yes() {
    if !has("python3") {
        return;
    }
    let server = notion(|asked| match asked.method.as_str() {
        "PATCH" => Reply { after: Duration::from_millis(300), ..yes(page(1, "Buy milk", true, Some("In progress"), Some("2026-12-30"))) },
        _ => yes(three_tasks()),
    });
    let mut talk = Talk::start("tick", &server.address);
    talk.until_shown("Buy milk");
    talk.tick(1, true);
    // While Notion thinks, the box is as it was.
    let lines = talk.until_shown("Saving…");
    assert_eq!(&lines[3..6], ["[ ]", "Buy milk", "In progress  ·  2026-12-30  ·  Saving…"]);
    let lines = talk.until("the answer", |lines| !lines.iter().any(|line| line.contains("Saving")));
    assert_eq!(&lines[3..6], ["[x]", "Buy milk", "In progress  ·  2026-12-30"]);
    let change = server.asked().pop().unwrap();
    assert_eq!((change.method.as_str(), change.path), ("PATCH", format!("/v1/pages/{}", page_id(1))));
    assert_eq!(change.body, json!({ "properties": { "Done": { "checkbox": true } } }));
    talk.finish();
}

#[test]
fn a_tick_notion_refuses_goes_back_and_is_said() {
    if !has("python3") {
        return;
    }
    let server = notion(|asked| match asked.method.as_str() {
        // Page 1 may not be changed. For page 2 Notion fails, and may have saved it or not.
        "PATCH" if asked.path.ends_with(&page_id(1)) => no(403, "restricted_resource", "Insufficient permissions."),
        "PATCH" => no(503, "service_unavailable", "Try later."),
        _ => yes(three_tasks()),
    });
    let mut talk = Talk::start("refused", &server.address);
    talk.until_shown("Buy milk");
    talk.tick(1, true);
    let lines = talk.until_shown("was not changed");
    assert!(lines.contains(&"“Buy milk” was not changed. The connection is not allowed to do this (403). On its Configuration tab in Notion, let it read content and update content.".into()), "{lines:?}");
    assert_eq!(lines.iter().filter(|line| *line == "[ ]").count(), 2);
    talk.tick(2, false);
    let lines = talk.until_shown("may not have been changed");
    assert_eq!(lines.iter().filter(|line| *line == "[x]").count(), 1);
    talk.finish();
}

#[test]
fn a_tick_saved_while_the_list_is_read_anew_is_not_lost() {
    if !has("python3") {
        return;
    }
    let looks = AtomicUsize::new(0);
    let server = notion(move |asked| match asked.method.as_str() {
        "PATCH" => yes(json!({ "object": "page", "id": page_id(1) })),
        // The second look is slow, and brings the list as it was before the tick.
        _ if looks.fetch_add(1, Ordering::SeqCst) == 1 => Reply { after: Duration::from_millis(1500), ..yes(three_tasks()) },
        _ => yes(three_tasks()),
    });
    let mut talk = Talk::start("race", &server.address);
    talk.until_shown("Buy milk");
    talk.click("look");
    talk.until_shown("Looking…");
    talk.tick(1, true);
    talk.until("the tick", |lines| lines.iter().filter(|line| *line == "[x]").count() == 2);
    let lines = talk.until("the end of the look", |lines| !lines.contains(&"Looking…".into()));
    assert_eq!(lines.iter().filter(|line| *line == "[x]").count(), 2, "{lines:?}");
    talk.finish();
}

#[test]
fn a_missing_token_and_a_missing_database_say_where_to_put_them() {
    if !has("python3") {
        return;
    }
    let server = notion(|_| yes(three_tasks()));
    let mut talk = Talk::start_with("setup", &server.address, &[], &[]);
    let lines = talk.until_shown("The token is missing");
    let data = talk.data();
    assert!(lines.iter().any(|line| line.contains("New connection")));
    assert!(lines.iter().any(|line| line.contains(&format!("the first line of the file {}", data.join("token").display()))), "{lines:?}");
    assert!(lines.iter().any(|line| line.starts_with("The database is missing")) && lines.iter().any(|line| line.contains("Add connection")));
    assert!(lines.iter().any(|line| line.contains(&data.join("config.json").display().to_string())));

    // With the token there, only the database is still asked for.
    std::fs::write(data.join("token"), format!("{TOKEN}\n")).unwrap();
    talk.click("look");
    let lines = talk.until_shown("The database is missing");
    assert!(!lines.iter().any(|line| line.contains("The token is missing")));
    assert!(server.asked().is_empty(), "Notion was asked before everything was there");

    // With both, the list comes without a restart. The link is taken as it was pasted.
    std::fs::write(data.join("config.json"), format!(r#"{{ "database": "https://www.notion.so/team/Our-tasks-{DATABASE}?v=ffffffffffffffffffffffffffffffff" }}"#)).unwrap();
    talk.click("look");
    talk.until_shown("3 tasks in Our tasks");
    let said = talk.finish();
    // Nothing in the setup is a line to type in: a secret could be pasted there.
    for message in &said {
        if let plugin::FromPlugin::Show { shapes, .. } = message {
            let typed = format!("{shapes:?}").matches("Input {").count();
            assert!(typed == 0 || (typed == 1 && format!("{shapes:?}").contains("Only titles with…")));
        }
    }
}

#[test]
fn something_that_is_no_token_is_not_repeated() {
    if !has("python3") {
        return;
    }
    let mut talk = Talk::start_with("odd", "http://127.0.0.1:9", &[("NOTION_DATABASE", DATABASE)], &[("token", "half a-secret\n")]);
    let lines = talk.until_shown("does not look like a token");
    assert!(!lines.iter().any(|line| line.contains("a-secret")), "{lines:?}");
    talk.finish();
}

#[test]
fn a_token_notion_does_not_accept_is_said_plainly_and_never_shown() {
    if !has("python3") {
        return;
    }
    // Two servers that repeat the token in their answer, as no server should.
    let server = StandIn::start(|_| no(401, "unauthorized", &format!("API token {TOKEN} is invalid.")));
    let mut talk = Talk::start("401", &server.address);
    let lines = talk.until_shown("(401)");
    assert!(lines.contains(&"Notion does not accept the token (401). It may be mistyped, expired or replaced by a newer one. It was read from NOTION_TOKEN.".into()), "{lines:?}");
    talk.finish();

    let server = StandIn::start(|_| no(400, "validation_error", &format!("{TOKEN} is wrong")));
    let mut talk = Talk::start("400", &server.address);
    talk.until_shown("Notion refused (400). It says: \"(token) is wrong\"");
    talk.finish();
}

#[test]
fn too_many_requests_and_a_database_that_is_not_shared_are_said() {
    if !has("python3") {
        return;
    }
    let asked_before = AtomicUsize::new(0);
    let server = StandIn::start(move |_| match asked_before.fetch_add(1, Ordering::SeqCst) {
        0 => Reply { head: "Retry-After: 12\r\n".into(), ..no(429, "rate_limited", "Slow down.") },
        _ => no(404, "object_not_found", "Could not find database."),
    });
    let mut talk = Talk::start("429", &server.address);
    talk.until_shown("Notion asks to wait (429). Try again in 12 seconds.");
    talk.click("look");
    talk.until_shown("not shared with your connection (404)");
    talk.finish();
}

#[test]
fn a_long_list_is_read_answer_by_answer_up_to_five_hundred() {
    if !has("python3") {
        return;
    }
    // Seven hundred tasks, a hundred to an answer. The cursor is the number to go on from.
    let server = notion(|asked| {
        let from: usize = asked.body["start_cursor"].as_str().map_or(0, |cursor| cursor.parse().unwrap());
        let next = (from + 100).to_string();
        yes(list((from..from + 100).map(|n| page(n, &format!("Task {n}"), false, None, None)).collect(), (from + 100 < 700).then_some(next.as_str())))
    });
    let mut talk = Talk::start("paging", &server.address);
    let lines = talk.until_shown("tasks in");
    assert!(lines.contains(&"The first 500 tasks in Our tasks; there are more in Notion".into()), "{:?}", &lines[..4]);
    assert!(lines.contains(&"Task 0".into()) && lines.contains(&"Task 499".into()) && !lines.contains(&"Task 500".into()));
    let cursors: Vec<_> = server.asked().iter().skip(2).map(|asked| asked.body["start_cursor"].as_str().map(String::from)).collect();
    assert_eq!(cursors, [None, Some("100".into()), Some("200".into()), Some("300".into()), Some("400".into())]);
    talk.finish();
}

#[test]
fn a_slow_notion_does_not_freeze_the_block_and_a_late_answer_is_dropped() {
    if !has("python3") {
        return;
    }
    let looks = AtomicUsize::new(0);
    let server = notion(move |_| match looks.fetch_add(1, Ordering::SeqCst) {
        // The first look is answered late, and with another list.
        0 => Reply { after: Duration::from_secs(3), ..yes(list(vec![page(9, "From the old look", false, None, None)], None)) },
        _ => yes(three_tasks()),
    });
    let began = Instant::now();
    let mut talk = Talk::start("slow", &server.address);
    talk.until_shown("Looking…");
    // The rows are being waited for now; only then is the second look a second look.
    while server.asked().len() < 3 {
        assert!(began.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    let waiting = Instant::now();
    talk.filter("milk");
    talk.until_shown("Looking…");
    talk.filter("");
    talk.click("look");
    talk.until_shown("3 tasks");
    assert!(waiting.elapsed() < Duration::from_secs(3), "the block waited for the slow answer");
    // The late answer arrives now, and changes nothing.
    std::thread::sleep(Duration::from_secs(3).saturating_sub(waiting.elapsed()) + Duration::from_millis(500));
    talk.filter("");
    talk.until_shown("Buy milk");
    let said = talk.finish();
    assert!(!format!("{said:?}").contains("From the old look"));
}

#[test]
fn a_click_on_a_title_opens_the_page_in_the_browser_and_nothing_else() {
    if !has("python3") {
        return;
    }
    let server = notion(|_| {
        let mut strange = page(2, "Not Notion", false, None, None);
        strange["url"] = json!("https://notion.so.example.com/x");
        let mut today = page(1, "Buy milk", false, None, None);
        today["url"] = json!(format!("https://app.notion.com/p/Buy-milk-{}", page_id(1).replace('-', "")));
        yes(list(vec![today, strange], None))
    });
    let mut talk = Talk::start("open", &server.address);
    talk.until_shown("Buy milk");
    talk.click(&format!("open-{}", page_id(2)));
    talk.until_shown("not one of Notion's, so it was not opened");
    talk.click(&format!("open-{}", page_id(1)));
    // One word, the address; and the browser is not handed the token.
    assert_eq!(opened(&talk), format!("1 https://www.notion.so/{} no token", page_id(1).replace('-', "")));
    talk.finish();
}

#[test]
fn a_database_without_a_checkbox_shows_titles_only() {
    if !has("python3") {
        return;
    }
    let server = StandIn::start(|asked| match asked.path.as_str() {
        path if path.starts_with("/v1/databases/") => yes(database()),
        path if path.contains("/query") => yes(list(vec![json!({ "object": "page", "id": page_id(1), "url": null, "properties": { "Name": { "type": "title", "title": [{ "plain_text": "Only a title" }] } } })], None)),
        _ => yes(json!({ "object": "data_source", "id": SOURCE, "properties": { "Name": { "type": "title" } } })),
    });
    let mut talk = Talk::start("plain", &server.address);
    assert_eq!(talk.until_shown("1 task"), ["[Look again]", "1 task in Our tasks", "Only a title"]);
    talk.finish();
}
