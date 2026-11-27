//! MCP surface: tool definitions, the MCP Apps UI resource and the server handler.
//! Tool schemas are written as JSON Schema, so the wire format is explicit.

use std::sync::Arc;

use rmcp::model::*;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::model::View;
use crate::service::{self as svc, Error};
use crate::store::Store;
use crate::views;

pub const SERVER_NAME: &str = "chapter-view";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const UI_URI: &str = "ui://chapter-view/app.html";
/// MIME type of MCP Apps UI resources (SEP-1865).
pub const UI_MIME: &str = "text/html;profile=mcp-app";
/// Origins the UI may load scripts and styles from. Used to render saved React and Mermaid micro apps.
pub const UI_RESOURCE_DOMAINS: &[&str] = &["https://cdn.jsdelivr.net", "https://unpkg.com", "https://esm.sh", "https://cdn.tailwindcss.com"];

/// The UI bundle, built from `ui/` with `npm run build` and embedded at compile time.
pub const UI_HTML: &str = include_str!("../assets/chapter-view-ui.html");

pub const INSTRUCTIONS: &str = "chapter-view keeps the user's study plans, project plans, Jira-like ticket boards and chat-generated micro apps.

Use it like this:
- When the user shares or asks for a study plan or project plan, save it with create_plan. Give the full plan text as `source` so the original plan stays available. Use createTickets=\"sections\" when the user wants to track each topic as a ticket.
- When you make an interactive micro app, HTML page, React component, SVG, Mermaid diagram or useful markdown in the chat, offer to save it with save_micro_app and link it to the plan and chapter it belongs to. To change a saved micro app, call get_micro_app_source, then save_micro_app with `app` set, which adds a new version.
- Use update_chapter and update_ticket to record progress. Use log_study_session for time spent.
- Use open_dashboard, show_plan, show_board, show_library and open_micro_app to show the interactive views. Each view lets the user go to the others.
- Plans have short keys (for example RUST). Tickets have keys like RUST-4. Chapters can be referenced by number (1 = first chapter), id or title.";

fn ui_html() -> String {
    // Development override: serve a UI file from disk without rebuilding the binary.
    if let Ok(p) = std::env::var("CHAPTER_VIEW_UI_HTML") {
        if let Ok(s) = std::fs::read_to_string(&p) {
            return s;
        }
    }
    UI_HTML.to_string()
}

fn resource_ui_meta() -> Value {
    json!({ "ui": {
        "prefersBorder": true,
        "csp": { "resourceDomains": UI_RESOURCE_DOMAINS, "connectDomains": UI_RESOURCE_DOMAINS },
        // Claude: open views in the side panel next to the conversation (full screen where no panel).
        // Other hosts ignore this field.
        "preferredDisplayMode": "fullscreen"
    } })
}

/// Tools that people can open without asking Claude (Claude lists them on the Artifacts
/// page, where they can be pinned to the sidebar). Needs a remote or custom connector.
const ENTRY_POINT_TOOLS: &[&str] = &["open_dashboard"];

// ------------------------------------------------------------------ tool definitions

const TICKET_TYPES: &[&str] = &["task", "story", "bug", "study", "spike"];
const PRIORITIES: &[&str] = &["lowest", "low", "medium", "high", "highest"];
const CHAPTER_STATUSES: &[&str] = &["not_started", "in_progress", "done", "skipped"];
const APP_FORMATS: &[&str] = &["html", "react", "svg", "markdown", "mermaid", "json"];

fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}
fn plan_ref() -> Value {
    s("Plan key (for example RUST), id or title.")
}
fn chapter_ref() -> Value {
    s("Chapter number (1 = first), id or title.")
}
fn str_list(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": desc })
}
fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}
fn column_schema() -> Value {
    json!({ "type": "object", "properties": {
        "name": { "type": "string" },
        "done": { "type": "boolean", "description": "Tickets here count as complete." },
        "wipLimit": { "type": "integer", "minimum": 1 }
    }, "required": ["name"] })
}
fn draft_chapter_schema() -> Value {
    json!({ "type": "object", "properties": {
        "title": { "type": "string" },
        "summary": { "type": "string" },
        "sections": { "type": "array", "description": "Topics, lessons or tasks inside the chapter.", "items": { "anyOf": [
            { "type": "string" },
            { "type": "object", "properties": { "title": { "type": "string" }, "done": { "type": "boolean" } }, "required": ["title"] }
        ] } },
        "resources": { "type": "array", "items": { "type": "object", "properties": { "title": { "type": "string" }, "url": { "type": "string" } }, "required": ["title"] } }
    }, "required": ["title"] })
}

struct ToolDef {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    schema: Value,
    /// Some = the tool renders the UI. (invoking, invoked) status strings for ChatGPT.
    ui: Option<(&'static str, &'static str)>,
    /// Only the UI may call it (hidden from the model).
    app_only: bool,
    read_only: bool,
    destructive: bool,
}

fn tool_defs() -> Vec<ToolDef> {
    let t = |name, title, description, schema, ui, read_only| ToolDef { name, title, description, schema, ui, app_only: false, read_only, destructive: false };
    vec![
        t(
            "open_dashboard",
            "chapter-view dashboard",
            "Show all study and project plans with progress, recent micro apps and recent activity. All inputs are optional.",
            obj(json!({ "includeArchived": { "type": "boolean" } }), &[]),
            Some(("Opening dashboard…", "Dashboard ready")),
            true,
        ),
        t(
            "show_plan",
            "Show plan",
            "Show one plan with its chapter layout, section checklists, linked tickets and micro apps, and the original plan text.",
            obj(json!({ "plan": plan_ref(), "chapter": s("Chapter to open and scroll to: number (1 = first), id or title.") }), &["plan"]),
            Some(("Opening plan…", "Plan ready")),
            true,
        ),
        t(
            "show_board",
            "Show ticket board",
            "Show the Jira-like board of a plan. Tickets can be dragged between columns. Without `plan`, shows the most recently changed plan.",
            obj(json!({ "plan": plan_ref(), "filter": s("Text, label, type, priority or chapter to filter tickets.") }), &[]),
            Some(("Opening board…", "Board ready")),
            true,
        ),
        t(
            "show_library",
            "Show micro app library",
            "Show the saved micro apps (HTML, React, SVG, Mermaid, markdown, JSON) as a gallery.",
            obj(
                json!({ "plan": plan_ref(), "query": { "type": "string" }, "format": { "type": "string", "enum": APP_FORMATS }, "tag": { "type": "string" } }),
                &[],
            ),
            Some(("Opening library…", "Library ready")),
            true,
        ),
        t(
            "open_micro_app",
            "Open micro app",
            "Render a saved micro app so the user can use it again.",
            obj(json!({ "app": s("Micro app id or title."), "version": { "type": "integer", "description": "Default: latest." } }), &["app"]),
            Some(("Opening micro app…", "Micro app ready")),
            true,
        ),
        t(
            "create_plan",
            "Create plan",
            "Save a study plan or project plan. Give `source` (the full plan as markdown, an indented outline or JSON; the text is kept unchanged as the original plan) or a `chapters` list. Markdown headings become chapters; sub-headings, list items and checkboxes become sections.",
            obj(
                json!({
                    "title": s("Default: the first heading of the source."),
                    "kind": { "type": "string", "enum": ["study", "project"], "description": "Default: study." },
                    "description": { "type": "string" },
                    "source": { "type": "string" },
                    "format": { "type": "string", "enum": ["markdown", "outline", "json"], "description": "Format of `source`. Default: detected." },
                    "chapters": { "type": "array", "items": draft_chapter_schema() },
                    "key": s("Short plan key, 2-8 letters. Default: made from the title."),
                    "tags": str_list(""),
                    "createTickets": { "type": "string", "enum": ["none", "chapters", "sections"], "description": "Also make board tickets: one per chapter or one per section. Default: none." },
                    "columns": { "type": "array", "items": column_schema(), "description": "Board columns. Default: Backlog, To Do, In Progress, Review, Done." }
                }),
                &[],
            ),
            Some(("Saving plan…", "Plan saved")),
            false,
        ),
        t(
            "list_plans",
            "List plans",
            "List plans with keys and progress (text only, no UI).",
            obj(json!({ "includeArchived": { "type": "boolean" } }), &[]),
            None,
            true,
        ),
        t(
            "update_plan",
            "Update plan",
            "Change plan details, add chapters, reorder chapters, archive a plan, or set the board columns.",
            obj(
                json!({
                    "plan": plan_ref(),
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "kind": { "type": "string", "enum": ["study", "project"] },
                    "tags": str_list(""),
                    "archived": { "type": "boolean" },
                    "addChapters": { "type": "array", "items": draft_chapter_schema() },
                    "reorder": str_list("Chapter refs in the new order. Chapters not listed go after them."),
                    "columns": { "type": "array", "items": column_schema(), "description": "New board columns. Tickets in removed columns move to the first column." }
                }),
                &["plan"],
            ),
            None,
            false,
        ),
        t(
            "export_plan",
            "Export plan",
            "Get a plan as text: `original` gives the plan text exactly as it was first saved; `markdown` gives the current layout with progress, tickets and notes; `json` gives all data.",
            obj(
                json!({ "plan": plan_ref(), "format": { "type": "string", "enum": ["original", "markdown", "json"], "description": "Default: markdown." } }),
                &["plan"],
            ),
            None,
            true,
        ),
        t(
            "update_chapter",
            "Update chapter",
            "Record progress on a chapter: set status, tick or untick sections, add sections, notes or resources. Sections linked to tickets move those tickets too.",
            obj(
                json!({
                    "plan": plan_ref(),
                    "chapter": chapter_ref(),
                    "status": { "type": "string", "enum": CHAPTER_STATUSES },
                    "completeSections": str_list("Section numbers (1 = first), ids or titles to mark done."),
                    "reopenSections": str_list("Section numbers, ids or titles to mark not done."),
                    "addSections": str_list(""),
                    "title": { "type": "string" },
                    "summary": { "type": "string" },
                    "notes": s("Replace the notes."),
                    "appendNote": s("Add to the notes."),
                    "addResources": { "type": "array", "items": { "type": "object", "properties": { "title": { "type": "string" }, "url": { "type": "string" } }, "required": ["title"] } }
                }),
                &["plan", "chapter"],
            ),
            None,
            false,
        ),
        t(
            "log_study_session",
            "Log study session",
            "Record time spent on a plan or chapter.",
            obj(
                json!({ "plan": plan_ref(), "chapter": chapter_ref(), "minutes": { "type": "number", "exclusiveMinimum": 0 }, "note": { "type": "string" } }),
                &["plan", "minutes"],
            ),
            None,
            false,
        ),
        t(
            "create_tickets",
            "Create tickets",
            "Add one or more tickets to a plan's board.",
            obj(
                json!({
                    "plan": plan_ref(),
                    "tickets": { "type": "array", "minItems": 1, "items": { "type": "object", "properties": {
                        "title": { "type": "string" },
                        "description": { "type": "string" },
                        "type": { "type": "string", "enum": TICKET_TYPES },
                        "priority": { "type": "string", "enum": PRIORITIES },
                        "status": s("Column name or id. Default: To Do."),
                        "chapter": s("Chapter number, id or title to link the ticket to."),
                        "points": { "type": "number" },
                        "labels": str_list(""),
                        "due": s("Due date, YYYY-MM-DD.")
                    }, "required": ["title"] } }
                }),
                &["plan", "tickets"],
            ),
            None,
            false,
        ),
        t(
            "update_ticket",
            "Update ticket",
            "Change a ticket or move it to another column. Moving a ticket made from a chapter section also ticks or unticks that section.",
            obj(
                json!({
                    "ticket": s("Ticket key, for example RUST-4."),
                    "status": s("Column name or id to move to."),
                    "position": { "type": "integer", "minimum": 0, "description": "Position in the column, 0 = top." },
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "type": { "type": "string", "enum": TICKET_TYPES },
                    "priority": { "type": "string", "enum": PRIORITIES },
                    "chapter": { "type": ["string", "null"], "description": "Chapter ref, or null to unlink." },
                    "points": { "type": ["number", "null"] },
                    "labels": str_list(""),
                    "due": { "type": ["string", "null"], "description": "YYYY-MM-DD, or null to clear." }
                }),
                &["ticket"],
            ),
            None,
            false,
        ),
        t(
            "save_micro_app",
            "Save micro app",
            "Save an interactive micro app or other generated output from the chat so it is not lost. Formats: html (full page or fragment), react (one component file with a default export; React and Tailwind load from a CDN), svg, mermaid, markdown, json. Give `app` to save a new version of an existing micro app.",
            obj(
                json!({
                    "content": s("The full source."),
                    "title": s("Required for a new micro app."),
                    "format": { "type": "string", "enum": APP_FORMATS, "description": "Default: detected." },
                    "description": { "type": "string" },
                    "app": s("Existing micro app id or title, to add a new version."),
                    "plan": plan_ref(),
                    "chapter": chapter_ref(),
                    "ticket": s("Ticket key to link."),
                    "tags": str_list(""),
                    "note": s("Version note."),
                    "pinned": { "type": "boolean" }
                }),
                &["content"],
            ),
            Some(("Saving micro app…", "Micro app saved")),
            false,
        ),
        t(
            "get_micro_app_source",
            "Get micro app source",
            "Return the source of a saved micro app so you can read or change it.",
            obj(json!({ "app": s("Micro app id or title."), "version": { "type": "integer" } }), &["app"]),
            None,
            true,
        ),
        t(
            "search",
            "Search",
            "Search plans, chapters, sections, tickets and micro apps.",
            obj(json!({ "query": { "type": "string" }, "limit": { "type": "integer", "minimum": 1, "maximum": 100 } }), &["query"]),
            None,
            true,
        ),
        ToolDef {
            name: "delete_item",
            title: "Delete item",
            description: "Delete a plan (with its tickets), a chapter, a ticket or a micro app. Ask the user before you use this.",
            schema: obj(
                json!({ "kind": { "type": "string", "enum": ["plan", "chapter", "ticket", "micro_app"] }, "ref": s("Key, id or title of the item."), "plan": s("Plan ref. Needed when kind is chapter.") }),
                &["kind", "ref"],
            ),
            ui: None,
            app_only: false,
            read_only: false,
            destructive: true,
        },
        ToolDef {
            name: "ui_view",
            title: "Load view (UI)",
            description: "Used by the chapter-view UI to load a view.",
            schema: obj(
                json!({
                    "view": { "type": "string", "enum": ["dashboard", "plan", "board", "library", "app"] },
                    "plan": { "type": "string" }, "chapter": { "type": "string" }, "filter": { "type": "string" },
                    "query": { "type": "string" }, "format": { "type": "string", "enum": APP_FORMATS },
                    "app": { "type": "string" }, "version": { "type": "integer" }
                }),
                &["view"],
            ),
            ui: Some(("", "")),
            app_only: true,
            read_only: true,
            destructive: false,
        },
        ToolDef {
            name: "ui_update_micro_app",
            title: "Update micro app details (UI)",
            description: "Used by the chapter-view UI to pin, rename, tag or relink a micro app.",
            schema: obj(
                json!({
                    "app": { "type": "string" }, "title": { "type": "string" }, "description": { "type": "string" },
                    "tags": str_list(""), "pinned": { "type": "boolean" },
                    "plan": { "type": ["string", "null"] }, "chapter": { "type": ["string", "null"] }
                }),
                &["app"],
            ),
            ui: Some(("", "")),
            app_only: true,
            read_only: false,
            destructive: false,
        },
    ]
}

fn to_tool(d: &ToolDef) -> Tool {
    let mut meta = Map::new();
    if let Some((invoking, invoked)) = d.ui {
        let mut ui = json!({ "resourceUri": UI_URI });
        if d.app_only {
            ui["visibility"] = json!(["app"]);
        }
        meta.insert("ui".into(), ui);
        // Older hosts read the flat key.
        meta.insert("ui/resourceUri".into(), json!(UI_URI));
        if !d.app_only {
            // ChatGPT (Apps SDK) aliases.
            meta.insert("openai/outputTemplate".into(), json!(UI_URI));
            meta.insert("openai/toolInvocation/invoking".into(), json!(invoking));
            meta.insert("openai/toolInvocation/invoked".into(), json!(invoked));
            meta.insert("openai/widgetAccessible".into(), json!(true));
        }
        if ENTRY_POINT_TOOLS.contains(&d.name) {
            meta.insert("openai/ui".into(), json!({ "entrypoints": [{ "type": "global" }] }));
        }
    }
    let mut v = json!({
        "name": d.name,
        "title": d.title,
        "description": d.description,
        "inputSchema": d.schema,
        "annotations": {
            "title": d.title,
            "readOnlyHint": d.read_only,
            "destructiveHint": d.destructive,
            "openWorldHint": false
        }
    });
    if !meta.is_empty() {
        v["_meta"] = Value::Object(meta);
    }
    serde_json::from_value(v).expect("valid tool definition")
}

// ------------------------------------------------------------------ results

fn tool_result(text: String, structured: Option<Value>, is_error: bool) -> CallToolResult {
    let mut v = json!({ "content": [{ "type": "text", "text": text }], "isError": is_error });
    if let Some(s) = structured {
        v["structuredContent"] = s;
    }
    serde_json::from_value(v).expect("valid tool result")
}

fn ok(text: impl Into<String>) -> svc::Result<CallToolResult> {
    Ok(tool_result(text.into(), None, false))
}

fn ok_with(text: impl Into<String>, structured: impl serde::Serialize) -> svc::Result<CallToolResult> {
    Ok(tool_result(text.into(), Some(serde_json::to_value(structured).map_err(anyhow::Error::from)?), false))
}

fn ok_view(prefix: &str, view: View) -> svc::Result<CallToolResult> {
    let text = if prefix.is_empty() { views::describe(&view) } else { format!("{prefix}\n\n{}", views::describe(&view)) };
    ok_with(text, view)
}

fn args<T: DeserializeOwned>(a: &Value) -> svc::Result<T> {
    serde_json::from_value(a.clone()).map_err(|e| Error::User(format!("Invalid arguments: {e}")))
}

// ------------------------------------------------------------------ dispatch

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ArchivedArg {
    #[serde(default)]
    include_archived: bool,
}

#[derive(Deserialize)]
struct PlanChapterArg {
    plan: String,
    chapter: Option<String>,
}

#[derive(Deserialize, Default)]
struct BoardArg {
    plan: Option<String>,
    filter: Option<String>,
}

#[derive(Deserialize)]
struct AppArg {
    app: String,
    version: Option<u32>,
}

#[derive(Deserialize)]
struct ExportArg {
    plan: String,
    format: Option<String>,
}

#[derive(Deserialize)]
struct TicketsArg {
    plan: String,
    tickets: Vec<svc::TicketInput>,
}

#[derive(Deserialize)]
struct SearchArg {
    query: String,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct DeleteArg {
    kind: svc::DeleteKind,
    #[serde(rename = "ref")]
    r: String,
    plan: Option<String>,
}

#[derive(Deserialize)]
struct ViewArg {
    view: String,
    plan: Option<String>,
    chapter: Option<String>,
    filter: Option<String>,
    query: Option<String>,
    format: Option<crate::model::MicroAppFormat>,
    app: Option<String>,
    version: Option<u32>,
}

/// Run one tool. Separate from the MCP handler so tests can call it directly.
pub fn call(store: &Store, name: &str, a: &Value) -> svc::Result<CallToolResult> {
    match name {
        "open_dashboard" => {
            let x: ArchivedArg = args(a)?;
            ok_view("", store.read(|db| views::dashboard_view(db, x.include_archived)))
        }
        "show_plan" => {
            let x: PlanChapterArg = args(a)?;
            let v = store.read(|db| {
                let pi = svc::find_plan(db, &x.plan)?;
                let focus = x.chapter.as_deref().map(|c| svc::find_chapter(&db.plans[pi], c).map(|ci| db.plans[pi].chapters[ci].id.clone())).transpose()?;
                views::plan_view(db, &db.plans[pi].id, focus)
            })?;
            ok_view("", v)
        }
        "show_board" => {
            let x: BoardArg = args(a)?;
            ok_view("", store.read(|db| views::board_view(db, x.plan.as_deref(), x.filter.as_deref()))?)
        }
        "show_library" => {
            let f: views::LibraryFilter = args(a)?;
            ok_view("", store.read(|db| views::library_view(db, &f))?)
        }
        "open_micro_app" => {
            let x: AppArg = args(a)?;
            ok_view("", store.read(|db| views::micro_app_view(db, &x.app, x.version, false))?)
        }
        "create_plan" => {
            let (plan, tickets) = svc::create_plan(store, args(a)?)?;
            let kind = if plan.kind == crate::model::PlanKind::Study { "study" } else { "project" };
            let mut msg = format!("Saved {kind} plan {} \"{}\" with {} chapters", plan.key, plan.title, plan.chapters.len());
            if let (Some(f), Some(l)) = (tickets.first(), tickets.last()) {
                msg += &format!(" and {} tickets ({}…{})", tickets.len(), f.key, l.key);
            }
            msg.push('.');
            ok_view(&msg, store.read(|db| views::plan_view(db, &plan.id, None))?)
        }
        "list_plans" => {
            let x: ArchivedArg = args(a)?;
            let v = store.read(|db| views::dashboard_view(db, x.include_archived));
            let text = views::describe(&v);
            let View::Dashboard { plans, .. } = v else { unreachable!() };
            ok_with(text, json!({ "plans": plans }))
        }
        "update_plan" => {
            let (p, moved) = svc::update_plan(store, args(a)?)?;
            let first = p.columns.first().map(|c| c.name.clone()).unwrap_or_default();
            ok(format!(
                "Updated plan {} \"{}\". Chapters: {}. Columns: {}.{}",
                p.key,
                p.title,
                p.chapters.len(),
                p.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "),
                if moved > 0 { format!(" {moved} ticket(s) moved to {first}.") } else { String::new() }
            ))
        }
        "export_plan" => {
            let x: ExportArg = args(a)?;
            store.read(|db| match x.format.as_deref().unwrap_or("markdown") {
                "original" => {
                    let p = &db.plans[svc::find_plan(db, &x.plan)?];
                    match &p.source {
                        Some(s) => ok(format!("Original plan {} ({}, saved {}):\n\n{}", p.key, s.format.as_str(), s.imported_at, s.text)),
                        None => svc::user(format!("Plan {} has no original text.", p.key)),
                    }
                }
                "json" => ok(serde_json::to_string_pretty(&views::export_plan_json(db, &x.plan)?).map_err(anyhow::Error::from)?),
                "markdown" => ok(views::export_plan_markdown(db, &x.plan, true)?),
                other => svc::user(format!("Unknown export format \"{other}\". Use original, markdown or json.")),
            })
        }
        "update_chapter" => {
            let (plan, ch, changes) = svc::update_chapter(store, args(a)?)?;
            let done = ch.sections.iter().filter(|s| s.done).count();
            ok(format!(
                "{} › {}: status {}, {done}/{} sections done.{}",
                plan.key,
                ch.title,
                ch.status.as_str(),
                ch.sections.len(),
                if changes.is_empty() { " No status change.".to_string() } else { format!(" Changes: {}.", changes.join("; ")) }
            ))
        }
        "log_study_session" => {
            let (plan, ch, s, total) = svc::log_session(store, args(a)?)?;
            ok(format!(
                "Logged {} min on {}{}. Total on this plan: {total} min.",
                s.minutes,
                plan.key,
                ch.map(|c| format!(" › {}", c.title)).unwrap_or_default()
            ))
        }
        "create_tickets" => {
            let x: TicketsArg = args(a)?;
            let (plan, made) = svc::create_tickets(store, &x.plan, x.tickets)?;
            let col = |id: &str| plan.columns.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| id.into());
            let lines: Vec<String> = made.iter().map(|t| format!("- {} [{}] {}", t.key, col(&t.status), t.title)).collect();
            ok_with(format!("Created {} ticket(s) on {}:\n{}", made.len(), plan.key, lines.join("\n")), json!({ "tickets": made }))
        }
        "update_ticket" => {
            let r = svc::update_ticket(store, args(a)?)?;
            let col = r.plan.columns.iter().find(|c| c.id == r.ticket.status).map(|c| c.name.clone()).unwrap_or_else(|| r.ticket.status.clone());
            let tt = serde_json::to_value(r.ticket.ticket_type).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            let pr = serde_json::to_value(r.ticket.priority).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            ok_with(
                format!("{} \"{}\" is in {col} ({tt}, {pr}).{}", r.ticket.key, r.ticket.title, r.warning.map(|w| format!(" Warning: {w}")).unwrap_or_default()),
                json!({ "ticket": r.ticket }),
            )
        }
        "save_micro_app" => {
            let (app, created, version) = svc::save_micro_app(store, args(a)?)?;
            let msg = if created {
                format!("Saved new micro app \"{}\" ({}, id {}).", app.title, app.format.as_str(), app.id)
            } else {
                format!("Saved version {version} of micro app \"{}\" ({}, id {}).", app.title, app.format.as_str(), app.id)
            };
            ok_view(&msg, store.read(|db| views::micro_app_view(db, &app.id, None, false))?)
        }
        "get_micro_app_source" => {
            let x: AppArg = args(a)?;
            let v = store.read(|db| views::micro_app_view(db, &x.app, x.version, true))?;
            let View::App { app, version, .. } = v else { unreachable!() };
            ok(format!("Micro app \"{}\" ({}) version {}:\n\n{}", app.title, app.format.as_str(), version.version, version.content))
        }
        "search" => {
            let x: SearchArg = args(a)?;
            let hits = store.read(|db| svc::search(db, &x.query, x.limit.unwrap_or(30)));
            let text = if hits.is_empty() {
                format!("Nothing matches \"{}\".", x.query)
            } else {
                hits.iter()
                    .map(|h| format!("- [{}] {}{} id {}", h.kind, h.label, h.plan.as_ref().map(|p| format!(" ({p})")).unwrap_or_default(), h.id))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            ok_with(text, json!({ "hits": hits }))
        }
        "delete_item" => {
            let x: DeleteArg = args(a)?;
            ok(svc::delete_item(store, x.kind, &x.r, x.plan.as_deref())?)
        }
        "ui_view" => {
            let x: ViewArg = args(a)?;
            let v = store.read(|db| -> svc::Result<View> {
                Ok(match x.view.as_str() {
                    "dashboard" => views::dashboard_view(db, false),
                    "plan" => {
                        let Some(p) = &x.plan else { return svc::user("plan is required") };
                        let pi = svc::find_plan(db, p)?;
                        let focus =
                            x.chapter.as_deref().map(|c| svc::find_chapter(&db.plans[pi], c).map(|ci| db.plans[pi].chapters[ci].id.clone())).transpose()?;
                        views::plan_view(db, &db.plans[pi].id, focus)?
                    }
                    "board" => views::board_view(db, x.plan.as_deref(), x.filter.as_deref())?,
                    "library" => views::library_view(db, &views::LibraryFilter { plan: x.plan.clone(), query: x.query.clone(), format: x.format, tag: None })?,
                    "app" => {
                        let Some(app) = &x.app else { return svc::user("app is required") };
                        views::micro_app_view(db, app, x.version, true)?
                    }
                    other => return svc::user(format!("Unknown view \"{other}\".")),
                })
            })?;
            ok_with(format!("Loaded {} view.", x.view), v)
        }
        "ui_update_micro_app" => {
            let a = svc::update_micro_app_meta(store, args(a)?)?;
            let summary = store.read(|db| views::summarize_app(db, &a));
            ok_with(format!("Updated micro app \"{}\".", a.title), summary)
        }
        other => svc::user(format!("Unknown tool \"{other}\".")),
    }
}

// ------------------------------------------------------------------ handler

#[derive(Clone)]
pub struct ChapterView {
    store: Arc<Store>,
    tools: Arc<Vec<Tool>>,
}

impl ChapterView {
    pub fn new(store: Arc<Store>) -> Self {
        Self { store, tools: Arc::new(tool_defs().iter().map(to_tool).collect()) }
    }
}

pub fn server_info() -> ServerConfig {
    serde_json::from_value(json!({
        "protocolVersion": ProtocolVersion::LATEST,
        "capabilities": {
            "tools": { "listChanged": false },
            "resources": { "listChanged": false, "subscribe": false },
            "extensions": { "io.modelcontextprotocol/ui": {} }
        },
        "serverInfo": { "name": SERVER_NAME, "title": "chapter-view", "version": SERVER_VERSION },
        "instructions": INSTRUCTIONS
    }))
    .expect("valid server info")
}

impl ServerHandler for ChapterView {
    fn get_info(&self) -> ServerConfig {
        server_info()
    }

    async fn list_tools(&self, _request: Option<PaginatedRequestParams>, _context: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        serde_json::from_value(json!({ "tools": *self.tools })).map_err(|e| ErrorData::internal_error(e.to_string(), None))
    }

    async fn call_tool(&self, request: CallToolRequestParams, _context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        if !self.tools.iter().any(|t| t.name == request.name) {
            return Err(ErrorData::invalid_params(format!("Unknown tool: {}", request.name), None));
        }
        let a = Value::Object(request.arguments.unwrap_or_default());
        let res = match call(&self.store, &request.name, &a) {
            Ok(r) => r,
            Err(e) => {
                if let Error::Internal(err) = &e {
                    eprintln!("[chapter-view] {} failed: {err:#}", request.name);
                }
                tool_result(e.to_string(), None, true)
            }
        };
        Ok(res.into())
    }

    async fn list_resources(&self, _request: Option<PaginatedRequestParams>, _context: RequestContext<RoleServer>) -> Result<ListResourcesResult, ErrorData> {
        serde_json::from_value(json!({ "resources": [{
            "uri": UI_URI,
            "name": "chapter-view app",
            "title": "chapter-view",
            "description": "Interactive dashboard, chapter view, ticket board and micro app library.",
            "mimeType": UI_MIME,
            "_meta": resource_ui_meta()
        }] }))
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))
    }

    async fn read_resource(&self, request: ReadResourceRequestParams, _context: RequestContext<RoleServer>) -> Result<ReadResourceResponse, ErrorData> {
        if request.uri != UI_URI {
            return Err(ErrorData::resource_not_found(format!("Unknown resource: {}", request.uri), None));
        }
        let r: ReadResourceResult = serde_json::from_value(json!({ "contents": [{
            "uri": UI_URI,
            "mimeType": UI_MIME,
            "text": ui_html(),
            "_meta": resource_ui_meta()
        }] }))
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(r.into())
    }
}
