//! The 8 tools that Claude sees (after the tool merge).

use chapter_view::mcp::call;
use chapter_view::store::Store;
use serde_json::{Value, json};

fn run(store: &Store, name: &str, args: Value) -> Value {
    let r = call(store, name, &args).unwrap_or_else(|e| panic!("{name} {args} failed: {e}"));
    serde_json::to_value(&r).unwrap()
}
fn text(v: &Value) -> String {
    v["content"][0]["text"].as_str().unwrap_or_default().to_string()
}
fn err(store: &Store, name: &str, args: Value) -> String {
    match call(store, name, &args) {
        Ok(r) => panic!("{name} should fail, got {}", serde_json::to_string(&r).unwrap()),
        Err(e) => e.to_string(),
    }
}

#[test]
fn open_picks_the_screen() {
    let s = Store::memory();
    let view = |args: Value| run(&s, "open", args)["structuredContent"].clone();
    // No plans: the (empty) plan list, also when a plan tab is asked for.
    assert_eq!(view(json!({}))["view"], "plans");
    assert_eq!(view(json!({ "view": "chapters" }))["view"], "plans");

    // One plan: open it straight away, on its first tab.
    run(&s, "save_plan", json!({ "title": "SQL", "kind": "study", "chapters": [{ "title": "Basics", "sections": ["select"] }, { "title": "Joins" }] }));
    let v = view(json!({}));
    assert_eq!((v["view"].as_str(), v["plan"]["key"].as_str(), v["tab"].as_str()), (Some("plan"), Some("SQL"), Some("chapters")));
    let v = view(json!({ "plan": "SQL", "chapter": 2 }));
    assert_eq!(v["focusChapterId"], v["chapters"][1]["id"], "chapter as a number works");
    assert_eq!(view(json!({ "view": "chapters" }))["plan"]["key"], "SQL", "no plan named, only one plan");
    assert_eq!(view(json!({ "plan": "SQL", "view": "original" }))["tab"], "original");
    assert_eq!(view(json!({ "plan": "SQL", "view": "apps" }))["tab"], "apps");
    assert_eq!(view(json!({ "plan": "SQL", "view": "time" }))["tab"], "time");
    let r = run(&s, "open", json!({ "plan": "SQL", "view": "board" }));
    assert_eq!(r["structuredContent"]["tab"], "chapters", "study plans have no board");
    assert!(text(&r).starts_with("SQL is a study plan."), "{}", text(&r));

    // Two plans and none named: the plan list. A project plan opens on its board.
    run(&s, "save_plan", json!({ "title": "Web", "kind": "project", "key": "WEB", "chapters": [{ "title": "Design" }] }));
    assert_eq!(view(json!({}))["view"], "plans");
    assert_eq!(view(json!({ "view": "board" }))["view"], "plans");
    assert!(text(&run(&s, "open", json!({}))).contains("SQL \"SQL\" (study)"));
    assert_eq!(view(json!({ "plan": "WEB" }))["tab"], "board");
    assert_eq!(view(json!({ "plan": "WEB", "view": "chapters" }))["tab"], "milestones", "project plans call chapters milestones");
    assert_eq!(view(json!({ "plan": "WEB" }))["plans"].as_array().unwrap().len(), 2, "plans for the plan menu");

    // Micro apps outside a plan, and one micro app.
    assert_eq!(view(json!({ "view": "apps" }))["view"], "library");
    assert!(err(&s, "open", json!({ "view": "app" })).contains("Give app"));
    assert!(err(&s, "open", json!({ "view": "nope" })).contains("Use plans, chapters"));
    assert!(err(&s, "ui_view", json!({ "view": "plan", "plan": "SQL", "tab": "nope" })).contains("Unknown tab"));
}

#[test]
fn save_plan_creates_and_changes() {
    let s = Store::memory();
    assert!(err(&s, "save_plan", json!({ "source": "# Rust\n## Basics", "createTickets": "sections" })).contains("Study plans have no board"));
    let r = run(&s, "save_plan", json!({ "source": "# Rust\n## Basics\n- a\n- b\n## Traits\n- c", "kind": "project", "createTickets": "sections" }));
    assert_eq!(r["structuredContent"]["plan"]["key"], "RUST");
    assert!(text(&r).contains("3 tickets"));
    let r = run(&s, "save_plan", json!({ "plan": "RUST", "title": "Rust 2026", "chapters": [{ "title": "Async" }], "reorder": [3, 1] }));
    assert!(text(&r).contains("Updated plan RUST \"Rust 2026\". Chapters: 3."), "{}", text(&r));
    let ch: Vec<String> = r["structuredContent"]["chapters"].as_array().unwrap().iter().map(|c| c["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(ch, ["Async", "Basics", "Traits"], "added chapter, then reordered by number");
    assert!(err(&s, "save_plan", json!({ "plan": "RUST", "source": "## x" })).contains("only be given when you create"));
}

#[test]
fn update_progress_and_tickets() {
    let s = Store::memory();
    run(
        &s,
        "save_plan",
        json!({ "title": "Web", "kind": "project", "key": "WEB", "chapters": [{ "title": "Design", "sections": ["Wireframes", "Colors"] }, { "title": "Build" }], "createTickets": "sections" }),
    );
    // Chapter as a number, sections as numbers, and time in one call.
    let r = run(&s, "update_progress", json!({ "plan": "WEB", "chapter": 1, "completeSections": [1], "minutes": 30, "timeNote": "sketches" }));
    let t = text(&r);
    assert!(t.contains("completed \"Wireframes\"") && t.contains("Logged 30 min on WEB › Design"), "{t}");
    let board = run(&s, "open", json!({ "plan": "WEB", "view": "board" }));
    let status = |key: &str| board["structuredContent"]["tickets"].as_array().unwrap().iter().find(|x| x["key"] == key).unwrap()["status"].clone();
    assert_eq!(status("WEB-1"), "done", "section ticked → its ticket is done");
    assert!(err(&s, "update_progress", json!({ "plan": "WEB" })).contains("Nothing to update"));
    assert!(err(&s, "update_progress", json!({ "plan": "WEB", "status": "done" })).contains("Give chapter"));
    assert!(err(&s, "update_progress", json!({ "plan": "WEB", "minutes": 0 })).contains("more than 0"));

    // Create and change tickets in one call.
    let r = run(
        &s,
        "update_tickets",
        json!({
            "plan": "WEB",
            "create": [{ "title": "Pick a host", "chapter": 2, "priority": "high" }],
            "update": [{ "ticket": "WEB-2", "status": "In Progress" }, { "ticket": "WEB-99", "status": "done" }]
        }),
    );
    let t = text(&r);
    assert!(t.contains("WEB-3 [To Do] Pick a host"), "{t}");
    assert!(t.contains("WEB-2 \"Colors\" is in In Progress"), "{t}");
    assert!(t.contains("Not changed: WEB-99"), "a bad item does not stop the others: {t}");
    assert!(err(&s, "update_tickets", json!({})).contains("Give create"));
    assert!(err(&s, "update_tickets", json!({ "create": [{ "title": "x" }] })).contains("Give plan"));
}

#[test]
fn export_find_delete_and_backup() {
    let s = Store::memory();
    run(&s, "save_plan", json!({ "title": "Notes", "key": "NT", "source": "## One\n- a" }));
    run(&s, "save_micro_app", json!({ "title": "Quiz", "content": "<p>quiz source</p>", "plan": "NT", "chapter": 1 }));
    assert!(text(&run(&s, "export", json!({ "plan": "NT", "format": "original" }))).ends_with("## One\n- a"));
    assert!(text(&run(&s, "export", json!({ "app": "Quiz" }))).contains("<p>quiz source</p>"));
    let all = text(&run(&s, "export", json!({})));
    let v: Value = serde_json::from_str(&all).unwrap();
    assert_eq!(v["data"]["plans"][0]["key"], "NT");
    assert!(!all.contains("quiz source"), "backup for the model leaves out app sources");
    let full = text(&run(&s, "export", json!({ "what": "all", "includeAppSource": true })));
    assert!(full.contains("quiz source"));
    let ui = run(&s, "ui_backup", json!({}));
    assert_eq!(ui["structuredContent"]["includesAppSource"], true);

    assert!(text(&run(&s, "find", json!({}))).contains("NT \"Notes\""));
    assert!(text(&run(&s, "find", json!({ "query": "quiz" }))).contains("[micro_app] Quiz"));
    assert!(text(&run(&s, "delete", json!({ "kind": "chapter", "ref": 1, "plan": "NT" }))).contains("Deleted chapter \"One\""));
}
