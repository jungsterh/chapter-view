import { ArrowRightIcon, BookOpenIcon, DownloadIcon, KanbanSquareIcon, PinIcon, PlusIcon, SparklesIcon } from "lucide-react"
import { toast } from "sonner"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "@/components/ui/card"
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty"
import { FORMAT_ICON, KeyBadge, ProgressRow, Section } from "@/components/cv"
import { useBridge } from "@/bridge"
import { ago, minutes } from "@/format"
import type { DashboardView } from "@/types"

export function DashboardScreen({ v }: { v: DashboardView }) {
  const b = useBridge()

  if (v.plans.length === 0 && v.recentApps.length === 0) {
    return (
      <Empty className="border border-dashed">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <BookOpenIcon aria-hidden="true" />
          </EmptyMedia>
          <EmptyTitle>No Plans Yet</EmptyTitle>
          <EmptyDescription>
            Ask the assistant for a study plan or a project plan. chapter-view keeps the original plan, its chapters, a ticket board and every micro app you save.
          </EmptyDescription>
        </EmptyHeader>
        <EmptyContent className="flex-row justify-center">
          <Button onClick={() => void b.ask("Help me make a study plan with chapters, then save it with chapter-view (save_plan with createTickets: sections).")}>
            <SparklesIcon aria-hidden="true" /> Create a Study Plan
          </Button>
          <Button variant="outline" onClick={() => void b.ask("Help me make a project plan with milestones, then save it with chapter-view as a project with tickets.")}>
            Create a Project Plan
          </Button>
        </EmptyContent>
      </Empty>
    )
  }

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 className="text-lg font-semibold tracking-tight">Your Plans</h1>
          <p className="text-muted-foreground text-xs tabular-nums">
            {v.plans.length} {v.plans.length === 1 ? "plan" : "plans"} · {v.recentApps.length} recent micro {v.recentApps.length === 1 ? "app" : "apps"}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="ghost" onClick={() => void downloadBackup(b)}>
            <DownloadIcon aria-hidden="true" /> Download Backup
          </Button>
          <Button size="sm" variant="outline" onClick={() => void b.ask("Help me make a new plan and save it with chapter-view.")}>
            <PlusIcon aria-hidden="true" /> New Plan
          </Button>
        </div>
      </div>

      {v.plans.length > 0 && (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {v.plans.map((p) => (
            <Card key={p.id} className="gap-4 py-4">
              <CardHeader className="px-4">
                <div className="flex items-center gap-1.5">
                  <KeyBadge>{p.key}</KeyBadge>
                  <Badge variant="outline" className="capitalize">
                    {p.kind}
                  </Badge>
                  {p.archived && <Badge variant="outline">Archived</Badge>}
                  <span className="text-muted-foreground ml-auto text-xs tabular-nums">{ago(p.updatedAt)}</span>
                </div>
                <CardTitle className="line-clamp-2 leading-snug break-words">{p.title}</CardTitle>
                {p.description && <CardDescription className="line-clamp-2 text-xs break-words">{p.description}</CardDescription>}
              </CardHeader>
              <CardContent className="flex flex-col gap-3 px-4">
                <ProgressRow label="Chapters" p={p.chapterProgress} />
                {p.ticketProgress.total > 0 && <ProgressRow label="Tickets" p={p.ticketProgress} tone="success" />}
                <div className="text-muted-foreground flex flex-wrap gap-x-3 gap-y-1 text-xs">
                  {p.currentChapter && (
                    <span className="min-w-0 truncate">
                      Up next: <span className="text-foreground font-medium">{p.currentChapter.title}</span>
                    </span>
                  )}
                  {p.minutes > 0 && <span className="tabular-nums">{minutes(p.minutes)}</span>}
                  {p.appCount > 0 && (
                    <span className="tabular-nums">
                      {p.appCount} micro {p.appCount === 1 ? "app" : "apps"}
                    </span>
                  )}
                </div>
              </CardContent>
              <CardFooter className="gap-2 px-4">
                <Button size="sm" onClick={() => void b.navigate({ view: "plan", plan: p.id })}>
                  Open Plan <ArrowRightIcon aria-hidden="true" />
                </Button>
                <Button size="sm" variant="ghost" onClick={() => void b.navigate({ view: "board", plan: p.id })}>
                  <KanbanSquareIcon aria-hidden="true" /> Board
                </Button>
              </CardFooter>
            </Card>
          ))}
        </div>
      )}

      {v.recentApps.length > 0 && (
        <Section
          title="Recent Micro Apps"
          action={
            <Button size="sm" variant="link" className="h-auto p-0 text-xs" onClick={() => void b.navigate({ view: "library" })}>
              View Library
            </Button>
          }
        >
          <ul className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
            {v.recentApps.map((a) => {
              const Icon = FORMAT_ICON[a.format]
              return (
                <li key={a.id}>
                  <button
                    type="button"
                    onClick={() => void b.navigate({ view: "app", app: a.id })}
                    className="hover:bg-accent focus-visible:ring-ring/50 flex w-full min-w-0 items-center gap-3 rounded-lg border p-2.5 text-left transition-colors outline-none focus-visible:ring-[3px]"
                  >
                    <span className="bg-muted text-muted-foreground grid size-9 shrink-0 place-items-center rounded-md">
                      <Icon className="size-4" aria-hidden="true" />
                    </span>
                    <span className="flex min-w-0 flex-col">
                      <span className="flex items-center gap-1 truncate text-sm font-medium">
                        {a.pinned && <PinIcon className="size-3 shrink-0" aria-label="Pinned" />}
                        <span className="truncate">{a.title}</span>
                      </span>
                      <span className="text-muted-foreground truncate text-xs">
                        {[a.planKey, a.chapterTitle, `v${a.latestVersion}`].filter(Boolean).join(" · ")}
                      </span>
                    </span>
                  </button>
                </li>
              )
            })}
          </ul>
        </Section>
      )}

      {v.activity.length > 0 && (
        <Section title="Recent Activity">
          <ol className="divide-y rounded-lg border text-xs">
            {v.activity.slice(0, 10).map((a, i) => (
              <li key={i} className="flex gap-3 px-3 py-2">
                <time dateTime={a.at} className="text-muted-foreground w-24 shrink-0 tabular-nums">
                  {ago(a.at)}
                </time>
                <span className="min-w-0 break-words">{a.text}</span>
              </li>
            ))}
          </ol>
        </Section>
      )}
    </div>
  )
}

/** Download all data (including micro app sources) as one JSON file, through the host. */
async function downloadBackup(b: ReturnType<typeof useBridge>) {
  try {
    const data = await b.call<unknown>("ui_backup", {})
    const day = new Date().toISOString().slice(0, 10)
    const r = await b.app.downloadFile({
      contents: [{ type: "resource", resource: { uri: `file:///chapter-view-backup-${day}.json`, mimeType: "application/json", text: JSON.stringify(data, null, 2) } }],
    })
    if ((r as { isError?: boolean }).isError) throw new Error("denied")
    toast.success("Backup ready")
  } catch {
    toast.error("The host did not allow the download. Ask Claude: “export all my chapter-view data”.")
  }
}
