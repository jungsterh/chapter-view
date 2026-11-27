// A minimal MCP Apps host, like Claude or ChatGPT, for headless tests.
// URL parameters:
//   mcp    MCP endpoint (default http://127.0.0.1:3001/mcp)
//   tool   tool to call and render (default open_dashboard)
//   args   JSON arguments for the tool
//   theme  light | dark
//   width  container width in px (default 860)
//   csp    1 to wrap the view in a strict Content-Security-Policy like real hosts
//
// Results for the test driver are put on window.__host.

import { AppBridge, PostMessageTransport } from "@modelcontextprotocol/ext-apps/app-bridge"
import { Client, StreamableHTTPClientTransport } from "@modelcontextprotocol/client"

type HostState = {
  ready: boolean
  initialized: boolean
  error?: string
  messages: unknown[]
  modelContext: unknown[]
  links: string[]
  downloads: unknown[]
  displayModes: string[]
  toolCalls: string[]
  height: number
}

const state: HostState = { ready: false, initialized: false, messages: [], modelContext: [], links: [], downloads: [], displayModes: [], toolCalls: [], height: 0 }
;(window as unknown as { __host: HostState }).__host = state

const q = new URLSearchParams(location.search)
const mcpUrl = q.get("mcp") ?? "http://127.0.0.1:3001/mcp"
const toolName = q.get("tool") ?? "open_dashboard"
const toolArgs = JSON.parse(q.get("args") ?? "{}") as Record<string, unknown>
const theme = (q.get("theme") ?? "light") as "light" | "dark"
const width = Number(q.get("width") ?? 860)
const strictCsp = q.get("csp") === "1"
const mobile = q.get("mobile") === "1"

document.body.classList.toggle("dark", theme === "dark")

// A subset of the style variables Claude sends, so the widget is tested with host theming.
const lightVars = {
  "--color-background-primary": "#ffffff",
  "--color-background-secondary": "#f5f4ef",
  "--color-background-tertiary": "#efeee8",
  "--color-text-primary": "#1f1e1d",
  "--color-text-secondary": "#5e5d59",
  "--color-border-primary": "#d1cfc5",
  "--color-border-secondary": "#e5e3da",
  "--font-sans": "ui-sans-serif, system-ui, sans-serif",
  "--border-radius-lg": "10px",
}
const darkVars = {
  "--color-background-primary": "#30302e",
  "--color-background-secondary": "#262624",
  "--color-background-tertiary": "#3a3a37",
  "--color-text-primary": "#faf9f5",
  "--color-text-secondary": "#c2c0b6",
  "--color-border-primary": "#4a4945",
  "--color-border-secondary": "#3d3c39",
  "--font-sans": "ui-sans-serif, system-ui, sans-serif",
  "--border-radius-lg": "10px",
}

function cspMeta(meta: { resourceDomains?: string[]; connectDomains?: string[] } | undefined): string {
  const res = (meta?.resourceDomains ?? []).join(" ")
  const con = (meta?.connectDomains ?? []).join(" ")
  const policy = [
    "default-src 'none'",
    `script-src 'self' 'unsafe-inline' 'unsafe-eval' blob: ${res}`,
    `style-src 'self' 'unsafe-inline' ${res}`,
    `img-src 'self' data: blob: ${res}`,
    `font-src 'self' data: ${res}`,
    `connect-src 'self' ${con}`,
    "frame-src 'self' blob: data:",
    "base-uri 'none'",
  ].join("; ")
  return `<meta http-equiv="Content-Security-Policy" content="${policy}">`
}

async function main() {
  const client = new Client({ name: "chapter-view-test-host", version: "1.0.0" })
  await client.connect(new StreamableHTTPClientTransport(new URL(mcpUrl)))

  const { tools } = await client.listTools()
  const tool = tools.find((t) => t.name === toolName)
  if (!tool) throw new Error(`tool ${toolName} not found`)
  const uri = (tool._meta as { ui?: { resourceUri?: string } } | undefined)?.ui?.resourceUri
  if (!uri) throw new Error(`tool ${toolName} has no UI`)

  const res = await client.readResource({ uri })
  const content = res.contents[0] as { text: string; mimeType: string; _meta?: { ui?: { csp?: { resourceDomains?: string[]; connectDomains?: string[] } } } }
  if (content.mimeType !== "text/html;profile=mcp-app") throw new Error(`bad mime ${content.mimeType}`)
  let html = content.text
  if (strictCsp) html = html.replace("<head>", `<head>${cspMeta(content._meta?.ui?.csp)}`)

  const iframe = document.getElementById("frame") as HTMLIFrameElement
  iframe.style.width = `${width}px`
  iframe.style.height = "200px"
  iframe.setAttribute("sandbox", "allow-scripts allow-forms allow-popups allow-modals allow-downloads")

  // Count tool calls the view makes (the bridge forwards them with client.request).
  const origRequest = client.request.bind(client) as (...a: unknown[]) => unknown
  ;(client as unknown as { request: (...a: unknown[]) => unknown }).request = (req: unknown, ...rest: unknown[]) => {
    const r = req as { method?: string; params?: { name?: string } }
    if (r.method === "tools/call" && r.params?.name) state.toolCalls.push(r.params.name)
    return origRequest(req, ...rest)
  }

  const bridge = new AppBridge(
    client,
    { name: "TestHost", version: "1.0.0" },
    { openLinks: {}, downloadFile: {}, serverTools: {}, logging: {}, updateModelContext: { text: {} }, message: { text: {} } },
    {
      hostContext: {
        theme,
        displayMode: "inline",
        availableDisplayModes: ["inline", "fullscreen"],
        platform: mobile ? "mobile" : "desktop",
        deviceCapabilities: { touch: mobile, hover: !mobile },
        locale: "en-US",
        containerDimensions: { maxHeight: 4000, width },
        styles: { variables: (theme === "dark" ? darkVars : lightVars) as unknown as NonNullable<NonNullable<Parameters<typeof bridge.setHostContext>[0]["styles"]>["variables"]> },
        toolInfo: { tool },
      },
    },
  )
  ;(window as unknown as { __bridge: AppBridge }).__bridge = bridge
  bridge.onmessage = async (p) => {
    state.messages.push(p)
    return {}
  }
  bridge.onupdatemodelcontext = async (p) => {
    state.modelContext.push(p)
    return {}
  }
  bridge.onopenlink = async (p) => {
    state.links.push(p.url)
    return {}
  }
  bridge.ondownloadfile = async (p) => {
    state.downloads.push(p)
    return {}
  }
  bridge.onrequestdisplaymode = async (p) => {
    state.displayModes.push(p.mode)
    bridge.sendHostContextChange({ displayMode: p.mode })
    return { mode: p.mode }
  }
  bridge.onsizechange = (p) => {
    if (p.height) {
      state.height = p.height
      iframe.style.height = `${Math.min(p.height, 4000)}px`
    }
  }
  bridge.oninitialized = async () => {
    state.initialized = true
    await bridge.sendToolInput({ arguments: toolArgs })
    const result = await client.callTool({ name: toolName, arguments: toolArgs })
    await bridge.sendToolResult(result as Parameters<typeof bridge.sendToolResult>[0])
    state.ready = true
  }

  // Listen before the view loads, so its first message is not missed.
  await bridge.connect(new PostMessageTransport(iframe.contentWindow!, iframe.contentWindow!))
  iframe.srcdoc = html
}

main().catch((e) => {
  state.error = String(e?.stack ?? e)
  document.getElementById("log")!.textContent = state.error
  console.error(e)
})
