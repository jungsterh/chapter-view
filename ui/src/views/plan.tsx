import { useEffect, useMemo, useRef, useState } from "react"
import {
  ArrowLeftIcon,
  ChevronDownIcon,
  ClockIcon,
  ExternalLinkIcon,
  KanbanSquareIcon,
  MessageSquareIcon,
  SparklesIcon,
  TicketIcon,
} from "lucide-react"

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
import { ChapterNumber, FORMAT_ICON, KeyBadge, Stat } from "@/components/cv"
import { cn } from "@/lib/utils"
import { useBridge } from "@/bridge"
import { dateTime, minutes, pct, statusLabel } from "@/format"
import { renderMarkdown } from "@/markdown"
import type { ChapterStatus, ChapterView, MicroAppSummary, PlanDetailView } from "@/types"

const STATUSES: ChapterStatus[] = ["not_started", "in_progress", "done", "skipped"]

export function PlanScreen({ v }: { v: PlanDetailView }) {
  const b = useBridge()
  const p = v.plan
  const [tab, setTab] = useState(v.tab === "original" && v.plan.source ? "original" : "chapters")
  const appsById = useMemo(() => new Map(v.apps.map((a) => [a.id, a])), [v.apps])
  const doneChapters = v.chapters.filter((c) => c.status === "done").length

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-col gap-2">
        <Button variant="ghost" size="sm" className="text-muted-foreground -ml-2 w-fit" onClick={() => void b.navigate({ view: "dashboard" })}>
          <ArrowLeftIcon aria-hidden="true" /> Dashboard
        </Button>
        <div className="flex flex-wrap items-center gap-2">
          <KeyBadge>{p.key}</KeyBadge>
          <Badge variant="outline" className="capitalize">
            {p.kind}
          </Badge>
          {p.tags.map((t) => (
            <Badge key={t} variant="secondary" className="font-normal">
              {t}
            </Badge>
          ))}
        </div>
        <h1 className="text-xl font-semibold tracking-tight break-words">{p.title}</h1>
        {p.description && <p className="text-muted-foreground max-w-prose text-sm text-pretty">{p.description}</p>}
      </div>

      <div className="grid grid-cols-2 gap-2 md:grid-cols-4">
        <Stat label="Chapters" value={pct(p.chapterProgress.ratio)}>
          <Progress value={Math.round(p.chapterProgress.ratio * 100)} className="h-1" aria-label="Chapter progress" />
          <span className="text-muted-foreground text-xs tabular-nums">
            {doneChapters}/{v.chapters.length} done
          </span>
        </Stat>
        <Stat label="Tickets" value={`${p.ticketProgress.done}/${p.ticketProgress.total}`}>
          <span className="text-muted-foreground text-xs">done</span>
        </Stat>
        <Stat label="Time Logged" value={p.minutes ? minutes(p.minutes) : "—"} />
        <Stat label="Micro Apps" value={p.appCount} />
      </div>

      <div className="flex flex-wrap gap-2">
        <Button size="sm" onClick={() => void b.navigate({ view: "board", plan: p.id })}>
          <KanbanSquareIcon aria-hidden="true" /> Open Board
        </Button>
        <Button size="sm" variant="outline" onClick={() => void b.ask(`Look at my chapter-view plan ${p.key} "${p.title}" and tell me what to do next.`)}>
          <SparklesIcon aria-hidden="true" /> Ask for Next Step
        </Button>
      </div>

      <Tabs value={tab} onValueChange={setTab}>
        <TabsList>
          <TabsTrigger value="chapters">Chapters</TabsTrigger>
          <TabsTrigger value="original" disabled={!p.source}>
            Original Plan
          </TabsTrigger>
          {v.sessions.length > 0 && <TabsTrigger value="sessions">Time Log</TabsTrigger>}
        </TabsList>
        <TabsContent value="chapters" className="mt-3">
          {v.chapters.length === 0 ? (
            <p className="text-muted-foreground text-sm">This plan has no chapters. Ask the assistant to add some.</p>
          ) : (
            <ol className="flex flex-col gap-2">
              {v.chapters.map((c, i) => (
                <ChapterItem key={c.id} plan={p} c={c} n={i + 1} focus={v.focusChapterId === c.id} apps={c.appIds.map((id) => appsById.get(id)).filter(Boolean) as MicroAppSummary[]} />
              ))}
            </ol>
          )}
        </TabsContent>
        <TabsContent value="original" className="mt-3">
          {p.source && <OriginalPlan format={p.source.format} text={p.source.text} importedAt={p.source.importedAt} />}
        </TabsContent>
        <TabsContent value="sessions" className="mt-3">
          <ol className="divide-y rounded-lg border text-xs">
            {v.sessions.map((s) => (
              <li key={s.id} className="flex gap-3 px-3 py-2">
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

function ChapterItem({ plan, c, n, focus, apps }: { plan: PlanDetailView["plan"]; c: ChapterView; n: number; focus: boolean; apps: MicroAppSummary[] }) {
  const b = useBridge()
  const [open, setOpen] = useState(focus || c.status === "in_progress")
  const ref = useRef<HTMLLIElement>(null)
  const [mins, setMins] = useState("")

  useEffect(() => {
    if (focus) {
      setOpen(true)
      ref.current?.scrollIntoView({ block: "start", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" })
    }
  }, [focus])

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
              aria-label={`Chapter ${n}: ${c.title}. ${statusLabel[c.status]}. ${open ? "Collapse" : "Expand"}`}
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
            {c.minutes > 0 && (
              <Badge variant="outline" className="tabular-nums">
                <ClockIcon aria-hidden="true" /> {minutes(c.minutes)}
              </Badge>
            )}
          </div>
          <StatusSelect className="hidden sm:flex" n={n} value={c.status} onChange={(st) => void update({ status: st }, `Chapter marked ${statusLabel[st]}`)} />
        </div>
        <CollapsibleContent>
          <div className="flex flex-col gap-4 border-t px-3 pt-3 pb-4 sm:pl-[3.25rem]">
            <div className="flex flex-wrap items-center gap-2 sm:hidden">
              <StatusSelect n={n} value={c.status} onChange={(st) => void update({ status: st }, `Chapter marked ${statusLabel[st]}`)} />
              {c.ticketCount > 0 && (
                <Badge variant="outline" className="tabular-nums">
                  <TicketIcon aria-hidden="true" /> {c.ticketsDone}/{c.ticketCount}
                </Badge>
              )}
              {c.minutes > 0 && (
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
              <Button size="sm" variant="outline" onClick={() => void b.ask(`Help me study chapter ${n} "${c.title}" of my chapter-view plan ${plan.key}.`)}>
                <MessageSquareIcon aria-hidden="true" /> Study With Assistant
              </Button>
              {c.ticketCount > 0 && (
                <Button size="sm" variant="ghost" onClick={() => void b.navigate({ view: "board", plan: plan.id, filter: c.title })}>
                  <TicketIcon aria-hidden="true" /> View Tickets
                </Button>
              )}
              <form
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
              </form>
            </div>
          </div>
        </CollapsibleContent>
      </Collapsible>
    </li>
  )
}

function StatusSelect({ n, value, onChange, className }: { n: number; value: ChapterStatus; onChange: (s: ChapterStatus) => void; className?: string }) {
  return (
    <Select value={value} onValueChange={(s) => onChange(s as ChapterStatus)}>
      <SelectTrigger size="sm" className={cn("w-[8.5rem]", className)} aria-label={`Status of chapter ${n}`}>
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

