// Small building blocks shared by the views.

import type { ComponentProps, ReactNode } from "react"
import { AtomIcon, BracesIcon, Code2Icon, FileTextIcon, ImageIcon, WorkflowIcon, type LucideIcon } from "lucide-react"
import { Badge } from "@/components/ui/badge"
import { Progress } from "@/components/ui/progress"
import { cn } from "@/lib/utils"
import { pct } from "@/format"
import type { ChapterStatus, MicroAppFormat, Progress as P, TicketPriority, TicketType } from "@/types"

export function KeyBadge({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <Badge variant="secondary" translate="no" className={cn("font-mono text-[11px] font-semibold tracking-tight", className)}>
      {children}
    </Badge>
  )
}

export function ProgressRow({ label, p, detail, tone }: { label: string; p: P; detail?: string; tone?: "success" }) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="text-muted-foreground flex items-baseline justify-between gap-2 text-xs">
        <span>{label}</span>
        <span className="text-foreground font-medium tabular-nums">{detail ?? `${p.done}/${p.total} · ${pct(p.ratio)}`}</span>
      </div>
      <Progress value={Math.round(p.ratio * 100)} aria-label={`${label}: ${pct(p.ratio)}`} className={cn("h-1.5", tone === "success" && "[&>div]:bg-success")} />
    </div>
  )
}

const STATUS_STYLE: Record<ChapterStatus, string> = {
  not_started: "bg-muted text-muted-foreground",
  in_progress: "bg-warning-soft text-warning ring-1 ring-inset ring-warning/50",
  done: "bg-success text-background",
  skipped: "bg-muted text-muted-foreground line-through",
}

export function ChapterNumber({ n, status }: { n: number; status: ChapterStatus }) {
  return (
    <span aria-hidden="true" className={cn("grid size-7 shrink-0 place-items-center rounded-full text-xs font-semibold tabular-nums", STATUS_STYLE[status])}>
      {n}
    </span>
  )
}

export const FORMAT_ICON: Record<MicroAppFormat, LucideIcon> = {
  html: Code2Icon,
  react: AtomIcon,
  svg: ImageIcon,
  markdown: FileTextIcon,
  mermaid: WorkflowIcon,
  json: BracesIcon,
}

export function FormatBadge({ format }: { format: MicroAppFormat }) {
  const Icon = FORMAT_ICON[format]
  return (
    <Badge variant="outline" className="gap-1 text-[10px] font-semibold tracking-wide uppercase">
      <Icon aria-hidden="true" />
      {format}
    </Badge>
  )
}

const TYPE_STYLE: Record<TicketType, { cls: string; letter: string }> = {
  task: { cls: "bg-sky-500", letter: "T" },
  story: { cls: "bg-emerald-500", letter: "S" },
  bug: { cls: "bg-red-500", letter: "B" },
  study: { cls: "bg-violet-500", letter: "L" },
  spike: { cls: "bg-slate-500", letter: "K" },
}

export function TypeIcon({ type }: { type: TicketType }) {
  const t = TYPE_STYLE[type]
  return (
    <span title={type} className={cn("inline-grid size-4 shrink-0 place-items-center rounded-[4px] text-[9px] font-bold text-white", t.cls)}>
      <span aria-hidden="true">{t.letter}</span>
      <span className="sr-only">{type}</span>
    </span>
  )
}

const PRIO_STYLE: Record<TicketPriority, string> = {
  highest: "bg-red-600",
  high: "bg-orange-500",
  medium: "bg-amber-400",
  low: "bg-emerald-500",
  lowest: "bg-slate-400",
}

export function PriorityDot({ priority }: { priority: TicketPriority }) {
  return (
    <span title={`${priority} priority`} className="inline-flex items-center">
      <span aria-hidden="true" className={cn("size-2 rounded-[2px]", PRIO_STYLE[priority])} />
      <span className="sr-only">{priority} priority</span>
    </span>
  )
}

export function Section({ title, action, children, className, ...rest }: { title: string; action?: ReactNode } & ComponentProps<"section">) {
  return (
    <section className={cn("flex flex-col gap-3", className)} {...rest}>
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-muted-foreground text-xs font-semibold tracking-wider uppercase">{title}</h2>
        {action}
      </div>
      {children}
    </section>
  )
}

export function Stat({ label, value, children }: { label: string; value: ReactNode; children?: ReactNode }) {
  return (
    <div className="bg-card flex min-w-0 flex-col gap-1 rounded-xl border p-3">
      <span className="text-muted-foreground text-xs">{label}</span>
      <span className="text-lg font-semibold tabular-nums">{value}</span>
      {children}
    </div>
  )
}
