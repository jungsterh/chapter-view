// Connection to the host (Claude, ChatGPT, ...) through the MCP Apps bridge.
// Views use `useBridge()` to load data and call server tools.

import { createContext, useContext } from "react"
import type { App, McpUiHostContext } from "@modelcontextprotocol/ext-apps"
import type { AnyView } from "@/types"

export type ViewRequest =
  | { view: "dashboard" }
  | { view: "plan"; plan: string; chapter?: string }
  | { view: "board"; plan?: string; filter?: string }
  | { view: "library"; plan?: string; query?: string; format?: string }
  | { view: "app"; app: string; version?: number }

export interface Bridge {
  app: App
  host: McpUiHostContext | undefined
  view: AnyView | undefined
  /** Load a view and show it. */
  navigate(req: ViewRequest): Promise<void>
  /** Load the current view again (after a change). */
  refresh(): Promise<void>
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
    case "dashboard":
      return { view: "dashboard" }
    case "plan":
      return { view: "plan", plan: v.plan.id }
    case "board":
      return { view: "board", plan: v.plan?.id, filter: v.filter }
    case "library":
      return { view: "library", plan: v.planId, query: v.query }
    case "app":
      return { view: "app", app: v.app.id, version: v.version.version }
  }
}
