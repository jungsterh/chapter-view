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
- When the user shares or asks for a study plan or project plan, save it with save_plan. Give the full plan text as `source` so the original plan stays available. Use createTickets=\"sections\" when the user wants to track each topic as a ticket.
- When you make an interactive micro app, HTML page, React component, SVG, Mermaid diagram or useful markdown in the chat, offer to save it with save_micro_app and link it to the plan and chapter it belongs to. To change a saved micro app, read it with export (what=app), then save_micro_app with `app` set, which adds a new version.
- Record progress with update_progress (chapters, sections, study time) and update_tickets (create, change or move tickets; many in one call).
- Show screens with open. find lists plans or searches. export gives text or a backup.
- Plans have short keys (for example RUST). Tickets have keys like RUST-4. Chapters and sections can be given by number (1 = first), id or title.";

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
const ENTRY_POINT_TOOLS: &[&str] = &["open"];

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
    json!({ "type": ["integer", "string"], "description": "Chapter number (1 = first), id or title." })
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

fn ref_list(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": ["integer", "string"] }, "description": desc })
}

fn ticket_fields() -> Value {
    json!({
        "title": { "type": "string" },
        "description": { "type": "string" },
        "type": { "type": "string", "enum": TICKET_TYPES },
        "priority": { "type": "string", "enum": PRIORITIES },
        "status": s("Column name or id, for example \"In Progress\" or \"done\"."),
        "chapter": { "type": ["integer", "string", "null"], "description": "Chapter number (1 = first), id or title. null unlinks it." },
        "points": { "type": ["number", "null"] },
        "labels": str_list(""),
        "due": { "type": ["string", "null"], "description": "Due date, YYYY-MM-DD." }
    })
}

/// The tools that Claude sees. Older tool names still work (see `call`), but are not listed.
fn tool_defs() -> Vec<ToolDef> {
    let t = |name, title, description, schema, ui, read_only| ToolDef { name, title, description, schema, ui, app_only: false, read_only, destructive: false };
    let mut ticket_new = ticket_fields();
    ticket_new.as_object_mut().unwrap().remove("chapter");
    ticket_new["chapter"] = json!({ "type": ["integer", "string"], "description": "Chapter number (1 = first), id or title to link the ticket to." });
    let mut ticket_upd = ticket_fields();
    ticket_upd["ticket"] = s("Ticket key, for example RUST-4.");
    ticket_upd["position"] = json!({ "type": "integer", "minimum": 0, "description": "Position in the column, 0 = top." });
    vec![
        t(
            "open",
            "chapter-view",
            "Show a chapter-view screen to the user. All inputs are optional. With no input: the list of plans. With plan: that plan's chapters. view picks the screen: plans, chapters, board, apps, original (the plan text as first saved) or app (one saved micro app).",
            obj(
                json!({
                    "view": { "type": "string", "enum": ["plans", "chapters", "board", "apps", "original", "app"] },
                    "plan": plan_ref(),
                    "chapter": chapter_ref(),
                    "filter": s("Board only: text, label, type, priority or chapter to filter tickets."),
                    "query": s("Apps only: search text."),
                    "app": s("Micro app id or title (view app)."),
                    "version": { "type": "integer", "description": "Micro app version. Default: latest." }
                }),
                &[],
            ),
            Some(("Opening chapter-view…", "chapter-view ready")),
            true,
        ),
        t(
            "save_plan",
            "Save plan",
            "Create a plan, or change one when plan is given. To create: give source (the full plan as markdown, an indented outline or JSON; kept unchanged as the original) or chapters. Markdown headings become chapters; sub-headings, list items and checkboxes become sections. To change: give plan plus only the fields to change.",
            obj(
                json!({
                    "plan": s("Existing plan key, id or title. Leave out to create a new plan."),
                    "title": s("Create: default is the first heading of the source."),
                    "kind": { "type": "string", "enum": ["study", "project"], "description": "Default: study." },
                    "description": { "type": "string" },
                    "source": s("Create only: the plan text."),
                    "format": { "type": "string", "enum": ["markdown", "outline", "json"], "description": "Format of source. Default: detected." },
                    "chapters": { "type": "array", "items": draft_chapter_schema(), "description": "Create: the chapters. Change: chapters to add at the end." },
                    "key": s("Create only: short plan key, 2-8 letters. Default: made from the title."),
                    "tags": str_list(""),
                    "createTickets": { "type": "string", "enum": ["none", "chapters", "sections"], "description": "Create only: also make board tickets, one per chapter or one per section. Default: none." },
                    "columns": { "type": "array", "items": column_schema(), "description": "Board columns. On change, tickets in removed columns move to the first column." },
                    "reorder": ref_list("Change only: chapter numbers, ids or titles in the new order."),
                    "archived": { "type": "boolean" }
                }),
                &[],
            ),
            Some(("Saving plan…", "Plan saved")),
            false,
        ),
        t(
            "update_progress",
            "Update progress",
            "Record progress on a plan: set a chapter's status, tick or untick sections, add sections, notes or resources, and log study time. Ticking a section also moves its ticket, if it has one.",
            obj(
                json!({
                    "plan": plan_ref(),
                    "chapter": chapter_ref(),
                    "status": { "type": "string", "enum": CHAPTER_STATUSES, "description": "Chapter status." },
                    "completeSections": ref_list("Section numbers in the chapter (1 = first), ids or titles to mark done."),
                    "reopenSections": ref_list("Section numbers, ids or titles to mark not done."),
                    "addSections": str_list("New section titles."),
                    "title": s("New chapter title."),
                    "summary": s("New chapter summary."),
                    "notes": s("Replace the chapter notes."),
                    "appendNote": s("Add to the chapter notes."),
                    "addResources": { "type": "array", "items": { "type": "object", "properties": { "title": { "type": "string" }, "url": { "type": "string" } }, "required": ["title"] } },
                    "minutes": { "type": "number", "exclusiveMinimum": 0, "description": "Study time to log, on the chapter if given, else on the plan." },
                    "timeNote": s("Note for the logged time.")
                }),
                &["plan"],
            ),
            None,
            false,
        ),
        t(
            "update_tickets",
            "Update tickets",
            "Create tickets on a plan's board, and change or move existing tickets, in one call. Moving a ticket made from a chapter section also ticks or unticks that section.",
            obj(
                json!({
                    "plan": s("Plan key, id or title. Needed for create."),
                    "create": { "type": "array", "items": { "type": "object", "properties": ticket_new, "required": ["title"] }, "description": "New tickets. Default column: To Do." },
                    "update": { "type": "array", "items": { "type": "object", "properties": ticket_upd, "required": ["ticket"] }, "description": "Changes to existing tickets. Give only the fields to change." }
                }),
                &[],
            ),
            None,
            false,
        ),
        t(
            "save_micro_app",
            "Save micro app",
            "Save an interactive micro app or other generated output from the chat so it is not lost. Formats: html (full page or fragment), react (one component file with a default export; React and Tailwind load from a CDN), svg, mermaid, markdown, json. Give app to save a new version of an existing micro app.",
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
            "export",
            "Export",
            "Get data as text. what=plan: a plan as markdown (current layout and progress), original (the plan text as first saved) or json. what=app: the source of a saved micro app, to read or change it. what=all: a backup of all data as JSON (micro app sources left out unless includeAppSource).",
            obj(
                json!({
                    "what": { "type": "string", "enum": ["plan", "app", "all"], "description": "Default: app if app is given, plan if plan is given, else all." },
                    "plan": plan_ref(),
                    "format": { "type": "string", "enum": ["markdown", "original", "json"], "description": "what=plan only. Default: markdown." },
                    "app": s("Micro app id or title."),
                    "version": { "type": "integer" },
                    "includeAppSource": { "type": "boolean", "description": "what=all only. Default: false." }
                }),
                &[],
            ),
            None,
            true,
        ),
        t(
            "find",
            "Find",
            "Without query: list all plans with keys and progress. With query: search plans, chapters, sections, tickets and micro apps.",
            obj(
                json!({ "query": { "type": "string" }, "includeArchived": { "type": "boolean" }, "limit": { "type": "integer", "minimum": 1, "maximum": 100 } }),
                &[],
            ),
            None,
            true,
        ),
        ToolDef {
            name: "delete",
            title: "Delete",
            description: "Delete a plan (with its tickets), a chapter, a ticket or a micro app. Ask the user before you use this.",
            schema: obj(
                json!({ "kind": { "type": "string", "enum": ["plan", "chapter", "ticket", "micro_app"] }, "ref": { "type": ["integer", "string"], "description": "Key, id, title, or chapter number." }, "plan": s("Plan ref. Needed when kind is chapter.") }),
                &["kind", "ref"],
            ),
            ui: None,
            app_only: false,
            read_only: false,
            destructive: true,
        },
        app_tool(
            "ui_view",
            "Load view (UI)",
            "Used by the chapter-view UI to load a view.",
            obj(
                json!({
                    "view": { "type": "string", "enum": ["dashboard", "plan", "board", "library", "app"] },
                    "plan": { "type": "string" }, "chapter": { "type": ["integer", "string"] }, "filter": { "type": "string" },
                    "query": { "type": "string" }, "format": { "type": "string", "enum": APP_FORMATS },
                    "app": { "type": "string" }, "version": { "type": "integer" }, "tab": { "type": "string" }
                }),
                &["view"],
            ),
            true,
        ),
        app_tool(
            "ui_update_micro_app",
            "Update micro app details (UI)",
            "Used by the chapter-view UI to pin, rename, tag or relink a micro app.",
            obj(
                json!({
                    "app": { "type": "string" }, "title": { "type": "string" }, "description": { "type": "string" },
                    "tags": str_list(""), "pinned": { "type": "boolean" },
                    "plan": { "type": ["string", "null"] }, "chapter": { "type": ["integer", "string", "null"] }
                }),
                &["app"],
            ),
            false,
        ),
        app_tool("ui_backup", "Backup (UI)", "Used by the chapter-view UI to download a full backup.", obj(json!({}), &[]), true),
    ]
}

fn app_tool(name: &'static str, title: &'static str, description: &'static str, schema: Value, read_only: bool) -> ToolDef {
    ToolDef { name, title, description, schema, ui: Some(("", "")), app_only: true, read_only, destructive: false }
}

/// Tool names from before the tool merge. They still work, so a chat with an old tool list keeps working.
const LEGACY_TOOLS: &[&str] = &[
    "open_dashboard",
    "show_plan",
    "show_board",
    "show_library",
    "open_micro_app",
    "create_plan",
    "list_plans",
    "update_plan",
    "export_plan",
    "update_chapter",
    "log_study_session",
    "create_tickets",
    "update_ticket",
    "get_micro_app_source",
    "search",
    "delete_item",
];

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
    #[serde(rename = "ref", deserialize_with = "svc::de_ref")]
    r: String,
    plan: Option<String>,
}

#[derive(Deserialize)]
struct ViewArg {
    view: String,
    plan: Option<String>,
    #[serde(default, deserialize_with = "svc::de_opt_ref")]
    chapter: Option<String>,
    tab: Option<String>,
    filter: Option<String>,
    query: Option<String>,
    format: Option<crate::model::MicroAppFormat>,
    app: Option<String>,
    version: Option<u32>,
}

#[derive(Deserialize, Default)]
struct OpenArg {
    view: Option<String>,
    plan: Option<String>,
    #[serde(default, deserialize_with = "svc::de_opt_ref")]
    chapter: Option<String>,
    filter: Option<String>,
    query: Option<String>,
    app: Option<String>,
    version: Option<u32>,
}

#[derive(Deserialize)]
struct TicketsBatch {
    plan: Option<String>,
    #[serde(default)]
    create: Vec<svc::TicketInput>,
    #[serde(default)]
    update: Vec<Value>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExportArg2 {
    what: Option<String>,
    plan: Option<String>,
    format: Option<String>,
    app: Option<String>,
    version: Option<u32>,
    #[serde(default)]
    include_app_source: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct FindArg {
    query: Option<String>,
    #[serde(default)]
    include_archived: bool,
    limit: Option<usize>,
}

fn text_of(r: &CallToolResult) -> String {
    serde_json::to_value(r).ok().and_then(|v| v["content"][0]["text"].as_str().map(str::to_string)).unwrap_or_default()
}

fn present(o: &Map<String, Value>, k: &str) -> bool {
    o.get(k).is_some_and(|v| !v.is_null())
}

fn open_view(db: &crate::model::Database, x: &OpenArg) -> svc::Result<View> {
    let default = if x.app.is_some() {
        "app"
    } else if x.plan.is_some() {
        "chapters"
    } else {
        "plans"
    };
    let view = x.view.as_deref().unwrap_or(default);
    match view {
        "plans" | "dashboard" => Ok(views::dashboard_view(db, false)),
        "chapters" | "plan" | "original" => {
            let pid = match &x.plan {
                Some(p) => db.plans[svc::find_plan(db, p)?].id.clone(),
                None => views::latest_plan_id(db).ok_or_else(|| Error::User("No plans yet. Create one with save_plan.".into()))?,
            };
            let pi = svc::find_plan(db, &pid)?;
            let focus = x.chapter.as_deref().map(|c| svc::find_chapter(&db.plans[pi], c).map(|ci| db.plans[pi].chapters[ci].id.clone())).transpose()?;
            let mut v = views::plan_view(db, &pid, focus)?;
            if view == "original" {
                if let View::Plan { tab, .. } = &mut v {
                    *tab = Some("original".into());
                }
            }
            Ok(v)
        }
        "board" => views::board_view(db, x.plan.as_deref(), x.filter.as_deref()),
        "apps" | "library" => views::library_view(db, &views::LibraryFilter { plan: x.plan.clone(), query: x.query.clone(), format: None, tag: None }),
        "app" => match &x.app {
            Some(app) => views::micro_app_view(db, app, x.version, false),
            None => svc::user("Give app (id or title) to open a micro app."),
        },
        other => svc::user(format!("Unknown view \"{other}\". Use plans, chapters, board, apps, original or app.")),
    }
}

/// All data as JSON, for backups. Micro app sources are left out unless asked for.
pub fn backup_json(db: &crate::model::Database, include_app_source: bool) -> Value {
    let mut data = serde_json::to_value(db).unwrap_or(Value::Null);
    if !include_app_source {
        if let Some(apps) = data.get_mut("apps").and_then(|a| a.as_array_mut()) {
            for a in apps {
                if let Some(vs) = a.get_mut("versions").and_then(|v| v.as_array_mut()) {
                    for v in vs {
                        if let Some(o) = v.as_object_mut() {
                            o.remove("content");
                        }
                    }
                }
            }
        }
    }
    json!({ "app": SERVER_NAME, "version": SERVER_VERSION, "exportedAt": svc::now(), "includesAppSource": include_app_source, "data": data })
}

/// Run one tool. Separate from the MCP handler so tests can call it directly.
pub fn call(store: &Store, name: &str, a: &Value) -> svc::Result<CallToolResult> {
    match name {
        // ---------------- current tools
        "open" => {
            let x: OpenArg = args(a)?;
            ok_view("", store.read(|db| open_view(db, &x))?)
        }
        "save_plan" => {
            let o = a.as_object().cloned().unwrap_or_default();
            if !present(&o, "plan") {
                return call(store, "create_plan", a);
            }
            for k in ["source", "key", "createTickets", "format"] {
                if present(&o, k) {
                    return svc::user(format!("{k} can only be given when you create a plan. To change an existing plan, leave {k} out."));
                }
            }
            let mut o = o;
            if let Some(ch) = o.remove("chapters") {
                o.insert("addChapters".into(), ch);
            }
            let (p, moved) = svc::update_plan(store, args(&Value::Object(o))?)?;
            let first = p.columns.first().map(|c| c.name.clone()).unwrap_or_default();
            let msg = format!(
                "Updated plan {} \"{}\". Chapters: {}. Columns: {}.{}",
                p.key,
                p.title,
                p.chapters.len(),
                p.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "),
                if moved > 0 { format!(" {moved} ticket(s) moved to {first}.") } else { String::new() }
            );
            ok_view(&msg, store.read(|db| views::plan_view(db, &p.id, None))?)
        }
        "update_progress" => {
            let o = a.as_object().cloned().unwrap_or_default();
            let chapter_fields = ["status", "completeSections", "reopenSections", "addSections", "title", "summary", "notes", "appendNote", "addResources"];
            let has_chapter_fields = chapter_fields.iter().any(|k| present(&o, k));
            let has_minutes = present(&o, "minutes");
            if !has_chapter_fields && !has_minutes {
                return svc::user("Nothing to update. Give chapter with status or sections to change, or minutes to log time.");
            }
            if has_chapter_fields && !present(&o, "chapter") {
                return svc::user("Give chapter (number, id or title) to change a chapter.");
            }
            if has_minutes && !o["minutes"].as_f64().is_some_and(|m| m > 0.0) {
                return svc::user("minutes must be a number more than 0.");
            }
            let mut parts = vec![];
            if has_chapter_fields {
                parts.push(text_of(&call(store, "update_chapter", a)?));
            }
            if has_minutes {
                let session = json!({ "plan": o.get("plan"), "chapter": o.get("chapter"), "minutes": o.get("minutes"), "note": o.get("timeNote") });
                parts.push(text_of(&call(store, "log_study_session", &session)?));
            }
            ok(parts.join("\n"))
        }
        "update_tickets" => {
            let x: TicketsBatch = args(a)?;
            if x.create.is_empty() && x.update.is_empty() {
                return svc::user("Give create (new tickets), update (changes to tickets), or both.");
            }
            let mut lines = vec![];
            let mut tickets = vec![];
            if !x.create.is_empty() {
                let Some(plan) = &x.plan else { return svc::user("Give plan to create tickets.") };
                let (p, made) = svc::create_tickets(store, plan, x.create)?;
                let col = |id: &str| p.columns.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| id.into());
                lines.push(format!("Created {} ticket(s) on {}:", made.len(), p.key));
                lines.extend(made.iter().map(|t| format!("- {} [{}] {}", t.key, col(&t.status), t.title)));
                tickets.extend(made.into_iter().map(|t| serde_json::to_value(t).unwrap_or(Value::Null)));
            }
            let mut failed = 0;
            for u in &x.update {
                match call(store, "update_ticket", u) {
                    Ok(r) => {
                        lines.push(text_of(&r));
                        if let Some(t) = serde_json::to_value(&r).ok().and_then(|v| v["structuredContent"].get("ticket").cloned()) {
                            tickets.push(t);
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        let key = u.get("ticket").and_then(|k| k.as_str()).unwrap_or("?");
                        lines.push(format!("Not changed: {key}: {e}"));
                    }
                }
            }
            if failed > 0 && tickets.is_empty() {
                return svc::user(lines.join("\n"));
            }
            ok_with(lines.join("\n"), json!({ "tickets": tickets }))
        }
        "export" => {
            let x: ExportArg2 = args(a)?;
            let default = if x.app.is_some() {
                "app"
            } else if x.plan.is_some() {
                "plan"
            } else {
                "all"
            };
            match x.what.as_deref().unwrap_or(default) {
                "plan" => {
                    let Some(plan) = &x.plan else { return svc::user("Give plan to export a plan.") };
                    call(store, "export_plan", &json!({ "plan": plan, "format": x.format }))
                }
                "app" => {
                    let Some(app) = &x.app else { return svc::user("Give app (id or title) to export a micro app.") };
                    call(store, "get_micro_app_source", &json!({ "app": app, "version": x.version }))
                }
                "all" => {
                    let v = store.read(|db| backup_json(db, x.include_app_source));
                    ok(serde_json::to_string_pretty(&v).map_err(anyhow::Error::from)?)
                }
                other => svc::user(format!("Unknown what \"{other}\". Use plan, app or all.")),
            }
        }
        "find" => {
            let x: FindArg = args(a)?;
            match x.query.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
                Some(q) => call(store, "search", &json!({ "query": q, "limit": x.limit })),
                None => call(store, "list_plans", &json!({ "includeArchived": x.include_archived })),
            }
        }
        "delete" => call(store, "delete_item", a),
        "ui_backup" => ok_with("Backup ready.", store.read(|db| backup_json(db, true))),

        // ---------------- older tool names (still accepted, not listed)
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
                        let mut v = views::plan_view(db, &db.plans[pi].id, focus)?;
                        if let View::Plan { tab, .. } = &mut v {
                            tab.clone_from(&x.tab);
                        }
                        v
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

// ------------------------------------------------------------------ logging

/// One log line per tool call. It holds the tool name, the result, the time and
/// the names of the arguments. It never holds argument values or user content:
/// text in quotes in an error message is replaced with "…".
pub fn log_line(name: &str, args: &Value, outcome: &svc::Result<CallToolResult>, took: std::time::Duration) -> String {
    use std::sync::LazyLock;
    static QUOTED: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#""[^"]*""#).unwrap());
    let keys = args.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")).unwrap_or_default();
    let ms = took.as_millis();
    match outcome {
        Ok(_) => format!("[chapter-view] tool={name} ok {ms}ms args=[{keys}]"),
        Err(e) => {
            let kind = if matches!(e, Error::Internal(_)) { "internal" } else { "user" };
            let msg = QUOTED.replace_all(&e.to_string(), "\"…\"").replace('\n', " ");
            format!("[chapter-view] tool={name} error={kind} {ms}ms args=[{keys}] msg={msg}")
        }
    }
}

// ------------------------------------------------------------------ handler

#[derive(Clone)]
pub struct ChapterView {
    /// The data of a server without login. `None` when each request must carry
    /// a signed-in user ([`crate::auth::Tenant`]) with their own data.
    store: Option<Arc<Store>>,
    tools: Arc<Vec<Tool>>,
}

impl ChapterView {
    /// One data file for all requests (stdio, or HTTP without login).
    pub fn new(store: Arc<Store>) -> Self {
        Self { store: Some(store), tools: Arc::new(tool_defs().iter().map(to_tool).collect()) }
    }

    /// HTTP with login: each request uses the data of its signed-in user.
    pub fn per_user() -> Self {
        Self { store: None, tools: Arc::new(tool_defs().iter().map(to_tool).collect()) }
    }

    fn store_for(&self, ctx: &RequestContext<RoleServer>) -> Result<Arc<Store>, ErrorData> {
        let tenant = ctx.extensions.get::<http::request::Parts>().and_then(|p| p.extensions.get::<crate::auth::Tenant>());
        match (tenant, &self.store) {
            (Some(t), _) => Ok(t.store.clone()),
            (None, Some(s)) => Ok(s.clone()),
            (None, None) => Err(ErrorData::invalid_request("Sign in first.", None)),
        }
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

    async fn call_tool(&self, request: CallToolRequestParams, context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        if !self.tools.iter().any(|t| t.name == request.name) && !LEGACY_TOOLS.contains(&request.name.as_ref()) {
            return Err(ErrorData::invalid_params(format!("Unknown tool: {}", request.name), None));
        }
        let a = Value::Object(request.arguments.unwrap_or_default());
        let started = std::time::Instant::now();
        let store = self.store_for(&context)?;
        let outcome = call(&store, &request.name, &a);
        eprintln!("{}", log_line(&request.name, &a, &outcome, started.elapsed()));
        let res = match outcome {
            Ok(r) => r,
            Err(e) => tool_result(e.to_string(), None, true),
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
