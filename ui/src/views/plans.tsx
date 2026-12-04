import { BookOpenIcon, ChevronRightIcon, KanbanSquareIcon, LayersIcon, SparklesIcon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty"
import { Progress } from "@/components/ui/progress"
import { KeyBadge } from "@/components/cv"
import { useBridge } from "@/bridge"
import { pct } from "@/format"
import type { PlanSummary, PlansView } from "@/types"

const STUDY_ASK = "Help me make a study plan with chapters and sections, then save it with chapter-view (save_plan, kind study)."
const PROJECT_ASK = "Help me make a project plan with milestones, then save it with chapter-view (save_plan, kind project, createTickets sections)."

/** The short plan list. It replaces the old dashboard: title, type, progress and "up next". Nothing else. */
export function PlansScreen({ v }: { v: PlansView }) {
  const b = useBridge()
  // The server leaves out archived plans unless they were asked for (open_dashboard includeArchived).
  const plans = v.plans

  return (
    <div className="flex flex-col gap-4">
      {plans.length === 0 ? (
        <Empty className="border border-dashed">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <BookOpenIcon aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>No Plans Yet</EmptyTitle>
            <EmptyDescription>
              Ask the assistant for a plan. A study plan has chapters to tick. A project plan has milestones and a ticket board. chapter-view keeps the original plan and every micro app you save.
            </EmptyDescription>
          </EmptyHeader>
          <EmptyContent className="flex-row flex-wrap justify-center">
            <Button onClick={() => void b.ask(STUDY_ASK)}>
              <SparklesIcon aria-hidden="true" /> Create a Study Plan
            </Button>
            <Button variant="outline" onClick={() => void b.ask(PROJECT_ASK)}>
              <KanbanSquareIcon aria-hidden="true" /> Create a Project
            </Button>
          </EmptyContent>
        </Empty>
      ) : (
        <>
          <div>
            <h1 className="text-lg font-semibold tracking-tight">Your Plans</h1>
            <p className="text-muted-foreground text-xs tabular-nums">
              {plans.length} {plans.length === 1 ? "plan" : "plans"}, newest first
            </p>
          </div>
          <ul className="divide-y rounded-xl border">
            {plans.map((p) => (
              <li key={p.id}>
                <PlanRow p={p} onOpen={() => void b.navigate({ view: "plan", plan: p.id })} />
              </li>
            ))}
          </ul>
        </>
      )}

      {v.unlinkedApps > 0 && (
        <Button variant="outline" size="sm" className="w-fit" onClick={() => void b.navigate({ view: "library" })}>
          <LayersIcon aria-hidden="true" /> Apps Without a Plan
          <span className="text-muted-foreground tabular-nums">{v.unlinkedApps}</span>
        </Button>
      )}
    </div>
  )
}

function PlanRow({ p, onOpen }: { p: PlanSummary; onOpen: () => void }) {
  const unit = p.kind === "project" ? "tickets" : "chapters"
  return (
    <button
      type="button"
      onClick={onOpen}
      className="hover:bg-accent focus-visible:ring-ring/50 flex w-full min-w-0 items-center gap-3 px-3 py-3 text-left transition-colors outline-none first:rounded-t-xl last:rounded-b-xl focus-visible:ring-[3px]"
    >
      <span className="flex min-w-0 flex-1 flex-col gap-1.5">
        <span className="flex min-w-0 items-center gap-1.5">
          <KeyBadge>{p.key}</KeyBadge>
          <span className="min-w-0 truncate font-medium">{p.title}</span>
          <Badge variant="outline" className="ml-1 shrink-0 capitalize">
            {p.kind}
          </Badge>
          {p.archived && (
            <Badge variant="secondary" className="shrink-0">
              Archived
            </Badge>
          )}
        </span>
        <span className="flex min-w-0 items-center gap-2">
          <Progress value={Math.round(p.progress.ratio * 100)} className="h-1 max-w-40" aria-hidden="true" />
          <span className="text-muted-foreground shrink-0 text-xs tabular-nums">
            {pct(p.progress.ratio)} · {p.progress.done}/{p.progress.total} {unit}
          </span>
        </span>
        {p.currentChapter && (
          <span className="text-muted-foreground min-w-0 truncate text-xs">
            Up next: <span className="text-foreground font-medium">{p.currentChapter.title}</span>
          </span>
        )}
      </span>
      <ChevronRightIcon className="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
    </button>
  )
}
