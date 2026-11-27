// Shared data model for the chapter-view server and UI.
// This file has NO runtime imports, so the UI bundle can import it safely.

export type PlanKind = "study" | "project";
export type ChapterStatus = "not_started" | "in_progress" | "done" | "skipped";
export type TicketType = "task" | "story" | "bug" | "study" | "spike";
export type TicketPriority = "lowest" | "low" | "medium" | "high" | "highest";
export type SourceFormat = "markdown" | "outline" | "json" | "chapters";
export type MicroAppFormat = "html" | "react" | "svg" | "markdown" | "mermaid" | "json";

export const CHAPTER_STATUSES: ChapterStatus[] = ["not_started", "in_progress", "done", "skipped"];
export const TICKET_TYPES: TicketType[] = ["task", "story", "bug", "study", "spike"];
export const TICKET_PRIORITIES: TicketPriority[] = ["lowest", "low", "medium", "high", "highest"];
export const MICRO_APP_FORMATS: MicroAppFormat[] = ["html", "react", "svg", "markdown", "mermaid", "json"];

export interface Section {
  id: string;
  title: string;
  done: boolean;
}

export interface Resource {
  title: string;
  url?: string;
}

export interface Chapter {
  id: string;
  title: string;
  summary: string;
  order: number;
  status: ChapterStatus;
  sections: Section[];
  notes: string;
  resources: Resource[];
}

export interface BoardColumn {
  id: string;
  name: string;
  /** Tickets in a column with done=true count as complete. */
  done: boolean;
  wipLimit?: number;
}

/** The original plan text, kept unchanged so the user can always go back to it. */
export interface PlanSource {
  format: SourceFormat;
  text: string;
  importedAt: string;
}

export interface Plan {
  id: string;
  /** Short Jira-like key, for example "RUST". Ticket keys use it: RUST-1. */
  key: string;
  title: string;
  kind: PlanKind;
  description: string;
  source?: PlanSource;
  chapters: Chapter[];
  columns: BoardColumn[];
  tags: string[];
  archived: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface TicketChange {
  at: string;
  field: string;
  from: unknown;
  to: unknown;
}

export interface Ticket {
  id: string;
  key: string;
  planId: string;
  chapterId?: string;
  /** Set when the ticket was made from a chapter section. They stay in sync. */
  sectionId?: string;
  title: string;
  description: string;
  status: string;
  type: TicketType;
  priority: TicketPriority;
  points?: number;
  labels: string[];
  due?: string;
  /** Sort order inside a column. Lower values show first. */
  rank: number;
  createdAt: string;
  updatedAt: string;
  history: TicketChange[];
}

export interface MicroAppVersion {
  version: number;
  content: string;
  note: string;
  createdAt: string;
}

/** An interactive micro app (or diagram / doc) that was generated in a chat. */
export interface MicroApp {
  id: string;
  title: string;
  description: string;
  format: MicroAppFormat;
  planId?: string;
  chapterId?: string;
  ticketKey?: string;
  tags: string[];
  pinned: boolean;
  versions: MicroAppVersion[];
  createdAt: string;
  updatedAt: string;
}

export interface StudySession {
  id: string;
  planId: string;
  chapterId?: string;
  minutes: number;
  note: string;
  at: string;
}

export interface Activity {
  at: string;
  planId?: string;
  text: string;
}

export interface Database {
  version: 1;
  plans: Plan[];
  tickets: Ticket[];
  apps: MicroApp[];
  sessions: StudySession[];
  activity: Activity[];
  counters: Record<string, number>;
}

// ---------- Derived / view models (sent to the UI as structuredContent) ----------

export interface Progress {
  /** 0..1 */
  ratio: number;
  done: number;
  total: number;
}

export interface ChapterView extends Chapter {
  progress: Progress;
  ticketCount: number;
  ticketsDone: number;
  appIds: string[];
  minutes: number;
}

export interface PlanSummary {
  id: string;
  key: string;
  title: string;
  kind: PlanKind;
  description: string;
  chapterCount: number;
  chapterProgress: Progress;
  ticketProgress: Progress;
  appCount: number;
  minutes: number;
  currentChapter?: { id: string; title: string };
  updatedAt: string;
  archived: boolean;
}

export interface MicroAppSummary {
  id: string;
  title: string;
  description: string;
  format: MicroAppFormat;
  planId?: string;
  planKey?: string;
  chapterId?: string;
  chapterTitle?: string;
  ticketKey?: string;
  tags: string[];
  pinned: boolean;
  latestVersion: number;
  updatedAt: string;
}

export interface DashboardView {
  view: "dashboard";
  plans: PlanSummary[];
  recentApps: MicroAppSummary[];
  activity: Activity[];
}

export interface PlanDetailView {
  view: "plan";
  plan: PlanSummary & {
    source?: PlanSource;
    tags: string[];
    columns: BoardColumn[];
  };
  chapters: ChapterView[];
  sessions: StudySession[];
  apps: MicroAppSummary[];
  focusChapterId?: string;
  /** Tab to open first: "chapters" (default) or "original". */
  tab?: string;
}

export interface BoardView {
  view: "board";
  plans: { id: string; key: string; title: string }[];
  plan?: { id: string; key: string; title: string; chapters: { id: string; title: string }[] };
  columns: BoardColumn[];
  tickets: Ticket[];
  filter?: string;
}

export interface LibraryView {
  view: "library";
  plans: { id: string; key: string; title: string }[];
  apps: MicroAppSummary[];
  planId?: string;
  query?: string;
}

export interface MicroAppView {
  view: "app";
  app: MicroAppSummary & { description: string };
  version: MicroAppVersion;
  versions: { version: number; note: string; createdAt: string }[];
  /** True when `version.content` was left out (the UI then loads it with ui_view). */
  contentOmitted?: boolean;
}

export type AnyView = DashboardView | PlanDetailView | BoardView | LibraryView | MicroAppView;
