import { toast } from "sonner"

import type { Bridge } from "@/bridge"

/** Download all data (including micro app sources) as one JSON file, through the host. */
export async function downloadBackup(b: Bridge) {
  try {
    const data = await b.call<unknown>("ui_backup", {})
    const day = new Date().toISOString().slice(0, 10)
    const r = await b.app.downloadFile({
      contents: [{ type: "resource", resource: { uri: `file:///chapter-view-backup-${day}.json`, mimeType: "application/json", text: JSON.stringify(data, null, 2) } }],
    })
    if ((r as { isError?: boolean }).isError) throw new Error("denied")
    toast.success("Backup ready")
  } catch {
    toast.error("The host did not allow the download. Ask Claude: “export all my chapter-view data”.")
  }
}

/** File name for a plan's markdown export, for example "WEB-portfolio-website.md". */
export function markdownFileName(key: string, title: string): string {
  const slug = title
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 50)
  return `${key}${slug ? `-${slug}` : ""}.md`
}

/** Download a plan as a markdown file (chapters, ticks, tickets, notes and the original plan), to keep in a project folder. */
export async function downloadPlanMarkdown(b: Bridge, plan: { id: string; key: string; title: string }) {
  let text: string
  try {
    const r = await b.app.callServerTool({ name: "export", arguments: { what: "plan", plan: plan.id, format: "markdown" } })
    if (r.isError) throw new Error("export failed")
    text = r.content
      .filter((c) => c.type === "text")
      .map((c) => (c as { text: string }).text)
      .join("\n")
  } catch {
    toast.error("Could not make the markdown file. Try again.")
    return
  }
  try {
    const r = await b.app.downloadFile({
      contents: [{ type: "resource", resource: { uri: `file:///${markdownFileName(plan.key, plan.title)}`, mimeType: "text/markdown", text } }],
    })
    if ((r as { isError?: boolean }).isError) throw new Error("denied")
    toast.success("Markdown file ready")
  } catch {
    toast.error(`The host did not allow the download. Ask Claude: “export plan ${plan.key} as markdown”.`)
  }
}
