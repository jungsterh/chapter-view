import { useEffect, useMemo, useRef, useState } from "react"
import { ChevronDownIcon, ClockIcon, DownloadIcon, ExternalLinkIcon, KanbanSquareIcon, MessageSquareIcon, PlusIcon, SparklesIcon, TicketIcon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Progress } from "@/components/ui/progress"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { Textarea } from "@/components/ui/textarea"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { ChapterNumber, FORMAT_ICON, KeyBadge, PriorityDot, TypeIcon } from "@/components/cv"
import { cn } from "@/lib/utils"
import { downloadPlanMarkdown } from "@/backup"
import { useBridge } from "@/bridge"
import { dateTime, minutes, pct, statusLabel } from "@/format"
import { renderMarkdown } from "@/markdown"
import { boardData, type ChapterStatus, type ChapterView, type MicroAppSummary, type PlanDetailView, type PlanTab, type Ticket } from "@/types"
import { AppsTab } from "@/views/apps"
import { BoardTab } from "@/views/board"
import { TicketSheet } from "@/views/ticket-sheet"

const STATUSES: ChapterStatus[] = ["not_started", "in_progress", "done", "skipped"]

export const TAB_LABEL: Record<PlanTab, string> = {
  chapters: "Chapters",
  milestones: "Milestones",
  board: "Board",
  apps: "Apps",
  original: "Original",
  time: "Time Log",
}

/** The tabs a plan has: study plans have chapters and a time log, project plans a board and milestones. */
function tabsFor(v: PlanDetailView): PlanTab[] {
  const original: PlanTab[] = v.plan.source ? ["original"] : []
  return v.plan.kind === "project" ? ["board", "milestones", "apps", ...original] : ["chapters", "apps", ...original, ...(v.sessions.length ? (["time"] as PlanTab[]) : [])]
}

export function PlanScreen({ v }: { v: PlanDetailView }) {
  const b = useBridge()
  const p = v.plan
  const project = p.kind === "project"
  const tabs = tabsFor(v)
  const tab = tabs.includes(v.tab) ? v.tab : tabs[0]!
  const chapterWord = project ? "Milestone" : "Chapter"

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-1.5">
        <div className="flex flex-wrap items-center gap-2">
          <KeyBadge>{p.key}</KeyBadge>
          <Badge variant="outline" className="capitalize">
            {p.kind} plan
          </Badge>
          {p.tags.map((t) => (
            <Badge key={t} variant="secondary" className="font-normal">
              {t}
            </Badge>
          ))}
        </div>
        <div className="flex flex-wrap items-start gap-x-3 gap-y-2">
          <h1 className="min-w-60 flex-1 text-xl font-semibold tracking-tight break-words">{p.title}</h1>
          <div className="flex flex-wrap gap-2">
            <Button size="sm" variant="ghost" title="Download this plan as a .md file, for example for a project folder" onClick={() => void downloadPlanMarkdown(b, p)}>
              <DownloadIcon aria-hidden="true" /> Export Markdown
            </Button>
            <Button size="sm" variant="outline" onClick={() => void b.ask(`Look at my chapter-view plan ${p.key} "${p.title}" and tell me what to do next.`)}>
              <SparklesIcon aria-hidden="true" /> Ask for Next Step
            </Button>
          </div>
        </div>
        {p.description && <p className="text-muted-foreground max-w-prose text-sm text-pretty">{p.description}</p>}
        <p className="text-muted-foreground text-xs tabular-nums">
          {project
            ? `${p.ticketProgress.done}/${p.ticketProgress.total} tickets done · ${v.chapters.length} ${v.chapters.length === 1 ? "milestone" : "milestones"}`
            : `${p.chapterProgress.done}/${p.chapterProgress.total} chapters done${p.minutes ? ` · ${minutes(p.minutes)} studied` : ""}`}
          {p.currentChapter && ` · Up next: ${p.currentChapter.title}`}
        </p>
      </div>

      <Tabs value={tab} onValueChange={(t) => b.setTab(t as PlanTab)}>
        <div className="-mx-1 overflow-x-auto px-1">
          <TabsList>
            {tabs.map((t) => (
              <TabsTrigger key={t} value={t}>
                {TAB_LABEL[t]}
                {t === "apps" && v.apps.length > 0 && <span className="text-muted-foreground tabular-nums">{v.apps.length}</span>}
              </TabsTrigger>
            ))}
          </TabsList>
        </div>
        <TabsContent value="chapters" className="mt-3">
          <ChapterList v={v} />
        </TabsContent>
        <TabsContent value="milestones" className="mt-3">
          <ChapterList v={v} />
        </TabsContent>
        <TabsContent value="board" className="mt-3">
          {tab === "board" && <BoardTab v={v} />}
        </TabsContent>
        <TabsContent value="apps" className="mt-3">
          <AppsTab v={v} chapterWord={chapterWord} />
        </TabsContent>
        <TabsContent value="original" className="mt-3">
          {p.source && <OriginalPlan format={p.source.format} text={p.source.text} importedAt={p.source.importedAt} />}
        </TabsContent>
        <TabsContent value="time" className="mt-3">
          <ol className="divide-y rounded-lg border text-xs">
            {v.sessions.map((s) => (
              <li key={s.id} className="flex flex-wrap gap-x-3 gap-y-0.5 px-3 py-2">
                <time dateTime={s.at} className="text-muted-foreground w-36 shrink-0 tabular-nums">
                  {dateTime(s.at)}
                </time>
                <span className="w-16 shrink-0 font-medium tabular-nums">{minutes(s.minutes)}</span>
                <span className="min-w-0 break-words">
                  {v.chapters.find((c) => c.id === s.chapterId)?.title ?? "Whole plan"}
                  {s.note && <span className="text-muted-foreground"> — {s.note}</span>}
                </span>
              </li>
            ))}
          </ol>
        </TabsContent>
      </Tabs>
    </div>
  )
}

/** Chapters (study) or milestones (project), as cards that open. */
function ChapterList({ v }: { v: PlanDetailView }) {
  const project = v.plan.kind === "project"
  const appsById = useMemo(() => new Map(v.apps.map((a) => [a.id, a])), [v.apps])
  const [openTicket, setOpenTicket] = useState<{ ticket: Ticket | null; chapterId?: string } | null>(null)
  // No chapter named: scroll to the current one, so a long plan opens where you are.
  const scrollTo = v.focusChapterId ? undefined : v.plan.currentChapter?.id !== v.chapters[0]?.id ? v.plan.currentChapter?.id : undefined
  if (v.chapters.length === 0) {
    return <p className="text-muted-foreground text-sm">This plan has no {project ? "milestones" : "chapters"}. Ask the assistant to add some.</p>
  }
  return (
    <>
      <ol className="flex flex-col gap-2">
        {v.chapters.map((c, i) => (
          <ChapterItem
            key={c.id}
            v={v}
            c={c}
            n={i + 1}
            focus={v.focusChapterId === c.id}
            scrollTo={scrollTo === c.id}
            apps={c.appIds.map((id) => appsById.get(id)).filter(Boolean) as MicroAppSummary[]}
            tickets={project ? v.tickets.filter((t) => t.chapterId === c.id).sort((a, z) => a.rank - z.rank) : []}
            onTicket={(ticket) => setOpenTicket({ ticket, chapterId: c.id })}
          />
        ))}
      </ol>
      {project && (
        <TicketSheet
          key={openTicket ? (openTicket.ticket?.id ?? `new-${openTicket.chapterId}`) : "none"}
          open={openTicket !== null}
          onOpenChange={(o) => !o && setOpenTicket(null)}
          ticket={openTicket?.ticket ?? null}
          chapterId={openTicket?.chapterId}
          board={boardData(v)}
        />
      )}
    </>
  )
}

function ChapterItem({
  v,
  c,
  n,
  focus,
  scrollTo,
  apps,
  tickets,
  onTicket,
}: {
  v: PlanDetailView
  c: ChapterView
  n: number
  focus: boolean
  /** Scroll here when the plan opens (the current chapter). */
  scrollTo: boolean
  apps: MicroAppSummary[]
  /** Project plans: this milestone's tickets. */
  tickets: Ticket[]
  /** Open a ticket in the editor; null = a new ticket on this milestone. */
  onTicket: (t: Ticket | null) => void
}) {
  const b = useBridge()
  const plan = v.plan
  const project = plan.kind === "project"
  const word = project ? "Milestone" : "Chapter"
  const [open, setOpen] = useState(focus || c.status === "in_progress")
  const ref = useRef<HTMLLIElement>(null)
  const [mins, setMins] = useState("")
  const colName = (id: string) => plan.columns.find((x) => x.id === id)?.name ?? id

  useEffect(() => {
    if (focus || scrollTo) {
      setOpen(true)
      ref.current?.scrollIntoView({ block: "start", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" })
    }
  }, [focus, scrollTo])

  const update = (args: Record<string, unknown>, msg?: string) => b.mutate("update_progress", { plan: plan.id, chapter: c.id, ...args }, msg)

  return (
    <li ref={ref} className="scroll-mt-16">
      <Collapsible open={open} onOpenChange={setOpen} className={cn("bg-card rounded-xl border", focus && "ring-ring/40 ring-2")}>
        <div className="flex items-center gap-3 p-3">
          <ChapterNumber n={n} status={c.status} />
          <CollapsibleTrigger asChild>
            <button
              type="button"
              className="focus-visible:ring-ring/50 group flex min-w-0 flex-1 flex-col gap-1.5 rounded-md text-left outline-none focus-visible:ring-[3px]"
              aria-label={`${word} ${n}: ${c.title}. ${statusLabel[c.status]}. ${open ? "Collapse" : "Expand"}`}
            >
              <span className="flex items-center gap-2">
                <span className={cn("min-w-0 font-medium break-words", c.status === "skipped" && "text-muted-foreground line-through")}>{c.title}</span>
                <ChevronDownIcon className={cn("text-muted-foreground size-4 shrink-0 transition-transform", open && "rotate-180")} aria-hidden="true" />
              </span>
              <span className="flex items-center gap-2">
                <Progress value={Math.round(c.progress.ratio * 100)} className="h-1 max-w-48" aria-hidden="true" />
                <span className="text-muted-foreground text-xs tabular-nums">
                  {c.progress.total > 1 || c.sections.length ? `${c.progress.done}/${c.progress.total}` : pct(c.progress.ratio)}
                </span>
              </span>
            </button>
          </CollapsibleTrigger>
          <div className="hidden items-center gap-1.5 sm:flex">
            {c.ticketCount > 0 && (
              <Badge variant="outline" className="tabular-nums" title="Tickets done / total">
                <TicketIcon aria-hidden="true" /> {c.ticketsDone}/{c.ticketCount}
              </Badge>
            )}
            {!project && c.minutes > 0 && (
              <Badge variant="outline" className="tabular-nums">
                <ClockIcon aria-hidden="true" /> {minutes(c.minutes)}
              </Badge>
            )}
          </div>
          <StatusSelect className="hidden sm:flex" word={word} n={n} value={c.status} onChange={(st) => void update({ status: st }, `${word} marked ${statusLabel[st]}`)} />
        </div>
        <CollapsibleContent>
          <div className="flex flex-col gap-4 border-t px-3 pt-3 pb-4 sm:pl-[3.25rem]">
            <div className="flex flex-wrap items-center gap-2 sm:hidden">
              <StatusSelect word={word} n={n} value={c.status} onChange={(st) => void update({ status: st }, `${word} marked ${statusLabel[st]}`)} />
              {c.ticketCount > 0 && (
                <Badge variant="outline" className="tabular-nums">
                  <TicketIcon aria-hidden="true" /> {c.ticketsDone}/{c.ticketCount}
                </Badge>
              )}
              {!project && c.minutes > 0 && (
                <Badge variant="outline" className="tabular-nums">
                  <ClockIcon aria-hidden="true" /> {minutes(c.minutes)}
                </Badge>
              )}
            </div>
            {c.summary && <p className="text-muted-foreground max-w-prose text-sm text-pretty">{c.summary}</p>}

            {c.sections.length > 0 && (
              <fieldset className="flex flex-col gap-0.5">
                <legend className="text-muted-foreground mb-1 text-xs font-medium">Sections</legend>
                {c.sections.map((s) => {
                  const id = `sec-${s.id}`
                  return (
                    <Label
                      key={s.id}
                      htmlFor={id}
                      className="hover:bg-accent flex cursor-pointer items-start gap-2.5 rounded-md px-1.5 py-1.5 text-sm font-normal"
                    >
                      <Checkbox
                        id={id}
                        checked={s.done}
                        className="mt-0.5"
                        onCheckedChange={(v) => void update(v === true ? { completeSections: [s.id] } : { reopenSections: [s.id] })}
                      />
                      <span className={cn("min-w-0 break-words", s.done && "text-muted-foreground line-through")}>{s.title}</span>
                    </Label>
                  )
                })}
              </fieldset>
            )}

            {c.resources.length > 0 && (
              <div className="flex flex-col gap-1">
                <span className="text-muted-foreground text-xs font-medium">Resources</span>
                <ul className="flex flex-wrap gap-1.5">
                  {c.resources.map((r, i) => (
                    <li key={i}>
                      {r.url ? (
                        <a
                          href={r.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          onClick={(e) => {
                            e.preventDefault()
                            void b.openLink(r.url!)
                          }}
                          className="hover:bg-accent focus-visible:ring-ring/50 inline-flex max-w-72 items-center gap-1 rounded-full border px-2.5 py-0.5 text-xs outline-none focus-visible:ring-[3px]"
                        >
                          <span className="truncate">{r.title}</span>
                          <ExternalLinkIcon className="size-3 shrink-0" aria-hidden="true" />
                        </a>
                      ) : (
                        <span className="inline-flex rounded-full border px-2.5 py-0.5 text-xs">{r.title}</span>
                      )}
                    </li>
                  ))}
                </ul>
              </div>
            )}

            {project && (
              <div className="flex flex-col gap-1">
                <span className="text-muted-foreground text-xs font-medium">Tickets</span>
                {tickets.length > 0 && (
                  <ul className="divide-y rounded-lg border">
                    {tickets.map((t) => (
                      <li key={t.id}>
                        <button
                          type="button"
                          onClick={() => onTicket(t)}
                          className="hover:bg-accent focus-visible:ring-ring/50 flex w-full min-w-0 items-center gap-2 px-2.5 py-2 text-left text-sm outline-none focus-visible:ring-[3px]"
                        >
                          <TypeIcon type={t.type} />
                          <span translate="no" className="text-muted-foreground shrink-0 font-mono text-xs font-semibold">
                            {t.key}
                          </span>
                          <span className="min-w-0 flex-1 truncate">{t.title}</span>
                          <PriorityDot priority={t.priority} />
                          <Badge variant="secondary" className="shrink-0 font-normal">
                            {colName(t.status)}
                          </Badge>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
                <Button size="sm" variant="ghost" className="text-muted-foreground w-fit" onClick={() => onTicket(null)}>
                  <PlusIcon aria-hidden="true" /> Add Ticket
                </Button>
              </div>
            )}

            {apps.length > 0 && (
              <div className="flex flex-col gap-1">
                <span className="text-muted-foreground text-xs font-medium">Micro Apps</span>
                <ul className="flex flex-wrap gap-1.5">
                  {apps.map((a) => {
                    const Icon = FORMAT_ICON[a.format]
                    return (
                      <li key={a.id}>
                        <Button size="sm" variant="outline" className="h-7 rounded-full text-xs" onClick={() => void b.navigate({ view: "app", app: a.id })}>
                          <Icon aria-hidden="true" /> {a.title}
                        </Button>
                      </li>
                    )
                  })}
                </ul>
              </div>
            )}

            <div className="flex flex-col gap-1.5">
              <Label htmlFor={`notes-${c.id}`} className="text-muted-foreground text-xs">
                Notes
              </Label>
              <Textarea
                id={`notes-${c.id}`}
                name="notes"
                autoComplete="off"
                defaultValue={c.notes}
                placeholder="Key ideas, questions, links…"
                className="min-h-20 text-sm"
                onBlur={(e) => {
                  if (e.currentTarget.value !== c.notes) void update({ notes: e.currentTarget.value }, "Notes saved")
                }}
              />
            </div>

            <div className="flex flex-wrap items-end gap-2">
              {project ? (
                <Button size="sm" variant="outline" onClick={() => void b.ask(`Help me plan milestone ${n} "${c.title}" of my chapter-view project ${plan.key}.`)}>
                  <MessageSquareIcon aria-hidden="true" /> Plan With Assistant
                </Button>
              ) : (
                <Button size="sm" variant="outline" onClick={() => void b.ask(`Help me study chapter ${n} "${c.title}" of my chapter-view plan ${plan.key}.`)}>
                  <MessageSquareIcon aria-hidden="true" /> Study With Assistant
                </Button>
              )}
              {project && c.ticketCount > 0 && (
                <Button size="sm" variant="ghost" onClick={() => void b.navigate({ view: "plan", plan: plan.id, tab: "board", filter: c.title })}>
                  <KanbanSquareIcon aria-hidden="true" /> View on Board
                </Button>
              )}
              {!project && <form
                className="ml-auto flex items-end gap-1.5"
                onSubmit={(e) => {
                  e.preventDefault()
                  const m = Number(mins)
                  if (!(m > 0)) return
                  void b.mutate("update_progress", { plan: plan.id, chapter: c.id, minutes: m }, `Logged ${minutes(m)}`).then((ok) => ok && setMins(""))
                }}
              >
                <div className="flex flex-col gap-1">
                  <Label htmlFor={`mins-${c.id}`} className="text-muted-foreground text-xs">
                    Minutes
                  </Label>
                  <Input
                    id={`mins-${c.id}`}
                    name="minutes"
                    type="number"
                    inputMode="numeric"
                    min={1}
                    autoComplete="off"
                    placeholder="25…"
                    value={mins}
                    onChange={(e) => setMins(e.target.value)}
                    className="h-8 w-20 tabular-nums"
                  />
                </div>
                <Button size="sm" type="submit" variant="secondary" disabled={!(Number(mins) > 0)}>
                  <ClockIcon aria-hidden="true" /> Log Time
                </Button>
              </form>}
            </div>
          </div>
        </CollapsibleContent>
      </Collapsible>
    </li>
  )
}

function StatusSelect({ word, n, value, onChange, className }: { word: string; n: number; value: ChapterStatus; onChange: (s: ChapterStatus) => void; className?: string }) {
  return (
    <Select value={value} onValueChange={(s) => onChange(s as ChapterStatus)}>
      <SelectTrigger size="sm" className={cn("w-[8.5rem]", className)} aria-label={`Status of ${word.toLowerCase()} ${n}`}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {STATUSES.map((s) => (
          <SelectItem key={s} value={s}>
            {statusLabel[s]}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}

function OriginalPlan({ format, text, importedAt }: { format: string; text: string; importedAt: string }) {
  const b = useBridge()
  const [mode, setMode] = useState(format === "markdown" ? "rendered" : "raw")
  const html = useMemo(() => (format === "markdown" ? renderMarkdown(text) : ""), [format, text])
  return (
    <div className="bg-card flex flex-col gap-3 rounded-xl border p-4">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-muted-foreground text-xs">
          Saved {dateTime(importedAt)} as <span className="font-medium uppercase">{format}</span>. This text never changes, so you can always go back to it.
        </span>
        {format === "markdown" && (
          <ToggleGroup type="single" size="sm" variant="outline" value={mode} onValueChange={(m) => m && setMode(m)} className="ml-auto" aria-label="Display">
            <ToggleGroupItem value="rendered">Rendered</ToggleGroupItem>
            <ToggleGroupItem value="raw">Source</ToggleGroupItem>
          </ToggleGroup>
        )}
      </div>
      {mode === "rendered" && format === "markdown" ? (
        <div
          className="prose-cv text-sm"
          onClick={(e) => {
            const a = (e.target as HTMLElement).closest("a")
            if (a?.href) {
              e.preventDefault()
              void b.openLink(a.href)
            }
          }}
          dangerouslySetInnerHTML={{ __html: html }}
        />
      ) : (
        <pre className="bg-muted overflow-auto rounded-lg p-3 font-mono text-xs leading-relaxed break-words whitespace-pre-wrap">{text}</pre>
      )}
    </div>
  )
}

