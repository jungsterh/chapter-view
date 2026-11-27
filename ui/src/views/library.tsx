import { useState } from "react"
import { LibraryIcon, PinIcon, PinOffIcon, SearchIcon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { FORMAT_ICON, FormatBadge } from "@/components/cv"
import { useBridge } from "@/bridge"
import { ago } from "@/format"
import type { LibraryView, MicroAppFormat } from "@/types"

const ALL = "__all__"
const FORMATS: MicroAppFormat[] = ["html", "react", "svg", "mermaid", "markdown", "json"]

export function LibraryScreen({ v }: { v: LibraryView }) {
  const b = useBridge()
  const [query, setQuery] = useState(v.query ?? "")
  const [format, setFormat] = useState(ALL)
  const reload = (next: { plan?: string; query?: string; format?: string }) =>
    void b.navigate({
      view: "library",
      plan: next.plan ?? v.planId,
      query: (next.query ?? query).trim() || undefined,
      format: (next.format ?? format) === ALL ? undefined : (next.format ?? format),
    })

  return (
    <div className="flex flex-col gap-4">
      <div>
        <h1 className="text-lg font-semibold tracking-tight">Micro App Library</h1>
        <p className="text-muted-foreground text-xs">Interactive apps, diagrams and docs saved from your chats. Open one to use it again.</p>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <form
          role="search"
          className="relative flex min-w-48 flex-1 items-center"
          onSubmit={(e) => {
            e.preventDefault()
            reload({})
          }}
        >
          <SearchIcon className="text-muted-foreground pointer-events-none absolute left-2.5 size-3.5" aria-hidden="true" />
          <Input type="search" name="q" aria-label="Search micro apps" autoComplete="off" placeholder="Search title, description, tag…" value={query} onChange={(e) => setQuery(e.target.value)} className="h-8 pl-8" />
        </form>
        <Select value={v.planId ?? ALL} onValueChange={(p) => reload({ plan: p === ALL ? "" : p })}>
          <SelectTrigger size="sm" className="w-44" aria-label="Plan">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ALL}>All Plans</SelectItem>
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
        <Select
          value={format}
          onValueChange={(f) => {
            setFormat(f)
            reload({ format: f })
          }}
        >
          <SelectTrigger size="sm" className="w-36" aria-label="Format">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ALL}>All Formats</SelectItem>
            {FORMATS.map((f) => (
              <SelectItem key={f} value={f} className="uppercase">
                {f}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>

      {v.apps.length === 0 ? (
        <Empty className="border border-dashed">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <LibraryIcon aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>{v.query || v.planId || format !== ALL ? "No Matches" : "No Micro Apps Saved"}</EmptyTitle>
            <EmptyDescription>
              {v.query || v.planId || format !== ALL
                ? "Change the search or the filters."
                : "When the assistant makes an interactive app, a diagram or a useful doc, ask it to save it to chapter-view. It shows up here."}
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {v.apps.map((a) => {
            const Icon = FORMAT_ICON[a.format]
            return (
              <li key={a.id}>
                <Card className="h-full gap-0 overflow-hidden py-0">
                  <div className="bg-muted relative grid h-20 place-items-center">
                    <Icon className="text-muted-foreground size-7" aria-hidden="true" />
                    <Button
                      variant="ghost"
                      size="icon"
                      className="absolute top-1.5 right-1.5 size-7"
                      aria-label={a.pinned ? `Unpin ${a.title}` : `Pin ${a.title}`}
                      aria-pressed={a.pinned}
                      onClick={() => void b.mutate("ui_update_micro_app", { app: a.id, pinned: !a.pinned }, a.pinned ? "Unpinned" : "Pinned")}
                    >
                      {a.pinned ? <PinIcon className="fill-current" aria-hidden="true" /> : <PinOffIcon className="opacity-50" aria-hidden="true" />}
                    </Button>
                  </div>
                  <div className="flex flex-1 flex-col gap-2 p-3">
                    <div className="flex items-center gap-1.5">
                      <FormatBadge format={a.format} />
                      <span className="text-muted-foreground text-xs tabular-nums">v{a.latestVersion}</span>
                      <span className="text-muted-foreground ml-auto text-xs tabular-nums">{ago(a.updatedAt)}</span>
                    </div>
                    <h3 className="line-clamp-2 text-sm font-medium break-words">{a.title}</h3>
                    {a.description && <p className="text-muted-foreground line-clamp-2 text-xs break-words">{a.description}</p>}
                    {(a.planKey || a.tags.length > 0) && (
                      <div className="flex min-w-0 flex-wrap gap-1">
                        {a.planKey && (
                          <Badge variant="secondary" className="max-w-full font-normal">
                            <span translate="no" className="font-mono font-semibold">
                              {a.planKey}
                            </span>
                            {a.chapterTitle && <span className="truncate">› {a.chapterTitle}</span>}
                          </Badge>
                        )}
                        {a.tags.map((t) => (
                          <Badge key={t} variant="outline" className="font-normal">
                            {t}
                          </Badge>
                        ))}
                      </div>
                    )}
                    <Button size="sm" className="mt-auto w-fit" onClick={() => void b.navigate({ view: "app", app: a.id })}>
                      Open App
                    </Button>
                  </div>
                </Card>
              </li>
            )
          })}
        </ul>
      )}
    </div>
  )
}
