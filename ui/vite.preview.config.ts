import fs from "node:fs"
import path from "node:path"
import { defineConfig, type Plugin } from "vite"
import { viteSingleFile } from "vite-plugin-singlefile"

// Builds the stand-alone preview page (preview/index.html): the real widget,
// a small MCP Apps host and demo data, in one HTML file.
// The widget is embedded as base64, so its own <script> tags cannot end the page's script.
function widgetBase64(): Plugin {
  const id = "virtual:widget-b64"
  return {
    name: "widget-b64",
    resolveId: (s) => (s === id ? "\0" + id : undefined),
    load(s) {
      if (s !== "\0" + id) return
      const file = path.resolve(import.meta.dirname, "dist/index.html")
      if (!fs.existsSync(file)) throw new Error("Build the widget first: npm run build")
      return `export default ${JSON.stringify(fs.readFileSync(file).toString("base64"))}`
    },
  }
}

export default defineConfig({
  root: path.resolve(import.meta.dirname, "preview"),
  plugins: [widgetBase64(), viteSingleFile()],
  build: { outDir: path.resolve(import.meta.dirname, "dist-preview"), emptyOutDir: true, target: "es2022", chunkSizeWarningLimit: 4000 },
})
