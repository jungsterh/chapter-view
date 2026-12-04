//! End-to-end flows through the tool layer (no transport).

use chapter_view::mcp::call;
use chapter_view::store::Store;
use serde_json::{Value, json};

const PLAN_MD: &str = "# Learn Rust\nA six-week plan.\n\n## Basics\nOwnership and borrowing. See [the book](https://doc.rust-lang.org/book/).\n- [ ] Install toolchain\n- [ ] Variables and types\n- [ ] Ownership\n\n## Traits\n- Generics\n- Trait objects\n\n## Async\n- Futures\n- Tokio\n";

fn run(store: &Store, name: &str, args: Value) -> Value {
    let r = call(store, name, &args).unwrap_or_else(|e| panic!("{name} failed: {e}"));
    let v = serde_json::to_value(&r).unwrap();
    assert_ne!(v["isError"], json!(true), "{name} returned an error: {v}");
    v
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
fn project_plan_flow() {
    let store = Store::memory();

    // Create from markdown, one ticket per section.
    let r = run(&store, "create_plan", json!({ "source": PLAN_MD, "kind": "project", "createTickets": "sections", "tags": ["rust"] }));
    let sc = &r["structuredContent"];
    assert_eq!(sc["view"], "plan");
    assert_eq!(sc["tab"], "board", "a project plan opens on its board");
    assert_eq!(sc["plan"]["key"], "LR");
    assert_eq!(sc["plan"]["title"], "Learn Rust");
    assert_eq!(sc["plan"]["description"], "A six-week plan.");
    assert_eq!(sc["chapters"].as_array().unwrap().len(), 3);
    assert_eq!(sc["chapters"][0]["resources"][0]["url"], "https://doc.rust-lang.org/book/");
    assert!(text(&r).contains("7 tickets (LR-1…LR-7)"), "{}", text(&r));

    // The original text is kept unchanged.
    let orig = run(&store, "export_plan", json!({ "plan": "lr", "format": "original" }));
    assert!(text(&orig).ends_with(PLAN_MD));

    // Ticking a section moves its ticket to Done.
    run(&store, "update_chapter", json!({ "plan": "LR", "chapter": "1", "completeSections": ["1", "variables"] }));
    let board = run(&store, "show_board", json!({ "plan": "LR" }));
    let tickets = board["structuredContent"]["tickets"].as_array().unwrap();
    let status = |key: &str| tickets.iter().find(|t| t["key"] == key).unwrap()["status"].as_str().unwrap().to_string();
    assert_eq!(status("LR-1"), "done");
    assert_eq!(status("LR-2"), "done");
    assert_eq!(status("LR-3"), "backlog");

    // Moving a ticket to Done ticks its section and completes the chapter.
    let r = run(&store, "update_ticket", json!({ "ticket": "lr-3", "status": "finished" }));
    assert!(text(&r).contains("is in Done"));
    let plan = run(&store, "show_plan", json!({ "plan": "Learn Rust", "chapter": "Basics" }));
    let ch = &plan["structuredContent"]["chapters"][0];
    assert_eq!(ch["status"], "done");
    assert_eq!(ch["progress"]["done"], 3);
    assert_eq!(ch["ticketsDone"], 3);
    assert_eq!(plan["structuredContent"]["focusChapterId"], ch["id"]);

    // Moving it back reopens the section.
    run(&store, "update_ticket", json!({ "ticket": "LR-3", "status": "In Progress" }));
    let plan = run(&store, "show_plan", json!({ "plan": "LR" }));
    assert_eq!(plan["structuredContent"]["chapters"][0]["status"], "in_progress");

    // Drag and drop order: put LR-7 at the top of Backlog.
    run(&store, "update_ticket", json!({ "ticket": "LR-7", "position": 0 }));
    let board = run(&store, "show_board", json!({}));
    let todo: Vec<String> = board["structuredContent"]["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["status"] == "backlog")
        .map(|t| t["key"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(todo.first().unwrap(), "LR-7");

    // Time log moves a not-started chapter to in progress.
    run(&store, "log_study_session", json!({ "plan": "LR", "chapter": "3", "minutes": 25 }));
    let dash = run(&store, "open_dashboard", json!({}));
    assert_eq!(dash["structuredContent"]["view"], "plans");
    assert_eq!(dash["structuredContent"]["plans"][0]["minutes"], 25);
    assert_eq!(dash["structuredContent"]["plans"][0]["currentChapter"]["title"], "Basics");

    // Markdown export has progress and the original.
    let md = text(&run(&store, "export_plan", json!({ "plan": "LR" })));
    assert!(md.contains("## 1. Basics") && md.contains("- [x] Install toolchain") && md.contains("## Original plan (markdown"));

    // Search.
    let s = run(&store, "search", json!({ "query": "tokio" }));
    assert!(text(&s).contains("[section] Async › Tokio"));
    assert!(text(&s).contains("[ticket] LR-7 Tokio"));
}

#[test]
fn micro_apps_and_board_config() {
    let store = Store::memory();
    run(
        &store,
        "create_plan",
        json!({ "title": "Website Launch", "kind": "project", "key": "web", "chapters": [
        { "title": "Design", "sections": ["Wireframes", { "title": "Brand", "done": true }] },
        { "title": "Build" }
    ], "createTickets": "chapters" }),
    );

    // Save a micro app (format detected), linked to a chapter.
    let r = run(
        &store,
        "save_micro_app",
        json!({ "title": "Color picker", "content": "<div id=app></div><script>app.textContent='hi'</script>", "plan": "WEB", "chapter": "design", "tags": ["tool"] }),
    );
    let sc = &r["structuredContent"];
    assert_eq!(sc["view"], "app");
    assert_eq!(sc["app"]["format"], "html");
    assert_eq!(sc["app"]["chapterTitle"], "Design");
    // The model-facing result leaves out the source.
    assert_eq!(sc["contentOmitted"], true);
    assert_eq!(sc["version"]["content"], "");
    let id = sc["app"]["id"].as_str().unwrap().to_string();

    // New version; the UI gets the content through ui_view.
    run(&store, "save_micro_app", json!({ "app": "color picker", "content": "<svg viewBox='0 0 1 1'></svg>", "format": "svg", "note": "now svg" }));
    let v = run(&store, "ui_view", json!({ "view": "app", "app": id }));
    assert_eq!(v["structuredContent"]["version"]["version"], 2);
    assert!(v["structuredContent"]["version"]["content"].as_str().unwrap().starts_with("<svg"));
    assert!(v["structuredContent"].get("contentOmitted").is_none());
    let v1 = run(&store, "get_micro_app_source", json!({ "app": id, "version": 1 }));
    assert!(text(&v1).contains("<div id=app>"));

    // Pin from the UI and search the micro apps of all plans.
    run(&store, "ui_update_micro_app", json!({ "app": id, "pinned": true }));
    let lib = run(&store, "show_library", json!({ "format": "svg" }));
    assert_eq!(lib["structuredContent"]["apps"][0]["pinned"], true);
    let lib = run(&store, "show_library", json!({ "tag": "TOOL" }));
    assert_eq!(lib["structuredContent"]["apps"][0]["title"], "Color picker", "legacy tag filter still searches all plans");
    let lib = run(&store, "show_library", json!({ "plan": "WEB", "format": "svg" }));
    assert_eq!(lib["structuredContent"]["apps"].as_array().unwrap().len(), 1);
    let lib = run(&store, "show_library", json!({ "plan": "WEB", "format": "html" }));
    assert!(lib["structuredContent"]["apps"].as_array().unwrap().is_empty(), "plan-scoped library keeps the format filter");
    let lib = run(&store, "show_library", json!({ "plan": "WEB", "tag": "other" }));
    assert!(lib["structuredContent"]["apps"].as_array().unwrap().is_empty());
    let lib = run(&store, "show_library", json!({ "query": "nothing-like-this" }));
    assert!(lib["structuredContent"]["apps"].as_array().unwrap().is_empty());

    // Custom columns keep tickets in matching columns and move the rest.
    let r = run(
        &store,
        "update_plan",
        json!({ "plan": "WEB", "columns": [{ "name": "To Do" }, { "name": "Doing", "wipLimit": 1 }, { "name": "Shipped", "done": true }] }),
    );
    assert!(text(&r).contains("Columns: To Do, Doing, Shipped"), "{}", text(&r));
    let r = run(&store, "update_ticket", json!({ "ticket": "WEB-1", "status": "doing" }));
    assert!(!text(&r).contains("WIP"));
    let r = run(&store, "update_ticket", json!({ "ticket": "WEB-2", "status": "doing" }));
    assert!(text(&r).contains("WIP limit of 1"), "{}", text(&r));

    // Errors are clear and change nothing.
    assert!(err(&store, "update_ticket", json!({ "ticket": "WEB-1", "status": "nowhere" })).contains("Columns: To Do, Doing, Shipped"));
    assert!(err(&store, "save_micro_app", json!({ "content": "x" })).contains("needs a title"));
    assert!(err(&store, "show_plan", json!({ "plan": "zzz" })).contains("No plan matches"));
    assert!(err(&store, "create_plan", json!({ "source": "   " })).contains("Give the plan"));

    // Delete a plan: tickets go, micro apps stay.
    let r = run(&store, "delete_item", json!({ "kind": "plan", "ref": "WEB" }));
    assert!(text(&r).contains("Its micro apps stay"));
    let lib = run(&store, "show_library", json!({}));
    assert_eq!(lib["structuredContent"]["view"], "library", "apps without a plan");
    assert_eq!(lib["structuredContent"]["apps"].as_array().unwrap().len(), 1);
    assert!(lib["structuredContent"]["apps"][0].get("planId").is_none());
}

#[test]
fn file_store_persists_and_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("nested").join("data.json");
    {
        let store = Store::open(&file).unwrap();
        run(&store, "create_plan", json!({ "source": "Week 1\n  setup\nWeek 2\n  build", "format": "outline", "kind": "project" }));
        // A failing call must not save half a change.
        let _ = err(&store, "create_tickets", json!({ "plan": "WEEK", "tickets": [{ "title": "ok" }, { "title": "bad", "status": "nope" }] }));
    }
    let store = Store::open(&file).unwrap();
    let board = run(&store, "show_board", json!({}));
    assert_eq!(board["structuredContent"]["tab"], "board");
    assert_eq!(board["structuredContent"]["chapters"].as_array().unwrap().len(), 2);
    assert!(board["structuredContent"]["tickets"].as_array().unwrap().is_empty(), "rolled back");
}

#[test]
fn example_plans_import() {
    let store = Store::memory();
    for (file, chapters) in [("learn-rust.md", 4), ("website-launch.json", 3), ("exam-outline.txt", 3)] {
        let src = std::fs::read_to_string(format!("{}/examples/plans/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let r = run(&store, "create_plan", json!({ "source": src }));
        assert_eq!(r["structuredContent"]["chapters"].as_array().unwrap().len(), chapters, "{file}");
    }
    let r = run(&store, "list_plans", json!({}));
    assert!(text(&r).contains("Portfolio Website") && text(&r).contains("Learn Rust"));
}

#[test]
fn log_line_has_no_user_content() {
    use chapter_view::mcp::log_line;
    let store = Store::memory();
    let args = json!({ "plan": "My secret thesis plan", "chapter": "Chapter about \"private\" things" });
    let out = call(&store, "show_plan", &args);
    let line = log_line("show_plan", &args, &out, std::time::Duration::from_millis(3));
    assert!(line.contains("tool=show_plan error=user"), "{line}");
    assert!(line.contains("args=[chapter,plan]") || line.contains("args=[plan,chapter]"), "{line}");
    assert!(!line.contains("secret") && !line.contains("thesis") && !line.contains("private"), "user text leaked: {line}");
    let ok = call(&store, "open_dashboard", &json!({}));
    assert!(log_line("open_dashboard", &json!({}), &ok, std::time::Duration::from_millis(1)).contains("tool=open_dashboard ok"));
}

#[test]
fn study_plans_have_no_tickets() {
    let store = Store::memory();
    // Asking for tickets on a study plan is refused with a clear message.
    let e = err(&store, "create_plan", json!({ "source": PLAN_MD, "createTickets": "sections" }));
    assert!(e.contains("Study plans have no board") && e.contains("kind"), "{e}");
    run(&store, "create_plan", json!({ "source": PLAN_MD }));
    let e = err(&store, "create_tickets", json!({ "plan": "LR", "tickets": [{ "title": "x" }] }));
    assert!(e.contains("LR is a study plan"), "{e}");

    // A study plan opens on its chapters; it has no board tab.
    let v = run(&store, "show_board", json!({ "plan": "LR" }));
    assert_eq!(v["structuredContent"]["tab"], "chapters");
    assert!(text(&v).contains("Study plans have no board"), "{}", text(&v));

    // Becoming a project plan gives it a board, and tickets work.
    run(&store, "update_plan", json!({ "plan": "LR", "kind": "project" }));
    run(&store, "create_tickets", json!({ "plan": "LR", "tickets": [{ "title": "Read chapter 1" }] }));
    let v = run(&store, "show_plan", json!({ "plan": "LR" }));
    assert_eq!(v["structuredContent"]["tab"], "board");
    assert_eq!(v["structuredContent"]["tickets"].as_array().unwrap().len(), 1);

    // Back to a study plan: the tickets are kept, but not shown.
    run(&store, "update_plan", json!({ "plan": "LR", "kind": "study" }));
    let v = run(&store, "show_plan", json!({ "plan": "LR" }));
    assert!(v["structuredContent"]["tickets"].as_array().unwrap().is_empty());
    assert_eq!(v["structuredContent"]["plan"]["progress"], v["structuredContent"]["plan"]["chapterProgress"], "study progress counts sections");
    let all = text(&run(&store, "export", json!({})));
    assert!(all.contains("Read chapter 1"), "the ticket is still stored");
    let md = text(&run(&store, "export", json!({ "plan": "LR", "format": "markdown" })));
    assert!(md.contains("Kind: study") && !md.contains("Read chapter 1"), "a study plan exports without tickets: {md}");
}
