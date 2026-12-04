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
