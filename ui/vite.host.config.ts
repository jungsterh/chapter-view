import path from "node:path"
import { defineConfig } from "vite"

// Test host page: plays the part of Claude / ChatGPT for headless browser tests.
export default defineConfig({
  root: path.resolve(import.meta.dirname, "test-host"),
  build: { outDir: path.resolve(import.meta.dirname, "dist-host"), emptyOutDir: true, target: "es2022" },
})
