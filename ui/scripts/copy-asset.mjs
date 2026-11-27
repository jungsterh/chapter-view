// Copy the built single-file widget to the Rust crate's assets folder.
import fs from "node:fs"
import path from "node:path"
const root = path.resolve(import.meta.dirname, "..")
const from = path.join(root, "dist", "index.html")
const to = path.join(root, "..", "assets", "chapter-view-ui.html")
fs.mkdirSync(path.dirname(to), { recursive: true })
fs.copyFileSync(from, to)
console.log(`copied ${path.relative(process.cwd(), from)} -> ${path.relative(process.cwd(), to)} (${(fs.statSync(to).size / 1024).toFixed(0)} KB)`)
