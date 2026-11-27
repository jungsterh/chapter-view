# chapter-view

An **MCP App** that keeps your study plans and project plans, their chapter layout, a Jira-like ticket board, and the interactive micro apps that the assistant makes in chat — all in one place, with an interactive UI inside the chat.

- **Do not lose useful micro apps.** When the assistant makes a quiz, a calculator, a diagram or a cheat sheet, it saves it to your library, linked to the plan and chapter. Each change is a new version.
- **Go back to the original plan.** The plan text you started with is kept unchanged, next to the live chapter layout.
- **Move work on a board.** Chapter sections can become tickets. Drag a ticket to Done and its section is ticked (and the other way round).

Targets **Claude Desktop** first and **ChatGPT** second. The UI is responsive and works with touch, so it also runs in the Claude mobile apps (through a hosted server, see below).

| Dashboard | Chapters | Board |
|---|---|---|
| ![Dashboard](docs/screenshots/01-dashboard.png) | ![Plan](docs/screenshots/02-plan-chapters.png) | ![Board](docs/screenshots/04-board.png) |
| **Saved micro app** | **Ticket editor** | **Dark theme** |
| ![Micro app](docs/screenshots/07-micro-app.png) | ![Ticket](docs/screenshots/05-ticket-editor.png) | ![Dark](docs/screenshots/09-board-dark.png) |
| **Phone: board** | **Phone: plan** | **Phone: ticket** |
| ![Phone board](docs/screenshots/13-phone-board.png) | ![Phone plan](docs/screenshots/12-phone-plan.png) | ![Phone ticket](docs/screenshots/14-phone-ticket.png) |

## How it works

```
 Claude Desktop / ChatGPT
 ┌───────────────────────────────┐        stdio (Claude Desktop)
 │ chat ── tool calls ───────────┼──────► or Streamable HTTP (ChatGPT)
 │                               │        ┌───────────────────────────────┐
 │ ┌───────────────────────────┐ │        │ chapter-view (Rust, rmcp)     │
 │ │ widget (iframe)           │◄┼─ ui:// │  tools · views · JSON store   │
 │ │ React + shadcn/ui         │─┼──────► │  ~/.chapter-view/data.json    │
 │ │  └ micro app (iframe)     │ │ calls  └───────────────────────────────┘
 │ └───────────────────────────┘ │
 └───────────────────────────────┘
```

- **Server:** Rust, on the official MCP Rust SDK ([`rmcp`](https://crates.io/crates/rmcp)). One binary, no runtime dependencies.
- **Widget:** React + Tailwind + [shadcn/ui](https://ui.shadcn.com/) components, built into one HTML file and **embedded in the binary**. It is served as the MCP Apps resource `ui://chapter-view/app.html` (`text/html;profile=mcp-app`). It uses the host's theme variables, so it looks native in Claude and ChatGPT.
- **Micro apps** run in a second, sandboxed iframe inside the widget. Formats: `html`, `react` (one component file; React and Tailwind load from a CDN), `svg`, `mermaid`, `markdown`, `json`.
- **Storage:** one JSON file, atomic writes, reload on outside change. Default `~/.chapter-view/data.json` (`--data` or `CHAPTER_VIEW_DATA` to change).

## Install

Needs Rust 1.85 or later. Node is **not** needed to run the server (the UI is already built in `assets/`).

```sh
git clone https://github.com/<you>/chapter-view
cd chapter-view
cargo build --release
./target/release/chapter-view --help
```

### Claude Desktop

1. Open **Settings → Developer → Edit Config**. This opens `claude_desktop_config.json`
   (macOS: `~/Library/Application Support/Claude/`, Windows: `%APPDATA%\Claude\`).
2. Add the server. Use the absolute path to the binary:

   ```json
   {
     "mcpServers": {
       "chapter-view": {
         "command": "/ABSOLUTE/PATH/TO/chapter-view/target/release/chapter-view",
         "args": []
       }
     }
   }
   ```
   On Windows the path ends in `chapter-view.exe`.
3. Restart Claude Desktop. Ask: *"Make me a 4-week study plan for SQL and save it to chapter-view with tickets for each topic."*

### ChatGPT

ChatGPT connects to MCP servers over HTTPS, so the server must have a public URL.

1. Start the HTTP server with a long random path:

   ```sh
   chapter-view --http --port 3001 --mcp-path /mcp-$(openssl rand -hex 12)
   ```
2. Expose it with a tunnel (for example `cloudflared tunnel --url http://localhost:3001`). Add the tunnel's host name to the allowed hosts:

   ```sh
   CHAPTER_VIEW_ALLOWED_HOSTS=your-name.trycloudflare.com chapter-view --http --port 3001 --mcp-path /mcp-<secret>
   ```
3. In ChatGPT, turn on developer mode and add a connector with the URL `https://your-name.trycloudflare.com/mcp-<secret>`. See the [Apps SDK docs](https://developers.openai.com/apps-sdk) for the current steps.

> **Warning.** HTTP mode has no user login yet. Anyone who knows the full URL can read and change your data. Use a long random `--mcp-path`, and stop the tunnel when you do not use it.

### Claude on your phone (and claude.ai)

The mobile apps cannot start a local program. They use **custom connectors**, which Claude reaches from Anthropic's cloud, so the server must have a public HTTPS URL. The [Dockerfile](Dockerfile) runs it on any container host.

#### Railway

All steps work from a phone browser.

1. On railway.com, choose **New Project → Deploy from GitHub repo** and pick this repository. Railway finds the `Dockerfile` by itself.
2. Open the service, then **Variables**, and add:
   - `CHAPTER_VIEW_MCP_PATH` = `/mcp-` followed by a long random string (this is your secret)
   - `RAILWAY_RUN_UID` = `0` (Railway mounts volumes as root)
3. Add a **volume** to the service with mount path `/data`. Without it, your data is lost when the service restarts.
4. Add the variable `PORT` = `3001`. In **Settings → Networking**, choose **Generate Domain** with port `3001`.
5. Optional: in **Settings → Deploy**, set the healthcheck path to `/health`.
6. On claude.ai (web), open **Settings → Connectors → Add custom connector**, and enter `https://<your-domain>/mcp-<your-secret>`. The connector then shows in the mobile apps too.

There is no `railway.json` on purpose: Railway no longer lets new services use config files.

To test each deploy automatically, add the repo secret `CHAPTER_VIEW_URL` (your full connector address) in **GitHub → Settings → Secrets and variables → Actions**. The **Live smoke test** workflow then waits for Railway to run the new commit (it reads `/health`), and runs the full flow with a test plan that it deletes at the end.

The same warning as for ChatGPT applies: there is no login yet, so keep the path secret.

### Use it the Claude way: pinned, side panel, live

chapter-view uses three Claude features, so you do not need to ask for it again and again:

- **Pin it.** `open` is a global entry point. Claude lists the app on the **Artifacts** page on claude.ai, where you open it without asking Claude and can pin it to the sidebar. After a deploy, refresh the tool list once: **Settings → Connectors → chapter-view → ⋯ → Refresh tools list**.
- **Side panel.** Views ask to open in the side panel next to the conversation (`preferredDisplayMode: "fullscreen"`), so the app stays visible while you chat. A new chapter-view view replaces the one in the panel. On phones and in narrow windows the view opens full screen instead.
- **Claude drives the open view.** The view gives Claude three app tools: `show_view` (switch to the dashboard, a plan, a board, the library or a micro app), `refresh_view` and `get_view_state`. So "show me the CV board" changes the open view instead of opening a new one.
- **Live.** The open view reloads its data every 15 seconds while it is visible, and when you come back to it, so changes that Claude makes in the chat show up by themselves.

These features need the unified Claude experience (chat and Cowork in one). Where they are not available, the views still work inline in the chat.

### Try the UI without a server

`npm run build:preview` (in `ui/`) builds `ui/dist-preview/index.html`: one HTML page with the real widget, a small in-browser stand-in for the server, and demo data made by the real server (`scripts/make_preview_seed.py`). Open it on any device. Changes stay in that browser.

### Other hosts

Any host that supports the MCP Apps extension (VS Code Copilot, Goose, MCPJam, …) works over stdio or HTTP. Browser-based inspectors must be allowed with `--cors <origin>`.

## Tools

Claude sees 8 tools. Fewer tools means fewer wrong calls.

| Tool | UI | What it does |
|---|:-:|---|
| `open` | ✓ | Show a screen: `plans`, `chapters`, `board`, `apps`, `original` (the plan text as first saved) or `app` (one micro app). All inputs are optional; it is also the pin-able entry point |
| `save_plan` | ✓ | Create a plan from markdown, an outline, JSON or a chapter list (optional tickets per chapter or section), or change a plan when `plan` is given |
| `update_progress` | | Chapter status, tick sections, notes, resources, and study time, in one call |
| `update_tickets` | | Create, change and move tickets, many in one call. A bad item does not stop the others |
| `save_micro_app` | ✓ | Save generated output; with `app` set, add a new version |
| `export` | | A plan as markdown / original / JSON, a micro app's source, or a backup of all data |
| `find` | | List plans, or search everything |
| `delete` | | Delete a plan, chapter, ticket or micro app |

The view also offers app tools to Claude (`show_view`, `refresh_view`, `get_view_state`), and uses three tools of its own that Claude does not see (`ui_view`, `ui_update_micro_app`, `ui_backup`).

Chapters and sections can be given as a number (1 = first) or as text. The tool names from before the merge (`create_plan`, `show_board`, …) still work, so a chat with an old tool list does not break.

References are forgiving: plans by key (`RUST`), id or title; tickets by key (`RUST-4`); board columns by name or synonym (`doing`, `finished`).

### Backup

The dashboard has a **Download Backup** button: one JSON file with all your data, including micro app sources. You can also ask Claude to "export all my chapter-view data".

### Plan formats

- **Markdown** — `#` title, `##` chapters, `###`/list items/checkboxes become sections, paragraphs become the summary, links become resources. [Example](examples/plans/learn-rust.md)
- **Outline** — lines without indent are chapters, indented lines are sections. [Example](examples/plans/exam-outline.txt)
- **JSON** — `chapters`, `modules`, `weeks`, `units`, `phases` or `milestones`; sections from `sections`, `topics`, `lessons`, `items` or `tasks`. [Example](examples/plans/website-launch.json)

## Security

- The widget and every micro app run in sandboxed iframes. Micro apps get no access to the widget, the host or your data.
- The UI resource declares a CSP. Outside scripts can load only from `cdn.jsdelivr.net`, `unpkg.com`, `esm.sh` and `cdn.tailwindcss.com` (for React and Mermaid micro apps).
- HTTP mode checks the `Host` header (only localhost by default) and rejects browser requests from other origins, unless you allow them with `--cors`.
- The HTTP server is stateless, so a redeploy does not break an open chat.
- Each tool call writes one log line: tool name, result, time and the names of the arguments. It never logs your content; quoted text in error messages is replaced with "…".
- Tool results that go to the model leave out micro app source code, so large apps do not fill the context. The widget loads the source with an app-only tool.

## Development

```sh
cargo test                       # unit, flow and protocol tests (stdio + HTTP)
cargo clippy --all-targets

cd ui
npm install
npm run build                    # builds the widget and copies it to ../assets/
npm run build:host               # builds the test host for the browser test

cd ..
pip install playwright
python3 tests/e2e/ui_e2e.py      # headless Chrome: every view in an MCP Apps host, desktop and phone (390 px, touch), with screenshots
python3 tests/e2e/preview_e2e.py # the stand-alone preview page on a phone
CHAPTER_VIEW_URL=https://<host>/<secret-path> python3 scripts/smoke_test.py   # full flow against a live server
```

To try UI changes without a Rust rebuild, point the server at the built file: `CHAPTER_VIEW_UI_HTML=ui/dist/index.html`.

Layout:

```
src/            Rust server: model, store, importers, service (domain), views, mcp (tools + resource), main (CLI)
ui/src/         Widget: app shell, views, shadcn/ui components, micro app renderer
ui/test-host/   Minimal MCP Apps host (AppBridge) used by the browser test
ui/preview/     Stand-alone preview page: widget + in-browser stand-in server + demo data
assets/         Built widget, embedded with include_str!
tests/          Rust integration tests, and tests/e2e (Python + Playwright)
```

## Roadmap

- Login for HTTP mode (OAuth), so ChatGPT use does not depend on a secret URL.
- Sync the data file between machines.
- Run the preview engine from the Rust code compiled to WebAssembly, so the preview and the server share one code path.

## License

MIT
