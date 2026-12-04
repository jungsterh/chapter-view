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
//! People sign in in one of two ways:
//!
//! - **Providers through Supabase Auth** (Google, GitHub and any other provider
//!   turned on in the Supabase project). The first sign-in makes the account, so
//!   there is no separate sign-up. The server runs the Supabase PKCE flow on the
//!   server side and keeps only the Supabase user id, email and provider. It
//!   keeps no Supabase token. The number of accounts and the data size of each
//!   account have limits.
//! - **Passwords** from `CHAPTER_VIEW_USERS`, for the operator and for tests.
//!
//! Each user has their own data file (tenant isolation). The owner keeps the existing data file, so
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
use axum::extract::{Form, Path as UrlPath, Query, Request, State};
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
/// How long a person has to finish signing in with a provider.
const FLOW_TTL: i64 = 10 * 60;
/// Most provider sign-ins in progress at one time, so the map has a bound.
const MAX_FLOWS: usize = 1000;
/// A random id for the browser. Each sign-in is tied to it, so the callback
/// works only in the browser that started the sign-in. One cookie for all
/// sign-ins, so sign-ins in two tabs do not replace each other.
const BROWSER_COOKIE: &str = "cv_browser";
/// Tenant names of provider accounts start with this. Password user names are
/// at most 32 characters, and these are 39, so the two cannot be the same.
const ACCOUNT_PREFIX: &str = "sb-";

/// Whether a tenant name is a provider account: `sb-` and a full UUID. A
/// password user named `sb-something` is not one (password names are at most 32).
fn is_account_name(user: &str) -> bool {
    user.len() == ACCOUNT_PREFIX.len() + 36 && user.strip_prefix(ACCOUNT_PREFIX).is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
}

/// Most bytes of `state`, `scope` and `resource` that the server takes. A
/// provider sign-in keeps the request in memory for some minutes, so it must be small.
const MAX_PARAM: usize = 1024;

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
    /// Sign-in with providers through Supabase Auth. `None`: passwords only.
    pub supabase: Option<SupabaseConfig>,
}

/// Settings for sign-in through Supabase Auth.
#[derive(Clone)]
pub struct SupabaseConfig {
    /// The project URL, for example `https://abcd.supabase.co`, no trailing slash.
    pub url: String,
    /// The publishable (anon) key. It is public: Supabase uses it to know the project.
    pub key: String,
    /// Provider names as Supabase spells them, for example `google`, `github`.
    pub providers: Vec<String>,
    /// A person who signs in with this verified email gets the owner's data.
    pub owner_email: Option<String>,
    /// Most provider accounts. When reached, new people cannot sign up. 0 closes sign-up.
    pub max_accounts: usize,
    /// Largest data file of a provider account, in bytes.
    pub max_bytes: usize,
    /// A page where people can help pay for the server (GitHub Sponsors, Ko-fi, a Stripe Payment Link).
    pub support_url: Option<String>,
}

impl SupabaseConfig {
    /// Read the settings from the environment. `Ok(None)` when CHAPTER_VIEW_SUPABASE_URL is not set.
    pub fn from_env() -> Result<Option<Self>> {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let Some(url) = var("CHAPTER_VIEW_SUPABASE_URL") else { return Ok(None) };
        let url = url.trim_end_matches('/').trim_end_matches("/auth/v1").to_string();
        if !url.starts_with("https://") && !is_loopback(&url) {
            bail!("CHAPTER_VIEW_SUPABASE_URL must start with https:// (http only for localhost)");
        }
        if origin_of(&url).as_deref() != Some(url.as_str()) {
            bail!("CHAPTER_VIEW_SUPABASE_URL must be the project URL only, for example https://abcd.supabase.co");
        }
        let key =
            var("CHAPTER_VIEW_SUPABASE_KEY").context("CHAPTER_VIEW_SUPABASE_URL needs CHAPTER_VIEW_SUPABASE_KEY, the project's publishable (anon) key")?;
        if key.starts_with("sb_secret_") {
            bail!("CHAPTER_VIEW_SUPABASE_KEY must be the publishable (anon) key, not a secret key");
        }
        let providers = parse_providers(&var("CHAPTER_VIEW_PROVIDERS").unwrap_or_else(|| "google,github".into()))?;
        let owner_email = var("CHAPTER_VIEW_OWNER_EMAIL").map(|e| e.to_ascii_lowercase());
        if owner_email.as_ref().is_some_and(|e| !e.contains('@')) {
            bail!("CHAPTER_VIEW_OWNER_EMAIL must be an email address");
        }
        let num = |k: &str, default: usize| -> Result<usize> {
            match var(k) {
                Some(v) => v.parse().with_context(|| format!("{k} must be a whole number")),
                None => Ok(default),
            }
        };
        let max_accounts = num("CHAPTER_VIEW_MAX_ACCOUNTS", 100)?;
        let max_mb = num("CHAPTER_VIEW_MAX_DATA_MB", 20)?;
        if max_mb == 0 {
            bail!("CHAPTER_VIEW_MAX_DATA_MB must be 1 or more");
        }
        let support_url = var("CHAPTER_VIEW_SUPPORT_URL");
        if let Some(u) = &support_url {
            if !u.starts_with("https://") || origin_of(u).is_none() || u.len() > 512 || u.contains(['"', '<', '>', ' ']) {
                bail!("CHAPTER_VIEW_SUPPORT_URL must be an https:// address");
            }
        }
        Ok(Some(Self { url, key, providers, owner_email, max_accounts, max_bytes: max_mb.saturating_mul(1_000_000), support_url }))
    }
}

/// `google,github,azure`. Names: 1–32 of a-z, 0-9, `_`. At most 10.
pub fn parse_providers(s: &str) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for p in s.split(',').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()) {
        if p.len() > 32 || !p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            bail!("CHAPTER_VIEW_PROVIDERS: \"{p}\" is not a Supabase provider name (for example google, github, azure)");
        }
        if !out.contains(&p) {
            out.push(p);
        }
    }
    if out.is_empty() || out.len() > 10 {
        bail!("CHAPTER_VIEW_PROVIDERS: give 1 to 10 providers, for example google,github");
    }
    Ok(out)
}

/// The name on the button for a Supabase provider.
fn provider_label(p: &str) -> String {
    let known = match p {
        "google" => "Google",
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "bitbucket" => "Bitbucket",
        "apple" => "Apple",
        "azure" => "Microsoft",
        "discord" => "Discord",
        "facebook" => "Facebook",
        "twitter" | "x" => "X",
        "linkedin_oidc" | "linkedin" => "LinkedIn",
        "slack_oidc" | "slack" => "Slack",
        "spotify" => "Spotify",
        "twitch" => "Twitch",
        "notion" => "Notion",
        "figma" => "Figma",
        "zoom" => "Zoom",
        "kakao" => "Kakao",
        "workos" => "WorkOS",
        "keycloak" => "Keycloak",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let mut c = p.chars();
    c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
}

impl AuthConfig {
    /// Read the settings from the environment. `Ok(None)` when login is off.
    pub fn from_env(mcp_path: &str, owner_data: &Path) -> Result<Option<Self>> {
        let secret = std::env::var("CHAPTER_VIEW_AUTH_SECRET").unwrap_or_default();
        let users = std::env::var("CHAPTER_VIEW_USERS").unwrap_or_default();
        let supabase = SupabaseConfig::from_env()?;
        if secret.trim().is_empty() && users.trim().is_empty() && supabase.is_none() {
            return Ok(None);
        }
        if secret.trim().len() < 32 {
            bail!("CHAPTER_VIEW_AUTH_SECRET must be at least 32 characters (try: openssl rand -hex 32)");
        }
        // With providers, password users are optional (the operator and tests).
        let users = if supabase.is_some() && users.trim().is_empty() { Vec::new() } else { parse_users(&users)? };
        let public_url = std::env::var("CHAPTER_VIEW_PUBLIC_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| std::env::var("RAILWAY_PUBLIC_DOMAIN").ok().filter(|s| !s.trim().is_empty()).map(|d| format!("https://{}", d.trim())))
            .context("login needs CHAPTER_VIEW_PUBLIC_URL, the public https address of this server (for example https://cv.example.com)")?;
        let public_url = public_url.trim().trim_end_matches('/').to_string();
        if !public_url.starts_with("https://") && !public_url.starts_with("http://localhost") && !public_url.starts_with("http://127.0.0.1") {
            bail!("CHAPTER_VIEW_PUBLIC_URL must start with https:// (http only for localhost)");
        }
        Ok(Some(Self {
            secret: secret.trim().as_bytes().to_vec(),
            users,
            public_url,
            mcp_path: mcp_path.to_string(),
            owner_data: owner_data.to_path_buf(),
            supabase,
        }))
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
    /// Accounts made by signing in with a provider, by tenant name (`sb-<Supabase user id>`).
    #[serde(default)]
    accounts: HashMap<String, Account>,
}

/// A person who signed up with a provider. Only what the operator needs to see who it is.
#[derive(Serialize, Deserialize, Clone)]
struct Account {
    #[serde(default)]
    email: String,
    #[serde(default)]
    provider: String,
    created: i64,
    last_sign_in: i64,
}

/// A provider sign-in in progress: the client's request and our Supabase PKCE verifier.
struct Flow {
    params: AuthorizeParams,
    verifier: String,
    /// SHA-256 of the browser cookie.
    browser: String,
    exp: i64,
}

/// Who Supabase says signed in.
#[derive(Debug, PartialEq)]
struct SupabaseUser {
    id: uuid::Uuid,
    email: Option<String>,
    email_verified: bool,
    provider: String,
}

impl SupabaseUser {
    fn from_json(v: &Value) -> Option<Self> {
        let u = v.get("user")?;
        let id = uuid::Uuid::parse_str(u["id"].as_str()?).ok()?;
        let email = u["email"].as_str().filter(|e| !e.is_empty() && e.len() <= 320).map(|e| e.to_ascii_lowercase());
        let email_verified = u["email_confirmed_at"].as_str().is_some_and(|t| !t.is_empty());
        let provider: String =
            u["app_metadata"]["provider"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(32).collect();
        Some(Self { id, email, email_verified, provider })
    }
}

pub struct Auth {
    cfg: AuthConfig,
    owner: String,
    tenants: Mutex<HashMap<String, Arc<Store>>>,
    file: PathBuf,
    state: Mutex<AuthFile>,
    failures: Mutex<HashMap<String, (u32, i64)>>,
    flows: Mutex<HashMap<String, Flow>>,
    http: reqwest::Client,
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
                // With providers only, the owner signs in by email and has no password name.
                let first = cfg.users.first().map(|(n, _)| n.clone()).unwrap_or_else(|| "owner".into());
                state.owner = Some(first.clone());
                std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
                write_durable(&file, serde_json::to_string_pretty(&state)?.as_bytes()).with_context(|| format!("cannot write {}", file.display()))?;
                first
            }
        };
        let owner_by_email = cfg.supabase.as_ref().is_some_and(|s| s.owner_email.is_some());
        if !cfg.users.iter().any(|(n, _)| *n == owner) && !owner_by_email {
            eprintln!(
                "[chapter-view] note: the owner \"{owner}\" is not in CHAPTER_VIEW_USERS and CHAPTER_VIEW_OWNER_EMAIL is not set, so no one can open the main data file"
            );
        }
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("cannot make the HTTP client")?;
        Ok(Self { cfg, owner, tenants: Mutex::default(), file, state: Mutex::new(state), failures: Mutex::default(), flows: Mutex::default(), http })
    }

    /// The user who owns the main data file.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn users(&self) -> impl Iterator<Item = &str> {
        self.cfg.users.iter().map(|(n, _)| n.as_str())
    }

    /// One line for the start log, with no personal data.
    pub fn summary(&self) -> String {
        let mut s = format!("{} password user(s)", self.cfg.users.len());
        if let Some(sb) = &self.cfg.supabase {
            let n = self.state.lock().unwrap().accounts.len();
            s.push_str(&format!(" · sign-in with {} · {n}/{} account(s)", sb.providers.join(", "), sb.max_accounts));
        }
        s
    }

    /// Whether `sub` may use the server now: a password user, the owner by
    /// email, or a provider account. A user taken out loses access at once.
    fn known_user(&self, sub: &str) -> bool {
        self.known_user_in(&self.state.lock().unwrap(), sub)
    }

    /// `known_user` with the state already locked (inside `commit`): the lock is not reentrant.
    fn known_user_in(&self, st: &AuthFile, sub: &str) -> bool {
        if self.users().any(|u| u == sub) {
            return true;
        }
        let Some(sb) = &self.cfg.supabase else { return false };
        (sub == self.owner && sb.owner_email.is_some()) || st.accounts.contains_key(sub)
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
        let users_dir = self.cfg.owner_data.parent().map(Path::to_path_buf).unwrap_or_default().join("users");
        let store = if user == self.owner {
            Store::open(&self.cfg.owner_data)?
        } else if is_account_name(user) {
            // People who signed up themselves get a size limit.
            Store::open_limited(users_dir.join(format!("{user}.json")), self.cfg.supabase.as_ref().map(|s| s.max_bytes))?
        } else {
            Store::open(users_dir.join(format!("{user}.json")))?
        };
        let store = Arc::new(store);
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
        self.known_user(sub).then(|| sub.to_string())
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

    // -------------------------------------------------------------- provider sign-in

    /// Keep a new sign-in. `None` when too many are in progress.
    fn start_flow(&self, params: AuthorizeParams, browser: &str) -> Option<(String, String)> {
        let mut flows = self.flows.lock().unwrap();
        let t = now();
        flows.retain(|_, f| f.exp > t);
        if flows.len() >= MAX_FLOWS {
            return None;
        }
        let id = random_token();
        let verifier = random_token();
        flows.insert(id.clone(), Flow { params, verifier: verifier.clone(), browser: sha256_b64(browser), exp: t + FLOW_TTL });
        Some((id, verifier))
    }

    /// Take out a sign-in, if this browser started it. Each can finish one
    /// time only. Another browser's try leaves the sign-in in place.
    fn take_flow(&self, id: &str, browser: Option<&str>) -> Option<Flow> {
        let mut flows = self.flows.lock().unwrap();
        let ours = flows.get(id).is_some_and(|f| browser.is_some_and(|b| sha256_b64(b) == f.browser));
        if !ours {
            return None;
        }
        flows.remove(id).filter(|f| f.exp > now())
    }

    /// Ask Supabase who signed in, with the code from its redirect and our PKCE verifier.
    async fn exchange_with_supabase(&self, sb: &SupabaseConfig, code: &str, verifier: &str) -> Result<SupabaseUser, String> {
        let res = self
            .http
            .post(format!("{}/auth/v1/token?grant_type=pkce", sb.url))
            .header("apikey", &sb.key)
            .json(&json!({ "auth_code": code, "code_verifier": verifier }))
            .send()
            .await
            .map_err(|e| format!("cannot reach Supabase: {e}"))?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let why = body["msg"].as_str().or(body["error_description"].as_str()).or(body["message"].as_str()).unwrap_or("no details");
            return Err(format!("Supabase answered {status}: {}", why.chars().take(200).collect::<String>()));
        }
        SupabaseUser::from_json(&body).ok_or_else(|| "Supabase sent no user".to_string())
    }

    /// The tenant name of a person who signed in with a provider. The owner,
    /// by verified email, gets the owner's name. A new person gets a new
    /// account if there is space. The account is saved before the code is sent.
    fn account_for(&self, sb: &SupabaseConfig, u: &SupabaseUser) -> Result<String, Refused> {
        let verified_email = u.email.as_deref().filter(|_| u.email_verified);
        if sb.owner_email.is_some() && verified_email == sb.owner_email.as_deref() {
            return Ok(self.owner.clone());
        }
        let sub = format!("{ACCOUNT_PREFIX}{}", u.id.hyphenated());
        self.commit(|st| {
            let t = now();
            if let Some(acc) = st.accounts.get_mut(&sub) {
                acc.last_sign_in = t;
                if let Some(e) = &u.email {
                    acc.email = e.clone();
                }
                return Ok(sub.clone());
            }
            if st.accounts.len() >= sb.max_accounts {
                return Err(Refused::Full);
            }
            st.accounts.insert(sub.clone(), Account { email: u.email.clone().unwrap_or_default(), provider: u.provider.clone(), created: t, last_sign_in: t });
            eprintln!("[chapter-view] oauth new account provider={}", u.provider);
            Ok(sub.clone())
        })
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
        .route("/oauth/provider", get(provider_start))
        .route("/oauth/callback/{flow}", get(provider_callback))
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
    /// No space for a new account.
    Full,
}

impl Refused {
    fn response(self) -> Response {
        match self {
            Refused::Grant(why) => oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", why),
            Refused::NotSaved => oauth_error(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "The server could not save the change. Try again."),
            Refused::Full => oauth_error(StatusCode::FORBIDDEN, "access_denied", "No new accounts can be made now."),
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
    // Only in the submitted forms.
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    provider: Option<String>,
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
.prov{{display:block;box-sizing:border-box;margin-top:10px;padding:10px;border-radius:8px;text-align:center;font-weight:600;text-decoration:none;color:CanvasText;border:1px solid color-mix(in srgb,CanvasText 30%,transparent)}}\
details{{margin-top:20px;font-size:14px}}summary{{cursor:pointer}}.note{{margin-top:16px;font-size:13px}}\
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
    if [&p.state, &p.scope, &p.resource].into_iter().flatten().any(|v| v.len() > MAX_PARAM) {
        return Err(Box::new(error_page("The sign-in request is too long.")));
    }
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

/// The hidden fields that carry the client's request through a form.
fn hidden_fields(p: &AuthorizeParams) -> String {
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
    fields
}

/// The client's request as a URL query, for the provider links.
fn request_query(p: &AuthorizeParams) -> String {
    let mut q = String::new();
    let mut add = |k: &str, v: &str| {
        if !q.is_empty() {
            q.push('&');
        }
        q.push_str(k);
        q.push('=');
        q.push_str(&enc(v));
    };
    add("response_type", &p.response_type);
    add("client_id", &p.client_id);
    add("redirect_uri", &p.redirect_uri);
    add("code_challenge", &p.code_challenge);
    add("code_challenge_method", &p.code_challenge_method);
    for (k, v) in [("state", &p.state), ("scope", &p.scope), ("resource", &p.resource)] {
        if let Some(v) = v {
            add(k, v);
        }
    }
    q
}

/// "Help pay for the server" with the link, or nothing when no link is set.
fn support_note(sb: &SupabaseConfig) -> String {
    match &sb.support_url {
        Some(u) => format!(
            "<p class=\"note\">chapter-view is free. If it helps you, you can <a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">help pay for the server</a>.</p>",
            esc(u)
        ),
        None => String::new(),
    }
}

fn login_form(a: &Auth, p: &AuthorizeParams, error: Option<&str>) -> Response {
    let host = p.redirect_uri.split("://").nth(1).and_then(|r| r.split(['/', '?']).next()).unwrap_or("");
    let client = a.verify("client", &p.client_id).and_then(|c| c["name"].as_str().map(String::from)).unwrap_or_else(|| "An app".into());
    let fields = hidden_fields(p);
    let warn = if is_loopback(&p.redirect_uri) { "<p class=\"err\">This app runs on your own computer. Continue only if you started it.</p>" } else { "" };
    let err = error.map(|e| format!("<p class=\"err\" role=\"alert\">{}</p>", esc(e))).unwrap_or_default();
    // Show back at most a user name's worth of what was typed.
    let user: String = p.username.as_deref().unwrap_or("").chars().take(64).collect();
    let status = if error.is_some() { StatusCode::UNAUTHORIZED } else { StatusCode::OK };
    let password_form = format!(
        "<form method=\"post\" action=\"/oauth/authorize\">{fields}<label for=\"u\">User name</label><input id=\"u\" name=\"username\" autocomplete=\"username\" autocapitalize=\"none\" required value=\"{}\">\
<label for=\"p\">Password</label><input id=\"p\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required><button type=\"submit\">Sign In and Allow</button></form>",
        esc(&user)
    );
    let intro = format!(
        "<p><span class=\"host\">{}</span> asks to read and change your plans. After you sign in, you go back to <span class=\"host\">{}</span>.</p>{warn}{err}",
        esc(&client),
        esc(host)
    );
    let Some(sb) = &a.cfg.supabase else {
        return page(status, format!("<h1>Sign in to chapter-view</h1>{intro}{password_form}"), Some(&p.redirect_uri));
    };
    // Links, not a form: Chrome checks `form-action` on every redirect after a
    // form post, and Supabase redirects on to the provider (Google, GitHub, …),
    // which this page cannot list. A link starts a plain navigation.
    let query = request_query(p);
    let buttons: String = sb
        .providers
        .iter()
        .map(|pr| format!("<a class=\"prov\" href=\"/oauth/provider?{}&amp;provider={}\">Continue with {}</a>", esc(&query), enc(pr), esc(&provider_label(pr))))
        .collect();
    let passwords = if a.cfg.users.is_empty() {
        String::new()
    } else {
        // Open the password form when the error came from it.
        let open = if p.username.is_some() { " open" } else { "" };
        format!("<details{open}><summary>Sign in with a user name and password</summary>{password_form}</details>")
    };
    page(
        status,
        format!(
            "<h1>Sign in to chapter-view</h1>{intro}{buttons}{passwords}\
<p class=\"note\">New here? Continue with a provider. Your account is made the first time you sign in.</p>{}",
            support_note(sb)
        ),
        Some(&p.redirect_uri),
    )
}

async fn authorize_page(State(a): State<Shared>, Query(p): Query<AuthorizeParams>) -> Response {
    if let Err(r) = check_authorize(&a, &p) {
        return *r;
    }
    login_form(&a, &AuthorizeParams { username: None, password: None, provider: None, ..p }, None)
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
    eprintln!("[chapter-view] oauth login ok user={user}");
    send_code(&a, &p, &user)
}

/// Send the browser back to the client with an authorization code for `user`.
fn send_code(a: &Auth, p: &AuthorizeParams, user: &str) -> Response {
    let code = a.sign(
        "code",
        json!({ "sub": user, "cid": sha256_b64(&p.client_id), "ru": p.redirect_uri, "cc": p.code_challenge, "jti": random_token(), "exp": now() + CODE_TTL }),
    );
    let mut u = format!("{}{}code={}&iss={}", p.redirect_uri, if p.redirect_uri.contains('?') { '&' } else { '?' }, enc(&code), enc(a.issuer()));
    if let Some(s) = &p.state {
        u.push_str(&format!("&state={}", enc(s)));
    }
    // 303: the browser follows with GET.
    no_store(Redirect::to(&u).into_response())
}

/// A provider button (a link): start the Supabase PKCE flow on the server side.
async fn provider_start(State(a): State<Shared>, headers: HeaderMap, Query(p): Query<AuthorizeParams>) -> Response {
    if let Err(r) = check_authorize(&a, &p) {
        return *r;
    }
    let Some(sb) = &a.cfg.supabase else { return error_page("Sign-in with a provider is not turned on.") };
    let provider = p.provider.clone().unwrap_or_default();
    if !sb.providers.contains(&provider) {
        return error_page("Unknown sign-in provider.");
    }
    let params = AuthorizeParams { username: None, password: None, provider: None, ..p };
    let browser = cookie_value(&headers, BROWSER_COOKIE).filter(|v| v.len() == 43 && v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    let browser = browser.map(String::from).unwrap_or_else(random_token);
    let Some((flow, verifier)) = a.start_flow(params, &browser) else {
        return error_page("Too many sign-ins are in progress. Wait a minute, then try again.");
    };
    // The flow id is in the path, so Supabase's redirect URL list needs one entry: /oauth/callback/**.
    let callback = format!("{}/oauth/callback/{flow}", a.issuer());
    let url = format!(
        "{}/auth/v1/authorize?provider={}&redirect_to={}&code_challenge={}&code_challenge_method=s256",
        sb.url,
        enc(&provider),
        enc(&callback),
        enc(&B64.encode(Sha256::digest(verifier.as_bytes())))
    );
    // The cookie ties the callback to this browser, so a sign-in that someone
    // else started cannot be finished here, and the reverse.
    let secure = if a.issuer().starts_with("https://") { "; Secure" } else { "" };
    let cookie = format!("{BROWSER_COOKIE}={browser}; Path=/oauth; Max-Age={FLOW_TTL}; HttpOnly; SameSite=Lax{secure}");
    let mut res = no_store(Redirect::to(&url).into_response());
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

#[derive(Deserialize, Default)]
pub struct CallbackParams {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

fn cookie_value<'h>(headers: &'h HeaderMap, name: &str) -> Option<&'h str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

/// Supabase sends the browser back here after the provider. Find out who
/// signed in, make or find their account, then go back to the client.
async fn provider_callback(State(a): State<Shared>, headers: HeaderMap, UrlPath(flow): UrlPath<String>, Query(q): Query<CallbackParams>) -> Response {
    let Some(sb) = a.cfg.supabase.clone() else { return error_page("Sign-in with a provider is not turned on.") };
    let flow = a.take_flow(&flow, cookie_value(&headers, BROWSER_COOKIE));
    callback_result(&a, &sb, flow, q).await
}

async fn callback_result(a: &Auth, sb: &SupabaseConfig, flow: Option<Flow>, q: CallbackParams) -> Response {
    let Some(flow) = flow else {
        return error_page("The sign-in took too long, or it started in another browser. Go back to the app and connect again.");
    };
    if let Some(e) = q.error {
        let why: String = q.error_description.unwrap_or(e).chars().take(200).collect();
        return error_page(&format!("The provider did not sign you in: {why}"));
    }
    let Some(code) = q.code.filter(|c| !c.is_empty() && c.len() <= 256) else { return error_page("Supabase sent no sign-in code.") };
    let user = match a.exchange_with_supabase(sb, &code, &flow.verifier).await {
        Ok(u) => u,
        Err(e) => {
            eprintln!("[chapter-view] oauth provider sign-in failed: {e}");
            return error_page("Supabase could not finish the sign-in. Try again.");
        }
    };
    // The client could have changed since the sign-in started (for example a new deploy with a new secret).
    if let Err(r) = check_authorize(a, &flow.params) {
        return *r;
    }
    let sub = match a.account_for(sb, &user) {
        Ok(s) => s,
        Err(Refused::Full) => {
            return page(
                StatusCode::FORBIDDEN,
                format!("<h1>No space for new accounts</h1><p>chapter-view cannot take new people now. Ask the owner of this server.</p>{}", support_note(sb)),
                None,
            );
        }
        Err(_) => return error_page("The server could not save your account. Try again."),
    };
    eprintln!("[chapter-view] oauth login ok provider={} owner={}", user.provider, sub == a.owner);
    send_code(a, &flow.params, &sub)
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
            if !a.known_user(sub) {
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
                if e.cid != cid || !a.known_user_in(st, &e.sub) {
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
    fn account_names_need_a_full_uuid() {
        assert!(is_account_name("sb-11111111-1111-4111-8111-111111111111"));
        assert!(!is_account_name("sb-alice"), "a password user may be called sb-alice");
        assert!(!is_account_name("sb-11111111-1111-4111-8111-11111111111x"));
        assert!(!is_account_name("11111111-1111-4111-8111-111111111111"));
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
            supabase: None,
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
