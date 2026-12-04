//! Domain operations. All MCP tools call these functions. They do not know about MCP.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::importers::{DraftChapter, detect_format, parse_plan_source};
use crate::model::*;
use crate::store::Store;

// ---------------------------------------------------------------- errors

#[derive(Debug)]
pub enum Error {
    /// A problem with the request. The message is shown to the model as is.
    User(String),
    Internal(anyhow::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::User(m) => f.write_str(m),
            Self::Internal(e) => write!(f, "Error: {e:#}"),
        }
    }
}

impl From<anyhow::Error> for Error {
    fn from(e: anyhow::Error) -> Self {
        Self::Internal(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn user<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error::User(msg.into()))
}

/// Deserialize a field that can be missing (None), null (Some(None)) or a value (Some(Some(v))).
pub fn double_option<'de, D, T>(d: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// A reference to a chapter or section: the schema allows a number (1 = first) or text.
#[derive(Deserialize)]
#[serde(untagged)]
enum RefValue {
    Num(i64),
    Text(String),
}

impl RefValue {
    fn into_string(self) -> String {
        match self {
            Self::Num(n) => n.to_string(),
            Self::Text(s) => s,
        }
    }
}

pub fn de_ref<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<String, D::Error> {
    RefValue::deserialize(d).map(RefValue::into_string)
}

pub fn de_opt_ref<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    Option::<RefValue>::deserialize(d).map(|o| o.map(RefValue::into_string))
}

pub fn de_refs<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    Option::<Vec<RefValue>>::deserialize(d).map(|o| o.unwrap_or_default().into_iter().map(RefValue::into_string).collect())
}

/// Like `double_option`, for a chapter reference: missing, null, a number or text.
pub fn de_double_opt_ref<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::<RefValue>::deserialize(d).map(|o| Some(o.map(RefValue::into_string)))
}

// ---------------------------------------------------------------- helpers

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn new_id(prefix: &str) -> String {
    let u = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}_{}", &u[..10])
}

const MAX_ACTIVITY: usize = 300;
const MAX_APP_BYTES: usize = 2_000_000;

pub fn default_columns() -> Vec<BoardColumn> {
    [("backlog", "Backlog", false), ("todo", "To Do", false), ("in_progress", "In Progress", false), ("review", "Review", false), ("done", "Done", true)]
        .into_iter()
        .map(|(id, name, done)| BoardColumn { id: id.into(), name: name.into(), done, wip_limit: None })
        .collect()
}

fn slug(s: &str) -> String {
    static NON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9]+").unwrap());
    let s = NON.replace_all(&s.to_lowercase(), "_").trim_matches('_').chars().take(40).collect::<String>();
    if s.is_empty() { "col".into() } else { s }
}

fn log(db: &mut Database, text: impl Into<String>, plan_id: Option<&str>) {
    db.activity.insert(0, Activity { at: now(), plan_id: plan_id.map(str::to_string), text: text.into() });
    db.activity.truncate(MAX_ACTIVITY);
}

fn lc(s: &str) -> String {
    s.trim().to_lowercase()
}

// ---------------------------------------------------------------- lookups

pub fn find_plan(db: &Database, r: &str) -> Result<usize> {
    let l = lc(r);
    if let Some(i) = db.plans.iter().position(|p| p.id == r || p.key.to_lowercase() == l || p.title.to_lowercase() == l) {
        return Ok(i);
    }
    let partial: Vec<usize> = db.plans.iter().enumerate().filter(|(_, p)| p.title.to_lowercase().contains(&l)).map(|(i, _)| i).collect();
    match partial.len() {
        1 => Ok(partial[0]),
        0 => user(format!("No plan matches \"{r}\". Use list_plans to see plan keys.")),
        _ => user(format!(
            "More than one plan matches \"{r}\": {}. Use the plan key.",
            partial.iter().map(|&i| format!("{} ({})", db.plans[i].key, db.plans[i].title)).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn ordered_chapter_idx(plan: &Plan) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..plan.chapters.len()).collect();
    idx.sort_by_key(|&i| plan.chapters[i].order);
    idx
}

pub fn find_chapter(plan: &Plan, r: &str) -> Result<usize> {
    let l = lc(r);
    if let Some(i) = plan.chapters.iter().position(|c| c.id == r) {
        return Ok(i);
    }
    if let Ok(n) = l.parse::<usize>() {
        if let Some(&i) = n.checked_sub(1).and_then(|k| ordered_chapter_idx(plan).get(k).copied()).as_ref() {
            return Ok(i);
        }
    }
    if let Some(i) = plan.chapters.iter().position(|c| c.title.to_lowercase() == l) {
        return Ok(i);
    }
    let partial: Vec<usize> = plan.chapters.iter().enumerate().filter(|(_, c)| c.title.to_lowercase().contains(&l)).map(|(i, _)| i).collect();
    match partial.len() {
        1 => Ok(partial[0]),
        0 => user(format!("No chapter in {} matches \"{r}\". Use a chapter number (1-{}), id or title.", plan.key, plan.chapters.len())),
        _ => user(format!("More than one chapter in {} matches \"{r}\". Use the chapter number.", plan.key)),
    }
}

pub fn find_ticket(db: &Database, r: &str) -> Result<usize> {
    let l = lc(r);
    db.tickets
        .iter()
        .position(|t| t.id == r || t.key.to_lowercase() == l)
        .map_or_else(|| user(format!("No ticket matches \"{r}\". Use a ticket key such as ABC-3.")), Ok)
}

pub fn find_app(db: &Database, r: &str) -> Result<usize> {
    let l = lc(r);
    if let Some(i) = db.apps.iter().position(|a| a.id == r || a.title.to_lowercase() == l) {
        return Ok(i);
    }
    let partial: Vec<usize> = db.apps.iter().enumerate().filter(|(_, a)| a.title.to_lowercase().contains(&l)).map(|(i, _)| i).collect();
    match partial.len() {
        1 => Ok(partial[0]),
        0 => user(format!("No micro app matches \"{r}\". Use show_library to find it.")),
        _ => user(format!("More than one micro app matches \"{r}\". Use the app id.")),
    }
}

/// Returns the column id.
pub fn find_column(plan: &Plan, r: &str) -> Result<String> {
    let l = lc(r);
    if let Some(c) = plan.columns.iter().find(|c| c.id == l || c.name.to_lowercase() == l || slug(&c.name) == slug(&l)) {
        return Ok(c.id.clone());
    }
    // Common synonyms.
    const SYN: &[(&str, &[&str])] = &[
        ("done", &["complete", "completed", "finished", "closed"]),
        ("in_progress", &["doing", "wip", "started", "in progress", "active"]),
        ("todo", &["to do", "to-do", "next", "ready"]),
        ("backlog", &["later", "icebox", "new"]),
        ("review", &["qa", "testing", "in review"]),
    ];
    for (id, words) in SYN {
        if words.contains(&l.as_str()) {
            if let Some(c) = plan.columns.iter().find(|c| c.id == *id) {
                return Ok(c.id.clone());
            }
        }
    }
    user(format!("No column \"{r}\" on the {} board. Columns: {}.", plan.key, plan.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")))
}

fn done_column(plan: &Plan) -> &BoardColumn {
    plan.columns.iter().find(|c| c.done).unwrap_or_else(|| plan.columns.last().unwrap())
}

fn is_done_status(plan: &Plan, status: &str) -> bool {
    plan.columns.iter().any(|c| c.id == status && c.done)
}

// ---------------------------------------------------------------- plans

fn make_key(db: &Database, title: &str, wanted: Option<&str>) -> String {
    const STOP: &[&str] = &["THE", "A", "AN", "OF", "AND", "TO", "FOR", "IN"];
    let mut base: String = wanted.unwrap_or("").to_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if base.is_empty() {
        let up: String = title.to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
        let words: Vec<&str> = up.split_whitespace().filter(|w| !STOP.contains(w)).collect();
        base = if words.len() >= 2 {
            words.iter().filter_map(|w| w.chars().next()).take(5).collect()
        } else {
            words.first().copied().unwrap_or("PLAN").chars().take(4).collect()
        };
    }
    if !base.starts_with(|c: char| c.is_ascii_alphabetic()) {
        base = format!("P{base}");
    }
    base = base.chars().take(8).collect();
    let mut key = base.clone();
    let mut n = 2;
    while db.plans.iter().any(|p| p.key == key) {
        key = format!("{base}{n}");
        n += 1;
    }
    key
}

fn dedupe_resources(rs: Vec<Resource>) -> Vec<Resource> {
    let mut out: Vec<Resource> = vec![];
    for r in rs {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

fn auto_status(ch: &mut Chapter) {
    if ch.status == ChapterStatus::Skipped || ch.sections.is_empty() {
        return;
    }
    let done = ch.sections.iter().filter(|s| s.done).count();
    ch.status = if done == 0 {
        if ch.status == ChapterStatus::InProgress { ChapterStatus::InProgress } else { ChapterStatus::NotStarted }
    } else if done == ch.sections.len() {
        ChapterStatus::Done
    } else {
        ChapterStatus::InProgress
    };
}

fn build_chapters(drafts: &[DraftChapter], start: usize) -> Vec<Chapter> {
    drafts
        .iter()
        .filter(|d| !d.title.trim().is_empty())
        .enumerate()
        .map(|(i, d)| {
            let sections = d
                .sections
                .iter()
                .filter(|s| !s.title().trim().is_empty())
                .map(|s| Section { id: new_id("sec"), title: s.title().trim().to_string(), done: s.done() })
                .collect();
            let mut ch = Chapter {
                id: new_id("ch"),
                title: d.title.trim().to_string(),
                summary: d.summary.clone().unwrap_or_default().trim().to_string(),
                order: start + i,
                status: ChapterStatus::NotStarted,
                sections,
                notes: String::new(),
                resources: dedupe_resources(d.resources.clone()),
            };
            auto_status(&mut ch);
            ch
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnInput {
    pub name: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub wip_limit: Option<u32>,
    #[serde(skip)]
    pub id: Option<String>,
}

fn normalise_columns(cols: &[ColumnInput]) -> Vec<BoardColumn> {
    let mut out: Vec<BoardColumn> = vec![];
    for c in cols {
        let mut id = c.id.clone().unwrap_or_else(|| slug(&c.name));
        while out.iter().any(|o| o.id == id) {
            id = format!("{id}_2");
        }
        out.push(BoardColumn { id, name: c.name.trim().to_string(), done: c.done, wip_limit: c.wip_limit.filter(|w| *w > 0) });
    }
    if !out.iter().any(|c| c.done) {
        if let Some(last) = out.last_mut() {
            last.done = true;
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TicketMode {
    #[default]
    None,
    Chapters,
    Sections,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePlanInput {
    pub title: Option<String>,
    pub kind: Option<PlanKind>,
    pub description: Option<String>,
    pub format: Option<SourceFormat>,
    pub source: Option<String>,
    #[serde(default)]
    pub chapters: Vec<DraftChapter>,
    pub key: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub create_tickets: TicketMode,
    #[serde(default)]
    pub columns: Vec<ColumnInput>,
}

/// Study plans have no board, so tickets are refused. Old study plans may still
/// hold tickets from before; they are kept and show again if the plan becomes a project.
const STUDY_NO_TICKETS: &str = "Study plans have no board, so they have no tickets. To track work as tickets, make it a project plan (kind: \"project\").";

pub fn create_plan(store: &Store, input: CreatePlanInput) -> Result<(Plan, Vec<Ticket>)> {
    if input.create_tickets != TicketMode::None && input.kind.unwrap_or_default() == PlanKind::Study {
        return user(format!("{STUDY_NO_TICKETS} Or leave createTickets out."));
    }
    let source = input.source.as_deref().filter(|s| !s.trim().is_empty());
    if source.is_none() && input.chapters.is_empty() {
        return user("Give the plan as `source` text (markdown, outline or JSON) or as a `chapters` list.");
    }
    let (format, source_text, drafts, parsed_title, parsed_desc) = if let Some(src) = source {
        let format = match input.format {
            Some(f) if f != SourceFormat::Chapters => f,
            _ => detect_format(src),
        };
        let parsed = parse_plan_source(format, src).map_err(Error::User)?;
        (format, src.to_string(), parsed.chapters, parsed.title, parsed.description)
    } else {
        let chapters_json: Vec<Value> = input
            .chapters
            .iter()
            .map(|c| {
                json!({
                    "title": c.title, "summary": c.summary,
                    "sections": c.sections.iter().map(|s| json!({"title": s.title(), "done": s.done()})).collect::<Vec<_>>(),
                    "resources": c.resources,
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&json!({ "title": input.title, "chapters": chapters_json })).unwrap_or_default();
        (SourceFormat::Chapters, text, input.chapters.clone(), None, None)
    };
    if drafts.iter().all(|d| d.title.trim().is_empty()) {
        return user("No chapters were found in the plan. For markdown, use headings (## Chapter) for each chapter.");
    }

    store.mutate(|db| {
        let title = input.title.clone().or(parsed_title).unwrap_or_else(|| "Untitled plan".into()).trim().to_string();
        let columns = if input.columns.is_empty() { default_columns() } else { normalise_columns(&input.columns) };
        let plan = Plan {
            id: new_id("pl"),
            key: make_key(db, &title, input.key.as_deref()),
            title,
            kind: input.kind.unwrap_or_default(),
            description: input.description.clone().or(parsed_desc).unwrap_or_default().trim().to_string(),
            source: Some(PlanSource { format, text: source_text, imported_at: now() }),
            chapters: build_chapters(&drafts, 0),
            columns,
            tags: input.tags.clone(),
            archived: false,
            created_at: now(),
            updated_at: now(),
        };
        let kind_word = if plan.kind == PlanKind::Study { "study" } else { "project" };
        log(db, format!("Created {kind_word} plan {} \"{}\" with {} chapters", plan.key, plan.title, plan.chapters.len()), Some(&plan.id));
        db.plans.push(plan.clone());
        let pi = db.plans.len() - 1;

        let mut made = vec![];
        if input.create_tickets != TicketMode::None {
            let first = plan.columns.iter().find(|c| !c.done).unwrap_or(&plan.columns[0]).id.clone();
            let done_col = done_column(&plan).id.clone();
            for ch in &plan.chapters {
                if input.create_tickets == TicketMode::Chapters {
                    made.push(add_ticket(
                        db,
                        pi,
                        TicketInput {
                            title: ch.title.clone(),
                            description: Some(ch.summary.clone()),
                            chapter_id: Some(ch.id.clone()),
                            ticket_type: Some(TicketType::Story),
                            status: Some(if ch.status == ChapterStatus::Done { done_col.clone() } else { first.clone() }),
                            ..Default::default()
                        },
                    )?);
                } else {
                    for s in &ch.sections {
                        made.push(add_ticket(
                            db,
                            pi,
                            TicketInput {
                                title: s.title.clone(),
                                chapter_id: Some(ch.id.clone()),
                                section_id: Some(s.id.clone()),
                                ticket_type: Some(TicketType::Task),
                                status: Some(if s.done { done_col.clone() } else { first.clone() }),
                                ..Default::default()
                            },
                        )?);
                    }
                }
            }
            if !made.is_empty() {
                let mode = if input.create_tickets == TicketMode::Chapters { "chapters" } else { "sections" };
                log(db, format!("Created {} tickets from {mode}", made.len()), Some(&plan.id));
            }
        }
        Ok((plan, made))
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlanInput {
    pub plan: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub kind: Option<PlanKind>,
    pub tags: Option<Vec<String>>,
    pub archived: Option<bool>,
    #[serde(default)]
    pub add_chapters: Vec<DraftChapter>,
    #[serde(default, deserialize_with = "de_refs")]
    pub reorder: Vec<String>,
    #[serde(default)]
    pub columns: Vec<ColumnInput>,
}

/// Returns the plan and how many tickets moved because their column was removed.
pub fn update_plan(store: &Store, input: UpdatePlanInput) -> Result<(Plan, usize)> {
    store.mutate(|db| {
        let pi = find_plan(db, &input.plan)?;
        let mut moved = 0;
        let mut notes = vec![];
        {
            let plan = &mut db.plans[pi];
            if let Some(t) = &input.title {
                plan.title = t.clone();
            }
            if let Some(d) = &input.description {
                plan.description = d.clone();
            }
            if let Some(k) = input.kind {
                plan.kind = k;
            }
            if let Some(t) = &input.tags {
                plan.tags = t.clone();
            }
            if let Some(a) = input.archived {
                plan.archived = a;
            }
            if !input.add_chapters.is_empty() {
                let added = build_chapters(&input.add_chapters, plan.chapters.len());
                notes.push(format!("Added {} chapter(s) to {}", added.len(), plan.key));
                plan.chapters.extend(added);
            }
            if !input.reorder.is_empty() {
                let mut ordered: Vec<usize> = vec![];
                for r in &input.reorder {
                    let i = find_chapter(plan, r)?;
                    if !ordered.contains(&i) {
                        ordered.push(i);
                    }
                }
                let rest: Vec<usize> = ordered_chapter_idx(plan).into_iter().filter(|i| !ordered.contains(i)).collect();
                for (n, i) in ordered.into_iter().chain(rest).enumerate() {
                    plan.chapters[i].order = n;
                }
            }
            plan.updated_at = now();
        }
        if !input.columns.is_empty() {
            // Keep ids of columns with the same name so tickets stay in place.
            let old = db.plans[pi].columns.clone();
            let cols: Vec<ColumnInput> = input
                .columns
                .iter()
                .map(|c| ColumnInput {
                    id: old.iter().find(|o| o.name.eq_ignore_ascii_case(&c.name) || o.id == slug(&c.name)).map(|o| o.id.clone()),
                    ..c.clone()
                })
                .collect();
            let next = normalise_columns(&cols);
            let first = next[0].id.clone();
            let plan_id = db.plans[pi].id.clone();
            for t in db.tickets.iter_mut().filter(|t| t.plan_id == plan_id) {
                if !next.iter().any(|c| c.id == t.status) {
                    t.status = first.clone();
                    moved += 1;
                }
            }
            notes.push(format!("Board columns of {} set to: {}", db.plans[pi].key, next.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")));
            db.plans[pi].columns = next;
        }
        let pid = db.plans[pi].id.clone();
        for n in notes {
            log(db, n, Some(&pid));
        }
        Ok((db.plans[pi].clone(), moved))
    })
}

// ---------------------------------------------------------------- chapters

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChapterInput {
    pub plan: String,
    #[serde(deserialize_with = "de_ref")]
    pub chapter: String,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub status: Option<ChapterStatus>,
    pub notes: Option<String>,
    pub append_note: Option<String>,
    #[serde(default, deserialize_with = "de_refs")]
    pub complete_sections: Vec<String>,
    #[serde(default, deserialize_with = "de_refs")]
    pub reopen_sections: Vec<String>,
    #[serde(default)]
    pub add_sections: Vec<String>,
    #[serde(default)]
    pub add_resources: Vec<Resource>,
}

fn find_section(ch: &Chapter, r: &str) -> Result<usize> {
    let l = lc(r);
    ch.sections
        .iter()
        .position(|s| s.id == r)
        .or_else(|| l.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|&i| i < ch.sections.len()))
        .or_else(|| ch.sections.iter().position(|s| s.title.to_lowercase() == l))
        .or_else(|| ch.sections.iter().position(|s| s.title.to_lowercase().contains(&l)))
        .map_or_else(|| user(format!("No section \"{r}\" in chapter \"{}\".", ch.title)), Ok)
}

pub fn update_chapter(store: &Store, input: UpdateChapterInput) -> Result<(Plan, Chapter, Vec<String>)> {
    store.mutate(|db| {
        let pi = find_plan(db, &input.plan)?;
        let ci = find_chapter(&db.plans[pi], &input.chapter)?;
        let mut changes = vec![];
        let mut synced: Vec<(String, bool)> = vec![];
        {
            let ch = &mut db.plans[pi].chapters[ci];
            if let Some(t) = &input.title {
                ch.title = t.clone();
            }
            if let Some(s) = &input.summary {
                ch.summary = s.clone();
            }
            if let Some(n) = &input.notes {
                ch.notes = n.clone();
            }
            if let Some(n) = input.append_note.as_deref().filter(|n| !n.is_empty()) {
                ch.notes = if ch.notes.is_empty() { n.to_string() } else { format!("{}\n\n{n}", ch.notes) };
            }
            for t in &input.add_sections {
                ch.sections.push(Section { id: new_id("sec"), title: t.clone(), done: false });
            }
            if !input.add_resources.is_empty() {
                let mut all = ch.resources.clone();
                all.extend(input.add_resources.iter().cloned());
                ch.resources = dedupe_resources(all);
            }
            let mut set = |ch: &mut Chapter, r: &str, done: bool| -> Result<()> {
                let si = find_section(ch, r)?;
                let s = &mut ch.sections[si];
                if s.done != done {
                    s.done = done;
                    changes.push(format!("{} \"{}\"", if done { "completed" } else { "reopened" }, s.title));
                    synced.push((s.id.clone(), done));
                }
                Ok(())
            };
            for r in &input.complete_sections {
                set(ch, r, true)?;
            }
            for r in &input.reopen_sections {
                set(ch, r, false)?;
            }
            if let Some(st) = input.status {
                if st == ChapterStatus::Done {
                    let ids: Vec<String> = ch.sections.iter().filter(|s| !s.done).map(|s| s.id.clone()).collect();
                    for id in ids {
                        set(ch, &id, true)?;
                    }
                }
                if ch.status != st {
                    changes.push(format!("status {} → {}", ch.status.as_str(), st.as_str()));
                }
                ch.status = st;
            } else {
                let before = ch.status;
                auto_status(ch);
                if before != ch.status {
                    changes.push(format!("status {} → {}", before.as_str(), ch.status.as_str()));
                }
            }
        }
        for (sid, done) in synced {
            sync_ticket_from_section(db, pi, &sid, done);
        }
        db.plans[pi].updated_at = now();
        if !changes.is_empty() {
            let (key, title, pid) = (db.plans[pi].key.clone(), db.plans[pi].chapters[ci].title.clone(), db.plans[pi].id.clone());
            log(db, format!("{key} · {title}: {}", changes.join(", ")), Some(&pid));
        }
        Ok((db.plans[pi].clone(), db.plans[pi].chapters[ci].clone(), changes))
    })
}

fn sync_ticket_from_section(db: &mut Database, pi: usize, section_id: &str, done: bool) {
    let Some(ti) = db.tickets.iter().position(|t| t.section_id.as_deref() == Some(section_id)) else { return };
    let plan = &db.plans[pi];
    let in_done = is_done_status(plan, &db.tickets[ti].status);
    if done && !in_done {
        let to = done_column(plan).id.clone();
        change_ticket_status(db, ti, &to);
    } else if !done && in_done {
        let to = plan.columns.iter().find(|c| c.id == "in_progress").or_else(|| plan.columns.iter().find(|c| !c.done)).map(|c| c.id.clone());
        if let Some(to) = to {
            change_ticket_status(db, ti, &to);
        }
    }
}

fn sync_section_from_ticket(db: &mut Database, pi: usize, ti: usize) {
    let Some(sid) = db.tickets[ti].section_id.clone() else { return };
    let done = is_done_status(&db.plans[pi], &db.tickets[ti].status);
    for ch in db.plans[pi].chapters.iter_mut() {
        if let Some(s) = ch.sections.iter_mut().find(|s| s.id == sid) {
            s.done = done;
            auto_status(ch);
            return;
        }
    }
}

// ---------------------------------------------------------------- tickets

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketInput {
    pub title: String,
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub ticket_type: Option<TicketType>,
    pub priority: Option<TicketPriority>,
    pub status: Option<String>,
    #[serde(default, deserialize_with = "de_opt_ref")]
    pub chapter: Option<String>,
    pub points: Option<f64>,
    #[serde(default)]
    pub labels: Vec<String>,
    pub due: Option<String>,
    #[serde(skip)]
    pub chapter_id: Option<String>,
    #[serde(skip)]
    pub section_id: Option<String>,
}

fn next_rank(db: &Database, plan_id: &str, status: &str) -> i64 {
    db.tickets.iter().filter(|t| t.plan_id == plan_id && t.status == status).map(|t| t.rank + 1).max().unwrap_or(0)
}

fn add_ticket(db: &mut Database, pi: usize, input: TicketInput) -> Result<Ticket> {
    if input.title.trim().is_empty() {
        return user("A ticket needs a title.");
    }
    let plan = &db.plans[pi];
    let status = match &input.status {
        Some(s) => find_column(plan, s)?,
        None => plan.columns.iter().find(|c| c.id == "todo").unwrap_or(&plan.columns[0]).id.clone(),
    };
    let chapter_id = match (&input.chapter_id, &input.chapter) {
        (Some(id), _) => Some(id.clone()),
        (None, Some(c)) => Some(plan.chapters[find_chapter(plan, c)?].id.clone()),
        _ => None,
    };
    let (plan_id, key) = (plan.id.clone(), plan.key.clone());
    let n = db.counters.entry(key.clone()).or_insert(0);
    *n += 1;
    let t = Ticket {
        id: new_id("tk"),
        key: format!("{key}-{n}"),
        rank: next_rank(db, &plan_id, &status),
        plan_id,
        chapter_id,
        section_id: input.section_id,
        title: input.title.trim().to_string(),
        description: input.description.unwrap_or_default().trim().to_string(),
        status,
        ticket_type: input.ticket_type.unwrap_or_default(),
        priority: input.priority.unwrap_or_default(),
        points: input.points,
        labels: input.labels,
        due: input.due,
        created_at: now(),
        updated_at: now(),
        history: vec![],
    };
    db.tickets.push(t.clone());
    Ok(t)
}

pub fn create_tickets(store: &Store, plan_ref: &str, tickets: Vec<TicketInput>) -> Result<(Plan, Vec<Ticket>)> {
    if tickets.is_empty() {
        return user("Give at least one ticket.");
    }
    store.mutate(|db| {
        let pi = find_plan(db, plan_ref)?;
        if db.plans[pi].kind == PlanKind::Study {
            return user(format!("{} is a study plan. {STUDY_NO_TICKETS} To change it: save_plan with plan and kind.", db.plans[pi].key));
        }
        let made = tickets.into_iter().map(|t| add_ticket(db, pi, t)).collect::<Result<Vec<_>>>()?;
        db.plans[pi].updated_at = now();
        let pid = db.plans[pi].id.clone();
        log(db, format!("Created {}", made.iter().map(|t| t.key.as_str()).collect::<Vec<_>>().join(", ")), Some(&pid));
        Ok((db.plans[pi].clone(), made))
    })
}

fn change_ticket_status(db: &mut Database, ti: usize, status: &str) {
    if db.tickets[ti].status == status {
        return;
    }
    let rank = next_rank(db, &db.tickets[ti].plan_id.clone(), status);
    let t = &mut db.tickets[ti];
    t.history.push(TicketChange { at: now(), field: "status".into(), from: json!(t.status), to: json!(status) });
    t.status = status.to_string();
    t.rank = rank;
    t.updated_at = now();
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTicketInput {
    pub ticket: String,
    pub status: Option<String>,
    pub position: Option<usize>,
    pub title: Option<String>,
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub ticket_type: Option<TicketType>,
    pub priority: Option<TicketPriority>,
    #[serde(default, deserialize_with = "de_double_opt_ref")]
    pub chapter: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub points: Option<Option<f64>>,
    pub labels: Option<Vec<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub due: Option<Option<String>>,
}

pub struct TicketUpdate {
    pub plan: Plan,
    pub ticket: Ticket,
    pub warning: Option<String>,
}

pub fn update_ticket(store: &Store, input: UpdateTicketInput) -> Result<TicketUpdate> {
    store.mutate(|db| {
        let ti = find_ticket(db, &input.ticket)?;
        let pi = db.plans.iter().position(|p| p.id == db.tickets[ti].plan_id).ok_or_else(|| Error::User("The ticket's plan is missing.".into()))?;
        let chapter_id = match &input.chapter {
            Some(Some(c)) => Some(Some(db.plans[pi].chapters[find_chapter(&db.plans[pi], c)?].id.clone())),
            Some(None) => Some(None),
            None => None,
        };
        {
            let t = &mut db.tickets[ti];
            fn track<T: Serialize + PartialEq>(t: &mut Vec<TicketChange>, field: &str, cur: &mut T, v: T) {
                if *cur != v {
                    t.push(TicketChange { at: now(), field: field.into(), from: json!(cur), to: json!(v) });
                    *cur = v;
                }
            }
            let h = &mut t.history;
            if let Some(v) = input.title.clone() {
                track(h, "title", &mut t.title, v);
            }
            if let Some(v) = input.description.clone() {
                track(h, "description", &mut t.description, v);
            }
            if let Some(v) = input.ticket_type {
                track(h, "type", &mut t.ticket_type, v);
            }
            if let Some(v) = input.priority {
                track(h, "priority", &mut t.priority, v);
            }
            if let Some(v) = input.points {
                track(h, "points", &mut t.points, v);
            }
            if let Some(v) = input.due.clone() {
                track(h, "due", &mut t.due, v);
            }
            if let Some(v) = chapter_id {
                track(h, "chapterId", &mut t.chapter_id, v);
            }
            if let Some(v) = input.labels.clone() {
                t.labels = v;
            }
            t.updated_at = now();
        }
        let mut warning = None;
        if input.status.is_some() || input.position.is_some() {
            let to = match &input.status {
                Some(s) => find_column(&db.plans[pi], s)?,
                None => db.tickets[ti].status.clone(),
            };
            let from = db.tickets[ti].status.clone();
            if to != from {
                change_ticket_status(db, ti, &to);
                sync_section_from_ticket(db, pi, ti);
            }
            // Re-rank the lane with the ticket at the wanted position.
            let plan_id = db.plans[pi].id.clone();
            let tid = db.tickets[ti].id.clone();
            let mut lane: Vec<usize> = (0..db.tickets.len()).filter(|&i| db.tickets[i].plan_id == plan_id && db.tickets[i].status == to && i != ti).collect();
            lane.sort_by_key(|&i| db.tickets[i].rank);
            let pos = input.position.unwrap_or(lane.len()).min(lane.len());
            lane.insert(pos, ti);
            for (r, &i) in lane.iter().enumerate() {
                db.tickets[i].rank = r as i64;
            }
            let col = db.plans[pi].columns.iter().find(|c| c.id == to).cloned().unwrap();
            if let Some(w) = col.wip_limit.filter(|w| lane.len() > *w as usize) {
                warning = Some(format!("WIP limit of {w} is passed in {}.", col.name));
            }
            if to != from {
                let from_name = db.plans[pi].columns.iter().find(|c| c.id == from).map(|c| c.name.clone()).unwrap_or(from);
                let key = db.tickets[ti].key.clone();
                log(db, format!("{key} moved {from_name} → {}", col.name), Some(&plan_id));
            }
            let _ = tid;
        }
        db.plans[pi].updated_at = now();
        Ok(TicketUpdate { plan: db.plans[pi].clone(), ticket: db.tickets[ti].clone(), warning })
    })
}

// ---------------------------------------------------------------- micro apps

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAppInput {
    pub content: String,
    pub app: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub format: Option<MicroAppFormat>,
    pub plan: Option<String>,
    #[serde(default, deserialize_with = "de_opt_ref")]
    pub chapter: Option<String>,
    pub ticket: Option<String>,
    pub tags: Option<Vec<String>>,
    pub note: Option<String>,
    pub pinned: Option<bool>,
}

pub fn guess_app_format(content: &str) -> MicroAppFormat {
    static SVG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^<svg[\s>]").unwrap());
    static HTML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(<!doctype html|<html|<head|<body|<div|<style|<script|<main|<section|<canvas)").unwrap());
    static MERMAID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(graph|flowchart|sequenceDiagram|classDiagram|stateDiagram|erDiagram|gantt|pie|mindmap|timeline|journey)\b").unwrap());
    static REACT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?m)(^\s*import\s.+from\s+['"]react['"]|export\s+default\s+function|const\s+\w+\s*=\s*\(\)\s*=>\s*[({<]|useState\()"#).unwrap()
    });
    let t = content.trim();
    if SVG.is_match(t) {
        MicroAppFormat::Svg
    } else if HTML.is_match(t) {
        MicroAppFormat::Html
    } else if MERMAID.is_match(t) {
        MicroAppFormat::Mermaid
    } else if REACT.is_match(t) {
        MicroAppFormat::React
    } else if (t.starts_with('{') || t.starts_with('[')) && serde_json::from_str::<Value>(t).is_ok() {
        MicroAppFormat::Json
    } else {
        MicroAppFormat::Markdown
    }
}

/// Returns (app, created, version).
pub fn save_micro_app(store: &Store, input: SaveAppInput) -> Result<(MicroApp, bool, u32)> {
    if input.content.trim().is_empty() {
        return user("Micro app content is empty.");
    }
    if input.content.len() > MAX_APP_BYTES {
        return user(format!("Micro app content is larger than {} MB.", MAX_APP_BYTES / 1_000_000));
    }
    store.mutate(|db| {
        let pi = input.plan.as_deref().map(|p| find_plan(db, p)).transpose()?;
        let chapter_id = match (pi, &input.chapter) {
            (Some(pi), Some(c)) => Some(db.plans[pi].chapters[find_chapter(&db.plans[pi], c)?].id.clone()),
            (None, Some(_)) => return user("Give `plan` to link a micro app to a chapter."),
            _ => None,
        };
        let ticket = input.ticket.as_deref().map(|t| find_ticket(db, t).map(|i| db.tickets[i].clone())).transpose()?;
        let plan_id = pi.map(|i| db.plans[i].id.clone()).or_else(|| ticket.as_ref().map(|t| t.plan_id.clone()));

        if let Some(r) = &input.app {
            let ai = find_app(db, r)?;
            let a = &mut db.apps[ai];
            let version = a.latest().version + 1;
            a.versions.push(MicroAppVersion { version, content: input.content.clone(), note: input.note.clone().unwrap_or_default(), created_at: now() });
            if let Some(t) = input.title.as_deref().filter(|t| !t.trim().is_empty()) {
                a.title = t.trim().to_string();
            }
            if let Some(d) = &input.description {
                a.description = d.clone();
            }
            if let Some(f) = input.format {
                a.format = f;
            }
            if let Some(t) = &input.tags {
                a.tags = t.clone();
            }
            if let Some(p) = input.pinned {
                a.pinned = p;
            }
            if plan_id.is_some() {
                a.plan_id = plan_id;
            }
            if chapter_id.is_some() {
                a.chapter_id = chapter_id;
            }
            if let Some(t) = &ticket {
                a.ticket_key = Some(t.key.clone());
            }
            a.updated_at = now();
            let a = a.clone();
            log(db, format!("Saved version {version} of micro app \"{}\"", a.title), a.plan_id.as_deref());
            return Ok((a, false, version));
        }
        let Some(title) = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) else {
            return user("A new micro app needs a title.");
        };
        let app = MicroApp {
            id: new_id("app"),
            title: title.to_string(),
            description: input.description.clone().unwrap_or_default().trim().to_string(),
            format: input.format.unwrap_or_else(|| guess_app_format(&input.content)),
            plan_id: plan_id.clone(),
            chapter_id: chapter_id.or_else(|| ticket.as_ref().and_then(|t| t.chapter_id.clone())),
            ticket_key: ticket.map(|t| t.key),
            tags: input.tags.clone().unwrap_or_default(),
            pinned: input.pinned.unwrap_or(false),
            versions: vec![MicroAppVersion {
                version: 1,
                content: input.content.clone(),
                note: input.note.clone().unwrap_or_else(|| "First version".into()),
                created_at: now(),
            }],
            created_at: now(),
            updated_at: now(),
        };
        log(db, format!("Saved micro app \"{}\" ({})", app.title, app.format.as_str()), plan_id.as_deref());
        db.apps.push(app.clone());
        Ok((app, true, 1))
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMetaPatch {
    pub app: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    pub pinned: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub plan: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub chapter: Option<Option<String>>,
}

pub fn update_micro_app_meta(store: &Store, patch: AppMetaPatch) -> Result<MicroApp> {
    store.mutate(|db| {
        let ai = find_app(db, &patch.app)?;
        let plan_idx = match &patch.plan {
            Some(Some(p)) => Some(Some(find_plan(db, p)?)),
            Some(None) => Some(None),
            None => None,
        };
        let a = &mut db.apps[ai];
        if let Some(t) = patch.title.as_deref().filter(|t| !t.trim().is_empty()) {
            a.title = t.trim().to_string();
        }
        if let Some(d) = &patch.description {
            a.description = d.clone();
        }
        if let Some(t) = &patch.tags {
            a.tags = t.clone();
        }
        if let Some(p) = patch.pinned {
            a.pinned = p;
        }
        match plan_idx {
            Some(None) => {
                a.plan_id = None;
                a.chapter_id = None;
            }
            Some(Some(pi)) => a.plan_id = Some(db.plans[pi].id.clone()),
            None => {}
        }
        match &patch.chapter {
            Some(None) => a.chapter_id = None,
            Some(Some(c)) => {
                let Some(pid) = a.plan_id.clone() else { return user("Link the micro app to a plan before you link it to a chapter.") };
                let plan = db.plans.iter().find(|p| p.id == pid).ok_or_else(|| Error::User("The micro app's plan is missing.".into()))?;
                a.chapter_id = Some(plan.chapters[find_chapter(plan, c)?].id.clone());
            }
            None => {}
        }
        a.updated_at = now();
        Ok(a.clone())
    })
}

// ---------------------------------------------------------------- sessions

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInput {
    pub plan: String,
    #[serde(default, deserialize_with = "de_opt_ref")]
    pub chapter: Option<String>,
    pub minutes: f64,
    pub note: Option<String>,
}

pub fn log_session(store: &Store, input: SessionInput) -> Result<(Plan, Option<Chapter>, StudySession, u32)> {
    if input.minutes.is_nan() || input.minutes <= 0.0 {
        return user("Minutes must be more than 0.");
    }
    store.mutate(|db| {
        let pi = find_plan(db, &input.plan)?;
        let ci = input.chapter.as_deref().map(|c| find_chapter(&db.plans[pi], c)).transpose()?;
        let plan_id = db.plans[pi].id.clone();
        let s = StudySession {
            id: new_id("ss"),
            plan_id: plan_id.clone(),
            chapter_id: ci.map(|ci| db.plans[pi].chapters[ci].id.clone()),
            minutes: input.minutes.round().max(1.0) as u32,
            note: input.note.clone().unwrap_or_default(),
            at: now(),
        };
        db.sessions.push(s.clone());
        if let Some(ci) = ci {
            let ch = &mut db.plans[pi].chapters[ci];
            if ch.status == ChapterStatus::NotStarted {
                ch.status = ChapterStatus::InProgress;
            }
        }
        db.plans[pi].updated_at = now();
        let label = format!("{}{}", db.plans[pi].key, ci.map(|ci| format!(" · {}", db.plans[pi].chapters[ci].title)).unwrap_or_default());
        log(db, format!("Logged {} min on {label}", s.minutes), Some(&plan_id));
        let total = db.sessions.iter().filter(|x| x.plan_id == plan_id).map(|x| x.minutes).sum();
        Ok((db.plans[pi].clone(), ci.map(|ci| db.plans[pi].chapters[ci].clone()), s, total))
    })
}

// ---------------------------------------------------------------- delete

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteKind {
    Plan,
    Chapter,
    Ticket,
    MicroApp,
}

pub fn delete_item(store: &Store, kind: DeleteKind, r: &str, plan_ref: Option<&str>) -> Result<String> {
    store.mutate(|db| match kind {
        DeleteKind::Plan => {
            let pi = find_plan(db, r)?;
            let plan = db.plans.remove(pi);
            let n = db.tickets.iter().filter(|t| t.plan_id == plan.id).count();
            db.tickets.retain(|t| t.plan_id != plan.id);
            db.sessions.retain(|s| s.plan_id != plan.id);
            for a in db.apps.iter_mut().filter(|a| a.plan_id.as_deref() == Some(&plan.id)) {
                a.plan_id = None;
                a.chapter_id = None;
            }
            log(db, format!("Deleted plan {} \"{}\" and {n} tickets", plan.key, plan.title), None);
            Ok(format!("Deleted plan {} \"{}\" and its {n} tickets. Its micro apps stay in the library.", plan.key, plan.title))
        }
        DeleteKind::Chapter => {
            let Some(pr) = plan_ref else { return user("Give `plan` to delete a chapter.") };
            let pi = find_plan(db, pr)?;
            let ci = find_chapter(&db.plans[pi], r)?;
            let ch = db.plans[pi].chapters.remove(ci);
            let order = ordered_chapter_idx(&db.plans[pi]);
            for (n, i) in order.into_iter().enumerate() {
                db.plans[pi].chapters[i].order = n;
            }
            for t in db.tickets.iter_mut().filter(|t| t.chapter_id.as_deref() == Some(&ch.id)) {
                t.chapter_id = None;
                t.section_id = None;
            }
            for a in db.apps.iter_mut().filter(|a| a.chapter_id.as_deref() == Some(&ch.id)) {
                a.chapter_id = None;
            }
            let (key, pid) = (db.plans[pi].key.clone(), db.plans[pi].id.clone());
            log(db, format!("Deleted chapter \"{}\" from {key}", ch.title), Some(&pid));
            Ok(format!("Deleted chapter \"{}\" from {key}. Its tickets stay on the board.", ch.title))
        }
        DeleteKind::Ticket => {
            let ti = find_ticket(db, r)?;
            let t = db.tickets.remove(ti);
            log(db, format!("Deleted ticket {}", t.key), Some(&t.plan_id));
            Ok(format!("Deleted ticket {} \"{}\".", t.key, t.title))
        }
        DeleteKind::MicroApp => {
            let ai = find_app(db, r)?;
            let a = db.apps.remove(ai);
            log(db, format!("Deleted micro app \"{}\"", a.title), a.plan_id.as_deref());
            Ok(format!("Deleted micro app \"{}\" and its {} version(s).", a.title, a.versions.len()))
        }
    })
}

// ---------------------------------------------------------------- search

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

pub fn search(db: &Database, query: &str, limit: usize) -> Vec<SearchHit> {
    let q = lc(query);
    if q.is_empty() {
        return vec![];
    }
    let has = |xs: &[&str]| xs.iter().any(|x| x.to_lowercase().contains(&q));
    let mut hits = vec![];
    for p in &db.plans {
        let mut fields = vec![p.title.as_str(), p.description.as_str(), p.key.as_str()];
        fields.extend(p.tags.iter().map(String::as_str));
        if has(&fields) {
            hits.push(SearchHit { kind: "plan", id: p.id.clone(), label: format!("{} {}", p.key, p.title), plan: Some(p.key.clone()) });
        }
        for c in &p.chapters {
            if has(&[&c.title, &c.summary, &c.notes]) {
                hits.push(SearchHit { kind: "chapter", id: c.id.clone(), label: c.title.clone(), plan: Some(p.key.clone()) });
            }
            for s in &c.sections {
                if has(&[&s.title]) {
                    hits.push(SearchHit { kind: "section", id: s.id.clone(), label: format!("{} › {}", c.title, s.title), plan: Some(p.key.clone()) });
                }
            }
        }
    }
    for t in &db.tickets {
        let mut fields = vec![t.title.as_str(), t.description.as_str(), t.key.as_str()];
        fields.extend(t.labels.iter().map(String::as_str));
        if has(&fields) {
            hits.push(SearchHit {
                kind: "ticket",
                id: t.id.clone(),
                label: format!("{} {}", t.key, t.title),
                plan: t.key.split('-').next().map(str::to_string),
            });
        }
    }
    for a in &db.apps {
        let mut fields = vec![a.title.as_str(), a.description.as_str()];
        fields.extend(a.tags.iter().map(String::as_str));
        if has(&fields) {
            hits.push(SearchHit { kind: "micro_app", id: a.id.clone(), label: a.title.clone(), plan: None });
        }
    }
    hits.truncate(limit);
    hits
}
