import { useEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent } from "react"
import { ArrowDownIcon, ArrowRightLeftIcon, ArrowUpIcon, BookOpenIcon, CalendarIcon, CheckIcon, KanbanSquareIcon, PlusIcon, SearchIcon, XIcon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Kbd } from "@/components/ui/kbd"
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import { KeyBadge, PriorityDot, TypeIcon } from "@/components/cv"
import { cn } from "@/lib/utils"
import { useBridge } from "@/bridge"
import { date } from "@/format"
import type { BoardColumn, BoardView, Ticket } from "@/types"
import { TicketSheet } from "@/views/ticket-sheet"

export function BoardScreen({ v }: { v: BoardView }) {
  const b = useBridge()
  const [tickets, setTickets] = useState<Ticket[]>(v.tickets)
  const [dragId, setDragIdState] = useState<string | null>(null)
  // A ref, so drag events always see the current ticket (state updates are async).
  const dragRef = useRef<string | null>(null)
  const dropRef = useRef<{ col: string; index: number } | null>(null)
  const setDragId = (id: string | null) => {
    dragRef.current = id
    setDragIdState(id)
  }
  const [drop, setDrop] = useState<{ col: string; index: number } | null>(null)
  const [openTicket, setOpenTicket] = useState<Ticket | "new" | null>(null)
  const [filter, setFilter] = useState(v.filter ?? "")
  const [announce, setAnnounce] = useState("")
  useEffect(() => setTickets(v.tickets), [v.tickets])
  useEffect(() => setFilter(v.filter ?? ""), [v.filter])

  const chapterTitle = useMemo(() => new Map((v.plan?.chapters ?? []).map((c) => [c.id, c.title])), [v.plan])
  const lanes = useMemo(() => {
    const m = new Map<string, Ticket[]>()
    for (const c of v.columns) m.set(c.id, [])
    for (const t of tickets) m.get(t.status)?.push(t)
    for (const l of m.values()) l.sort((a, z) => a.rank - z.rank)
    return m
  }, [tickets, v.columns])

  if (!v.plan) {
    return (
      <Empty className="border border-dashed">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <KanbanSquareIcon aria-hidden="true" />
          </EmptyMedia>
          <EmptyTitle>No Board Yet</EmptyTitle>
          <EmptyDescription>Every plan has a board. Ask the assistant to make a plan first.</EmptyDescription>
        </EmptyHeader>
      </Empty>
    )
  }
  const plan = v.plan

  /** Move a ticket. Updates the screen at once, then saves. */
  const move = async (t: Ticket, col: BoardColumn, index: number) => {
    const lane = (lanes.get(col.id) ?? []).filter((x) => x.id !== t.id)
    const pos = Math.max(0, Math.min(index, lane.length))
    lane.splice(pos, 0, { ...t, status: col.id })
    const ranked = new Map(lane.map((x, i) => [x.id, i]))
    setTickets((all) => all.map((x) => (x.id === t.id ? { ...x, status: col.id, rank: ranked.get(x.id)! } : ranked.has(x.id) ? { ...x, rank: ranked.get(x.id)! } : x)))
    setAnnounce(`${t.key} moved to ${col.name}, position ${pos + 1}.`)
    await b.mutate("update_tickets", { update: [{ ticket: t.key, status: col.id, position: pos }] })
  }

  const onDragOver = (e: DragEvent<HTMLDivElement>, col: string) => {
    const dragId = dragRef.current
    if (!dragId) return
    e.preventDefault()
    e.dataTransfer.dropEffect = "move"
    const cards = Array.from(e.currentTarget.querySelectorAll<HTMLElement>("[data-ticket]")).filter((el) => el.dataset.ticket !== dragId)
    let index = cards.length
    for (let i = 0; i < cards.length; i++) {
      const r = cards[i]!.getBoundingClientRect()
      if (e.clientY < r.top + r.height / 2) {
        index = i
        break
      }
    }
    if (dropRef.current?.col !== col || dropRef.current.index !== index) {
      dropRef.current = { col, index }
      setDrop({ col, index })
    }
  }

  const onDrop = (e: DragEvent<HTMLDivElement>, col: BoardColumn) => {
    e.preventDefault()
    const t = tickets.find((x) => x.id === dragRef.current)
    const d = dropRef.current
    const index = d?.col === col.id ? d.index : (lanes.get(col.id)?.length ?? 0)
    setDragId(null)
    dropRef.current = null
    setDrop(null)
    if (t) void move(t, col, index)
  }

  /** Keyboard alternative to drag and drop: Alt + arrows. */
  const onTicketKey = (e: KeyboardEvent<HTMLButtonElement>, t: Ticket) => {
    if (!e.altKey) return
    const ci = v.columns.findIndex((c) => c.id === t.status)
    const lane = lanes.get(t.status) ?? []
    const i = lane.findIndex((x) => x.id === t.id)
    let target: { col: BoardColumn; index: number } | null = null
    if (e.key === "ArrowRight" && ci < v.columns.length - 1) target = { col: v.columns[ci + 1]!, index: lanes.get(v.columns[ci + 1]!.id)?.length ?? 0 }
    if (e.key === "ArrowLeft" && ci > 0) target = { col: v.columns[ci - 1]!, index: lanes.get(v.columns[ci - 1]!.id)?.length ?? 0 }
    if (e.key === "ArrowUp" && i > 0) target = { col: v.columns[ci]!, index: i - 1 }
    if (e.key === "ArrowDown" && i < lane.length - 1) target = { col: v.columns[ci]!, index: i + 1 }
    if (target) {
      e.preventDefault()
      void move(t, target.col, target.index).then(() => {
        requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-ticket="${t.id}"] > button`)?.focus())
      })
    }
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <Select value={plan.id} onValueChange={(id) => void b.navigate({ view: "board", plan: id })}>
          <SelectTrigger size="sm" className="max-w-64 min-w-0" aria-label="Plan">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {v.plans.map((p) => (
              <SelectItem key={p.id} value={p.id}>
                <span translate="no" className="font-mono text-xs font-semibold">
                  {p.key}
                </span>
                <span className="truncate">{p.title}</span>
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <form
          role="search"
          className="relative flex min-w-40 flex-1 items-center sm:max-w-72"
          onSubmit={(e) => {
            e.preventDefault()
            void b.navigate({ view: "board", plan: plan.id, filter: filter.trim() || undefined })
          }}
        >
          <SearchIcon className="text-muted-foreground pointer-events-none absolute left-2.5 size-3.5" aria-hidden="true" />
          <Input
            type="search"
            name="filter"
            aria-label="Filter tickets"
            autoComplete="off"
            spellCheck={false}
            placeholder="Filter: text, label, bug, high…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            className="h-8 pl-8"
          />
        </form>
        {v.filter && (
          <Button size="sm" variant="ghost" onClick={() => void b.navigate({ view: "board", plan: plan.id })}>
            <XIcon aria-hidden="true" /> Clear Filter
          </Button>
        )}
        <div className="flex-1" />
        <Button size="sm" variant="ghost" onClick={() => void b.navigate({ view: "plan", plan: plan.id })}>
          <BookOpenIcon aria-hidden="true" /> Chapters
        </Button>
        <Button size="sm" onClick={() => setOpenTicket("new")}>
          <PlusIcon aria-hidden="true" /> New Ticket
        </Button>
      </div>
      <p className="text-muted-foreground hidden text-xs sm:block">
        Drag tickets between columns, or focus a ticket and press <Kbd>Alt</Kbd>&nbsp;+&nbsp;<Kbd>←</Kbd>/<Kbd>→</Kbd> to move it and <Kbd>Alt</Kbd>&nbsp;+&nbsp;<Kbd>↑</Kbd>/<Kbd>↓</Kbd> to reorder.
      </p>
      <div className="sr-only" aria-live="polite">
        {announce}
      </div>

      <nav aria-label="Columns" className="relative -mx-1 flex gap-1.5 overflow-x-auto px-1 sm:hidden">
        {v.columns.map((col) => (
          <Button
            key={col.id}
            size="sm"
            variant="outline"
            className="shrink-0 rounded-full"
            onClick={() => document.getElementById(`col-${col.id}`)?.scrollIntoView({ inline: "start", block: "nearest", behavior: "smooth" })}
          >
            {col.name}
            <span className="text-muted-foreground tabular-nums">{lanes.get(col.id)?.length ?? 0}</span>
          </Button>
        ))}
      </nav>

      <div className="relative -mx-1 snap-x snap-mandatory overflow-x-auto scroll-px-1 px-1 pb-2 sm:snap-none" style={{ overscrollBehaviorX: "contain" }}>
        <div className="grid auto-cols-[86%] grid-flow-col items-start gap-3 sm:auto-cols-[minmax(12rem,1fr)]">
          {v.columns.map((col) => {
            const lane = lanes.get(col.id) ?? []
            const overWip = col.wipLimit !== undefined && lane.length > col.wipLimit
            return (
              <section
                key={col.id}
                id={`col-${col.id}`}
                aria-label={`${col.name} column, ${lane.length} tickets`}
                className="bg-muted/60 flex snap-start flex-col gap-2 rounded-xl p-2"
              >
                <header className="flex items-center gap-2 px-1 pt-0.5">
                  <h3 className="text-muted-foreground truncate text-xs font-semibold tracking-wider uppercase">{col.name}</h3>
                  <Badge variant="secondary" className={cn("h-5 min-w-5 px-1.5 tabular-nums", overWip && "text-destructive")}>
                    {lane.length}
                    {col.wipLimit !== undefined && `/${col.wipLimit}`}
                  </Badge>
                  {col.done && <span className="sr-only">(counts as done)</span>}
                </header>
                <div
                  className={cn("flex min-h-12 flex-col gap-2 rounded-lg transition-[box-shadow]", dragId && drop?.col === col.id && "ring-ring/40 ring-2")}
                  onDragOver={(e) => onDragOver(e, col.id)}
                  onDragLeave={(e) => {
                    if (!e.currentTarget.contains(e.relatedTarget as Node)) setDrop((d) => (d?.col === col.id ? null : d))
                  }}
                  onDrop={(e) => onDrop(e, col)}
                >
                  {lane.map((t) => (
                    <div key={t.id} className="flex flex-col gap-2">
                      {dragId && drop?.col === col.id && t.id !== dragId && lane.filter((x) => x.id !== dragId).indexOf(t) === drop.index && (
                        <div className="bg-ring h-0.5 rounded-full" aria-hidden="true" />
                      )}
                      <TicketCard
                        t={t}
                        chapter={t.chapterId ? chapterTitle.get(t.chapterId) : undefined}
                        dragging={dragId === t.id}
                        onOpen={() => setOpenTicket(t)}
                        onKeyDown={(e) => onTicketKey(e, t)}
                        columns={v.columns}
                        position={lane.indexOf(t)}
                        laneSize={lane.length}
                        onMove={(c, index) => void move(t, c, index ?? lanes.get(c.id)?.length ?? 0)}
                        onDragStart={(e) => {
                          e.dataTransfer.effectAllowed = "move"
                          e.dataTransfer.setData("text/plain", t.key)
                          setDragId(t.id)
                        }}
                        onDragEnd={() => {
                          setDragId(null)
                          dropRef.current = null
                          setDrop(null)
                        }}
                      />
                    </div>
                  ))}
                  {dragId && drop?.col === col.id && drop.index >= lane.filter((x) => x.id !== dragId).length && <div className="bg-ring h-0.5 rounded-full" aria-hidden="true" />}
                </div>
                <QuickAdd plan={plan.id} col={col} />
              </section>
            )
          })}
        </div>
      </div>

      <TicketSheet
        key={openTicket === "new" ? "new" : openTicket?.id ?? "none"}
        open={openTicket !== null}
        onOpenChange={(o) => !o && setOpenTicket(null)}
        ticket={openTicket === "new" ? null : openTicket}
        board={v}
      />
    </div>
  )
}

function TicketCard({
  t,
  chapter,
  dragging,
  onOpen,
  onKeyDown,
  onDragStart,
  onDragEnd,
  columns,
  position,
  laneSize,
  onMove,
}: {
  t: Ticket
  chapter?: string
  dragging: boolean
  onOpen: () => void
  onKeyDown: (e: KeyboardEvent<HTMLButtonElement>) => void
  onDragStart: (e: DragEvent<HTMLDivElement>) => void
  onDragEnd: () => void
  columns: BoardColumn[]
  position: number
  laneSize: number
  /** index undefined = end of the column */
  onMove: (col: BoardColumn, index?: number) => void
}) {
  const here = columns.find((c) => c.id === t.status)
  return (
    <div
      data-ticket={t.id}
      draggable
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      className={cn(
        "bg-card hover:border-input relative cursor-grab rounded-lg border shadow-xs transition-[border-color,opacity,box-shadow] select-none focus-within:shadow-sm active:cursor-grabbing",
        dragging && "opacity-40",
      )}
    >
      <button
        type="button"
        onClick={onOpen}
        onKeyDown={onKeyDown}
        aria-label={`${t.key}: ${t.title}. ${t.type}, ${t.priority} priority. Press Enter to edit.`}
        className="focus-visible:ring-ring/50 flex w-full flex-col gap-2 rounded-lg p-2.5 pr-10 text-left outline-none focus-visible:ring-[3px]"
      >
        <span className="line-clamp-3 text-[13px] leading-snug break-words">{t.title}</span>
        <span className="text-muted-foreground flex min-w-0 flex-wrap items-center gap-1.5 text-[11px]">
          <TypeIcon type={t.type} />
          <span translate="no" className="text-foreground/80 font-mono font-semibold">
            {t.key}
          </span>
          <PriorityDot priority={t.priority} />
          {t.points !== undefined && (
            <span className="bg-muted rounded-full px-1.5 tabular-nums" title="Story points">
              {t.points}
            </span>
          )}
          {t.due && (
            <span className="inline-flex items-center gap-0.5 tabular-nums">
              <CalendarIcon className="size-3" aria-hidden="true" />
              {date(t.due)}
            </span>
          )}
        </span>
        {(chapter || t.labels.length > 0) && (
          <span className="flex min-w-0 flex-wrap gap-1">
            {chapter && (
              <span className="bg-info-soft text-info max-w-full truncate rounded px-1.5 py-px text-[10.5px]" title={`Chapter: ${chapter}`}>
                {chapter}
              </span>
            )}
            {t.labels.map((l) => (
              <span key={l} className="bg-muted max-w-full truncate rounded px-1.5 py-px text-[10.5px]">
                {l}
              </span>
            ))}
          </span>
        )}
      </button>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="ghost" size="icon" className="text-muted-foreground absolute top-1 right-1 size-8" aria-label={`Move ${t.key}`}>
            <ArrowRightLeftIcon aria-hidden="true" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-48">
          <DropdownMenuLabel className="text-muted-foreground text-xs font-normal">Move {t.key} to</DropdownMenuLabel>
          {columns.map((c) => (
            <DropdownMenuItem key={c.id} disabled={c.id === t.status} onSelect={() => onMove(c)}>
              {c.id === t.status ? <CheckIcon aria-hidden="true" /> : <span className="size-4" aria-hidden="true" />}
              {c.name}
            </DropdownMenuItem>
          ))}
          {here && laneSize > 1 && <DropdownMenuSeparator />}
          {here && position > 0 && (
            <DropdownMenuItem onSelect={() => onMove(here, position - 1)}>
              <ArrowUpIcon aria-hidden="true" /> Move Up
            </DropdownMenuItem>
          )}
          {here && position < laneSize - 1 && (
            <DropdownMenuItem onSelect={() => onMove(here, position + 1)}>
              <ArrowDownIcon aria-hidden="true" /> Move Down
            </DropdownMenuItem>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  )
}

function QuickAdd({ plan, col }: { plan: string; col: BoardColumn }) {
  const b = useBridge()
  const [open, setOpen] = useState(false)
  const [saving, setSaving] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (open) input.current?.focus()
  }, [open])
  if (!open) {
    return (
      <Button size="sm" variant="ghost" className="text-muted-foreground justify-start" onClick={() => setOpen(true)}>
        <PlusIcon aria-hidden="true" /> Add Ticket
      </Button>
    )
  }
  return (
    <form
      className="flex flex-col gap-1.5"
      onSubmit={async (e) => {
        e.preventDefault()
        const title = input.current?.value.trim()
        if (!title) return
        setSaving(true)
        const ok = await b.mutate("update_tickets", { plan, create: [{ title, status: col.id }] })
        setSaving(false)
        if (ok && input.current) input.current.value = ""
      }}
      onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
    >
      <Input ref={input} name="title" aria-label={`New ticket title in ${col.name}`} autoComplete="off" placeholder="Ticket title…" className="bg-background h-8" />
      <div className="flex gap-1.5">
        <Button size="sm" type="submit" disabled={saving}>
          {saving ? "Adding…" : "Add"}
        </Button>
        <Button size="sm" type="button" variant="ghost" onClick={() => setOpen(false)}>
          Cancel
        </Button>
      </div>
    </form>
  )
}
