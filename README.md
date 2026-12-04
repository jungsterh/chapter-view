# chapter-view

An **MCP App** that keeps your study plans and project plans, their chapter layout, a Jira-like ticket board, and the interactive micro apps that the assistant makes in chat — all in one place, with an interactive UI inside the chat.

- **Open straight to your plan.** The app opens the plan you work on, with one row of tabs. With no plan named and two or more plans, it shows a short plan list.
- **Screens that fit the plan.** A **study plan** has Chapters (sections to tick, notes, study time), Apps, Original and a Time Log. A **project plan** has a Board, Milestones, Apps and Original. Only project plans have tickets.
- **Do not lose useful micro apps.** When the assistant makes a quiz, a calculator, a diagram or a cheat sheet, it saves it to the plan's **Apps** tab, under its chapter. Each change is a new version.
- **Take a plan to your project folder.** The **Export Markdown** button on each plan downloads it as a `.md` file: chapters or milestones with their ticks, tickets, notes and the original plan.
- **Go back to the original plan.** The plan text you started with is kept unchanged, next to the live chapter layout.
- **Move work on a board.** In a project plan, milestone sections can become tickets. Drag a ticket to Done and its section is ticked (and the other way round).

Targets **Claude Desktop** first and **ChatGPT** second. The UI is responsive and works with touch, so it also runs in the Claude mobile apps (through a hosted server, see below).

| Plan list | Study plan: chapters | Project plan: board |
|---|---|---|
| ![Plan list](docs/screenshots/01-plan-list.png) | ![Plan](docs/screenshots/02-plan-chapters.png) | ![Board](docs/screenshots/04-board.png) |
| **Project plan: milestones** | **Apps tab** | **Original plan** |
| ![Milestones](docs/screenshots/19-milestones.png) | ![Apps](docs/screenshots/06-plan-apps.png) | ![Original](docs/screenshots/03-plan-original.png) |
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

> **Warning.** Without [login](#login-oauth), anyone who knows the full URL can read and change your data. Turn login on for any public URL. Without login, use a long random `--mcp-path`, and stop the tunnel when you do not use it.

### Claude on your phone (and claude.ai)

The mobile apps cannot start a local program. They use **custom connectors**, which Claude reaches from Anthropic's cloud, so the server must have a public HTTPS URL. The [Dockerfile](Dockerfile) runs it on any container host.

#### Railway

All steps work from a phone browser.

1. On railway.com, choose **New Project → Deploy from GitHub repo** and pick this repository. Railway finds the `Dockerfile` by itself.
2. Open the service, then **Variables**, and add:
   - `CHAPTER_VIEW_AUTH_SECRET` = a long random string (`openssl rand -hex 32`)
   - `CHAPTER_VIEW_USERS` = `owner:<a long password>` (see [Login](#login-oauth))
   - `RAILWAY_RUN_UID` = `0` (Railway mounts volumes as root)
3. Add a **volume** to the service with mount path `/data`. Without it, your data is lost when the service restarts.
4. Add the variable `PORT` = `3001`. In **Settings → Networking**, choose **Generate Domain** with port `3001`.
5. Optional: in **Settings → Deploy**, set the healthcheck path to `/health`.
6. On claude.ai (web), open **Settings → Connectors → Add custom connector**, enter `https://<your-domain>/mcp`, and leave the OAuth fields empty. Select **Connect**, and sign in with your user name and password. The connector then shows in the mobile apps too.

There is no `railway.json` on purpose: Railway no longer lets new services use config files.

Railway gives the public domain to the server (`RAILWAY_PUBLIC_DOMAIN`), so you do not need to set `CHAPTER_VIEW_PUBLIC_URL` there.

To test each deploy automatically, add these repo secrets in **GitHub → Settings → Secrets and variables → Actions**: `CHAPTER_VIEW_URL` (your connector address), and, with login on, `CHAPTER_VIEW_SMOKE_USER` and `CHAPTER_VIEW_SMOKE_PASSWORD`. Use a separate user for the test (for example `owner:…,smoke:…` in `CHAPTER_VIEW_USERS`), so the test plan never goes into your own data. The **Live smoke test** workflow then waits for Railway to run the new commit (it reads `/health`), signs in, and runs the full flow with a test plan that it deletes at the end.

### Login (OAuth)

For a public URL, turn login on. The server is then its own OAuth 2.1 authorization server. Claude (web, Desktop, mobile, Claude Code) and ChatGPT find it by themselves: they register, open the sign-in page, and keep the tokens.

People sign in in one of two ways. You can turn on one or both:

- **Providers through Supabase** (Google, GitHub and others). Use this to share chapter-view. People make their own account the first time they sign in, so you do not make users. See [Sign-in with Google, GitHub and others](#sign-in-with-google-github-and-others-supabase).
- **Passwords** in `CHAPTER_VIEW_USERS`, for you and for tests.

| Variable | Value |
|---|---|
| `CHAPTER_VIEW_AUTH_SECRET` | At least 32 random characters. It signs the tokens. A new value signs everyone out. |
| `CHAPTER_VIEW_USERS` | `name:password`, comma-separated. Names: a-z, 0-9, `-`, `_`. Passwords: 12 characters or more, no commas. Optional when Supabase sign-in is on. |
| `CHAPTER_VIEW_PUBLIC_URL` | The public `https://` address of the server, without a path. On Railway it comes from `RAILWAY_PUBLIC_DOMAIN`. |

- **Each user has their own data.** The owner keeps the existing data file (`/data/data.json`), so turning on login loses nothing. Other users get `users/<name>.json` next to it.
- **The owner does not change.** The owner is the first user in `CHAPTER_VIEW_USERS` at the first start with login on. The server saves that name in `auth.json`. If you later remove the owner or change the order of users, no other user gets the owner's data.
- **The MCP address can be `/mcp` again.** With login on, the path does not need to be a secret. If you change the path, add the connector again with the new address.
- **Tokens:** access tokens last 1 hour. Refresh tokens last 30 days and change at each use. The server keeps them as hashes in `auth.json` next to the data file, with the used sign-in codes. It writes and syncs each change to disk before it answers. Thus a redeploy does not sign you out, and a used token or code does not work again.
- **Remove a user:** take them out of `CHAPTER_VIEW_USERS` and redeploy. Their tokens stop at once. Their data file stays.
- After 10 wrong passwords for a user in 15 minutes, sign-in for that user stops for 15 minutes.

The server stops at start with a clear message when a value is missing or too short. Login applies to HTTP mode only; stdio (Claude Desktop on your computer) needs none.

#### Sign-in with Google, GitHub and others (Supabase)

The sign-in page shows a **Continue with …** button for each provider (a link, so that Chrome lets Supabase redirect on to the provider). The button sends the person to [Supabase Auth](https://supabase.com/docs/guides/auth), which signs them in with the provider and sends them back. The server then finishes the sign-in (Supabase PKCE flow, on the server side), makes the account if it is new, and goes back to Claude. The server keeps only the Supabase user id, email and provider in `auth.json`. It keeps no Supabase token.

1. In Supabase, open **Authentication → Sign In / Providers**. Turn on the providers that you want, and give each one its client id and secret (each provider page in Supabase shows how to get them).
2. Open **Authentication → URL Configuration**. Under **Redirect URLs**, add `https://<your-domain>/oauth/callback/**` (each sign-in has its own address under it).
3. Open **Project Settings → API Keys** and copy the project URL and the **publishable** (anon) key. Do not use a secret key.
4. Add these variables on the server, and deploy:

| Variable | Value |
|---|---|
| `CHAPTER_VIEW_SUPABASE_URL` | The project URL, for example `https://abcd.supabase.co`. |
| `CHAPTER_VIEW_SUPABASE_KEY` | The publishable (anon) key. |
| `CHAPTER_VIEW_PROVIDERS` | Providers to show, in order, with Supabase names: for example `google,github,azure,discord`. Default: `google,github`. Each one must be on in Supabase. |
| `CHAPTER_VIEW_OWNER_EMAIL` | Your email. When you sign in with a provider that gives this email as verified, you get the owner's data (the main data file). |
| `CHAPTER_VIEW_MAX_ACCOUNTS` | Most accounts that people can make. Default `100`. When it is reached, new people see "No space for new accounts"; people with an account can still sign in. `0` closes sign-up. |
| `CHAPTER_VIEW_MAX_DATA_MB` | Largest data for each account, in MB. Default `20`. A change that makes the data bigger than this is refused. The owner and password users have no limit. |
| `CHAPTER_VIEW_SUPPORT_URL` | Optional. An `https://` page where people can help pay for the server (GitHub Sponsors, Ko-fi, a Stripe Payment Link). The sign-in page shows it as a small link. |

- **Each account has its own data**, in `users/sb-<Supabase user id>.json`. The same person with the same provider always gets the same account.
- **Remove an account:** delete its entry under `accounts` in `auth.json` (stop the server first). Its access stops at once, and its data file stays. To block the person from coming back, also block them in Supabase (**Authentication → Users**).
- `CHAPTER_VIEW_USERS` is optional with Supabase. Keep a `smoke` user there for the live smoke test.

### Use it the Claude way: pinned, side panel, live

chapter-view uses three Claude features, so you do not need to ask for it again and again:

- **Pin it.** `open` is a global entry point. Claude lists the app on the **Artifacts** page on claude.ai, where you open it without asking Claude and can pin it to the sidebar. After a deploy, refresh the tool list once: **Settings → Connectors → chapter-view → ⋯ → Refresh tools list**.
- **Side panel.** Views ask to open in the side panel next to the conversation (`preferredDisplayMode: "fullscreen"`), so the app stays visible while you chat. A new chapter-view view replaces the one in the panel. On phones and in narrow windows the view opens full screen instead.
- **Claude drives the open view.** The view gives Claude three app tools: `show_view` (switch to the plan list, a plan and one of its tabs, a project board, a plan's micro apps or one micro app), `refresh_view` and `get_view_state`. So "show me the CV board" changes the open view instead of opening a new one.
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
| `open` | ✓ | Show a plan, on its first tab or on `chapters`, `milestones`, `board`, `apps`, `original` (the plan text as first saved) or `time`. With no plan: the only plan, or the plan list for 0 or 2+ plans. Also `plans`, `apps` with no plan (micro apps without a plan) and `app` (one micro app). All inputs are optional; it is also the pin-able entry point |
| `save_plan` | ✓ | Create a plan (`kind` study or project) from markdown, an outline, JSON or a chapter list (project plans: optional tickets per chapter or section), or change a plan when `plan` is given |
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

The plan menu in the header has a **Download Backup** item: one JSON file with all your data, including micro app sources. You can also ask Claude to "export all my chapter-view data".

### Plan formats

- **Markdown** — `#` title, `##` chapters, `###`/list items/checkboxes become sections, paragraphs become the summary, links become resources. [Example](examples/plans/learn-rust.md)
- **Outline** — lines without indent are chapters, indented lines are sections. [Example](examples/plans/exam-outline.txt)
- **JSON** — `chapters`, `modules`, `weeks`, `units`, `phases` or `milestones`; sections from `sections`, `topics`, `lessons`, `items` or `tasks`. [Example](examples/plans/website-launch.json)

## Security

- The widget and every micro app run in sandboxed iframes. Micro apps get no access to the widget, the host or your data.
- The UI resource declares a CSP. Outside scripts can load only from `cdn.jsdelivr.net`, `unpkg.com`, `esm.sh` and `cdn.tailwindcss.com` (for React and Mermaid micro apps).
- HTTP mode can require [login](#login-oauth) (OAuth 2.1 with PKCE, dynamic client registration, rotating refresh tokens), with separate data for each user. People can sign up with Google, GitHub and other providers through Supabase, with limits on accounts and data size.
- HTTP mode checks the `Host` header (only localhost by default) and rejects browser requests from other origins, unless you allow them with `--cors`.
- The HTTP server is stateless, so a redeploy does not break an open chat.
- Each tool call writes one log line: tool name, result, time and the names of the arguments. It never logs your content; quoted text in error messages is replaced with "…".
- Tool results that go to the model leave out micro app source code, so large apps do not fill the context. The widget loads the source with an app-only tool.

## Development

```sh
cargo test                       # unit, flow, protocol (stdio + HTTP) and OAuth tests
cargo clippy --all-targets

cd ui
npm install
npm run build                    # builds the widget and copies it to ../assets/
npm run build:host               # builds the test host for the browser test

cd ..
pip install playwright
python3 tests/e2e/ui_e2e.py      # headless Chrome: every view in an MCP Apps host, desktop and phone (390 px, touch), with screenshots
python3 tests/e2e/preview_e2e.py # the stand-alone preview page on a phone
python3 tests/e2e/oauth_e2e.py   # sign in through the login page in Chrome and return to the client
CHAPTER_VIEW_URL=https://<host>/mcp CHAPTER_VIEW_SMOKE_USER=smoke CHAPTER_VIEW_SMOKE_PASSWORD=... python3 scripts/smoke_test.py   # full flow against a live server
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

- Sync the data file between machines.
- Run the preview engine from the Rust code compiled to WebAssembly, so the preview and the server share one code path.

## License

MIT
