# AGENTS.md

Instructions for contributors and coding agents. Apply to the entire repository. Read [SECURITY.md](SECURITY.md) before changing trust boundaries.

## Architecture

Chapter View is an MCP App for persistent plans, chapters, tickets and versioned micro apps. Claude Desktop is the primary host; ChatGPT and other MCP Apps hosts are also supported.

- `src/model.rs`: domain types; `src/service.rs`: business rules; `src/store.rs`: JSON persistence.
- `src/importers.rs`: plan parsing; `src/views.rs`: view data; `src/mcp.rs`: tool/resource adapter; `src/main.rs`: CLI and transport.
- `ui/src/`: React/TypeScript widget; `ui/test-host/` and `ui/preview/`: host and preview.
- `assets/chapter-view-ui.html`: generated embedded widget; rebuild from source, never edit by hand.
- `tests/`: Rust integration and Python Playwright browser tests.

## Engineering principles

Adapted from [pstack's engineering principles](https://github.com/cursor/plugins/tree/main/pstack/skills).

- Keep the design simple. Remove obsolete complexity before adding abstractions. Apply SOLID and design patterns only when they solve an actual problem; prefer composition and small cohesive functions.
- Validate and convert untrusted inputs at CLI, MCP, HTTP, storage and UI boundaries. Use domain types and explicit errors internally; keep transport adapters thin. Do not confuse input validation with authorization.
- Fix the producer of invalid state rather than hiding symptoms with defaults, retries or swallowed errors. Reproduce failures and add regression tests.
- Model domain invariants explicitly. Preserve the original plan, ticket/section synchronization and micro-app version history. Keep state transitions centralized.
- Design retryable mutations to avoid duplicate effects. Distinguish intentional creation/versioning from retried requests; do not silently change existing tool semantics.
- Preserve atomic storage writes and reload behavior. Examine concurrent read-modify-write operations, lost updates, failure recovery and crash consistency.
- Preserve public MCP tool names, schemas, visibility, legacy aliases and resource metadata unless an intentional compatibility change is documented. Keep preview behavior aligned with the server.
- Prefer Rust enums, Result and ownership over unchecked assumptions; avoid panic paths on untrusted input. In TypeScript, prefer narrow types and explicit state over unchecked casts.
- Explain why a non-obvious decision exists, not what obvious code does. Avoid unrelated formatting and speculative refactors.

## Verification

Use the CI workflow as the source of truth. From the root:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cd ui
npm ci
npm run build
npm run build:host
npm run build:preview
cd ..
git diff --exit-code -- assets/chapter-view-ui.html
```

For intentional UI changes, inspect and commit the regenerated asset; the diff check should pass against the committed result. For browser tests, install Playwright and Chromium, then run:

```sh
cargo build
python tests/e2e/ui_e2e.py
python tests/e2e/preview_e2e.py
```

Test observable behavior, not internal call order. Cover invalid input, retries, persistence/reload, partial failures and host compatibility when relevant. Inspect actual desktop and mobile behavior for UI changes. Never claim a check passed unless it ran successfully. State skipped checks and why. Do not run live smoke tests against a user's deployment without permission.

## Code review guidelines

Prioritize actionable regressions introduced by the diff. Trace callers and affected invariants before reporting. Report concrete triggering conditions, impact and a minimal fix; use file/line references. Prioritize:

- P0/P1: unauthorized access, secret leakage, sandbox escape, data loss, serious corruption or core functionality unavailable.
- P2: reproducible incorrect behavior, protocol incompatibility, concurrency or retry defects, broken UI flows or meaningful performance regressions.

Check SECURITY.md, Rust/TypeScript boundaries, generated asset freshness and tests for changed behavior. Do not flag style preferences or hypothetical issues without evidence. Group duplicate findings. Do not suppress a real defect merely because an existing test passes.

Keep changes scoped, inspect the final diff, and report verification results. Do not publish secrets, change deployment settings or merge a PR without authorization.
