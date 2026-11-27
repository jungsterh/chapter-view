// Preview-only stand-in for the chapter-view server, so the widget can be tried
// in a plain web page (for example on a phone) with no MCP server.
// It covers the tools the widget calls and follows the rules in src/service.rs
// and src/views.rs. The real server is the Rust binary; this file is not used by it.

import type {
  AnyView,
  BoardColumn,
  Chapter,
  ChapterStatus,
  Database,
  MicroApp,
  MicroAppSummary,
  Plan,
  PlanSummary,
  Progress,
  Ticket,
} from "../src/types"

type Args = Record<string, unknown>
export interface ToolResult {
  content: { type: "text"; text: string }[]
  structuredContent?: Record<string, unknown>
  isError?: boolean
}

class UserError extends Error {}
const now = () => new Date().toISOString()
const newId = (p: string) => `${p}_${crypto.randomUUID().replace(/-/g, "").slice(0, 10)}`
const lc = (s: string) => s.trim().toLowerCase()
const prog = (done: number, total: number): Progress => ({ done, total, ratio: total ? done / total : 0 })
const str = (a: Args, k: string) => (typeof a[k] === "string" ? (a[k] as string) : undefined)

export class Engine {
  constructor(public db: Database) {}

  // ------------------------------------------------------------- lookups
  plan(ref: string): Plan {
    const l = lc(ref)
    const p = this.db.plans.find((p) => p.id === ref || p.key.toLowerCase() === l || p.title.toLowerCase() === l) ?? this.db.plans.filter((p) => p.title.toLowerCase().includes(l))[0]
    if (!p) throw new UserError(`No plan matches "${ref}".`)
    return p
  }
  chapter(plan: Plan, ref: string): Chapter {
    const ordered = plan.chapters.slice().sort((a, b) => a.order - b.order)
    const c = plan.chapters.find((c) => c.id === ref) ?? (/^\d+$/.test(ref) ? ordered[Number(ref) - 1] : undefined) ?? plan.chapters.find((c) => lc(c.title) === lc(ref))
    if (!c) throw new UserError(`No chapter in ${plan.key} matches "${ref}".`)
    return c
  }
  ticket(ref: string): Ticket {
    const t = this.db.tickets.find((t) => t.id === ref || t.key.toLowerCase() === lc(ref))
    if (!t) throw new UserError(`No ticket matches "${ref}".`)
    return t
  }
  app(ref: string): MicroApp {
    const a = this.db.apps.find((a) => a.id === ref || lc(a.title) === lc(ref))
    if (!a) throw new UserError(`No micro app matches "${ref}".`)
    return a
  }
  column(plan: Plan, ref: string): BoardColumn {
    const c = plan.columns.find((c) => c.id === lc(ref) || lc(c.name) === lc(ref))
    if (!c) throw new UserError(`No column "${ref}" on the ${plan.key} board.`)
    return c
  }
  planOf(t: Ticket) {
    return this.db.plans.find((p) => p.id === t.planId)!
  }
  log(text: string, planId?: string) {
    this.db.activity.unshift({ at: now(), planId, text })
    this.db.activity.length = Math.min(this.db.activity.length, 300)
  }

  // ------------------------------------------------------------- views
  chapterProgress(c: Chapter): Progress {
    if (c.status === "skipped") return prog(0, 0)
    if (c.sections.length) return prog(c.sections.filter((s) => s.done).length, c.sections.length)
    return prog(c.status === "done" ? 1 : 0, 1)
  }
  summarizePlan(p: Plan): PlanSummary {
    const active = p.chapters.filter((c) => c.status !== "skipped")
    const sum = active.reduce((a, c) => a + this.chapterProgress(c).ratio, 0)
    const ordered = p.chapters.slice().sort((a, b) => a.order - b.order)
    const cur = ordered.find((c) => c.status === "in_progress") ?? ordered.find((c) => c.status === "not_started")
    const doneCols = p.columns.filter((c) => c.done).map((c) => c.id)
    const ts = this.db.tickets.filter((t) => t.planId === p.id)
    return {
      id: p.id,
      key: p.key,
      title: p.title,
      kind: p.kind,
      description: p.description,
      chapterCount: p.chapters.length,
      chapterProgress: { done: active.filter((c) => c.status === "done").length, total: active.length, ratio: active.length ? sum / active.length : 0 },
      ticketProgress: prog(ts.filter((t) => doneCols.includes(t.status)).length, ts.length),
      appCount: this.db.apps.filter((a) => a.planId === p.id).length,
      minutes: this.db.sessions.filter((s) => s.planId === p.id).reduce((a, s) => a + s.minutes, 0),
      currentChapter: cur ? { id: cur.id, title: cur.title } : undefined,
      updatedAt: p.updatedAt,
      archived: p.archived,
    }
  }
  summarizeApp(a: MicroApp): MicroAppSummary {
    const p = this.db.plans.find((p) => p.id === a.planId)
    return {
      id: a.id,
      title: a.title,
      description: a.description,
      format: a.format,
      planId: a.planId,
      planKey: p?.key,
      chapterId: a.chapterId,
      chapterTitle: p?.chapters.find((c) => c.id === a.chapterId)?.title,
      ticketKey: a.ticketKey,
      tags: a.tags,
      pinned: a.pinned,
      latestVersion: a.versions[a.versions.length - 1]!.version,
      updatedAt: a.updatedAt,
    }
  }
  private refs() {
    return this.db.plans.filter((p) => !p.archived).map((p) => ({ id: p.id, key: p.key, title: p.title }))
  }
  private appsSorted(apps: MicroApp[]) {
    return apps.slice().sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updatedAt.localeCompare(a.updatedAt))
  }

  view(a: Args): AnyView {
    const db = this.db
    switch (a.view) {
      case "dashboard":
        return {
          view: "dashboard",
          plans: db.plans.filter((p) => !p.archived).sort((x, y) => y.updatedAt.localeCompare(x.updatedAt)).map((p) => this.summarizePlan(p)),
          recentApps: this.appsSorted(db.apps).slice(0, 12).map((x) => this.summarizeApp(x)),
          activity: db.activity.slice(0, 20),
        }
      case "plan": {
        const p = this.plan(str(a, "plan")!)
        const focus = str(a, "chapter") ? this.chapter(p, str(a, "chapter")!).id : undefined
        const doneCols = p.columns.filter((c) => c.done).map((c) => c.id)
        const ts = db.tickets.filter((t) => t.planId === p.id)
        const ss = db.sessions.filter((s) => s.planId === p.id)
        const apps = db.apps.filter((x) => x.planId === p.id)
        return {
          view: "plan",
          plan: { ...this.summarizePlan(p), source: p.source, tags: p.tags, columns: p.columns },
          chapters: p.chapters
            .slice()
            .sort((x, y) => x.order - y.order)
            .map((c) => ({
              ...c,
              progress: this.chapterProgress(c),
              ticketCount: ts.filter((t) => t.chapterId === c.id).length,
              ticketsDone: ts.filter((t) => t.chapterId === c.id && doneCols.includes(t.status)).length,
              appIds: apps.filter((x) => x.chapterId === c.id).map((x) => x.id),
              minutes: ss.filter((s) => s.chapterId === c.id).reduce((n, s) => n + s.minutes, 0),
            })),
          sessions: ss.slice(-30).reverse(),
          apps: apps.sort((x, y) => y.updatedAt.localeCompare(x.updatedAt)).map((x) => this.summarizeApp(x)),
          focusChapterId: focus,
        }
      }
      case "board": {
        const plans = this.refs()
        const ref = str(a, "plan") ?? db.plans.filter((p) => !p.archived).sort((x, y) => y.updatedAt.localeCompare(x.updatedAt))[0]?.id
        if (!ref) return { view: "board", plans, columns: [], tickets: [] }
        const p = this.plan(ref)
        const f = lc(str(a, "filter") ?? "")
        let ts = db.tickets.filter((t) => t.planId === p.id)
        if (f)
          ts = ts.filter(
            (t) =>
              t.title.toLowerCase().includes(f) ||
              t.key.toLowerCase() === f ||
              t.labels.some((l) => l.toLowerCase() === f) ||
              t.type === f ||
              t.priority === f ||
              !!p.chapters.find((c) => c.id === t.chapterId)?.title.toLowerCase().includes(f),
          )
        return {
          view: "board",
          plans,
          plan: { id: p.id, key: p.key, title: p.title, chapters: p.chapters.slice().sort((x, y) => x.order - y.order).map((c) => ({ id: c.id, title: c.title })) },
          columns: p.columns,
          tickets: ts.sort((x, y) => x.rank - y.rank),
          filter: f || undefined,
        }
      }
      case "library": {
        let apps = db.apps.slice()
        const planId = str(a, "plan") ? this.plan(str(a, "plan")!).id : undefined
        if (planId) apps = apps.filter((x) => x.planId === planId)
        if (str(a, "format")) apps = apps.filter((x) => x.format === a.format)
        const q = lc(str(a, "query") ?? "")
        if (q) apps = apps.filter((x) => x.title.toLowerCase().includes(q) || x.description.toLowerCase().includes(q) || x.tags.some((t) => t.toLowerCase().includes(q)))
        return { view: "library", plans: this.refs(), apps: this.appsSorted(apps).map((x) => this.summarizeApp(x)), planId, query: q || undefined }
      }
      case "app": {
        const app = this.app(str(a, "app")!)
        const v = typeof a.version === "number" ? app.versions.find((x) => x.version === a.version) : app.versions[app.versions.length - 1]
        if (!v) throw new UserError("No such version.")
        return { view: "app", app: this.summarizeApp(app), version: v, versions: app.versions.map(({ version, note, createdAt }) => ({ version, note, createdAt })) }
      }
    }
    throw new UserError(`Unknown view "${String(a.view)}".`)
  }

  // ------------------------------------------------------------- changes
  private autoStatus(c: Chapter) {
    if (c.status === "skipped" || !c.sections.length) return
    const d = c.sections.filter((s) => s.done).length
    c.status = d === 0 ? (c.status === "in_progress" ? "in_progress" : "not_started") : d === c.sections.length ? "done" : "in_progress"
  }
  private rankEnd(planId: string, status: string) {
    return Math.max(-1, ...this.db.tickets.filter((t) => t.planId === planId && t.status === status).map((t) => t.rank)) + 1
  }
  private setStatus(t: Ticket, status: string) {
    if (t.status === status) return
    t.history.push({ at: now(), field: "status", from: t.status, to: status })
    t.rank = this.rankEnd(t.planId, status)
    t.status = status
    t.updatedAt = now()
  }
  private syncSection(p: Plan, t: Ticket) {
    if (!t.sectionId) return
    for (const c of p.chapters) {
      const s = c.sections.find((s) => s.id === t.sectionId)
      if (s) {
        s.done = !!p.columns.find((c) => c.id === t.status)?.done
        this.autoStatus(c)
      }
    }
  }

  updateChapter(a: Args): string {
    const p = this.plan(str(a, "plan")!)
    const c = this.chapter(p, str(a, "chapter")!)
    const set = (ref: string, done: boolean) => {
      const s = c.sections.find((s) => s.id === ref) ?? c.sections[Number(ref) - 1]
      if (!s || s.done === done) return
      s.done = done
      const t = this.db.tickets.find((t) => t.sectionId === s.id)
      if (t) {
        const inDone = !!p.columns.find((x) => x.id === t.status)?.done
        if (done && !inDone) this.setStatus(t, p.columns.find((x) => x.done)!.id)
        if (!done && inDone) this.setStatus(t, (p.columns.find((x) => x.id === "in_progress") ?? p.columns.find((x) => !x.done)!).id)
      }
    }
    for (const r of (a.completeSections as string[]) ?? []) set(r, true)
    for (const r of (a.reopenSections as string[]) ?? []) set(r, false)
    if (typeof a.notes === "string") c.notes = a.notes
    if (typeof a.status === "string") {
      if (a.status === "done") for (const s of c.sections) set(s.id, true)
      c.status = a.status as ChapterStatus
    } else this.autoStatus(c)
    p.updatedAt = now()
    this.log(`${p.key} · ${c.title}: updated`, p.id)
    return `${p.key} › ${c.title}: ${c.status}`
  }

  updateTicket(a: Args): string {
    const t = this.ticket(str(a, "ticket")!)
    const p = this.planOf(t)
    for (const k of ["title", "description", "type", "priority"] as const) if (typeof a[k] === "string") (t as unknown as Args)[k] = a[k]
    if ("points" in a) t.points = typeof a.points === "number" ? a.points : undefined
    if ("due" in a) t.due = typeof a.due === "string" ? a.due : undefined
    if (Array.isArray(a.labels)) t.labels = a.labels as string[]
    if ("chapter" in a) t.chapterId = typeof a.chapter === "string" ? this.chapter(p, a.chapter).id : undefined
    if (typeof a.status === "string" || typeof a.position === "number") {
      const to = typeof a.status === "string" ? this.column(p, a.status).id : t.status
      const from = t.status
      if (to !== from) {
        this.setStatus(t, to)
        this.syncSection(p, t)
        this.log(`${t.key} moved ${p.columns.find((c) => c.id === from)?.name} → ${p.columns.find((c) => c.id === to)?.name}`, p.id)
      }
      const lane = this.db.tickets.filter((x) => x.planId === p.id && x.status === to && x !== t).sort((x, y) => x.rank - y.rank)
      lane.splice(Math.min(typeof a.position === "number" ? a.position : lane.length, lane.length), 0, t)
      lane.forEach((x, i) => (x.rank = i))
    }
    t.updatedAt = p.updatedAt = now()
    return `${t.key} saved.`
  }

  createTickets(a: Args): string {
    const p = this.plan(str(a, "plan")!)
    const made: string[] = []
    for (const x of (a.tickets as Args[]) ?? []) {
      if (!str(x, "title")?.trim()) throw new UserError("A ticket needs a title.")
      const status = str(x, "status") ? this.column(p, str(x, "status")!).id : (p.columns.find((c) => c.id === "todo") ?? p.columns[0]!).id
      const n = (this.db.counters[p.key] = (this.db.counters[p.key] ?? 0) + 1)
      const t: Ticket = {
        id: newId("tk"),
        key: `${p.key}-${n}`,
        planId: p.id,
        chapterId: str(x, "chapter") ? this.chapter(p, str(x, "chapter")!).id : undefined,
        title: str(x, "title")!.trim(),
        description: str(x, "description") ?? "",
        status,
        type: (str(x, "type") as Ticket["type"]) ?? "task",
        priority: (str(x, "priority") as Ticket["priority"]) ?? "medium",
        points: typeof x.points === "number" ? x.points : undefined,
        labels: (x.labels as string[]) ?? [],
        due: str(x, "due"),
        rank: this.rankEnd(p.id, status),
        createdAt: now(),
        updatedAt: now(),
        history: [],
      }
      this.db.tickets.push(t)
      made.push(t.key)
    }
    p.updatedAt = now()
    this.log(`Created ${made.join(", ")}`, p.id)
    return `Created ${made.join(", ")}.`
  }

  call(name: string, a: Args): ToolResult {
    try {
      const ok = (text: string, sc?: unknown): ToolResult => ({ content: [{ type: "text", text }], structuredContent: sc as Record<string, unknown> })
      switch (name) {
        case "ui_view":
          return ok("Loaded.", this.view(a))
        case "open_dashboard":
          return ok("Dashboard.", this.view({ view: "dashboard" }))
        case "update_chapter":
          return ok(this.updateChapter(a))
        case "update_ticket":
          return ok(this.updateTicket(a))
        case "create_tickets":
          return ok(this.createTickets(a))
        case "update_progress": {
          const parts: string[] = []
          const chapterFields = ["status", "completeSections", "reopenSections", "addSections", "notes", "appendNote"]
          if (chapterFields.some((k) => a[k] !== undefined && a[k] !== null)) parts.push(this.updateChapter({ ...a, chapter: String(a.chapter) }))
          if (typeof a.minutes === "number") parts.push(this.call("log_study_session", { ...a, chapter: a.chapter === undefined ? undefined : String(a.chapter) }).content[0]!.text)
          if (!parts.length) throw new UserError("Nothing to update.")
          return ok(parts.join("\n"))
        }
        case "update_tickets": {
          const parts: string[] = []
          if (Array.isArray(a.create) && a.create.length) parts.push(this.createTickets({ plan: a.plan, tickets: a.create }))
          for (const u of (a.update as Args[]) ?? []) parts.push(this.updateTicket(u))
          return ok(parts.join("\n"))
        }
        case "delete":
          return this.call("delete_item", a)
        case "ui_backup":
          return ok("Backup ready.", { app: "chapter-view", preview: true, data: this.db })
        case "log_study_session": {
          const p = this.plan(str(a, "plan")!)
          const c = str(a, "chapter") ? this.chapter(p, str(a, "chapter")!) : undefined
          const minutes = Math.max(1, Math.round(Number(a.minutes)))
          this.db.sessions.push({ id: newId("ss"), planId: p.id, chapterId: c?.id, minutes, note: str(a, "note") ?? "", at: now() })
          if (c && c.status === "not_started") c.status = "in_progress"
          p.updatedAt = now()
          this.log(`Logged ${minutes} min on ${p.key}${c ? ` · ${c.title}` : ""}`, p.id)
          return ok(`Logged ${minutes} min.`)
        }
        case "delete_item": {
          if (a.kind !== "ticket") throw new UserError("The preview can only delete tickets.")
          const t = this.ticket(str(a, "ref")!)
          this.db.tickets = this.db.tickets.filter((x) => x !== t)
          this.log(`Deleted ticket ${t.key}`, t.planId)
          return ok(`Deleted ${t.key}.`)
        }
        case "ui_update_micro_app": {
          const app = this.app(str(a, "app")!)
          if (typeof a.pinned === "boolean") app.pinned = a.pinned
          app.updatedAt = now()
          return ok("Updated.", this.summarizeApp(app))
        }
      }
      throw new UserError(`The preview does not support "${name}". It works in the full app.`)
    } catch (e) {
      return { content: [{ type: "text", text: e instanceof Error ? e.message : String(e) }], isError: true }
    }
  }
}
