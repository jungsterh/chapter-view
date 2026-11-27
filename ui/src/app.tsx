import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { applyDocumentTheme, type App as McpApp, type McpUiHostContext } from "@modelcontextprotocol/ext-apps"
import type { CallToolResult, Tool } from "@modelcontextprotocol/client"
import { useApp, useHostStyles } from "@modelcontextprotocol/ext-apps/react"
import { BookOpenIcon, KanbanSquareIcon, LayoutDashboardIcon, LibraryIcon, Maximize2Icon, Minimize2Icon } from "lucide-react"
import { toast } from "sonner"

import { Button } from "@/components/ui/button"
import { Spinner } from "@/components/ui/spinner"
import { Toaster } from "@/components/ui/sonner"
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip"
import { cn } from "@/lib/utils"
import { BridgeContext, requestFor, resultText, type Bridge, type ViewRequest } from "@/bridge"
import type { AnyView } from "@/types"
import { BoardScreen } from "@/views/board"
import { DashboardScreen } from "@/views/dashboard"
import { LibraryScreen } from "@/views/library"
import { PlanScreen } from "@/views/plan"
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
  const lastPlan = useRef<string | undefined>(undefined)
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
      if (v.view === "plan") lastPlan.current = v.plan.id
      if (v.view === "board" && v.plan) lastPlan.current = v.plan.id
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
    // Opened without a tool result (for example from a resource link): show the dashboard.
    const t = setTimeout(() => {
      if (!sawToolTraffic.current) void navigateRef.current({ view: "dashboard" })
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
        const req = { ...args } as unknown as ViewRequest
        if (!["dashboard", "plan", "board", "library", "app"].includes(String(args.view))) return toolText("Give view: dashboard, plan, board, library or app.", true)
        if (args.view === "plan" && !args.plan) return toolText("Give plan (key, id or title) to show a plan.", true)
        if (args.view === "app" && !args.app) return toolText("Give app (id or title) to show a micro app.", true)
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
  const active = view?.view === "app" ? "library" : view?.view
  // Full screen on phones: keep content out of notches and home bars.
  const inset = host?.safeAreaInsets
  const safeStyle = inset ? { paddingTop: inset.top, paddingRight: inset.right, paddingBottom: inset.bottom, paddingLeft: inset.left } : undefined

  const goPlan = async () => {
    if (lastPlan.current) return navigate({ view: "plan", plan: lastPlan.current })
    try {
      const b = await bridge.call<AnyView>("ui_view", { view: "board" })
      if (b.view === "board" && b.plan) return navigate({ view: "plan", plan: b.plan.id })
      toast.info("Create a plan first. Ask the assistant to make one.")
    } catch (e) {
      toast.error((e as Error).message)
    }
  }

  const nav = [
    { id: "dashboard", label: "Dashboard", icon: LayoutDashboardIcon, go: () => navigate({ view: "dashboard" }) },
    { id: "plan", label: "Plan", icon: BookOpenIcon, go: goPlan },
    { id: "board", label: "Board", icon: KanbanSquareIcon, go: () => navigate({ view: "board", plan: lastPlan.current }) },
    { id: "library", label: "Library", icon: LibraryIcon, go: () => navigate({ view: "library" }) },
  ] as const

  return (
    <BridgeContext.Provider value={bridge}>
      <TooltipProvider delayDuration={300}>
        <div className={cn("flex flex-col", fullscreen && "min-h-screen")} style={safeStyle}>
          <header className="bg-background/95 supports-[backdrop-filter]:bg-background/80 sticky top-0 z-20 flex items-center gap-2 border-b px-3 py-2 backdrop-blur">
            <div className="flex items-center gap-2 pr-1 font-semibold tracking-tight" translate="no">
              <span aria-hidden="true" className="bg-primary text-primary-foreground grid size-6 place-items-center rounded-md text-[11px] font-bold">
                CV
              </span>
              <span className="hidden sm:inline">chapter-view</span>
            </div>
            <nav aria-label="Views" className="bg-muted flex items-center gap-0.5 rounded-lg p-[3px]">
              {nav.map((n) => (
                <button
                  key={n.id}
                  type="button"
                  onClick={() => void n.go()}
                  aria-current={active === n.id ? "page" : undefined}
                  className={cn(
                    "text-muted-foreground hover:text-foreground focus-visible:ring-ring/50 inline-flex h-7 items-center gap-1.5 rounded-md px-2.5 text-[13px] font-medium transition-[color,background-color,box-shadow] outline-none focus-visible:ring-[3px]",
                    active === n.id && "bg-background text-foreground shadow-sm",
                  )}
                >
                  <n.icon className="size-3.5" aria-hidden="true" />
                  <span className="hidden sm:inline">{n.label}</span>
                  <span className="sr-only sm:hidden">{n.label}</span>
                </button>
              ))}
            </nav>
            <div className="flex-1" />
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
            ) : view.view === "dashboard" ? (
              <DashboardScreen v={view} />
            ) : view.view === "plan" ? (
              <PlanScreen v={view} />
            ) : view.view === "board" ? (
              <BoardScreen v={view} />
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

function toolText(text: string, isError = false): CallToolResult {
  return { content: [{ type: "text", text }], ...(isError && { isError: true }) }
}

const APP_TOOLS: Tool[] = [
  {
    name: "show_view",
    title: "Show a chapter-view screen",
    description:
      "Switch the open chapter-view view to the dashboard, a plan, a ticket board, the micro app library or one micro app, instead of opening a new view.\nview: dashboard | plan | board | library | app. plan: plan key, id or title (needed for plan). chapter: chapter number or title to open in a plan. filter: board ticket filter. query: library search. app: micro app id or title (needed for app).",
    inputSchema: {
      type: "object",
      properties: {
        view: { type: "string", enum: ["dashboard", "plan", "board", "library", "app"] },
        plan: { type: "string" },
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
    description: "Tell which chapter-view screen the user has open now: the view, the plan and the current chapter.",
    inputSchema: { type: "object", properties: {} },
  },
]

function describeForModel(v: AnyView): string {
  switch (v.view) {
    case "dashboard":
      return `The user is viewing the chapter-view dashboard (${v.plans.length} plans).`
    case "plan":
      return `The user is viewing plan ${v.plan.key} "${v.plan.title}" in chapter-view.${v.plan.currentChapter ? ` Current chapter: "${v.plan.currentChapter.title}".` : ""}`
    case "board":
      return v.plan ? `The user is viewing the ticket board of plan ${v.plan.key} "${v.plan.title}" in chapter-view.` : "The user is viewing an empty board in chapter-view."
    case "library":
      return `The user is viewing the chapter-view micro app library (${v.apps.length} apps).`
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
