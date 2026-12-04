//! chapter-view MCP server.
//!
//!   chapter-view                      stdio (default), for Claude Desktop and other local hosts
//!   chapter-view --http [--port 3001] Streamable HTTP at /mcp, for ChatGPT and remote hosts
//!
//! Options:
//!   --data <file>   data file (default ~/.chapter-view/data.json, or $CHAPTER_VIEW_DATA)
//!   --host <addr>   HTTP bind address (default 127.0.0.1, or $HOST)
//!   --port <n>      HTTP port (default 3001, or $PORT)
//!   --mcp-path <p> URL path of the MCP endpoint (default /mcp, or $CHAPTER_VIEW_MCP_PATH). Use a
//!                   long random path when you expose the server through a public tunnel.
//!   --cors <list>   comma-separated browser origins allowed to call /mcp, or * (default: none,
//!                   or $CHAPTER_VIEW_CORS_ORIGINS). Only needed for browser-based hosts/inspectors.
//!
//! Login (HTTP only): set CHAPTER_VIEW_AUTH_SECRET and CHAPTER_VIEW_PUBLIC_URL, then
//! CHAPTER_VIEW_USERS (passwords) and/or CHAPTER_VIEW_SUPABASE_URL and
//! CHAPTER_VIEW_SUPABASE_KEY (sign-in with Google, GitHub, ...). See `auth.rs` and the README.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::routing::get;
use chapter_view::auth::{self, Auth, AuthConfig};
use chapter_view::mcp::{ChapterView, SERVER_NAME, SERVER_VERSION};
use chapter_view::store::{Store, default_data_file};
use rmcp::ServiceExt;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == &format!("--{name}")).and_then(|i| args.get(i + 1).cloned())
}

fn has(name: &str) -> bool {
    std::env::args().any(|a| a == format!("--{name}"))
}

#[tokio::main]
async fn main() -> Result<()> {
    if has("help") || has("h") {
        println!(
            "{SERVER_NAME} {SERVER_VERSION}\n\nUsage:\n  chapter-view [--stdio]\n  chapter-view --http [--port 3001] [--host 127.0.0.1] [--mcp-path /mcp] [--cors <origins>]\n\nOptions:\n  --data <file>      data file (default {})\n  --mcp-path <path>  MCP endpoint path for --http (default /mcp)\n  --cors <origins>   browser origins allowed to call the endpoint (default none)",
            default_data_file().display()
        );
        return Ok(());
    }
    if has("version") {
        println!("{SERVER_VERSION}");
        return Ok(());
    }

    let data = arg("data").map(Into::into).unwrap_or_else(default_data_file);
    let store = Arc::new(Store::open(&data)?);

    if !has("http") {
        eprintln!("[{SERVER_NAME}] ready on stdio · data {}", data.display());
        let service = ChapterView::new(store).serve(rmcp::transport::stdio()).await.context("stdio handshake failed")?;
        service.waiting().await?;
        return Ok(());
    }

    let port: u16 = arg("port").or_else(|| std::env::var("PORT").ok()).as_deref().unwrap_or("3001").parse().context("bad --port")?;
    let host = arg("host").or_else(|| std::env::var("HOST").ok()).unwrap_or_else(|| "127.0.0.1".into());

    let mut config = StreamableHttpServerConfig::default();
    // Stateless: no MCP session to lose when the server restarts or redeploys.
    // Each request stands alone; all state is in the data file.
    config.legacy_session_mode = false;
    config.json_response = true;
    // DNS-rebinding protection: when bound to localhost only local Host headers
    // are accepted. Tunnels (ngrok, cloudflared) send the public host name, so
    // add it to CHAPTER_VIEW_ALLOWED_HOSTS, or bind to 0.0.0.0.
    let local = host == "127.0.0.1" || host == "localhost";
    let mut allowed: Vec<String> = if local { vec!["localhost".into(), "127.0.0.1".into(), "::1".into(), "[::1]".into()] } else { vec![] };
    if let Ok(extra) = std::env::var("CHAPTER_VIEW_ALLOWED_HOSTS") {
        allowed.extend(extra.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    }
    config.allowed_hosts = allowed;
    // Origin validation: browsers may only call /mcp from origins given with --cors.
    // Server-to-server clients (ChatGPT, Claude) send no Origin header and pass.
    let cors = arg("cors").or_else(|| std::env::var("CHAPTER_VIEW_CORS_ORIGINS").ok()).unwrap_or_default();
    let origins: Vec<String> = cors.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if origins.iter().any(|o| o == "*") {
        // Any origin (development only).
    } else if origins.is_empty() {
        config = config.enforce_origin_validation();
    } else {
        config.allowed_origins = origins.clone();
    }

    let mut mcp_path = arg("mcp-path").or_else(|| std::env::var("CHAPTER_VIEW_MCP_PATH").ok()).unwrap_or_else(|| "/mcp".into());
    if !mcp_path.starts_with('/') {
        mcp_path.insert(0, '/');
    }
    let login = AuthConfig::from_env(&mcp_path, &data)?.map(Auth::new).transpose()?.map(Arc::new);

    let mcp_store = store.clone();
    let per_user = login.is_some();
    let service = StreamableHttpService::new(
        move || Ok(if per_user { ChapterView::per_user() } else { ChapterView::new(mcp_store.clone()) }),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    // Railway sets RAILWAY_GIT_COMMIT_SHA; the smoke test waits for the new commit here.
    let commit = std::env::var("RAILWAY_GIT_COMMIT_SHA").or_else(|_| std::env::var("CHAPTER_VIEW_COMMIT")).unwrap_or_else(|_| "unknown".into());
    let health = serde_json::json!({ "ok": true, "name": SERVER_NAME, "version": SERVER_VERSION, "commit": commit, "login": per_user }).to_string();
    let mcp = Router::new().nest_service(&mcp_path, service);
    let mut app = match &login {
        Some(a) => mcp.layer(axum::middleware::from_fn_with_state(a.clone(), auth::require_bearer)).merge(auth::routes(a.clone())),
        None => mcp,
    }
    .route("/health", get(move || async move { ([("content-type", "application/json")], health) }));
    if !cors.trim().is_empty() {
        use tower_http::cors::{AllowOrigin, Any, CorsLayer};
        let origin = if cors.trim() == "*" { AllowOrigin::any() } else { AllowOrigin::list(cors.split(',').filter_map(|o| o.trim().parse().ok())) };
        app = app.layer(CorsLayer::new().allow_origin(origin).allow_methods(Any).allow_headers(Any).expose_headers(Any));
        eprintln!("[{SERVER_NAME}] CORS enabled for: {cors}");
    }

    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await.with_context(|| format!("cannot listen on {host}:{port}"))?;
    // Do not print a secret path in full: hosting platforms keep logs.
    let shown_path = if mcp_path == "/mcp" { mcp_path.clone() } else { format!("{}…", mcp_path.chars().take(8).collect::<String>()) };
    eprintln!("[{SERVER_NAME}] ready on http://{}{shown_path} · data {}", listener.local_addr()?, data.display());
    match &login {
        Some(a) => eprintln!("[{SERVER_NAME}] login on · {}", a.summary()),
        None if host != "127.0.0.1" && host != "localhost" => eprintln!(
            "[{SERVER_NAME}] warning: login is off. Anyone with the URL can read and change the data. Set CHAPTER_VIEW_AUTH_SECRET and CHAPTER_VIEW_USERS."
        ),
        None => {}
    }
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
