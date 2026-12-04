import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { applyDocumentTheme, type App as McpApp, type McpUiHostContext } from "@modelcontextprotocol/ext-apps"
import type { CallToolResult, Tool } from "@modelcontextprotocol/client"
import { useApp, useHostStyles } from "@modelcontextprotocol/ext-apps/react"
import { CheckIcon, ChevronsUpDownIcon, DownloadIcon, ListIcon, Maximize2Icon, Minimize2Icon, PlusIcon } from "lucide-react"
import { toast } from "sonner"

import { Button } from "@/components/ui/button"
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import { Progress } from "@/components/ui/progress"
import { Spinner } from "@/components/ui/spinner"
import { Toaster } from "@/components/ui/sonner"
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip"
import { cn } from "@/lib/utils"
import { downloadBackup } from "@/backup"
import { BridgeContext, requestFor, resultText, type Bridge, type ViewRequest } from "@/bridge"
import { pct } from "@/format"
import type { AnyView, PlanRef, PlanTab } from "@/types"
import { LibraryScreen } from "@/views/apps"
import { PlanScreen, TAB_LABEL } from "@/views/plan"
import { PlansScreen } from "@/views/plans"
import { ViewerScreen } from "@/views/viewer"
import { Skeleton } from "@/components/ui/skeleton"

const VERSION = "0.1.0"

function isView(v: unknown): v is AnyView {
  return !!v && typeof v === "object" && typeof (v as { view?: unknown }).view === "string"
}

function systemTheme(): "light" | "dark" {
  return typeof matchMedia !== "undefined" && matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light"
}

export function Root() {
  const [view, setView] = useState<AnyView>()
  const [host, setHost] = useState<McpUiHostContext>()
  const [busy, setBusy] = useState(0)
  const [waitingForTool, setWaitingForTool] = useState(false)
  const sawToolTraffic = useRef(false)
  const appRef = useRef<McpApp | null>(null)

  const callRaw = useCallback(async (name: string, args: Record<string, unknown>, quiet = false) => {
    const app = appRef.current
    if (!app) throw new Error("Not connected to the host yet. Try again in a moment.")
    if (!quiet) setBusy((n) => n + 1)
    try {
      const r = await app.callServerTool({ name, arguments: args })
      if (r.isError) throw new Error(resultText(r) || `${name} failed.`)
      return r
    } finally {
      if (!quiet) setBusy((n) => n - 1)
    }
  }, [])

  const show = useCallback(
    async (v: AnyView) => {
      if (v.view === "app" && v.contentOmitted) {
        // Tool results that go to the model leave out the source. Load it here.
        setView({ ...v })
        try {
          const r = await callRaw("ui_view", { view: "app", app: v.app.id, version: v.version.version })
          if (isView(r.structuredContent)) setView(r.structuredContent)
        } catch (e) {
          toast.error((e as Error).message)
        }
        return
      }
      setView(v)
    },
    [callRaw],
  )

  const { app, isConnected, error } = useApp({
    appInfo: { name: "chapter-view", version: VERSION },
    // Both modes: inline in the chat, and fullscreen (Claude's side panel, or full screen on phones).
    // tools: the view offers app tools that Claude can call to change what is on screen.
    capabilities: { availableDisplayModes: ["inline", "fullscreen"], tools: { listChanged: true } },
    onAppCreated: (a) => {
      appRef.current = a
      a.onlisttools = async () => ({ tools: APP_TOOLS })
      a.oncalltool = async (p) => appToolRef.current(p.name, (p.arguments ?? {}) as Record<string, unknown>)
      a.ontoolinput = () => {
        sawToolTraffic.current = true
        setWaitingForTool(true)
      }
      a.ontoolresult = (r) => {
        sawToolTraffic.current = true
        setWaitingForTool(false)
        if (r.isError) {
          toast.error(resultText(r) || "The tool call failed.")
          return
        }
        if (isView(r.structuredContent)) void show(r.structuredContent)
      }
      a.ontoolcancelled = () => setWaitingForTool(false)
      a.onhostcontextchanged = (ctx) => setHost((prev) => ({ ...prev, ...ctx }))
    },
  })
  useHostStyles(app, app?.getHostContext())

  useEffect(() => {
    if (!isConnected || !app) return
    setHost(app.getHostContext())
    // Opened without a tool result (for example from a resource link): the only plan, or the plan list.
    const t = setTimeout(() => {
      if (!sawToolTraffic.current) void navigateRef.current({ view: "plan" })
    }, 1200)
    return () => clearTimeout(t)
  }, [isConnected, app])

  useEffect(() => {
    applyDocumentTheme(host?.theme ?? systemTheme())
  }, [host?.theme])

  const navigate = useCallback(
    async (req: ViewRequest) => {
      try {
        const r = await callRaw("ui_view", req as unknown as Record<string, unknown>)
        if (isView(r.structuredContent)) await show(r.structuredContent)
      } catch (e) {
        toast.error((e as Error).message)
      }
    },
    [callRaw, show],
  )
  const navigateRef = useRef(navigate)
  navigateRef.current = navigate
  const viewRef = useRef(view)
  viewRef.current = view
  const busyRef = useRef(busy)
  busyRef.current = busy

  /** Load the current view again without a spinner. Only re-render when the data changed. */
  const refreshQuietly = useCallback(async () => {
    const v = viewRef.current
    if (!v || busyRef.current > 0) return
    try {
      const r = await callRaw("ui_view", requestFor(v) as unknown as Record<string, unknown>, true)
      const next = r.structuredContent
      if (isView(next) && viewRef.current === v && JSON.stringify(next) !== JSON.stringify(v)) setView(next)
    } catch {
      /* keep what is shown; the next refresh tries again */
    }
  }, [callRaw])

  // App tools: Claude can change the open view instead of opening a new one.
  const appToolRef = useRef<(name: string, args: Record<string, unknown>) => Promise<CallToolResult>>(async () => toolText("Not ready.", true))
  appToolRef.current = async (name, args) => {
    switch (name) {
      case "show_view": {
        const req = showViewRequest(args)
        if (typeof req === "string") return toolText(req, true)
        try {
          const r = await callRaw("ui_view", req as unknown as Record<string, unknown>)
          if (!isView(r.structuredContent)) return toolText("The server sent no view.", true)
          await show(r.structuredContent)
          return toolText(`Now showing: ${describeForModel(r.structuredContent)}`)
        } catch (e) {
          return toolText((e as Error).message, true)
        }
      }
      case "refresh_view":
        if (!viewRef.current) return toolText("No view is open yet.", true)
        await navigateRef.current(requestFor(viewRef.current))
        return toolText(`Reloaded. ${viewRef.current ? describeForModel(viewRef.current) : ""}`)
      case "get_view_state":
        return toolText(viewRef.current ? describeForModel(viewRef.current) : "No view is open yet.")
    }
    return toolText(`Unknown tool ${name}. Use show_view, refresh_view or get_view_state.`, true)
  }

  // Keep the open view fresh: Claude may change data with other tools while it is open.
  useEffect(() => {
    if (!isConnected) return
    const tick = () => {
      if (document.visibilityState === "visible") void refreshQuietly()
    }
    const id = window.setInterval(tick, 15000)
    document.addEventListener("visibilitychange", tick)
    window.addEventListener("focus", tick)
    return () => {
      window.clearInterval(id)
      document.removeEventListener("visibilitychange", tick)
      window.removeEventListener("focus", tick)
    }
  }, [isConnected, refreshQuietly])

  // Tell the model what the user is looking at, so "this chapter" works in the chat.
  useEffect(() => {
    if (!app || !view) return
    const text = describeForModel(view)
    app.updateModelContext({ content: [{ type: "text", text }] }).catch(() => {})
  }, [app, view])

  const bridge = useMemo<Bridge | null>(() => {
    if (!app) return null
    return {
      app,
      host,
      view,
      busy: busy > 0,
      navigate,
      refresh: async () => {
        if (view) await navigate(requestFor(view))
      },
      setTab: (tab: PlanTab) => setView((v) => (v?.view === "plan" ? { ...v, tab } : v)),
      call: async <T,>(name: string, args: Record<string, unknown>) => (await callRaw(name, args)).structuredContent as T,
      mutate: async (name, args, success) => {
        try {
          await callRaw(name, args)
          if (success) toast.success(success)
          if (view) await navigate(requestFor(view))
          return true
        } catch (e) {
          toast.error((e as Error).message)
          if (view) await navigate(requestFor(view))
          return false
        }
      },
      ask: async (text) => {
        try {
          await app.sendMessage({ role: "user", content: [{ type: "text", text }] })
        } catch {
          toast.error("This host does not accept messages from apps. Copy the request into the chat.")
        }
      },
      openLink: async (url) => {
        try {
          await app.openLink({ url })
        } catch {
          toast.error("The host blocked the link.")
        }
      },
    }
  }, [app, host, view, busy, navigate, callRaw])

  if (error) {
    return (
      <div className="p-6 text-sm" role="alert">
        <p className="font-medium">chapter-view could not connect to the host.</p>
        <p className="text-muted-foreground mt-1">{error.message}. Open the view again from the chat.</p>
      </div>
    )
  }
  if (!bridge || !isConnected) return <LoadingShell label="Connecting…" />

  const fullscreen = host?.displayMode === "fullscreen"
  const canFullscreen = host?.availableDisplayModes?.includes("fullscreen")
  // Full screen on phones: keep content out of notches and home bars.
  const inset = host?.safeAreaInsets
  const safeStyle = inset ? { paddingTop: inset.top, paddingRight: inset.right, paddingBottom: inset.bottom, paddingLeft: inset.left } : undefined
  const progress = view?.view === "plan" ? view.plan.progress : undefined

  return (
    <BridgeContext.Provider value={bridge}>
      <TooltipProvider delayDuration={300}>
        <div className={cn("flex flex-col", fullscreen && "min-h-screen")} style={safeStyle}>
          <header className="bg-background/95 supports-[backdrop-filter]:bg-background/80 sticky top-0 z-20 flex items-center gap-2 border-b px-3 py-2 backdrop-blur">
            <span aria-hidden="true" translate="no" className="bg-primary text-primary-foreground grid size-6 shrink-0 place-items-center rounded-md text-[11px] font-bold">
              CV
            </span>
            <PlanMenu view={view} bridge={bridge} />
            <div className="flex-1" />
            {progress && (
              <div className="flex shrink-0 items-center gap-2" title={view?.view === "plan" && view.plan.kind === "project" ? "Tickets done" : "Sections done"}>
                <Progress value={Math.round(progress.ratio * 100)} className="hidden h-1.5 w-20 sm:block" aria-hidden="true" />
                <span className="text-muted-foreground text-xs font-medium tabular-nums" aria-label={`Progress ${pct(progress.ratio)}`}>
                  {pct(progress.ratio)}
                </span>
              </div>
            )}
            {(busy > 0 || waitingForTool) && <Spinner className="text-muted-foreground size-4" aria-label="Loading" />}
            {canFullscreen && (
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-8"
                    aria-label={fullscreen ? "Exit Full Screen" : "Full Screen"}
                    onClick={() => void app!.requestDisplayMode({ mode: fullscreen ? "inline" : "fullscreen" }).catch(() => toast.error("The host did not change the display mode."))}
                  >
                    {fullscreen ? <Minimize2Icon aria-hidden="true" /> : <Maximize2Icon aria-hidden="true" />}
                  </Button>
                </TooltipTrigger>
                <TooltipContent>{fullscreen ? "Exit Full Screen" : "Full Screen"}</TooltipContent>
              </Tooltip>
            )}
          </header>
          <main className="min-w-0 p-3 sm:p-4">
            {!view ? (
              <ContentSkeleton label={waitingForTool ? "Waiting for the assistant…" : "Loading…"} />
            ) : view.view === "plans" ? (
              <PlansScreen v={view} />
            ) : view.view === "plan" ? (
              <PlanScreen key={view.plan.id} v={view} />
            ) : view.view === "library" ? (
              <LibraryScreen v={view} />
            ) : (
              <ViewerScreen v={view} />
            )}
          </main>
        </div>
        <Toaster position="bottom-center" richColors closeButton />
      </TooltipProvider>
    </BridgeContext.Provider>
  )
}

/** The plan menu in the header: switch plan, all plans, new plan, backup. */
function PlanMenu({ view, bridge: b }: { view: AnyView | undefined; bridge: Bridge }) {
  const plans: PlanRef[] = !view ? [] : view.view === "plans" ? view.plans.filter((p) => !p.archived) : view.plans
  const currentId = view?.view === "plan" ? view.plan.id : view?.view === "app" ? view.app.planId : undefined
  const current = view?.view === "plan" ? view.plan : plans.find((p) => p.id === currentId)
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="sm" className="min-w-0 gap-1.5 px-2" aria-label={current ? `Plan: ${current.key} ${current.title}. Change plan` : "Plans menu"}>
          {current ? (
            <>
              <span translate="no" className="font-mono text-xs font-semibold">
                {current.key}
              </span>
              <span className="min-w-0 truncate font-medium">{current.title}</span>
            </>
          ) : (
            <span className="font-medium">{view?.view === "library" ? "Micro Apps" : "All Plans"}</span>
          )}
          <ChevronsUpDownIcon className="text-muted-foreground size-3.5 shrink-0" aria-hidden="true" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-64 max-w-[calc(100vw-1.5rem)]">
        {plans.length > 0 && <DropdownMenuLabel className="text-muted-foreground text-xs font-normal">Switch Plan</DropdownMenuLabel>}
        {plans.map((p) => (
          <DropdownMenuItem key={p.id} onSelect={() => void b.navigate({ view: "plan", plan: p.id })}>
            {p.id === currentId ? <CheckIcon aria-hidden="true" /> : <span className="size-4 shrink-0" aria-hidden="true" />}
            <span translate="no" className="font-mono text-xs font-semibold">
              {p.key}
            </span>
            <span className="min-w-0 truncate">{p.title}</span>
          </DropdownMenuItem>
        ))}
        {plans.length > 0 && <DropdownMenuSeparator />}
        <DropdownMenuItem onSelect={() => void b.navigate({ view: "plans" })}>
          <ListIcon aria-hidden="true" /> All Plans
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => void b.ask("Help me make a new plan and save it with chapter-view. Ask me first if it is a study plan or a project plan.")}>
          <PlusIcon aria-hidden="true" /> New Plan
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={() => void downloadBackup(b)}>
          <DownloadIcon aria-hidden="true" /> Download Backup
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** Turn show_view arguments into a view request, or an error text for Claude. */
function showViewRequest(args: Record<string, unknown>): ViewRequest | string {
  const str = (k: string) => (typeof args[k] === "string" && (args[k] as string).trim() ? (args[k] as string) : undefined)
  const plan = str("plan")
  switch (args.view) {
    case "plans":
    case "dashboard":
      return { view: "plans" }
    case "plan": {
      if (!plan) return "Give plan (key, id or title) to show a plan."
      const tab = str("tab") as PlanTab | undefined
      if (tab && !(tab in TAB_LABEL)) return "tab must be chapters, milestones, board, apps, original or time."
      return {
        view: "plan",
        plan,
        tab,
        chapter: str("chapter") ?? (typeof args.chapter === "number" ? String(args.chapter) : undefined),
        filter: str("filter"),
        query: str("query"),
      }
    }
    case "board":
      return { view: "plan", plan, tab: "board", filter: str("filter") }
    case "apps":
    case "library":
      return plan ? { view: "plan", plan, tab: "apps", query: str("query") } : { view: "library", query: str("query") }
    case "app": {
      const app = str("app")
      if (!app) return "Give app (id or title) to show a micro app."
      return { view: "app", app, version: typeof args.version === "number" ? args.version : undefined }
    }
  }
  return "Give view: plans, plan, board, apps or app."
}

function toolText(text: string, isError = false): CallToolResult {
  return { content: [{ type: "text", text }], ...(isError && { isError: true }) }
}

const APP_TOOLS: Tool[] = [
  {
    name: "show_view",
    title: "Show a chapter-view screen",
    description:
      "Switch the open chapter-view view instead of opening a new view: the plan list, a plan (on a tab), a project plan's board, a plan's micro apps or one micro app.\nview: plans | plan | board | apps | app. plan: plan key, id or title (needed for plan). tab: chapters, milestones, board, apps, original or time (view plan). chapter: chapter number or title to open in a plan. filter: board ticket filter. query: micro app search (view apps; with no plan: micro apps without a plan). app: micro app id or title (needed for app).",
    inputSchema: {
      type: "object",
      properties: {
        view: { type: "string", enum: ["plans", "plan", "board", "apps", "app"] },
        plan: { type: "string" },
        tab: { type: "string", enum: ["chapters", "milestones", "board", "apps", "original", "time"] },
        chapter: { type: "string" },
        filter: { type: "string" },
        query: { type: "string" },
        app: { type: "string" },
        version: { type: "integer" },
      },
      required: ["view"],
    },
  },
  {
    name: "refresh_view",
    title: "Refresh the chapter-view screen",
    description: "Reload the open chapter-view view from the server, after you changed plans, chapters, tickets or micro apps with other chapter-view tools.",
    inputSchema: { type: "object", properties: {} },
  },
  {
    name: "get_view_state",
    title: "Read the chapter-view screen",
    description: "Tell which chapter-view screen the user has open now: the view, the plan, the tab and the current chapter.",
    inputSchema: { type: "object", properties: {} },
  },
]

function describeForModel(v: AnyView): string {
  switch (v.view) {
    case "plans":
      return `The user is viewing the chapter-view plan list (${v.plans.length} plans).`
    case "plan":
      return `The user is viewing the ${TAB_LABEL[v.tab]} tab of ${v.plan.kind} plan ${v.plan.key} "${v.plan.title}" in chapter-view.${v.plan.currentChapter ? ` Up next: "${v.plan.currentChapter.title}".` : ""}`
    case "library":
      return v.query ? `The user is viewing chapter-view micro apps that match "${v.query}" (${v.apps.length}).` : `The user is viewing chapter-view micro apps without a plan (${v.apps.length}).`
    case "app":
      return `The user is viewing saved micro app "${v.app.title}" (id ${v.app.id}, version ${v.version.version}) in chapter-view.`
  }
}

function LoadingShell({ label }: { label: string }) {
  return (
    <div className="flex items-center gap-2 p-6 text-sm" aria-live="polite">
      <Spinner className="size-4" aria-hidden="true" />
      <span className="text-muted-foreground">{label}</span>
    </div>
  )
}

function ContentSkeleton({ label }: { label: string }) {
  return (
    <div className="flex flex-col gap-3" aria-live="polite" aria-busy="true">
      <span className="text-muted-foreground text-xs">{label}</span>
      <Skeleton className="h-6 w-48" />
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
        <Skeleton className="h-36" />
        <Skeleton className="h-36" />
        <Skeleton className="h-36" />
      </div>
    </div>
  )
}
