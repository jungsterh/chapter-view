import { useEffect, useMemo, useState } from "react"
import { ArrowLeftIcon, LayersIcon, PinIcon, PinOffIcon, SearchIcon, SparklesIcon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty"
import { Input } from "@/components/ui/input"
import { FORMAT_ICON, FormatBadge, Section } from "@/components/cv"
import { useBridge } from "@/bridge"
import { ago } from "@/format"
import type { LibraryView, MicroAppSummary, PlanDetailView } from "@/types"

function matches(a: MicroAppSummary, q: string) {
  const s = q.trim().toLowerCase()
  return !s || a.title.toLowerCase().includes(s) || a.description.toLowerCase().includes(s) || a.tags.some((t) => t.toLowerCase().includes(s))
}

/** Apps tab of a plan: the plan's micro apps, grouped by chapter (or milestone). */
export function AppsTab({ v, chapterWord }: { v: PlanDetailView; chapterWord: string }) {
  const b = useBridge()
  const [query, setQuery] = useState(v.query ?? "")
  // Claude can open this tab again with another search while it is open.
  useEffect(() => setQuery(v.query ?? ""), [v.query])
  const shown = useMemo(() => v.apps.filter((a) => matches(a, query)), [v.apps, query])
  const groups = useMemo(() => {
    const out = v.chapters
      .map((c, i) => ({ id: c.id, title: `${chapterWord} ${i + 1}: ${c.title}`, apps: shown.filter((a) => a.chapterId === c.id) }))
      .filter((g) => g.apps.length > 0)
    const known = new Set(v.chapters.map((c) => c.id))
    const loose = shown.filter((a) => !a.chapterId || !known.has(a.chapterId))
    if (loose.length) out.push({ id: "_none", title: `No ${chapterWord.toLowerCase()}`, apps: loose })
    return out
  }, [v.chapters, shown, chapterWord])

  if (v.apps.length === 0) {
    return (
      <Empty className="border border-dashed">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <LayersIcon aria-hidden="true" />
          </EmptyMedia>
          <EmptyTitle>No Micro Apps Yet</EmptyTitle>
          <EmptyDescription>When the assistant makes a quiz, a diagram or a cheat sheet for this plan, ask it to save it to chapter-view. It shows up here, under its {chapterWord.toLowerCase()}.</EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          <Button size="sm" onClick={() => void b.ask(`Make a useful micro app (for example a quiz) for my chapter-view plan ${v.plan.key} "${v.plan.title}", then save it to chapter-view linked to the right ${chapterWord.toLowerCase()}.`)}>
            <SparklesIcon aria-hidden="true" /> Ask for a Micro App
          </Button>
        </EmptyContent>
      </Empty>
    )
  }

  return (
    <div className="flex flex-col gap-5">
      {(v.apps.length > 4 || query.trim() !== "") && <SearchBox value={query} onChange={setQuery} />}
      {groups.length === 0 && <p className="text-muted-foreground text-sm">No micro apps match “{query}”.</p>}
      {groups.map((g) => (
        <Section key={g.id} title={g.title}>
          <AppGrid apps={g.apps} />
        </Section>
      ))}
    </div>
  )
}

/** Micro apps that belong to no plan, or a search of all micro apps. */
export function LibraryScreen({ v }: { v: LibraryView }) {
  const b = useBridge()
  const [query, setQuery] = useState(v.query ?? "")
  return (
    <div className="flex flex-col gap-4">
      <Button variant="ghost" size="sm" className="text-muted-foreground -ml-2 w-fit" onClick={() => void b.navigate({ view: "plans" })}>
        <ArrowLeftIcon aria-hidden="true" /> All Plans
      </Button>
      <div>
        <h1 className="text-lg font-semibold tracking-tight">{v.query ? "Micro App Search" : "Apps Without a Plan"}</h1>
        <p className="text-muted-foreground text-xs">
          {v.query ? `Micro apps of all plans that match “${v.query}”.` : "Micro apps saved from your chats that are not linked to a plan."}
        </p>
      </div>
      <form
        role="search"
        onSubmit={(e) => {
          e.preventDefault()
          void b.navigate({ view: "library", query: query.trim() || undefined })
        }}
      >
        <SearchBox value={query} onChange={setQuery} label="Search all micro apps" />
      </form>
      {v.apps.length === 0 ? (
        <Empty className="border border-dashed">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <LayersIcon aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>{v.query ? "No Matches" : "Nothing Here"}</EmptyTitle>
            <EmptyDescription>{v.query ? "Change the search." : "Every saved micro app belongs to a plan. Open a plan and go to its Apps tab."}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <AppGrid apps={v.apps} showPlan />
      )}
    </div>
  )
}

function SearchBox({ value, onChange, label = "Search micro apps" }: { value: string; onChange: (s: string) => void; label?: string }) {
  return (
    <div className="relative flex max-w-md items-center">
      <SearchIcon className="text-muted-foreground pointer-events-none absolute left-2.5 size-3.5" aria-hidden="true" />
      <Input type="search" name="q" aria-label={label} autoComplete="off" placeholder="Search title, description, tag…" value={value} onChange={(e) => onChange(e.target.value)} className="h-8 pl-8" />
    </div>
  )
}

function AppGrid({ apps, showPlan }: { apps: MicroAppSummary[]; showPlan?: boolean }) {
  const b = useBridge()
  return (
    <ul className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
      {apps.map((a) => {
        const Icon = FORMAT_ICON[a.format]
        return (
          <li key={a.id} className="bg-card relative flex min-w-0 items-start gap-3 rounded-xl border p-2.5 pr-11">
            <span className="bg-muted text-muted-foreground grid size-10 shrink-0 place-items-center rounded-md">
              <Icon className="size-4" aria-hidden="true" />
            </span>
            <span className="flex min-w-0 flex-1 flex-col gap-1">
              <button
                type="button"
                onClick={() => void b.navigate({ view: "app", app: a.id })}
                className="focus-visible:ring-ring/50 line-clamp-2 rounded-sm text-left text-sm font-medium break-words outline-none after:absolute after:inset-0 after:rounded-xl hover:underline focus-visible:ring-[3px]"
              >
                {a.title}
              </button>
              {a.description && <span className="text-muted-foreground line-clamp-2 text-xs break-words">{a.description}</span>}
              <span className="text-muted-foreground flex min-w-0 flex-wrap items-center gap-1.5 text-xs">
                <FormatBadge format={a.format} />
                <span className="tabular-nums">v{a.latestVersion}</span>
                <span className="tabular-nums">· {ago(a.updatedAt)}</span>
                {showPlan && a.planKey && (
                  <Badge variant="secondary" className="max-w-full font-normal">
                    <span translate="no" className="font-mono font-semibold">
                      {a.planKey}
                    </span>
                    {a.chapterTitle && <span className="truncate">› {a.chapterTitle}</span>}
                  </Badge>
                )}
              </span>
            </span>
            <Button
              variant="ghost"
              size="icon"
              className="absolute top-1.5 right-1.5 z-10 size-8"
              aria-label={a.pinned ? `Unpin ${a.title}` : `Pin ${a.title}`}
              aria-pressed={a.pinned}
              onClick={() => void b.mutate("ui_update_micro_app", { app: a.id, pinned: !a.pinned }, a.pinned ? "Unpinned" : "Pinned")}
            >
              {a.pinned ? <PinIcon className="fill-current" aria-hidden="true" /> : <PinOffIcon className="opacity-40" aria-hidden="true" />}
            </Button>
          </li>
        )
      })}
    </ul>
  )
}
