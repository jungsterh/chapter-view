//! Build the view models that the UI renders (sent as `structuredContent`),
//! the text summaries for the model, and plan export (markdown / json).

use serde_json::{Value, json};

use crate::model::*;
use crate::service::{Result, find_app, find_chapter, find_plan, user};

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
    let chapter_progress = plan_chapter_progress(plan);
    let ticket_progress = plan_ticket_progress(db, plan);
    PlanSummary {
        id: plan.id.clone(),
        key: plan.key.clone(),
        title: plan.title.clone(),
        kind: plan.kind,
        description: plan.description.clone(),
        chapter_count: plan.chapters.len(),
        chapter_progress,
        ticket_progress,
        progress: match plan.kind {
            PlanKind::Study => chapter_progress,
            PlanKind::Project => ticket_progress,
        },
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
    let mut live: Vec<&Plan> = db.plans.iter().filter(|p| !p.archived).collect();
    live.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    live.into_iter().map(|p| PlanRef { id: p.id.clone(), key: p.key.clone(), title: p.title.clone() }).collect()
}

fn apps_sorted(mut apps: Vec<&MicroApp>) -> Vec<&MicroApp> {
    apps.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated_at.cmp(&a.updated_at)));
    apps
}

/// The plan list: one row per plan, newest first.
pub fn plans_view(db: &Database, include_archived: bool) -> View {
    let mut plans: Vec<&Plan> = db.plans.iter().filter(|p| include_archived || !p.archived).collect();
    plans.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    View::Plans { plans: plans.into_iter().map(|p| summarize_plan(db, p)).collect(), unlinked_apps: db.apps.iter().filter(|a| a.plan_id.is_none()).count() }
}

/// The plan to open when none is named: the only active plan, if there is exactly one.
pub fn only_plan_id(db: &Database) -> Option<String> {
    let mut live = db.plans.iter().filter(|p| !p.archived);
    match (live.next(), live.next()) {
        (Some(p), None) => Some(p.id.clone()),
        _ => None,
    }
}

/// Does a ticket match the board filter? The filter is text in the title, or
/// exactly a key, label, type or priority, or text in the title of the ticket's
/// chapter (given as id and title). The view applies the same rule (ui/src/filter.ts).
pub fn ticket_matches(t: &Ticket, chapter: Option<(&str, &str)>, filter: &str) -> bool {
    let f = filter.trim().to_lowercase();
    if f.is_empty() {
        return true;
    }
    let word = |v: serde_json::Result<Value>| v.ok().and_then(|v| v.as_str().map(|s| s == f)).unwrap_or(false);
    t.title.to_lowercase().contains(&f)
        || t.key.to_lowercase() == f
        || t.labels.iter().any(|l| l.to_lowercase() == f)
        || word(serde_json::to_value(t.ticket_type))
        || word(serde_json::to_value(t.priority))
        || chapter.is_some_and(|(id, title)| title.to_lowercase().contains(&f) || id == f)
}

/// What to show inside a plan.
#[derive(Debug, Default, Clone)]
pub struct PlanOpen {
    pub tab: Option<PlanTab>,
    pub chapter: Option<String>,
    pub filter: Option<String>,
    pub query: Option<String>,
    /// Only micro apps of this format / with this tag (older `show_library` filters).
    pub format: Option<MicroAppFormat>,
    pub tag: Option<String>,
}

fn non_empty(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// A plan on one of its tabs. Returns the view and a note when the asked-for tab
/// does not exist for this plan type.
pub fn plan_view(db: &Database, plan_ref: &str, o: &PlanOpen) -> Result<(View, Option<String>)> {
    let plan = &db.plans[find_plan(db, plan_ref)?];
    let focus_chapter_id = o.chapter.as_deref().map(|c| find_chapter(plan, c).map(|ci| plan.chapters[ci].id.clone())).transpose()?;
    let asked = o.tab.unwrap_or(PlanTab::default_for(plan.kind));
    let mut tab = asked.for_kind(plan.kind);
    if tab == PlanTab::Original && plan.source.is_none() {
        tab = PlanTab::default_for(plan.kind);
    }
    let note = match (asked, plan.kind) {
        (PlanTab::Board, PlanKind::Study) => Some(format!("{} is a study plan. Study plans have no board, so the chapters are shown.", plan.key)),
        (PlanTab::Time, PlanKind::Project) => Some(format!("{} is a project plan. The time log is for study plans only.", plan.key)),
        (PlanTab::Original, _) if plan.source.is_none() => Some(format!("{} has no original plan text.", plan.key)),
        _ => None,
    };

    let study = plan.kind == PlanKind::Study;
    let dc = done_cols(plan);
    let tickets: Vec<&Ticket> = if study { vec![] } else { db.tickets.iter().filter(|t| t.plan_id == plan.id).collect() };
    let sessions: Vec<&StudySession> = if study { db.sessions.iter().filter(|s| s.plan_id == plan.id).collect() } else { vec![] };
    let apps: Vec<&MicroApp> = db.apps.iter().filter(|a| a.plan_id.as_deref() == Some(&plan.id)).collect();
    let tag = non_empty(&o.tag);
    let shown_apps: Vec<&MicroApp> = apps
        .iter()
        .copied()
        .filter(|a| o.format.is_none_or(|f| a.format == f) && tag.as_ref().is_none_or(|t| a.tags.iter().any(|x| x.eq_ignore_ascii_case(t))))
        .collect();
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
    let recent_sessions: Vec<StudySession> = sessions.iter().rev().take(30).map(|s| (*s).clone()).collect();
    let mut tickets: Vec<Ticket> = tickets.into_iter().cloned().collect();
    tickets.sort_by_key(|t| t.rank);
    let view = View::Plan {
        plans: plan_refs(db),
        plan: PlanDetail { summary: summarize_plan(db, plan), source: plan.source.clone(), tags: plan.tags.clone(), columns: plan.columns.clone() },
        chapters,
        sessions: recent_sessions,
        apps: apps_sorted(shown_apps).into_iter().map(|a| summarize_app(db, a)).collect(),
        tickets,
        tab,
        focus_chapter_id,
        filter: if study { None } else { non_empty(&o.filter) },
        query: non_empty(&o.query),
    };
    Ok((view, note))
}

#[derive(Debug, Default, Clone, serde::Deserialize)]
pub struct LibraryFilter {
    pub plan: Option<String>,
    pub query: Option<String>,
    pub format: Option<MicroAppFormat>,
    pub tag: Option<String>,
}

/// Micro apps outside a plan. Without a search: the apps that belong to no plan.
/// With query, format or tag: matching apps of all plans.
pub fn library_view(db: &Database, f: &LibraryFilter) -> View {
    let query = non_empty(&f.query);
    let tag = non_empty(&f.tag);
    let searching = query.is_some() || f.format.is_some() || tag.is_some();
    let mut apps: Vec<&MicroApp> = db.apps.iter().filter(|a| searching || a.plan_id.is_none()).collect();
    if let Some(fmt) = f.format {
        apps.retain(|a| a.format == fmt);
    }
    if let Some(tag) = &tag {
        apps.retain(|a| a.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)));
    }
    if let Some(q) = &query {
        let q = q.to_lowercase();
        apps.retain(|a| {
            a.title.to_lowercase().contains(&q) || a.description.to_lowercase().contains(&q) || a.tags.iter().any(|t| t.to_lowercase().contains(&q))
        });
    }
    View::Library { plans: plan_refs(db), apps: apps_sorted(apps).into_iter().map(|a| summarize_app(db, a)).collect(), query }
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
        plans: plan_refs(db),
        app: summarize_app(db, app),
        version,
        versions: app.versions.iter().map(|x| VersionInfo { version: x.version, note: x.note.clone(), created_at: x.created_at.clone() }).collect(),
        content_omitted: !with_content,
    })
}

/// A request for a screen, from the `open` tool, the view itself (`ui_view`) or an older tool.
#[derive(Debug, Default, Clone, serde::Deserialize)]
pub struct ViewRequest {
    /// plans, chapters, milestones, board, apps, original, time, app or plan.
    /// Older names: dashboard (= plans), library (= apps).
    pub view: Option<String>,
    pub plan: Option<String>,
    #[serde(default, deserialize_with = "crate::service::de_opt_ref")]
    pub chapter: Option<String>,
    /// With view=plan: the tab inside the plan.
    pub tab: Option<String>,
    pub filter: Option<String>,
    pub query: Option<String>,
    pub format: Option<MicroAppFormat>,
    /// Micro apps with this tag (older `show_library` tool).
    pub tag: Option<String>,
    pub app: Option<String>,
    pub version: Option<u32>,
}

fn parse_tab(s: &str) -> Result<PlanTab> {
    match s {
        "plan" | "" => user("plan is not a tab."),
        _ => serde_json::from_value(Value::String(s.to_string()))
            .or_else(|_| user(format!("Unknown tab \"{s}\". Use chapters, milestones, board, apps, original or time."))),
    }
}

/// Pick the screen for a request. Returns the view and a note for the model.
///
/// With no plan named: the only plan opens on its first tab; with 0 or 2+
/// plans the plan list shows, so the user picks.
pub fn resolve(db: &Database, r: &ViewRequest, with_app_content: bool) -> Result<(View, Option<String>)> {
    let default = if r.app.is_some() { "app" } else { "plan" };
    let view = r.view.as_deref().map(str::trim).filter(|v| !v.is_empty()).unwrap_or(default);
    let tab = match view {
        "app" => {
            let Some(app) = &r.app else { return user("Give app (id or title) to open a micro app.") };
            return Ok((micro_app_view(db, app, r.version, with_app_content)?, None));
        }
        "plans" | "dashboard" => return Ok((plans_view(db, false), None)),
        "apps" | "library" if non_empty(&r.plan).is_none() => {
            let f = LibraryFilter { plan: None, query: r.query.clone(), format: r.format, tag: r.tag.clone() };
            return Ok((library_view(db, &f), None));
        }
        "plan" => r.tab.as_deref().map(parse_tab).transpose()?,
        "apps" | "library" => Some(PlanTab::Apps),
        "chapters" => Some(PlanTab::Chapters),
        other => Some(
            parse_tab(other).or_else(|_| user(format!("Unknown view \"{other}\". Use plans, chapters, milestones, board, apps, original, time or app.")))?,
        ),
    };
    let pid = match non_empty(&r.plan) {
        Some(p) => db.plans[find_plan(db, &p)?].id.clone(),
        None => match only_plan_id(db) {
            Some(id) => id,
            None => {
                let v = plans_view(db, false);
                let note = match &v {
                    View::Plans { plans, .. } if !plans.is_empty() => {
                        Some("There is more than one plan, so the plan list is shown. Give plan to open one.".to_string())
                    }
                    _ => None,
                };
                return Ok((v, note));
            }
        },
    };
    plan_view(db, &pid, &PlanOpen { tab, chapter: r.chapter.clone(), filter: r.filter.clone(), query: r.query.clone(), format: r.format, tag: r.tag.clone() })
}

// ---------------------------------------------------------------- text for the model

fn kind_word(k: PlanKind) -> &'static str {
    match k {
        PlanKind::Study => "study",
        PlanKind::Project => "project",
    }
}

fn progress_text(p: &PlanSummary) -> String {
    match p.kind {
        PlanKind::Study => format!("{} ({}/{} chapters done)", p.chapter_progress.pct(), p.chapter_progress.done, p.chapter_progress.total),
        PlanKind::Project => format!("{} ({}/{} tickets done)", p.ticket_progress.pct(), p.ticket_progress.done, p.ticket_progress.total),
    }
}

pub fn describe(view: &View) -> String {
    match view {
        View::Plans { plans, unlinked_apps } => {
            let loose = if *unlinked_apps > 0 { format!("\n{unlinked_apps} micro app(s) belong to no plan.") } else { String::new() };
            if plans.is_empty() {
                return format!("No plans yet. Create one with save_plan.{loose}");
            }
            let lines: Vec<String> = plans
                .iter()
                .map(|p| {
                    format!(
                        "- {} \"{}\" ({}): {}, {} micro app(s){}",
                        p.key,
                        p.title,
                        kind_word(p.kind),
                        progress_text(p),
                        p.app_count,
                        p.current_chapter.as_ref().map(|c| format!(", up next: {}", c.title)).unwrap_or_default()
                    )
                })
                .collect();
            format!("Plans:\n{}{loose}", lines.join("\n"))
        }
        View::Plan { plan, chapters, apps, tickets, tab, filter, .. } => {
            let p = &plan.summary;
            let study = p.kind == PlanKind::Study;
            let mut out =
                vec![format!("Plan {} \"{}\" ({}). Progress {}. Showing the {} tab.", p.key, p.title, kind_word(p.kind), progress_text(p), tab.as_str())];
            out.push(if study { "Chapters:".into() } else { "Milestones:".into() });
            for (i, c) in chapters.iter().enumerate() {
                let detail = if study {
                    format!("{}/{} sections", c.progress.done, c.progress.total)
                } else {
                    format!("{}/{} tickets done", c.tickets_done, c.ticket_count)
                };
                out.push(format!("{}. {} [{}] {detail} (id {})", i + 1, c.chapter.title, c.chapter.status.as_str(), c.chapter.id));
            }
            if !study {
                let full = &plan.columns;
                let shown: Vec<&Ticket> = tickets
                    .iter()
                    .filter(|t| {
                        let ch =
                            chapters.iter().find(|c| t.chapter_id.as_deref() == Some(&c.chapter.id)).map(|c| (c.chapter.id.as_str(), c.chapter.title.as_str()));
                        filter.as_deref().is_none_or(|f| ticket_matches(t, ch, f))
                    })
                    .collect();
                out.push(format!("Board{}:", filter.as_ref().map(|f| format!(" (filter: {f})")).unwrap_or_default()));
                for c in full {
                    let ts: Vec<String> = shown.iter().filter(|t| t.status == c.id).map(|t| format!("{} {}", t.key, t.title)).collect();
                    out.push(format!("{} ({}): {}", c.name, ts.len(), if ts.is_empty() { "-".into() } else { ts.join("; ") }));
                }
            }
            if !apps.is_empty() {
                out.push(format!("Micro apps: {}", apps.iter().map(|a| format!("\"{}\" ({})", a.title, a.id)).collect::<Vec<_>>().join(", ")));
            }
            out.join("\n")
        }
        View::Library { apps, query, .. } => {
            let what = if query.is_some() { "Micro apps that match" } else { "Micro apps without a plan" };
            if apps.is_empty() {
                return format!("{what}: none.");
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
            format!("{what} ({}):\n{}", apps.len(), lines.join("\n"))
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
    // Same as the view: study plans have no tickets (old hidden ones stay out), project plans no time log.
    let study = plan.kind == PlanKind::Study;
    let tickets: Vec<&Ticket> = if study { vec![] } else { db.tickets.iter().filter(|t| t.plan_id == plan.id).collect() };
    let col_name = |id: &str| plan.columns.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| id.to_string());
    let mut out: Vec<String> = vec![];
    out.push(format!("# {}\n", plan.title));
    out.push(if study {
        format!("Key: {} · Kind: study · Chapters: {} · Time: {} min\n", plan.key, s.chapter_progress.pct(), s.minutes)
    } else {
        format!(
            "Key: {} · Kind: project · Milestones: {} · Tickets: {}/{} done\n",
            plan.key,
            s.chapter_progress.pct(),
            s.ticket_progress.done,
            s.ticket_progress.total
        )
    });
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
