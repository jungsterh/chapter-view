// The board ticket filter. Same rule as `ticket_matches` in src/views.rs:
// text in the title, or exactly a key, label, type or priority, or text in the chapter title.

import type { Ticket } from "./types"

export function ticketMatches(t: Ticket, chapter: { id: string; title: string } | undefined, filter: string): boolean {
  const f = filter.trim().toLowerCase()
  if (!f) return true
  return (
    t.title.toLowerCase().includes(f) ||
    t.key.toLowerCase() === f ||
    t.labels.some((l) => l.toLowerCase() === f) ||
    t.type === f ||
    t.priority === f ||
    (!!chapter && (chapter.title.toLowerCase().includes(f) || chapter.id === f))
  )
}
