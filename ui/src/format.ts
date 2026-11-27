// Locale-aware formatting (Intl), per the web interface guidelines.

const lang = typeof navigator !== "undefined" ? navigator.languages?.[0] ?? navigator.language : undefined

const rel = new Intl.RelativeTimeFormat(lang, { numeric: "auto" })
const dateFmt = new Intl.DateTimeFormat(lang, { dateStyle: "medium" })
const dateTimeFmt = new Intl.DateTimeFormat(lang, { dateStyle: "medium", timeStyle: "short" })
const pctFmt = new Intl.NumberFormat(lang, { style: "percent", maximumFractionDigits: 0 })
const numFmt = new Intl.NumberFormat(lang)

export const pct = (ratio: number) => pctFmt.format(ratio)
export const num = (n: number) => numFmt.format(n)
/** Date-only values (YYYY-MM-DD) are local dates, not UTC midnight. */
const parse = (iso: string) => new Date(/^\d{4}-\d{2}-\d{2}$/.test(iso) ? `${iso}T00:00:00` : iso)
export const date = (iso: string) => dateFmt.format(parse(iso))
export const dateTime = (iso: string) => dateTimeFmt.format(new Date(iso))

export function ago(iso: string): string {
  const s = (new Date(iso).getTime() - Date.now()) / 1000
  const abs = Math.abs(s)
  if (abs < 60) return rel.format(Math.round(s), "second")
  if (abs < 3600) return rel.format(Math.round(s / 60), "minute")
  if (abs < 86400) return rel.format(Math.round(s / 3600), "hour")
  if (abs < 86400 * 30) return rel.format(Math.round(s / 86400), "day")
  return date(iso)
}

export function minutes(m: number): string {
  if (m < 60) return `${num(m)} min`
  const h = Math.floor(m / 60)
  const r = m % 60
  return r ? `${num(h)} h ${num(r)} min` : `${num(h)} h`
}

export const statusLabel: Record<string, string> = {
  not_started: "Not Started",
  in_progress: "In Progress",
  done: "Done",
  skipped: "Skipped",
}
