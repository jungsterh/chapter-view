//! Data model. The JSON form (camelCase) is the storage format and is also the
//! `structuredContent` that the UI renders (see `ui/src/types.ts`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlanKind {
    #[default]
    Study,
    Project,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChapterStatus {
    #[default]
    NotStarted,
    InProgress,
    Done,
    Skipped,
}

impl ChapterStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotStarted => "not_started",
            Self::InProgress => "in_progress",
            Self::Done => "done",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TicketType {
    #[default]
    Task,
    Story,
    Bug,
    Study,
    Spike,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TicketPriority {
    Lowest,
    Low,
    #[default]
    Medium,
    High,
    Highest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    Markdown,
    Outline,
    Json,
    Chapters,
}

impl SourceFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Outline => "outline",
            Self::Json => "json",
            Self::Chapters => "chapters",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicroAppFormat {
    Html,
    React,
    Svg,
    Markdown,
    Mermaid,
    Json,
}

impl MicroAppFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::React => "react",
            Self::Svg => "svg",
            Self::Markdown => "markdown",
            Self::Mermaid => "mermaid",
            Self::Json => "json",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: String,
    pub title: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    pub order: usize,
    #[serde(default)]
    pub status: ChapterStatus,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub resources: Vec<Resource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardColumn {
    pub id: String,
    pub name: String,
    /// Tickets in a column with done=true count as complete.
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wip_limit: Option<u32>,
}

/// The original plan text, kept unchanged so the user can always go back to it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSource {
    pub format: SourceFormat,
    pub text: String,
    pub imported_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    /// Short Jira-like key, for example "RUST". Ticket keys use it: RUST-1.
    pub key: String,
    pub title: String,
    pub kind: PlanKind,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PlanSource>,
    pub chapters: Vec<Chapter>,
    pub columns: Vec<BoardColumn>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketChange {
    pub at: String,
    pub field: String,
    pub from: Value,
    pub to: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub id: String,
    pub key: String,
    pub plan_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_id: Option<String>,
    /// Set when the ticket was made from a chapter section. They stay in sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub status: String,
    #[serde(rename = "type", default)]
    pub ticket_type: TicketType,
    #[serde(default)]
    pub priority: TicketPriority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    /// Sort order inside a column. Lower values show first.
    pub rank: i64,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub history: Vec<TicketChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicroAppVersion {
    pub version: u32,
    pub content: String,
    #[serde(default)]
    pub note: String,
    pub created_at: String,
}

/// An interactive micro app (or diagram / doc) that was generated in a chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicroApp {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub format: MicroAppFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_key: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    pub versions: Vec<MicroAppVersion>,
    pub created_at: String,
    pub updated_at: String,
}

impl MicroApp {
    pub fn latest(&self) -> &MicroAppVersion {
        self.versions.last().expect("a micro app always has a version")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudySession {
    pub id: String,
    pub plan_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_id: Option<String>,
    pub minutes: u32,
    #[serde(default)]
    pub note: String,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Database {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub plans: Vec<Plan>,
    #[serde(default)]
    pub tickets: Vec<Ticket>,
    #[serde(default)]
    pub apps: Vec<MicroApp>,
    #[serde(default)]
    pub sessions: Vec<StudySession>,
    #[serde(default)]
    pub activity: Vec<Activity>,
    #[serde(default)]
    pub counters: std::collections::BTreeMap<String, u32>,
}

fn one() -> u32 {
    1
}

impl Default for Database {
    fn default() -> Self {
        Self { version: 1, plans: vec![], tickets: vec![], apps: vec![], sessions: vec![], activity: vec![], counters: Default::default() }
    }
}

// ---------------------------------------------------------------- view models

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Progress {
    /// 0..1
    pub ratio: f64,
    pub done: usize,
    pub total: usize,
}

impl Progress {
    pub fn new(done: usize, total: usize) -> Self {
        Self { done, total, ratio: if total > 0 { done as f64 / total as f64 } else { 0.0 } }
    }
    pub fn pct(&self) -> String {
        format!("{}%", (self.ratio * 100.0).round() as i64)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterView {
    #[serde(flatten)]
    pub chapter: Chapter,
    pub progress: Progress,
    pub ticket_count: usize,
    pub tickets_done: usize,
    pub app_ids: Vec<String>,
    pub minutes: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct IdTitle {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSummary {
    pub id: String,
    pub key: String,
    pub title: String,
    pub kind: PlanKind,
    pub description: String,
    pub chapter_count: usize,
    pub chapter_progress: Progress,
    pub ticket_progress: Progress,
    /// The progress that counts for this plan type: sections for study plans,
    /// tickets in a done column for project plans.
    pub progress: Progress,
    pub app_count: usize,
    pub minutes: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_chapter: Option<IdTitle>,
    pub updated_at: String,
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicroAppSummary {
    pub id: String,
    pub title: String,
    pub description: String,
    pub format: MicroAppFormat,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket_key: Option<String>,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub latest_version: u32,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanRef {
    pub id: String,
    pub key: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDetail {
    #[serde(flatten)]
    pub summary: PlanSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<PlanSource>,
    pub tags: Vec<String>,
    pub columns: Vec<BoardColumn>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub version: u32,
    pub note: String,
    pub created_at: String,
}

/// The tabs inside a plan. Which ones a plan has depends on its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanTab {
    /// Study plans: chapters with sections to tick.
    Chapters,
    /// Study plans: the list of logged study time.
    Time,
    /// Project plans: tickets in columns.
    Board,
    /// Project plans: the chapters, called milestones, with their tickets.
    Milestones,
    Apps,
    Original,
}

impl PlanTab {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chapters => "chapters",
            Self::Time => "time",
            Self::Board => "board",
            Self::Milestones => "milestones",
            Self::Apps => "apps",
            Self::Original => "original",
        }
    }

    /// The first tab of a plan of this type.
    pub fn default_for(kind: PlanKind) -> Self {
        match kind {
            PlanKind::Study => Self::Chapters,
            PlanKind::Project => Self::Board,
        }
    }

    pub fn exists_for(self, kind: PlanKind) -> bool {
        match self {
            Self::Chapters | Self::Time => kind == PlanKind::Study,
            Self::Board | Self::Milestones => kind == PlanKind::Project,
            Self::Apps | Self::Original => true,
        }
    }

    /// The same idea in the other plan type: chapters ⇄ milestones. Board and
    /// time log have no match, so they give the default tab.
    pub fn for_kind(self, kind: PlanKind) -> Self {
        if self.exists_for(kind) {
            return self;
        }
        match (self, kind) {
            (Self::Chapters, PlanKind::Project) => Self::Milestones,
            (Self::Milestones, PlanKind::Study) => Self::Chapters,
            _ => Self::default_for(kind),
        }
    }
}

/// Every view the UI can render. Serialized with a `view` tag.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "view", rename_all = "lowercase")]
pub enum View {
    /// The short list of plans, shown when no plan is named and there are 0 or 2+ plans.
    Plans {
        plans: Vec<PlanSummary>,
        /// Micro apps that belong to no plan ("Apps without a plan").
        #[serde(rename = "unlinkedApps")]
        unlinked_apps: usize,
    },
    Plan {
        /// All active plans, for the plan menu in the header.
        plans: Vec<PlanRef>,
        plan: PlanDetail,
        chapters: Vec<ChapterView>,
        /// Study plans only.
        sessions: Vec<StudySession>,
        apps: Vec<MicroAppSummary>,
        /// Project plans only. All tickets: the board filter is applied in the view.
        tickets: Vec<Ticket>,
        tab: PlanTab,
        #[serde(rename = "focusChapterId", skip_serializing_if = "Option::is_none")]
        focus_chapter_id: Option<String>,
        /// Board tab: the ticket filter to start with.
        #[serde(skip_serializing_if = "Option::is_none")]
        filter: Option<String>,
        /// Apps tab: the search text to start with.
        #[serde(skip_serializing_if = "Option::is_none")]
        query: Option<String>,
    },
    /// Micro apps that belong to no plan, or (with query) a search of all micro apps.
    Library {
        plans: Vec<PlanRef>,
        apps: Vec<MicroAppSummary>,
        #[serde(skip_serializing_if = "Option::is_none")]
        query: Option<String>,
    },
    App {
        plans: Vec<PlanRef>,
        app: MicroAppSummary,
        version: MicroAppVersion,
        versions: Vec<VersionInfo>,
        /// True when `version.content` was left out (the UI then loads it with ui_view).
        #[serde(rename = "contentOmitted", skip_serializing_if = "std::ops::Not::not")]
        content_omitted: bool,
    },
}
