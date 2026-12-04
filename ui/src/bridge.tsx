// Connection to the host (Claude, ChatGPT, ...) through the MCP Apps bridge.
// Views use `useBridge()` to load data and call server tools.

import { createContext, useContext } from "react"
import type { App, McpUiHostContext } from "@modelcontextprotocol/ext-apps"
import type { AnyView, PlanTab } from "@/types"

/** A screen to load with the ui_view tool. With no plan, the server opens the only plan or shows the plan list. */
export type ViewRequest =
  | { view: "plans" }
  | { view: "plan"; plan?: string; tab?: PlanTab; chapter?: string; filter?: string; query?: string }
  | { view: "library"; query?: string }
  | { view: "app"; app: string; version?: number }

export interface Bridge {
  app: App
  host: McpUiHostContext | undefined
  view: AnyView | undefined
  /** Load a view and show it. */
  navigate(req: ViewRequest): Promise<void>
  /** Load the current view again (after a change). */
  refresh(): Promise<void>
  /** Switch the tab of the open plan. No server call: the plan view holds the data of all tabs. */
  setTab(tab: PlanTab): void
  /** Call a server tool. Throws with the tool's message on error. */
  call<T = unknown>(name: string, args: Record<string, unknown>): Promise<T>
  /** Change data, then refresh the view. Shows a toast on error. Returns true on success. */
  mutate(name: string, args: Record<string, unknown>, success?: string): Promise<boolean>
  /** Put a message into the chat as if the user wrote it. */
  ask(text: string): Promise<void>
  openLink(url: string): Promise<void>
  busy: boolean
}

export const BridgeContext = createContext<Bridge | null>(null)

export function useBridge(): Bridge {
  const b = useContext(BridgeContext)
  if (!b) throw new Error("useBridge outside BridgeContext")
  return b
}

/** Text of a tool result's content blocks. */
export function resultText(r: { content?: Array<{ type: string; text?: string }> }): string {
  return (r.content ?? [])
    .filter((c) => c.type === "text" && c.text)
    .map((c) => c.text)
    .join("\n")
}

export function requestFor(v: AnyView): ViewRequest {
  switch (v.view) {
    case "plans":
      return { view: "plans" }
    case "plan":
      return { view: "plan", plan: v.plan.id, tab: v.tab, filter: v.filter, query: v.query }
    case "library":
      return { view: "library", query: v.query }
    case "app":
      return { view: "app", app: v.app.id, version: v.version.version }
  }
}
