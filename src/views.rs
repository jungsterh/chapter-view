//! Build the view models that the UI renders (sent as `structuredContent`),
//! the text summaries for the model, and plan export (markdown / json).

use serde_json::{Value, json};

use crate::model::*;
use crate::service::{Result, find_app, find_plan, user};

pub fn chapter_progress(ch: &Chapter) -> Progress {
    if ch.status == ChapterStatus::Skipped {
        return Progress::new(0, 0);
    }
    if !ch.sections.is_empty() {
        return Progress::new(ch.sections.iter().filter(|s| s.done).count(), ch.sections.len());
    }
    Progress::new(usize::from(ch.status == ChapterStatus::Done), 1)
}

/// Each chapter counts as 1. A chapter with sections counts as a fraction.
pub fn plan_chapter_progress(plan: &Plan) -> Progress {
    let active: Vec<&Chapter> = plan.chapters.iter().filter(|c| c.status != ChapterStatus::Skipped).collect();
    let sum: f64 = active.iter().map(|c| chapter_progress(c).ratio).sum();
    let done = active.iter().filter(|c| c.status == ChapterStatus::Done).count();
    Progress { done, total: active.len(), ratio: if active.is_empty() { 0.0 } else { sum / active.len() as f64 } }
}

fn done_cols(plan: &Plan) -> Vec<&str> {
    plan.columns.iter().filter(|c| c.done).map(|c| c.id.as_str()).collect()
}

pub fn plan_ticket_progress(db: &Database, plan: &Plan) -> Progress {
    let dc = done_cols(plan);
    let ts: Vec<&Ticket> = db.tickets.iter().filter(|t| t.plan_id == plan.id).collect();
    Progress::new(ts.iter().filter(|t| dc.contains(&t.status.as_str())).count(), ts.len())
}

fn sorted_chapters(plan: &Plan) -> Vec<&Chapter> {
    let mut v: Vec<&Chapter> = plan.chapters.iter().collect();
    v.sort_by_key(|c| c.order);
    v
}

pub fn summarize_plan(db: &Database, plan: &Plan) -> PlanSummary {
    let ordered = sorted_chapters(plan);
    let current = ordered.iter().find(|c| c.status == ChapterStatus::InProgress).or_else(|| ordered.iter().find(|c| c.status == ChapterStatus::NotStarted));
    PlanSummary {
        id: plan.id.clone(),
        key: plan.key.clone(),
        title: plan.title.clone(),
        kind: plan.kind,
        description: plan.description.clone(),
        chapter_count: plan.chapters.len(),
        chapter_progress: plan_chapter_progress(plan),
        ticket_progress: plan_ticket_progress(db, plan),
        app_count: db.apps.iter().filter(|a| a.plan_id.as_deref() == Some(&plan.id)).count(),
        minutes: db.sessions.iter().filter(|s| s.plan_id == plan.id).map(|s| s.minutes).sum(),
        current_chapter: current.map(|c| IdTitle { id: c.id.clone(), title: c.title.clone() }),
        updated_at: plan.updated_at.clone(),
        archived: plan.archived,
    }
}

pub fn summarize_app(db: &Database, a: &MicroApp) -> MicroAppSummary {
    let plan = a.plan_id.as_ref().and_then(|id| db.plans.iter().find(|p| &p.id == id));
    MicroAppSummary {
        id: a.id.clone(),
        title: a.title.clone(),
        description: a.description.clone(),
        format: a.format,
        plan_id: a.plan_id.clone(),
        plan_key: plan.map(|p| p.key.clone()),
        chapter_id: a.chapter_id.clone(),
        chapter_title: plan.and_then(|p| p.chapters.iter().find(|c| Some(&c.id) == a.chapter_id.as_ref())).map(|c| c.title.clone()),
        ticket_key: a.ticket_key.clone(),
        tags: a.tags.clone(),
        pinned: a.pinned,
        latest_version: a.latest().version,
        updated_at: a.updated_at.clone(),
    }
}

fn plan_refs(db: &Database) -> Vec<PlanRef> {
    db.plans.iter().filter(|p| !p.archived).map(|p| PlanRef { id: p.id.clone(), key: p.key.clone(), title: p.title.clone() }).collect()
}

fn apps_sorted(mut apps: Vec<&MicroApp>) -> Vec<&MicroApp> {
    apps.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated_at.cmp(&a.updated_at)));
    apps
}

pub fn dashboard_view(db: &Database, include_archived: bool) -> View {
    let mut plans: Vec<&Plan> = db.plans.iter().filter(|p| include_archived || !p.archived).collect();
    plans.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    View::Dashboard {
        plans: plans.into_iter().map(|p| summarize_plan(db, p)).collect(),
        recent_apps: apps_sorted(db.apps.iter().collect()).into_iter().take(12).map(|a| summarize_app(db, a)).collect(),
        activity: db.activity.iter().take(20).cloned().collect(),
    }
}

pub fn plan_view(db: &Database, plan_ref: &str, focus_chapter_id: Option<String>) -> Result<View> {
    let plan = &db.plans[find_plan(db, plan_ref)?];
    let dc = done_cols(plan);
    let tickets: Vec<&Ticket> = db.tickets.iter().filter(|t| t.plan_id == plan.id).collect();
    let sessions: Vec<&StudySession> = db.sessions.iter().filter(|s| s.plan_id == plan.id).collect();
    let apps: Vec<&MicroApp> = db.apps.iter().filter(|a| a.plan_id.as_deref() == Some(&plan.id)).collect();
    let chapters = sorted_chapters(plan)
        .into_iter()
        .map(|c| {
            let ct: Vec<&&Ticket> = tickets.iter().filter(|t| t.chapter_id.as_deref() == Some(&c.id)).collect();
            ChapterView {
                progress: chapter_progress(c),
                ticket_count: ct.len(),
                tickets_done: ct.iter().filter(|t| dc.contains(&t.status.as_str())).count(),
                app_ids: apps.iter().filter(|a| a.chapter_id.as_deref() == Some(&c.id)).map(|a| a.id.clone()).collect(),
                minutes: sessions.iter().filter(|s| s.chapter_id.as_deref() == Some(&c.id)).map(|s| s.minutes).sum(),
                chapter: c.clone(),
            }
        })
        .collect();
    let mut recent_sessions: Vec<StudySession> = sessions.iter().rev().take(30).map(|s| (*s).clone()).collect();
    recent_sessions.truncate(30);
    let mut by_recent = apps.clone();
    by_recent.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(View::Plan {
        plan: PlanDetail { summary: summarize_plan(db, plan), source: plan.source.clone(), tags: plan.tags.clone(), columns: plan.columns.clone() },
        chapters,
        sessions: recent_sessions,
        apps: by_recent.into_iter().map(|a| summarize_app(db, a)).collect(),
        focus_chapter_id,
        tab: None,
    })
}

/// The most recently changed active plan, if any.
pub fn latest_plan_id(db: &Database) -> Option<String> {
    let mut live: Vec<&Plan> = db.plans.iter().filter(|p| !p.archived).collect();
    live.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    live.first().map(|p| p.id.clone()).or_else(|| db.plans.first().map(|p| p.id.clone()))
}

pub fn board_view(db: &Database, plan_ref: Option<&str>, filter: Option<&str>) -> Result<View> {
    let plans = plan_refs(db);
    let pi = match plan_ref {
        Some(r) => find_plan(db, r)?,
        None => {
            // No plan given: show the most recently changed plan.
            let mut live: Vec<(usize, &Plan)> = db.plans.iter().enumerate().filter(|(_, p)| !p.archived).collect();
            live.sort_by(|a, b| b.1.updated_at.cmp(&a.1.updated_at));
            match live.first().map(|x| x.0).or(if db.plans.is_empty() { None } else { Some(0) }) {
                Some(i) => i,
                None => return Ok(View::Board { plans, plan: None, columns: vec![], tickets: vec![], filter: None }),
            }
        }
    };
    let plan = &db.plans[pi];
    let mut tickets: Vec<Ticket> = db.tickets.iter().filter(|t| t.plan_id == plan.id).cloned().collect();
    let filter = filter.map(str::trim).filter(|f| !f.is_empty());
    if let Some(f) = filter {
        let f = f.to_lowercase();
        tickets.retain(|t| {
            t.title.to_lowercase().contains(&f)
                || t.key.to_lowercase() == f
                || t.labels.iter().any(|l| l.to_lowercase() == f)
                || serde_json::to_value(t.ticket_type).ok().and_then(|v| v.as_str().map(|s| s == f)).unwrap_or(false)
                || serde_json::to_value(t.priority).ok().and_then(|v| v.as_str().map(|s| s == f)).unwrap_or(false)
                || t.chapter_id
                    .as_ref()
                    .and_then(|cid| plan.chapters.iter().find(|c| &c.id == cid))
                    .is_some_and(|c| c.title.to_lowercase().contains(&f) || c.id == f)
        });
    }
    tickets.sort_by_key(|t| t.rank);
    Ok(View::Board {
        plans,
        plan: Some(BoardPlan {
            id: plan.id.clone(),
            key: plan.key.clone(),
            title: plan.title.clone(),
            chapters: sorted_chapters(plan).into_iter().map(|c| IdTitle { id: c.id.clone(), title: c.title.clone() }).collect(),
        }),
        columns: plan.columns.clone(),
        tickets,
        filter: filter.map(str::to_string),
    })
}

#[derive(Debug, Default, Clone, serde::Deserialize)]
pub struct LibraryFilter {
    pub plan: Option<String>,
    pub query: Option<String>,
    pub format: Option<MicroAppFormat>,
    pub tag: Option<String>,
}

pub fn library_view(db: &Database, f: &LibraryFilter) -> Result<View> {
    let mut apps: Vec<&MicroApp> = db.apps.iter().collect();
    let mut plan_id = None;
    if let Some(p) = f.plan.as_deref().filter(|p| !p.is_empty()) {
        let id = db.plans[find_plan(db, p)?].id.clone();
        apps.retain(|a| a.plan_id.as_deref() == Some(&id));
        plan_id = Some(id);
    }
    if let Some(fmt) = f.format {
        apps.retain(|a| a.format == fmt);
    }
    if let Some(tag) = &f.tag {
        apps.retain(|a| a.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)));
    }
    let query = f.query.as_deref().map(str::trim).filter(|q| !q.is_empty());
    if let Some(q) = query {
        let q = q.to_lowercase();
        apps.retain(|a| {
            a.title.to_lowercase().contains(&q) || a.description.to_lowercase().contains(&q) || a.tags.iter().any(|t| t.to_lowercase().contains(&q))
        });
    }
    Ok(View::Library {
        plans: plan_refs(db),
        apps: apps_sorted(apps).into_iter().map(|a| summarize_app(db, a)).collect(),
        plan_id,
        query: query.map(str::to_string),
    })
}

pub fn micro_app_view(db: &Database, r: &str, version: Option<u32>, with_content: bool) -> Result<View> {
    let app = &db.apps[find_app(db, r)?];
    let v = match version {
        None => app.latest(),
        Some(n) => match app.versions.iter().find(|x| x.version == n) {
            Some(v) => v,
            None => {
                return user(format!(
                    "Micro app \"{}\" has no version {n}. Versions: {}.",
                    app.title,
                    app.versions.iter().map(|x| x.version.to_string()).collect::<Vec<_>>().join(", ")
                ));
            }
        },
    };
    let mut version = v.clone();
    if !with_content {
        version.content = String::new();
    }
    Ok(View::App {
        app: summarize_app(db, app),
        version,
        versions: app.versions.iter().map(|x| VersionInfo { version: x.version, note: x.note.clone(), created_at: x.created_at.clone() }).collect(),
        content_omitted: !with_content,
    })
}

// ---------------------------------------------------------------- text for the model

pub fn describe(view: &View) -> String {
    match view {
        View::Dashboard { plans, recent_apps, .. } => {
            if plans.is_empty() {
                return "No plans yet. Create one with create_plan.".into();
            }
            let lines: Vec<String> = plans
                .iter()
                .map(|p| {
                    format!(
                        "- {} \"{}\" ({}): chapters {} ({}/{} done), tickets {}/{} done, {} micro app(s){}",
                        p.key,
                        p.title,
                        if p.kind == PlanKind::Study { "study" } else { "project" },
                        p.chapter_progress.pct(),
                        p.chapter_progress.done,
                        p.chapter_progress.total,
                        p.ticket_progress.done,
                        p.ticket_progress.total,
                        p.app_count,
                        p.current_chapter.as_ref().map(|c| format!(", current chapter: {}", c.title)).unwrap_or_default()
                    )
                })
                .collect();
            let apps = if recent_apps.is_empty() {
                String::new()
            } else {
                format!("\nRecent micro apps: {}", recent_apps.iter().map(|a| format!("\"{}\" ({})", a.title, a.id)).collect::<Vec<_>>().join(", "))
            };
            format!("Plans:\n{}{apps}", lines.join("\n"))
        }
        View::Plan { plan, chapters, .. } => {
            let p = &plan.summary;
            let ch: Vec<String> = chapters
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    format!(
                        "{}. {} [{}] {}/{} sections, {}/{} tickets (id {})",
                        i + 1,
                        c.chapter.title,
                        c.chapter.status.as_str(),
                        c.progress.done,
                        c.progress.total,
                        c.tickets_done,
                        c.ticket_count,
                        c.chapter.id
                    )
                })
                .collect();
            format!(
                "Plan {} \"{}\". Progress {}. Tickets {}/{} done.\nChapters:\n{}",
                p.key,
                p.title,
                p.chapter_progress.pct(),
                p.ticket_progress.done,
                p.ticket_progress.total,
                ch.join("\n")
            )
        }
        View::Board { plan, columns, tickets, filter, .. } => {
            let Some(plan) = plan else { return "No plans yet, so the board is empty. Create one with create_plan.".into() };
            let cols: Vec<String> = columns
                .iter()
                .map(|c| {
                    let ts: Vec<String> = tickets.iter().filter(|t| t.status == c.id).map(|t| format!("{} {}", t.key, t.title)).collect();
                    format!("{} ({}): {}", c.name, ts.len(), if ts.is_empty() { "-".into() } else { ts.join("; ") })
                })
                .collect();
            format!("Board of {} \"{}\"{}.\n{}", plan.key, plan.title, filter.as_ref().map(|f| format!(" (filter: {f})")).unwrap_or_default(), cols.join("\n"))
        }
        View::Library { apps, .. } => {
            if apps.is_empty() {
                return "The micro app library is empty. Save one with save_micro_app.".into();
            }
            let lines: Vec<String> = apps
                .iter()
                .map(|a| {
                    format!(
                        "- \"{}\" {} v{}{}{} (id {})",
                        a.title,
                        a.format.as_str(),
                        a.latest_version,
                        a.plan_key.as_ref().map(|k| format!(" · {k}")).unwrap_or_default(),
                        a.chapter_title.as_ref().map(|c| format!(" › {c}")).unwrap_or_default(),
                        a.id
                    )
                })
                .collect();
            format!("Micro apps ({}):\n{}", apps.len(), lines.join("\n"))
        }
        View::App { app, version, versions, .. } => {
            format!("Micro app \"{}\" ({}, version {} of {}, id {}).", app.title, app.format.as_str(), version.version, versions.len(), app.id)
        }
    }
}

// ---------------------------------------------------------------- export

pub fn export_plan_markdown(db: &Database, plan_ref: &str, include_original: bool) -> Result<String> {
    let plan = &db.plans[find_plan(db, plan_ref)?];
    let s = summarize_plan(db, plan);
    let tickets: Vec<&Ticket> = db.tickets.iter().filter(|t| t.plan_id == plan.id).collect();
    let col_name = |id: &str| plan.columns.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| id.to_string());
    let mut out: Vec<String> = vec![];
    out.push(format!("# {}\n", plan.title));
    out.push(format!(
        "Key: {} · Kind: {} · Chapters: {} · Tickets: {}/{} done · Time: {} min\n",
        plan.key,
        if plan.kind == PlanKind::Study { "study" } else { "project" },
        s.chapter_progress.pct(),
        s.ticket_progress.done,
        s.ticket_progress.total,
        s.minutes
    ));
    if !plan.description.is_empty() {
        out.push(format!("{}\n", plan.description));
    }
    for c in sorted_chapters(plan) {
        out.push(format!("## {}. {}  _({}, {})_\n", c.order + 1, c.title, c.status.as_str().replace('_', " "), chapter_progress(c).pct()));
        if !c.summary.is_empty() {
            out.push(format!("{}\n", c.summary));
        }
        for sec in &c.sections {
            out.push(format!("- [{}] {}", if sec.done { "x" } else { " " }, sec.title));
        }
        if !c.sections.is_empty() {
            out.push(String::new());
        }
        if !c.resources.is_empty() {
            out.push("Resources:".into());
            for r in &c.resources {
                out.push(match &r.url {
                    Some(u) => format!("- [{}]({u})", r.title),
                    None => format!("- {}", r.title),
                });
            }
            out.push(String::new());
        }
        let ct: Vec<&&Ticket> = tickets.iter().filter(|t| t.chapter_id.as_deref() == Some(&c.id)).collect();
        if !ct.is_empty() {
            out.push("Tickets:".into());
            for t in ct {
                out.push(format!("- {} [{}] {}", t.key, col_name(&t.status), t.title));
            }
            out.push(String::new());
        }
        if !c.notes.is_empty() {
            out.push(format!("Notes:\n\n{}\n", c.notes));
        }
    }
    let loose: Vec<&&Ticket> = tickets.iter().filter(|t| t.chapter_id.is_none()).collect();
    if !loose.is_empty() {
        out.push("## Other tickets\n".into());
        for t in loose {
            out.push(format!("- {} [{}] {}", t.key, col_name(&t.status), t.title));
        }
        out.push(String::new());
    }
    let apps: Vec<&MicroApp> = db.apps.iter().filter(|a| a.plan_id.as_deref() == Some(&plan.id)).collect();
    if !apps.is_empty() {
        out.push("## Saved micro apps\n".into());
        for a in apps {
            out.push(format!("- {} ({}, v{}) — id {}", a.title, a.format.as_str(), a.versions.len(), a.id));
        }
        out.push(String::new());
    }
    if include_original {
        if let Some(src) = &plan.source {
            let lang = match src.format {
                SourceFormat::Json | SourceFormat::Chapters => "json",
                SourceFormat::Markdown => "markdown",
                SourceFormat::Outline => "",
            };
            out.push(format!("---\n\n## Original plan ({}, imported {})\n", src.format.as_str(), &src.imported_at[..10.min(src.imported_at.len())]));
            out.push(format!("````{lang}\n{}\n````", src.text));
        }
    }
    Ok(out.join("\n"))
}

pub fn export_plan_json(db: &Database, plan_ref: &str) -> Result<Value> {
    let plan = &db.plans[find_plan(db, plan_ref)?];
    let apps: Vec<Value> = db
        .apps
        .iter()
        .filter(|a| a.plan_id.as_deref() == Some(&plan.id))
        .map(|a| {
            let mut v = serde_json::to_value(a).unwrap_or(Value::Null);
            if let Some(vs) = v.get_mut("versions").and_then(|x| x.as_array_mut()) {
                for x in vs {
                    if let Some(o) = x.as_object_mut() {
                        o.remove("content");
                    }
                }
            }
            v
        })
        .collect();
    Ok(json!({
        "exportedAt": crate::service::now(),
        "plan": plan,
        "tickets": db.tickets.iter().filter(|t| t.plan_id == plan.id).collect::<Vec<_>>(),
        "sessions": db.sessions.iter().filter(|s| s.plan_id == plan.id).collect::<Vec<_>>(),
        "apps": apps,
    }))
}
