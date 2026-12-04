import { useMemo, useState } from "react"
import { CodeIcon, DownloadIcon, Maximize2Icon, MessageSquareIcon, PinIcon, RotateCwIcon, XIcon } from "lucide-react"
import { toast } from "sonner"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Skeleton } from "@/components/ui/skeleton"
import { Toggle } from "@/components/ui/toggle"
import { FormatBadge } from "@/components/cv"
import { useBridge } from "@/bridge"
import { dateTime } from "@/format"
import { buildMicroAppDocument, FORMAT_MIME } from "@/microapp"
import type { MicroAppView } from "@/types"

export function ViewerScreen({ v }: { v: MicroAppView }) {
  const b = useBridge()
  const [showSource, setShowSource] = useState(false)
  const [reloadKey, setReloadKey] = useState(0)
  const a = v.app
  const loading = v.contentOmitted || !v.version.content
  const doc = useMemo(() => (loading ? "" : buildMicroAppDocument(a.format, v.version.content)), [a.format, v.version.content, loading])
  const canFullscreen = b.host?.availableDisplayModes?.includes("fullscreen")

  const download = async () => {
    const { mime, ext } = FORMAT_MIME[a.format]
    const name = a.title.replace(/[^\w.-]+/g, "-").replace(/^-|-$/g, "").slice(0, 60) || "micro-app"
    try {
      const r = await b.app.downloadFile({ contents: [{ type: "resource", resource: { uri: `file:///${name}.${ext}`, mimeType: mime, text: v.version.content } }] })
      if ((r as { isError?: boolean }).isError) throw new Error("denied")
    } catch {
      toast.error("The host did not allow the download. Turn on Source to copy the code.")
    }
  }

  return (
    <div className="flex flex-col gap-3">
      {/* The micro app opens on top of its plan. Close goes back to the plan's Apps tab. */}
      <Button
        variant="ghost"
        size="sm"
        className="text-muted-foreground -ml-2 w-fit"
        onClick={() => void b.navigate(a.planId ? { view: "plan", plan: a.planId, tab: "apps" } : { view: "library" })}
      >
        <XIcon aria-hidden="true" /> Close
      </Button>
      <div className="flex flex-wrap items-start gap-x-3 gap-y-2">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <FormatBadge format={a.format} />
            {a.pinned && (
              <Badge variant="secondary">
                <PinIcon aria-hidden="true" /> Pinned
              </Badge>
            )}
            {a.planKey && (
              <Button
                variant="link"
                size="sm"
                className="h-auto p-0 text-xs"
                onClick={() => void b.navigate({ view: "plan", plan: a.planId!, tab: "chapters", chapter: a.chapterId })}
              >
                <span translate="no" className="font-mono font-semibold">
                  {a.planKey}
                </span>
                {a.chapterTitle && <span className="truncate">› {a.chapterTitle}</span>}
              </Button>
            )}
          </div>
          <h1 className="text-lg font-semibold tracking-tight break-words">{a.title}</h1>
          {a.description && <p className="text-muted-foreground max-w-prose text-sm text-pretty">{a.description}</p>}
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {v.versions.length > 1 && (
            <Select value={String(v.version.version)} onValueChange={(n) => void b.navigate({ view: "app", app: a.id, version: Number(n) })}>
              <SelectTrigger size="sm" className="w-40" aria-label="Version">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {v.versions
                  .slice()
                  .reverse()
                  .map((x) => (
                    <SelectItem key={x.version} value={String(x.version)}>
                      <span className="tabular-nums">v{x.version}</span>
                      <span className="text-muted-foreground truncate text-xs">{x.note || dateTime(x.createdAt)}</span>
                    </SelectItem>
                  ))}
              </SelectContent>
            </Select>
          )}
          <Toggle size="sm" variant="outline" pressed={a.pinned} aria-label={a.pinned ? "Unpin" : "Pin"} onPressedChange={(p) => void b.mutate("ui_update_micro_app", { app: a.id, pinned: p }, p ? "Pinned" : "Unpinned")}>
            <PinIcon aria-hidden="true" />
          </Toggle>
          <Toggle size="sm" variant="outline" pressed={showSource} onPressedChange={setShowSource} aria-label="Show source">
            <CodeIcon aria-hidden="true" /> Source
          </Toggle>
          <Button size="sm" variant="outline" onClick={() => setReloadKey((k) => k + 1)} aria-label="Restart app">
            <RotateCwIcon aria-hidden="true" />
          </Button>
          <Button size="sm" variant="outline" onClick={() => void download()} disabled={loading}>
            <DownloadIcon aria-hidden="true" /> Download
          </Button>
          {canFullscreen && b.host?.displayMode !== "fullscreen" && (
            <Button size="sm" variant="outline" aria-label="Full Screen" onClick={() => void b.app.requestDisplayMode({ mode: "fullscreen" }).catch(() => {})}>
              <Maximize2Icon aria-hidden="true" />
            </Button>
          )}
        </div>
      </div>

      {loading ? (
        <Skeleton className="h-[480px] w-full rounded-xl" aria-label="Loading micro app…" />
      ) : (
        <div className="bg-white h-[min(70vh,560px)] min-h-56 resize-y overflow-hidden rounded-xl border" style={b.host?.displayMode === "fullscreen" ? { height: "calc(100vh - 210px)" } : undefined}>
          <iframe
            key={`${a.id}-${v.version.version}-${reloadKey}`}
            title={a.title}
            srcDoc={doc}
            sandbox="allow-scripts allow-forms allow-modals allow-popups allow-downloads"
            className="block size-full border-0"
          />
        </div>
      )}

      {showSource && !loading && (
        <pre className="bg-muted max-h-96 overflow-auto rounded-xl p-3 font-mono text-xs leading-relaxed" aria-label="Source code">
          {v.version.content}
        </pre>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <span className="text-muted-foreground text-xs tabular-nums">
          Version {v.version.version} of {v.versions.length} · saved {dateTime(v.version.createdAt)}
          {v.version.note && ` · ${v.version.note}`}
        </span>
        <Button
          size="sm"
          variant="ghost"
          className="ml-auto"
          onClick={() => void b.ask(`Open my saved chapter-view micro app "${a.title}" (id ${a.id}) with chapter-view export (what=app) and help me improve it. Save the result as a new version.`)}
        >
          <MessageSquareIcon aria-hidden="true" /> Improve With Assistant
        </Button>
      </div>
    </div>
  )
}
