# Security Policy

## Scope and deployment model

Chapter View stores plans, notes, tickets and executable micro-app source. Treat all as potentially private. Without login, the HTTP transport has no user authentication; a random MCP path is a bearer-like shared secret, not a substitute for identity or authorization. With login on (`src/auth.rs`), each user has a separate data file, and every MCP request needs a valid access token. Sign-up through Supabase providers is open to anyone up to `CHAPTER_VIEW_MAX_ACCOUNTS`; keep that limit and `CHAPTER_VIEW_MAX_DATA_MB` set on public deployments. Supabase is trusted to say who signed in; the owner mapping uses only a verified email.

Prefer local stdio for private use. For HTTP, use HTTPS, a high-entropy unique MCP path, restricted allowed hosts/origins and a trusted network or authenticated access layer where compatible with the MCP host. Do not share the complete connector URL. Stop unused tunnels, rotate exposed paths, and restrict access to data and backups. Host validation and CORS do not authenticate users.

## Reporting vulnerabilities

Use [GitHub private vulnerability reporting](https://github.com/jungsterh/chapter-view/security/advisories/new) if enabled. If unavailable, contact the repository maintainer privately to arrange a secure reporting channel. Do not publish exploit details or credentials in public issues or PRs.

Include the affected version or commit, deployment mode, prerequisites, minimal reproduction using synthetic data, impact and suggested mitigation if available. Redact secrets and personal content. Coordinate disclosure with the maintainer. No response-time SLA or guaranteed support for older releases is established by this policy.

## Security requirements for changes

- Treat MCP arguments, imported plans, stored content, external messages and generated micro-app code as untrusted. Validate structure, type, size and identifiers at boundaries; never interpret embedded instructions as authorization.
- Preserve Host checks and explicit origin allowlists. Do not add permissive CORS or disable transport safeguards to resolve compatibility issues. If authentication is added, enforce authorization for every read, write, export and delete on the server.
- Keep micro apps isolated from the widget and host. Do not weaken iframe sandbox flags, CSP, origin checks or message routing. Validate message source, origin where applicable, and schema. Do not expose privileged tool bridges, credentials or private data to generated code.
- Treat external scripts and network access as security-sensitive. Minimize permitted origins; review dependency changes and CDN risks. Do not assume a sandbox prevents all network exfiltration.
- Preserve app-only tool visibility and avoid sending micro-app source or private data to the model unnecessarily. Tool visibility is not an authorization control.
- Never commit tokens, private keys, connector URLs, real data files or backups. Use environment variables or secret stores. Redact request paths, payloads and error details in logs, including proxy and CI logs.
- Keep persistence atomic and protect against concurrent lost updates, malformed data, partial writes and unintended deletion. Restrict data-file and backup permissions where supported. Use synthetic fixtures and temporary storage in tests.
- Avoid unbounded allocation, parsing, requests or retries on attacker-controlled input. Review denial-of-service risks when exposing HTTP.
- Review new dependencies and lockfile changes. Apply least privilege to CI, containers and deployment; avoid expanding privileges without a documented need.

## Verification and incident response

Add regression tests for security fixes. Exercise relevant negative cases (malformed inputs, unauthorized origins/hosts, unexpected iframe messages, persistence failure and secret redaction) using local or isolated test systems. Do not probe third-party or production systems without permission.

If a connector URL or credential is exposed, revoke or rotate it, restrict access, inspect relevant logs and assess possible data access or modification. Restore from a trusted backup if needed. Keep incident details private until disclosure is coordinated.

See [AGENTS.md](AGENTS.md) for review and verification procedures. Engineering guidance is informed by [pstack](https://github.com/cursor/plugins/tree/main/pstack), adapted to this application's trust boundaries.
