import { useState } from "react"
import { MessageSquareIcon, Trash2Icon } from "lucide-react"

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Separator } from "@/components/ui/separator"
import { Sheet, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle } from "@/components/ui/sheet"
import { Spinner } from "@/components/ui/spinner"
import { Textarea } from "@/components/ui/textarea"
import { KeyBadge } from "@/components/cv"
import { useBridge } from "@/bridge"
import { dateTime } from "@/format"
import type { BoardData, Ticket, TicketPriority, TicketType } from "@/types"

const TYPES: TicketType[] = ["task", "story", "bug", "study", "spike"]
const PRIORITIES: TicketPriority[] = ["highest", "high", "medium", "low", "lowest"]
const NONE = "__none__"

export function TicketSheet({
  open,
  onOpenChange,
  ticket,
  board,
  chapterId,
}: {
  open: boolean
  onOpenChange: (o: boolean) => void
  ticket: Ticket | null
  board: BoardData
  /** New ticket: the milestone to link it to. */
  chapterId?: string
}) {
  const b = useBridge()
  const plan = board.plan
  const isNew = !ticket
  const [title, setTitle] = useState(ticket?.title ?? "")
  const [description, setDescription] = useState(ticket?.description ?? "")
  const [status, setStatus] = useState(ticket?.status ?? board.columns.find((c) => c.id === "todo")?.id ?? board.columns[0]?.id ?? "")
  const [type, setType] = useState<TicketType>(ticket?.type ?? "task")
  const [priority, setPriority] = useState<TicketPriority>(ticket?.priority ?? "medium")
  const [chapter, setChapter] = useState(ticket?.chapterId ?? chapterId ?? NONE)
  const [points, setPoints] = useState(ticket?.points?.toString() ?? "")
  const [labels, setLabels] = useState(ticket?.labels.join(", ") ?? "")
  const [due, setDue] = useState(ticket?.due ?? "")
  const [saving, setSaving] = useState(false)
  const [titleError, setTitleError] = useState("")

  const colName = (id: unknown) => board.columns.find((c) => c.id === id)?.name ?? String(id)

  const save = async () => {
    if (!title.trim()) {
      setTitleError("Enter a title for the ticket.")
      document.getElementById("t-title")?.focus()
      return
    }
    setSaving(true)
    const labelList = labels
      .split(",")
      .map((l) => l.trim())
      .filter(Boolean)
    const pts = points.trim() === "" ? null : Number(points)
    let ok: boolean
    if (isNew) {
      ok = await b.mutate(
        "update_tickets",
        {
          plan: plan.id,
          create: [
            {
              title: title.trim(),
              description,
              status,
              type,
              priority,
              ...(chapter !== NONE && { chapter }),
              ...(pts !== null && { points: pts }),
              labels: labelList,
              ...(due && { due }),
            },
          ],
        },
        "Ticket created",
      )
    } else {
      ok = await b.mutate(
        "update_tickets",
        {
          update: [
            {
              ticket: ticket.key,
              title: title.trim(),
              description,
              ...(status !== ticket.status && { status }),
              type,
              priority,
              chapter: chapter === NONE ? null : chapter,
              points: pts,
              labels: labelList,
              due: due || null,
            },
          ],
        },
        `${ticket.key} saved`,
      )
    }
    setSaving(false)
    if (ok) onOpenChange(false)
  }

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        className="w-full gap-0 overflow-y-auto overscroll-contain sm:max-w-md"
        onOpenAutoFocus={(e) => {
          // No keyboard pop-up on phones (autofocus only with a fine pointer).
          if (matchMedia("(pointer: coarse)").matches) e.preventDefault()
        }}
      >
        <SheetHeader className="border-b">
          <div className="flex items-center gap-2">
            {ticket && <KeyBadge>{ticket.key}</KeyBadge>}
            <SheetTitle>{isNew ? "New Ticket" : "Edit Ticket"}</SheetTitle>
          </div>
          <SheetDescription>
            {isNew ? `Add a ticket to the ${plan.key} board.` : `Created ${dateTime(ticket.createdAt)} · updated ${dateTime(ticket.updatedAt)}`}
          </SheetDescription>
        </SheetHeader>

        <form
          id="ticket-form"
          className="flex flex-col gap-4 p-4"
          onSubmit={(e) => {
            e.preventDefault()
            void save()
          }}
        >
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="t-title">Title</Label>
            <Input
              id="t-title"
              name="title"
              autoComplete="off"
              value={title}
              aria-invalid={!!titleError}
              aria-describedby={titleError ? "t-title-error" : undefined}
              onChange={(e) => {
                setTitle(e.target.value)
                setTitleError("")
              }}
              placeholder="Read chapter 3 and make notes…"
            />
            {titleError && (
              <p id="t-title-error" className="text-destructive text-xs">
                {titleError}
              </p>
            )}
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="t-desc">Description</Label>
            <Textarea id="t-desc" name="description" autoComplete="off" value={description} onChange={(e) => setDescription(e.target.value)} className="min-h-24" placeholder="Details, acceptance criteria, links…" />
          </div>
          <div className="grid grid-cols-2 gap-3">
            <Field label="Status" id="t-status">
              <Select value={status} onValueChange={setStatus}>
                <SelectTrigger id="t-status" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {board.columns.map((c) => (
                    <SelectItem key={c.id} value={c.id}>
                      {c.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>
            <Field label="Type" id="t-type">
              <Select value={type} onValueChange={(v) => setType(v as TicketType)}>
                <SelectTrigger id="t-type" className="w-full capitalize">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {TYPES.map((t) => (
                    <SelectItem key={t} value={t} className="capitalize">
                      {t}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>
            <Field label="Priority" id="t-prio">
              <Select value={priority} onValueChange={(v) => setPriority(v as TicketPriority)}>
                <SelectTrigger id="t-prio" className="w-full capitalize">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {PRIORITIES.map((p) => (
                    <SelectItem key={p} value={p} className="capitalize">
                      {p}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>
            <Field label="Points" id="t-points">
              <Input id="t-points" name="points" type="number" inputMode="decimal" min={0} step="any" autoComplete="off" value={points} onChange={(e) => setPoints(e.target.value)} placeholder="3…" className="tabular-nums" />
            </Field>
            <Field label="Milestone" id="t-chapter" className="col-span-2">
              <Select value={chapter} onValueChange={setChapter}>
                <SelectTrigger id="t-chapter" className="w-full min-w-0">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={NONE}>No milestone</SelectItem>
                  {plan.chapters.map((c, i) => (
                    <SelectItem key={c.id} value={c.id}>
                      {i + 1}. {c.title}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>
            <Field label="Labels" id="t-labels">
              <Input id="t-labels" name="labels" autoComplete="off" spellCheck={false} value={labels} onChange={(e) => setLabels(e.target.value)} placeholder="exam, reading…" />
            </Field>
            <Field label="Due Date" id="t-due">
              <Input id="t-due" name="due" type="date" autoComplete="off" value={due} onChange={(e) => setDue(e.target.value)} />
            </Field>
          </div>
        </form>

        {ticket && ticket.history.length > 0 && (
          <div className="flex flex-col gap-2 px-4 pb-4">
            <Separator />
            <h3 className="text-muted-foreground text-xs font-semibold tracking-wider uppercase">History</h3>
            <ol className="text-muted-foreground flex flex-col gap-1 text-xs">
              {ticket.history
                .slice(-8)
                .reverse()
                .map((h, i) => (
                  <li key={i} className="break-words">
                    <time dateTime={h.at} className="tabular-nums">
                      {dateTime(h.at)}
                    </time>
                    {" · "}
                    {h.field === "status" ? `moved ${colName(h.from)} → ${colName(h.to)}` : `${h.field} changed`}
                  </li>
                ))}
            </ol>
          </div>
        )}

        <SheetFooter className="mt-auto flex-row flex-wrap border-t">
          <Button type="submit" form="ticket-form" disabled={saving}>
            {saving && <Spinner aria-hidden="true" />}
            {saving ? "Saving…" : isNew ? "Create Ticket" : "Save Ticket"}
          </Button>
          {ticket && (
            <Button type="button" variant="outline" onClick={() => void b.ask(`Help me with ticket ${ticket.key} "${ticket.title}" from my chapter-view board ${plan.key}.`)}>
              <MessageSquareIcon aria-hidden="true" /> Ask Assistant
            </Button>
          )}
          {ticket && (
            <AlertDialog>
              <AlertDialogTrigger asChild>
                <Button type="button" variant="ghost" className="text-destructive ml-auto" aria-label={`Delete ${ticket.key}`}>
                  <Trash2Icon aria-hidden="true" /> Delete
                </Button>
              </AlertDialogTrigger>
              <AlertDialogContent>
                <AlertDialogHeader>
                  <AlertDialogTitle>Delete {ticket.key}?</AlertDialogTitle>
                  <AlertDialogDescription>“{ticket.title}” is removed from the board. You cannot undo this.</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                  <AlertDialogCancel>Keep Ticket</AlertDialogCancel>
                  <AlertDialogAction
                    className="bg-destructive hover:bg-destructive/90 text-white"
                    onClick={async () => {
                      if (await b.mutate("delete", { kind: "ticket", ref: ticket.key }, `${ticket.key} deleted`)) onOpenChange(false)
                    }}
                  >
                    Delete Ticket
                  </AlertDialogAction>
                </AlertDialogFooter>
              </AlertDialogContent>
            </AlertDialog>
          )}
        </SheetFooter>
      </SheetContent>
    </Sheet>
  )
}

function Field({ label, id, className, children }: { label: string; id: string; className?: string; children: React.ReactNode }) {
  return (
    <div className={`flex min-w-0 flex-col gap-1.5 ${className ?? ""}`}>
      <Label htmlFor={id}>{label}</Label>
      {children}
    </div>
  )
}
