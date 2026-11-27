import path from "node:path"
import react from "@vitejs/plugin-react"
import tailwindcss from "@tailwindcss/vite"
import { defineConfig } from "vite"
import { viteSingleFile } from "vite-plugin-singlefile"

// Builds the whole widget (HTML + JS + CSS) into ONE self-contained file.
// scripts/copy-asset.mjs copies it to ../assets/chapter-view-ui.html, which the
// Rust server embeds with include_str! and serves as ui://chapter-view/app.html.
export default defineConfig({
  plugins: [react(), tailwindcss(), viteSingleFile()],
  resolve: { alias: { "@": path.resolve(import.meta.dirname, "src") } },
  build: { outDir: "dist", emptyOutDir: true, target: "es2022", chunkSizeWarningLimit: 2000 },
})
