//! OAuth 2.1 login for HTTP mode.
//!
//! The binary is its own authorization server, so a deploy needs no outside
//! identity provider. It follows the MCP authorization spec and what Claude
//! expects from a custom connector:
//!
//! - `401` with `WWW-Authenticate: Bearer resource_metadata="…"` on the MCP path
//! - protected resource metadata (RFC 9728) and authorization server metadata (RFC 8414)
//! - dynamic client registration (RFC 7591), public clients only
//! - authorization code with PKCE S256, and refresh tokens that rotate on each use
//!
//! Users and passwords come from `CHAPTER_VIEW_USERS`. Each user has their own
//! data file (tenant isolation). The owner keeps the existing data file, so
//! turning on login loses no data. The owner is the first user at the first
//! start with login on, and that name is saved in `auth.json`: a change to the
//! order or the list of users never gives the owner's data to someone else.
//!
//! Client ids, authorization codes and access tokens are signed with
//! `CHAPTER_VIEW_AUTH_SECRET`. Refresh tokens (as SHA-256 hashes) and used
//! authorization codes are kept in `auth.json` next to the data file. Each
//! change to that file is written and synced to disk before the server
//! answers, so a restart signs no one out and brings back no used token or code.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use axum::extract::{Form, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::store::Store;

type HmacSha256 = Hmac<Sha256>;

pub const SCOPE: &str = "chapter-view";
const ACCESS_TTL: i64 = 60 * 60;
const REFRESH_TTL: i64 = 30 * 24 * 60 * 60;
const CODE_TTL: i64 = 120;
const MAX_FAILURES: u32 = 10;
const FAILURE_WINDOW: i64 = 15 * 60;
/// The shared failure count for names that are not configured users. Not a valid user name.
const UNKNOWN_USER: &str = "*";

/// The signed-in user of an MCP request, with their own data. The auth
/// middleware puts it in the request extensions; tool calls read it there.
#[derive(Clone)]
pub struct Tenant {
    pub user: String,
    pub store: Arc<Store>,
}

pub struct AuthConfig {
    /// HMAC key, at least 32 bytes.
    pub secret: Vec<u8>,
    /// (user name, password). The first user is the owner.
    pub users: Vec<(String, String)>,
    /// Public base URL, no trailing slash, for example `https://cv.example.com`.
    pub public_url: String,
    /// Path of the MCP endpoint, for example `/mcp`.
    pub mcp_path: String,
    /// The data file of the owner. Other users get `users/<name>.json` next to it.
    pub owner_data: PathBuf,
}

impl AuthConfig {
    /// Read the settings from the environment. `Ok(None)` when login is off.
    pub fn from_env(mcp_path: &str, owner_data: &Path) -> Result<Option<Self>> {
        let secret = std::env::var("CHAPTER_VIEW_AUTH_SECRET").unwrap_or_default();
        let users = std::env::var("CHAPTER_VIEW_USERS").unwrap_or_default();
        if secret.trim().is_empty() && users.trim().is_empty() {
            return Ok(None);
        }
        if secret.trim().len() < 32 {
            bail!("CHAPTER_VIEW_AUTH_SECRET must be at least 32 characters (try: openssl rand -hex 32)");
        }
        let users = parse_users(&users)?;
        let public_url = std::env::var("CHAPTER_VIEW_PUBLIC_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| std::env::var("RAILWAY_PUBLIC_DOMAIN").ok().filter(|s| !s.trim().is_empty()).map(|d| format!("https://{}", d.trim())))
            .context("login needs CHAPTER_VIEW_PUBLIC_URL, the public https address of this server (for example https://cv.example.com)")?;
        let public_url = public_url.trim().trim_end_matches('/').to_string();
        if !public_url.starts_with("https://") && !public_url.starts_with("http://localhost") && !public_url.starts_with("http://127.0.0.1") {
            bail!("CHAPTER_VIEW_PUBLIC_URL must start with https:// (http only for localhost)");
        }
        Ok(Some(Self { secret: secret.trim().as_bytes().to_vec(), users, public_url, mcp_path: mcp_path.to_string(), owner_data: owner_data.to_path_buf() }))
    }
}

/// `name:password,name2:password2`. Names: 1–32 of a-z, 0-9, `-`, `_`.
pub fn parse_users(s: &str) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for entry in s.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let Some((name, password)) = entry.split_once(':') else { bail!("CHAPTER_VIEW_USERS: each entry must be name:password") };
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
            bail!("CHAPTER_VIEW_USERS: user name \"{name}\" must be 1-32 characters of a-z, 0-9, - or _");
        }
        if password.len() < 12 {
            bail!("CHAPTER_VIEW_USERS: the password of \"{name}\" must be at least 12 characters");
        }
        if out.iter().any(|(n, _)| *n == name) {
            bail!("CHAPTER_VIEW_USERS: user \"{name}\" is listed twice");
        }
        out.push((name, password.to_string()));
    }
    if out.is_empty() {
        bail!("login needs CHAPTER_VIEW_USERS, for example owner:<a long password>");
    }
    Ok(out)
}

#[derive(Serialize, Deserialize, Clone)]
struct RefreshEntry {
    sub: String,
    cid: String,
    exp: i64,
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct AuthFile {
    /// The user who owns the main data file. Set once, at the first start with login on.
    #[serde(default)]
    owner: Option<String>,
    /// SHA-256 of each live refresh token.
    #[serde(default)]
    refresh: HashMap<String, RefreshEntry>,
    /// SHA-256 of each used authorization code id, with its expiry time.
    #[serde(default)]
    used_codes: HashMap<String, i64>,
}

pub struct Auth {
    cfg: AuthConfig,
    owner: String,
    tenants: Mutex<HashMap<String, Arc<Store>>>,
    file: PathBuf,
    state: Mutex<AuthFile>,
    failures: Mutex<HashMap<String, (u32, i64)>>,
}

/// Write `body` to `file` so that it survives a crash: temp file, fsync, rename, fsync the folder.
fn write_durable(file: &Path, body: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = file.with_extension(format!("json.{}.tmp", std::process::id()));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(body)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, file)?;
    if let Some(dir) = file.parent() {
        // Not every platform can open a folder; the rename is still atomic there.
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn random_token() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("system random source");
    B64.encode(b)
}

fn sha256_b64(s: &str) -> String {
    B64.encode(Sha256::digest(s.as_bytes()))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

impl Auth {
    pub fn new(cfg: AuthConfig) -> Result<Self> {
        let dir = cfg.owner_data.parent().map(Path::to_path_buf).unwrap_or_default();
        let file = dir.join("auth.json");
        let mut state: AuthFile = match std::fs::read_to_string(&file) {
            Ok(s) => serde_json::from_str(&s).with_context(|| format!("cannot read {}", file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AuthFile::default(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", file.display())),
        };
        let owner = match &state.owner {
            Some(o) => o.clone(),
            None => {
                let first = cfg.users.first().map(|(n, _)| n.clone()).context("no users")?;
                state.owner = Some(first.clone());
                std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
                write_durable(&file, serde_json::to_string_pretty(&state)?.as_bytes()).with_context(|| format!("cannot write {}", file.display()))?;
                first
            }
        };
        if !cfg.users.iter().any(|(n, _)| *n == owner) {
            eprintln!("[chapter-view] note: the owner \"{owner}\" is not in CHAPTER_VIEW_USERS, so no one can open the main data file");
        }
        Ok(Self { cfg, owner, tenants: Mutex::default(), file, state: Mutex::new(state), failures: Mutex::default() })
    }

    /// The user who owns the main data file.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn users(&self) -> impl Iterator<Item = &str> {
        self.cfg.users.iter().map(|(n, _)| n.as_str())
    }

    /// The URL of the MCP endpoint, as the user enters it in Claude.
    pub fn resource(&self) -> String {
        format!("{}{}", self.cfg.public_url, self.cfg.mcp_path)
    }

    fn issuer(&self) -> &str {
        &self.cfg.public_url
    }

    fn resource_metadata_url(&self) -> String {
        format!("{}/.well-known/oauth-protected-resource{}", self.cfg.public_url, self.cfg.mcp_path)
    }

    // -------------------------------------------------------------- signing

    fn mac(&self, typ: &str, payload: &str) -> HmacSha256 {
        let mut m = <HmacSha256 as KeyInit>::new_from_slice(&self.cfg.secret).expect("any key length");
        m.update(typ.as_bytes());
        m.update(b".");
        m.update(payload.as_bytes());
        m
    }

    fn sign(&self, typ: &str, claims: Value) -> String {
        let payload = B64.encode(claims.to_string());
        let tag = B64.encode(self.mac(typ, &payload).finalize().into_bytes());
        format!("{payload}.{tag}")
    }

    /// The claims of a token of this type, if the signature is good and it has not expired.
    fn verify(&self, typ: &str, token: &str) -> Option<Value> {
        let (payload, tag) = token.trim().split_once('.')?;
        let tag = B64.decode(tag).ok()?;
        self.mac(typ, payload).verify_slice(&tag).ok()?;
        let claims: Value = serde_json::from_slice(&B64.decode(payload).ok()?).ok()?;
        if let Some(exp) = claims["exp"].as_i64() {
            if exp < now() {
                return None;
            }
        }
        Some(claims)
    }

    fn password_ok(&self, user: &str, password: &str) -> bool {
        // Compare MACs, not the strings, so the time does not depend on the password.
        let given = self.mac("pw", password).finalize().into_bytes();
        let mut ok = false;
        for (name, real) in &self.cfg.users {
            let m = self.mac("pw", real);
            let same = m.verify_slice(&given).is_ok();
            ok |= same && name == user;
        }
        ok
    }

    // -------------------------------------------------------------- tenants

    pub fn tenant(&self, user: &str) -> Result<Tenant> {
        let mut map = self.tenants.lock().unwrap();
        if let Some(s) = map.get(user) {
            return Ok(Tenant { user: user.to_string(), store: s.clone() });
        }
        let file = if user == self.owner {
            self.cfg.owner_data.clone()
        } else {
            self.cfg.owner_data.parent().map(Path::to_path_buf).unwrap_or_default().join("users").join(format!("{user}.json"))
        };
        let store = Arc::new(Store::open(&file)?);
        map.insert(user.to_string(), store.clone());
        Ok(Tenant { user: user.to_string(), store })
    }

    /// The user of a valid access token for this server.
    pub fn check_access_token(&self, token: &str) -> Option<String> {
        let c = self.verify("access", token)?;
        if c["aud"].as_str()? != self.resource() {
            return None;
        }
        let sub = c["sub"].as_str()?;
        // A user removed from CHAPTER_VIEW_USERS loses access at once.
        self.users().any(|u| u == sub).then(|| sub.to_string())
    }

    // -------------------------------------------------------------- refresh tokens

    /// Change the stored state as one step. `f` checks and changes a copy; the
    /// copy is written and synced to disk, and only then becomes the state. If
    /// `f` refuses or the write fails, nothing changes, in memory or on disk.
    fn commit<T>(&self, f: impl FnOnce(&mut AuthFile) -> Result<T, Refused>) -> Result<T, Refused> {
        let mut st = self.state.lock().unwrap();
        let mut next = st.clone();
        let out = f(&mut next)?;
        let t = now();
        next.refresh.retain(|_, e| e.exp > t);
        next.used_codes.retain(|_, exp| *exp > t);
        let body = serde_json::to_vec_pretty(&next).map_err(|_| Refused::NotSaved)?;
        if let Err(e) = write_durable(&self.file, &body) {
            eprintln!("[chapter-view] cannot save {}: {e}", self.file.display());
            return Err(Refused::NotSaved);
        }
        *st = next;
        Ok(out)
    }

    /// A new access token, and a new refresh token added to `st`.
    fn new_tokens(&self, st: &mut AuthFile, sub: &str, cid: &str) -> Value {
        let access = self.sign("access", json!({ "sub": sub, "aud": self.resource(), "scope": SCOPE, "exp": now() + ACCESS_TTL }));
        let refresh = random_token();
        st.refresh.insert(sha256_b64(&refresh), RefreshEntry { sub: sub.into(), cid: sha256_b64(cid), exp: now() + REFRESH_TTL });
        json!({ "access_token": access, "token_type": "Bearer", "expires_in": ACCESS_TTL, "refresh_token": refresh, "scope": SCOPE })
    }

    // -------------------------------------------------------------- clients

    fn client(&self, client_id: &str) -> Option<Vec<String>> {
        let c = self.verify("client", client_id)?;
        Some(c["redirect_uris"].as_array()?.iter().filter_map(|u| u.as_str().map(String::from)).collect())
    }

    /// The key for counting failed sign-ins. Each configured user has their own
    /// count; all other names share one, so the map never holds more entries
    /// than there are users, plus one, whatever names a caller sends.
    fn failure_key(&self, user: &str) -> String {
        match self.users().find(|u| *u == user) {
            Some(u) => u.to_string(),
            None => UNKNOWN_USER.to_string(),
        }
    }

    fn failed_too_often(&self, user: &str) -> bool {
        let f = self.failures.lock().unwrap();
        matches!(f.get(&self.failure_key(user)), Some((n, since)) if *n >= MAX_FAILURES && now() - since < FAILURE_WINDOW)
    }

    fn note_failure(&self, user: &str) {
        let key = self.failure_key(user);
        let mut f = self.failures.lock().unwrap();
        let t = now();
        f.retain(|_, (_, since)| t - *since < FAILURE_WINDOW);
        let e = f.entry(key).or_insert((0, t));
        e.0 += 1;
    }

    fn clear_failures(&self, user: &str) {
        self.failures.lock().unwrap().remove(&self.failure_key(user));
    }
}

/// Loopback redirect URIs (Claude Code, other native clients) match with any port.
fn is_loopback(u: &str) -> bool {
    ["http://localhost", "http://127.0.0.1", "http://[::1]"]
        .iter()
        .any(|p| u.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with(':') || rest.starts_with('/')))
}

fn without_port(u: &str) -> String {
    for p in ["http://localhost", "http://127.0.0.1", "http://[::1]"] {
        if let Some(rest) = u.strip_prefix(p) {
            let rest = rest.strip_prefix(':').map(|r| r.trim_start_matches(|c: char| c.is_ascii_digit())).unwrap_or(rest);
            return format!("{p}{rest}");
        }
    }
    u.to_string()
}

fn redirect_allowed(registered: &[String], given: &str) -> bool {
    registered.iter().any(|r| r == given || (is_loopback(r) && is_loopback(given) && without_port(r) == without_port(given)))
}

fn valid_redirect(u: &str) -> bool {
    u.len() <= 512 && !u.contains('#') && (u.starts_with("https://") || is_loopback(u))
}

// ------------------------------------------------------------------ HTTP

type Shared = Arc<Auth>;

/// The OAuth routes. Merge into the app next to the MCP endpoint.
pub fn routes(auth: Shared) -> Router {
    let prm_path = format!("/.well-known/oauth-protected-resource{}", auth.cfg.mcp_path);
    let mut r = Router::new()
        .route("/.well-known/oauth-protected-resource", get(protected_resource))
        .route("/.well-known/oauth-authorization-server", get(authorization_server))
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize_page).post(authorize_submit))
        .route("/oauth/token", post(token));
    if prm_path != "/.well-known/oauth-protected-resource" {
        r = r.route(&prm_path, get(protected_resource));
    }
    r.with_state(auth)
}

fn no_store(mut res: Response) -> Response {
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

async fn protected_resource(State(a): State<Shared>) -> Response {
    Json(json!({
        "resource": a.resource(),
        "authorization_servers": [a.issuer()],
        "scopes_supported": [SCOPE],
        "bearer_methods_supported": ["header"],
        "resource_name": "chapter-view"
    }))
    .into_response()
}

async fn authorization_server(State(a): State<Shared>) -> Response {
    let base = a.issuer();
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": [SCOPE, "offline_access"],
        "authorization_response_iss_parameter_supported": true
    }))
    .into_response()
}

/// Why a change to the stored state did not happen.
enum Refused {
    /// The request is not valid: `invalid_grant` with this description.
    Grant(&'static str),
    /// The change could not be written to disk.
    NotSaved,
}

impl Refused {
    fn response(self) -> Response {
        match self {
            Refused::Grant(why) => oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", why),
            Refused::NotSaved => oauth_error(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "The server could not save the change. Try again."),
        }
    }
}

fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    no_store((status, Json(json!({ "error": error, "error_description": description }))).into_response())
}

async fn register(State(a): State<Shared>, body: axum::body::Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<Value>(&body) else {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_client_metadata", "The body must be JSON.");
    };
    let uris: Vec<String> = req["redirect_uris"].as_array().map(|v| v.iter().filter_map(|u| u.as_str().map(String::from)).collect()).unwrap_or_default();
    if uris.is_empty() || uris.len() > 10 {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_redirect_uri", "Give 1 to 10 redirect_uris.");
    }
    if let Some(bad) = uris.iter().find(|u| !valid_redirect(u)) {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_redirect_uri", &format!("Redirect URI must use https (or http on a loopback address): {bad}"));
    }
    let name: String = req["client_name"].as_str().unwrap_or("MCP client").chars().take(80).collect();
    let issued = now();
    let client_id = a.sign("client", json!({ "redirect_uris": uris, "name": name, "iat": issued }));
    eprintln!("[chapter-view] oauth register client=\"{}\"", name.replace('"', "'"));
    no_store(
        (
            StatusCode::CREATED,
            Json(json!({
                "client_id": client_id,
                "client_id_issued_at": issued,
                "client_name": name,
                "redirect_uris": uris,
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "scope": SCOPE
            })),
        )
            .into_response(),
    )
}

#[derive(Deserialize, Default, Clone)]
pub struct AuthorizeParams {
    #[serde(default)]
    response_type: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    code_challenge: String,
    #[serde(default)]
    code_challenge_method: String,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    resource: Option<String>,
    // Only in the submitted form.
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

/// `scheme://host[:port]` of a URL, for a CSP source. `None` if it has none.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().filter(|h| !h.is_empty() && !h.contains(['\'', ' ', ';', ',', '"', '@']))?;
    Some(format!("{scheme}://{host}"))
}

/// An HTML page. `return_to` is the checked redirect URI that the sign-in form
/// may send the browser back to: Chrome applies `form-action` to the redirect
/// after a form post, so that origin must be allowed too.
fn page(status: StatusCode, body: String, return_to: Option<&str>) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\"><title>Sign in · chapter-view</title><style>\
body{{font:16px/1.5 system-ui,-apple-system,sans-serif;margin:0;min-height:100vh;display:grid;place-items:center;background:Canvas;color:CanvasText}}\
main{{box-sizing:border-box;width:min(360px,calc(100vw - 32px));padding:24px;border:1px solid color-mix(in srgb,CanvasText 15%,transparent);border-radius:12px}}\
h1{{font-size:20px;margin:0 0 4px}}p{{margin:0 0 16px;opacity:.8;font-size:14px}}label{{display:block;font-size:14px;font-weight:600;margin:12px 0 4px}}\
input{{box-sizing:border-box;width:100%;font:inherit;padding:10px 12px;border-radius:8px;border:1px solid color-mix(in srgb,CanvasText 25%,transparent);background:Field;color:FieldText}}\
button{{margin-top:20px;width:100%;font:inherit;font-weight:600;padding:10px;border:0;border-radius:8px;background:#2563eb;color:#fff;cursor:pointer}}\
.err{{color:#dc2626;opacity:1;font-weight:600}}.host{{font-weight:600;opacity:1}}</style></head><body><main>{body}</main></body></html>"
    );
    let mut res = (status, Html(html)).into_response();
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    let form_action = match return_to.and_then(origin_of) {
        Some(o) => format!("'self' {o}"),
        None => "'self'".into(),
    };
    let csp = format!("default-src 'none'; style-src 'unsafe-inline'; form-action {form_action}; frame-ancestors 'none'; base-uri 'none'");
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_str(&csp).unwrap_or(HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'")),
    );
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    res
}

fn error_page(msg: &str) -> Response {
    page(StatusCode::BAD_REQUEST, format!("<h1>Cannot sign in</h1><p class=\"err\">{}</p><p>Go back to the app and connect again.</p>", esc(msg)), None)
}

/// Check the request. `Err` is the response to send (an error page, or a redirect with an error).
fn check_authorize(a: &Auth, p: &AuthorizeParams) -> Result<(), Box<Response>> {
    let Some(registered) = a.client(&p.client_id) else { return Err(Box::new(error_page("Unknown client. The app must register again."))) };
    if !redirect_allowed(&registered, &p.redirect_uri) {
        return Err(Box::new(error_page("The redirect address is not registered for this client.")));
    }
    let fail = |error: &str, desc: &str| -> Box<Response> {
        let mut u = format!("{}{}error={}&error_description={}", p.redirect_uri, if p.redirect_uri.contains('?') { '&' } else { '?' }, error, enc(desc));
        if let Some(s) = &p.state {
            u.push_str(&format!("&state={}", enc(s)));
        }
        Box::new(Redirect::to(&u).into_response())
    };
    if p.response_type != "code" {
        return Err(fail("unsupported_response_type", "Only response_type=code is supported."));
    }
    if p.code_challenge_method != "S256" || p.code_challenge.len() < 43 || p.code_challenge.len() > 128 {
        return Err(fail("invalid_request", "PKCE with code_challenge_method=S256 is required."));
    }
    if let Some(r) = &p.resource {
        if r.trim_end_matches('/') != a.resource().trim_end_matches('/') {
            return Err(fail("invalid_target", "Unknown resource."));
        }
    }
    Ok(())
}

fn enc(s: &str) -> String {
    form_urlencode(s)
}

fn form_urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn login_form(a: &Auth, p: &AuthorizeParams, error: Option<&str>) -> Response {
    let host = p.redirect_uri.split("://").nth(1).and_then(|r| r.split(['/', '?']).next()).unwrap_or("");
    let client = a.verify("client", &p.client_id).and_then(|c| c["name"].as_str().map(String::from)).unwrap_or_else(|| "An app".into());
    let hidden = |k: &str, v: &str| format!("<input type=\"hidden\" name=\"{k}\" value=\"{}\">", esc(v));
    let mut fields = String::new();
    for (k, v) in [
        ("response_type", p.response_type.as_str()),
        ("client_id", p.client_id.as_str()),
        ("redirect_uri", p.redirect_uri.as_str()),
        ("code_challenge", p.code_challenge.as_str()),
        ("code_challenge_method", p.code_challenge_method.as_str()),
    ] {
        fields.push_str(&hidden(k, v));
    }
    for (k, v) in [("state", &p.state), ("scope", &p.scope), ("resource", &p.resource)] {
        if let Some(v) = v {
            fields.push_str(&hidden(k, v));
        }
    }
    let warn = if is_loopback(&p.redirect_uri) { "<p class=\"err\">This app runs on your own computer. Continue only if you started it.</p>" } else { "" };
    let err = error.map(|e| format!("<p class=\"err\" role=\"alert\">{}</p>", esc(e))).unwrap_or_default();
    // Show back at most a user name's worth of what was typed.
    let user: String = p.username.as_deref().unwrap_or("").chars().take(64).collect();
    let status = if error.is_some() { StatusCode::UNAUTHORIZED } else { StatusCode::OK };
    page(
        status,
        format!(
            "<h1>Sign in to chapter-view</h1><p><span class=\"host\">{}</span> asks to read and change your plans. After you sign in, you go back to <span class=\"host\">{}</span>.</p>{warn}{err}\
<form method=\"post\" action=\"/oauth/authorize\">{fields}<label for=\"u\">User name</label><input id=\"u\" name=\"username\" autocomplete=\"username\" autocapitalize=\"none\" required value=\"{}\">\
<label for=\"p\">Password</label><input id=\"p\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required><button type=\"submit\">Sign In and Allow</button></form>",
            esc(&client),
            esc(host),
            esc(&user)
        ),
        Some(&p.redirect_uri),
    )
}

async fn authorize_page(State(a): State<Shared>, Query(p): Query<AuthorizeParams>) -> Response {
    if let Err(r) = check_authorize(&a, &p) {
        return *r;
    }
    login_form(&a, &AuthorizeParams { username: None, password: None, ..p }, None)
}

async fn authorize_submit(State(a): State<Shared>, Form(p): Form<AuthorizeParams>) -> Response {
    if let Err(r) = check_authorize(&a, &p) {
        return *r;
    }
    let user = p.username.clone().unwrap_or_default().trim().to_ascii_lowercase();
    let password = p.password.clone().unwrap_or_default();
    if a.failed_too_often(&user) {
        return login_form(&a, &p, Some("Too many wrong passwords. Wait 15 minutes, then try again."));
    }
    if !a.password_ok(&user, &password) {
        a.note_failure(&user);
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        eprintln!("[chapter-view] oauth login failed");
        return login_form(&a, &p, Some("Wrong user name or password."));
    }
    a.clear_failures(&user);
    let code = a.sign(
        "code",
        json!({ "sub": user, "cid": sha256_b64(&p.client_id), "ru": p.redirect_uri, "cc": p.code_challenge, "jti": random_token(), "exp": now() + CODE_TTL }),
    );
    let mut u = format!("{}{}code={}&iss={}", p.redirect_uri, if p.redirect_uri.contains('?') { '&' } else { '?' }, enc(&code), enc(a.issuer()));
    if let Some(s) = &p.state {
        u.push_str(&format!("&state={}", enc(s)));
    }
    eprintln!("[chapter-view] oauth login ok user={user}");
    // 303: the browser follows with GET.
    no_store(Redirect::to(&u).into_response())
}

#[derive(Deserialize, Default)]
pub struct TokenParams {
    #[serde(default)]
    grant_type: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    code_verifier: String,
    #[serde(default)]
    refresh_token: String,
}

async fn token(State(a): State<Shared>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let form = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/x-www-form-urlencoded"));
    let p: TokenParams = if form { serde_urlencoded::from_bytes(&body).unwrap_or_default() } else { serde_json::from_slice(&body).unwrap_or_default() };
    if a.client(&p.client_id).is_none() {
        return oauth_error(StatusCode::UNAUTHORIZED, "invalid_client", "Unknown client_id.");
    }
    match p.grant_type.as_str() {
        "authorization_code" => {
            let Some(c) = a.verify("code", &p.code) else {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", "The code is not valid or has expired.");
            };
            if c["cid"].as_str() != Some(&sha256_b64(&p.client_id)) || c["ru"].as_str() != Some(p.redirect_uri.as_str()) {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", "The code was issued to another client or redirect_uri.");
            }
            if p.code_verifier.len() < 43 || p.code_verifier.len() > 128 || c["cc"].as_str() != Some(&sha256_b64(&p.code_verifier)) {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", "PKCE check failed.");
            }
            let sub = c["sub"].as_str().unwrap_or_default();
            if !a.users().any(|u| u == sub) {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", "Unknown user.");
            }
            let used = sha256_b64(c["jti"].as_str().unwrap_or_default());
            let exp = c["exp"].as_i64().unwrap_or(now() + CODE_TTL);
            // Mark the code used and add the refresh token in one durable write.
            let issued = a.commit(|st| {
                if st.used_codes.insert(used, exp).is_some() {
                    return Err(Refused::Grant("The code was already used."));
                }
                Ok(a.new_tokens(st, sub, &p.client_id))
            });
            match issued {
                Ok(t) => no_store(Json(t).into_response()),
                Err(r) => r.response(),
            }
        }
        "refresh_token" => {
            let key = sha256_b64(&p.refresh_token);
            let cid = sha256_b64(&p.client_id);
            // Take out the old token and add the new one in one durable write.
            let issued = a.commit(|st| {
                let bad = Refused::Grant("The refresh token is not valid.");
                let Some(e) = st.refresh.remove(&key).filter(|e| e.exp > now()) else { return Err(bad) };
                if e.cid != cid || !a.users().any(|u| u == e.sub) {
                    return Err(bad);
                }
                Ok(a.new_tokens(st, &e.sub, &p.client_id))
            });
            match issued {
                Ok(t) => no_store(Json(t).into_response()),
                Err(r) => r.response(),
            }
        }
        _ => oauth_error(StatusCode::BAD_REQUEST, "unsupported_grant_type", "Use authorization_code or refresh_token."),
    }
}

/// Middleware for the MCP endpoint: a valid bearer token or `401`.
pub async fn require_bearer(State(a): State<Shared>, mut req: Request, next: Next) -> Response {
    let token =
        req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")));
    let user = token.and_then(|t| a.check_access_token(t));
    let Some(user) = user else {
        let mut challenge = format!("Bearer resource_metadata=\"{}\", scope=\"{SCOPE}\"", a.resource_metadata_url());
        if token.is_some() {
            challenge.push_str(", error=\"invalid_token\"");
        }
        let mut res = (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized", "error_description": "Sign in to use chapter-view." }))).into_response();
        res.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_str(&challenge).unwrap_or(HeaderValue::from_static("Bearer")));
        return res;
    };
    match a.tenant(&user) {
        Ok(t) => {
            req.extensions_mut().insert(t);
            next.run(req).await
        }
        Err(e) => {
            eprintln!("[chapter-view] cannot open data for a user: {e:#}");
            (StatusCode::INTERNAL_SERVER_ERROR, "cannot open the data file").into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_redirects_match_any_port() {
        let reg = vec!["http://localhost/callback".to_string(), "https://claude.ai/api/mcp/auth_callback".to_string()];
        assert!(redirect_allowed(&reg, "http://localhost:3118/callback"));
        assert!(redirect_allowed(&reg, "http://localhost/callback"));
        assert!(redirect_allowed(&reg, "https://claude.ai/api/mcp/auth_callback"));
        assert!(!redirect_allowed(&reg, "http://localhost:3118/other"));
        assert!(!redirect_allowed(&reg, "https://claude.ai/api/mcp/auth_callback2"));
        assert!(!redirect_allowed(&reg, "http://localhost.evil.com/callback"));
        assert!(!is_loopback("http://localhost.evil.com/callback"));
        assert!(valid_redirect("http://127.0.0.1:9/cb"));
        assert!(!valid_redirect("http://example.com/cb"));
    }

    #[test]
    fn users_parse() {
        assert_eq!(
            parse_users("Owner:correct-horse-battery, sam:another-long-pass").unwrap(),
            vec![("owner".into(), "correct-horse-battery".into()), ("sam".into(), "another-long-pass".into())]
        );
        assert!(parse_users("owner:short").is_err());
        assert!(parse_users("bad name:correct-horse-battery").is_err());
        assert!(parse_users("a:correct-horse-battery,a:correct-horse-battery").is_err());
        assert!(parse_users("").is_err());
    }

    #[test]
    fn signed_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let a = Auth::new(AuthConfig {
            secret: b"0123456789abcdef0123456789abcdef".to_vec(),
            users: vec![("owner".into(), "correct-horse-battery".into())],
            public_url: "https://cv.example.com".into(),
            mcp_path: "/mcp".into(),
            owner_data: dir.path().join("data.json"),
        })
        .unwrap();
        let t = a.sign("access", json!({ "sub": "owner", "aud": "https://cv.example.com/mcp", "exp": now() + 60 }));
        assert_eq!(a.check_access_token(&t).as_deref(), Some("owner"));
        assert!(a.verify("code", &t).is_none(), "a token of one type is not valid as another type");
        let old = a.sign("access", json!({ "sub": "owner", "aud": "https://cv.example.com/mcp", "exp": now() - 1 }));
        assert!(a.check_access_token(&old).is_none(), "expired");
        let other = a.sign("access", json!({ "sub": "owner", "aud": "https://other.example.com/mcp", "exp": now() + 60 }));
        assert!(a.check_access_token(&other).is_none(), "wrong audience");
        let (p, _) = t.split_once('.').unwrap();
        assert!(a.check_access_token(&format!("{p}.AAAA")).is_none(), "bad signature");
        for i in 0..1000 {
            a.note_failure(&format!("{}{i}", "x".repeat(10_000)));
        }
        a.note_failure("owner");
        assert_eq!(a.failures.lock().unwrap().len(), 2, "unknown names share one entry");
        assert!(a.failed_too_often("someone-else"), "the shared entry is over the limit");
        assert!(!a.failed_too_often("owner"), "a real user has their own count");
        a.clear_failures("owner");
        assert_eq!(a.failures.lock().unwrap().len(), 1);
        assert!(a.password_ok("owner", "correct-horse-battery"));
        assert!(!a.password_ok("owner", "wrong"));
        assert!(!a.password_ok("nobody", "correct-horse-battery"));
    }
}
