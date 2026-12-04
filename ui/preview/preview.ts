// Stand-alone preview host: embeds the real chapter-view widget and answers its
// requests in the browser with the preview engine. No MCP server is needed.

import { AppBridge, PostMessageTransport } from "@modelcontextprotocol/ext-apps/app-bridge"
import widgetB64 from "virtual:widget-b64"
import type { Database } from "../src/types"
import { Engine } from "./engine"
import seed from "./seed.json"

const KEY = "chapter-view-preview-v1"
const widgetHtml = new TextDecoder().decode(Uint8Array.from(atob(widgetB64), (c) => c.charCodeAt(0)))
const fresh = () => JSON.parse(JSON.stringify(seed)) as Database

function load(): Database {
  try {
    const s = localStorage.getItem(KEY)
    if (s) return JSON.parse(s) as Database
  } catch {
    /* storage may be missing */
  }
  return fresh()
}
function save(db: Database) {
  try {
    localStorage.setItem(KEY, JSON.stringify(db))
  } catch {
    /* storage may be missing */
  }
}

const engine = new Engine(load())
const iframe = document.getElementById("frame") as HTMLIFrameElement
const wrap = document.getElementById("frame-wrap") as HTMLDivElement
const toastEl = document.getElementById("toast") as HTMLDivElement

let toastTimer = 0
function toast(title: string, body: Node | string) {
  toastEl.replaceChildren()
  const close = document.createElement("button")
  close.type = "button"
  close.textContent = "×"
  close.setAttribute("aria-label", "Close message")
  close.onclick = () => toastEl.classList.remove("show")
  const b = document.createElement("b")
  b.textContent = title
  toastEl.append(close, b, typeof body === "string" ? document.createTextNode(body) : body)
  toastEl.classList.add("show")
  clearTimeout(toastTimer)
  toastTimer = window.setTimeout(() => toastEl.classList.remove("show"), 9000)
}

const mql = matchMedia("(prefers-color-scheme: dark)")
const theme = (): "light" | "dark" => {
  const t = document.documentElement.dataset.theme
  return t === "dark" || t === "light" ? t : mql.matches ? "dark" : "light"
}
const vars = (t: "light" | "dark") =>
  t === "dark"
    ? { "--color-background-primary": "#22201d", "--color-background-secondary": "#1b1917", "--color-background-tertiary": "#2c2a26", "--color-text-primary": "#f2efe9", "--color-text-secondary": "#b3afa7", "--color-border-primary": "#45423d", "--color-border-secondary": "#34312d" }
    : { "--color-background-primary": "#ffffff", "--color-background-secondary": "#f5f3ef", "--color-background-tertiary": "#ece9e3", "--color-text-primary": "#141312", "--color-text-secondary": "#5d5a55", "--color-border-primary": "#d4d0c8", "--color-border-secondary": "#e6e2db" }
const coarse = matchMedia("(pointer: coarse)").matches
const context = () => ({
  theme: theme(),
  styles: { variables: vars(theme()) as never },
  platform: coarse ? ("mobile" as const) : ("web" as const),
  deviceCapabilities: { touch: coarse, hover: !coarse },
  locale: navigator.language,
  timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
})

let displayMode: "inline" | "fullscreen" = "inline"
const bridge = new AppBridge(
  null,
  { name: "chapter-view preview", version: "1.0.0" },
  { openLinks: {}, downloadFile: {}, serverTools: {}, message: { text: {} }, updateModelContext: { text: {} } },
  { hostContext: { ...context(), displayMode, availableDisplayModes: ["inline", "fullscreen"] } },
)

const MUTATING = new Set(["update_progress", "update_tickets", "delete", "ui_update_micro_app", "update_chapter", "update_ticket", "create_tickets", "log_study_session", "delete_item"])
bridge.oncalltool = async (p) => {
  const r = engine.call(p.name, (p.arguments ?? {}) as Record<string, unknown>)
  if (MUTATING.has(p.name) && !r.isError) save(engine.db)
  return r as never
}
bridge.onmessage = async (p) => {
  const text = p.content.map((c) => ("text" in c ? c.text : "")).join(" ")
  const q = document.createElement("q")
  q.textContent = text
  toast("In Claude, this goes to the chat:", q)
  return {}
}
bridge.onupdatemodelcontext = async () => ({})
bridge.onopenlink = async (p) => {
  const a = document.createElement("a")
  a.href = p.url
  a.target = "_blank"
  a.rel = "noopener noreferrer"
  a.textContent = p.url
  toast("Open the link:", a)
  return {}
}
bridge.ondownloadfile = async (p) => {
  // Text files (backup, markdown export, micro app source) are saved with a normal browser download.
  let saved = ""
  for (const c of p.contents) {
    if (c.type !== "resource" || !("text" in c.resource)) continue
    const name = c.resource.uri.split("/").pop() || "download.txt"
    const a = document.createElement("a")
    a.href = URL.createObjectURL(new Blob([c.resource.text], { type: c.resource.mimeType ?? "text/plain" }))
    a.download = name
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 1000)
    saved = name
  }
  if (!saved) {
    toast("Download", "This download works in the Claude and ChatGPT apps.")
    return { isError: true }
  }
  toast("Downloaded", saved)
  return {}
}
bridge.onrequestdisplaymode = async (p) => {
  displayMode = p.mode === "fullscreen" ? "fullscreen" : "inline"
  wrap.classList.toggle("full", displayMode === "fullscreen")
  bridge.sendHostContextChange({ displayMode })
  return { mode: displayMode }
}
bridge.onsizechange = (p) => {
  if (p.height && displayMode === "inline") iframe.style.height = `${Math.max(320, Math.ceil(p.height))}px`
}
bridge.oninitialized = async () => {
  await bridge.sendToolInput({ arguments: {} })
  await bridge.sendToolResult(engine.call("open", {}) as never)
}

const pushTheme = () => bridge.sendHostContextChange({ theme: theme(), styles: { variables: vars(theme()) as never } })
mql.addEventListener("change", pushTheme)
new MutationObserver(pushTheme).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] })

document.getElementById("reset")!.addEventListener("click", () => {
  save(fresh())
  location.reload()
})

iframe.setAttribute("sandbox", "allow-scripts allow-forms allow-popups allow-modals")
await bridge.connect(new PostMessageTransport(iframe.contentWindow!, iframe.contentWindow!))
iframe.srcdoc = widgetHtml
