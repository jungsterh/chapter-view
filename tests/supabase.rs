//! Sign-in with providers through Supabase Auth, end to end against the real
//! binary and a fake Supabase Auth server: the provider button, the Supabase
//! PKCE flow on the server side, the callback, then the normal token steps.
//! Also: the owner by verified email, the browser cookie check, the account
//! limit and the data size limit.

use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const BIN: &str = env!("CARGO_BIN_EXE_chapter-view");
const CALLBACK: &str = "https://claude.ai/api/mcp/auth_callback";
const KEY: &str = "sb_publishable_test_key";
const OWNER_EMAIL: &str = "han@example.com";

// ------------------------------------------------------------------ fake Supabase

/// Who each provider signs in, in the fake: (user id, email, email verified).
fn fake_user(provider: &str) -> (&'static str, &'static str, bool) {
    match provider {
        "github" => ("11111111-1111-4111-8111-111111111111", "alice@example.com", true),
        "gitlab" => ("22222222-2222-4222-8222-222222222222", "bob@example.com", true),
        // The owner's email, verified: gets the owner's data.
        "google" => ("33333333-3333-4333-8333-333333333333", OWNER_EMAIL, true),
        // The owner's email, not verified: must not get the owner's data.
        "discord" => ("44444444-4444-4444-8444-444444444444", OWNER_EMAIL, false),
        _ => ("55555555-5555-4555-8555-555555555555", "other@example.com", true),
    }
}

#[derive(Default)]
struct Fake {
    /// code -> (code_challenge, provider)
    codes: Mutex<HashMap<String, (String, String)>>,
    next: Mutex<u64>,
}

async fn fake_authorize(State(f): State<Arc<Fake>>, Query(q): Query<HashMap<String, String>>) -> Response {
    if q.get("code_challenge_method").map(String::as_str) != Some("s256") {
        return (StatusCode::BAD_REQUEST, "PKCE needed").into_response();
    }
    let mut n = f.next.lock().unwrap();
    *n += 1;
    let code = format!("00000000-0000-4000-8000-{:012}", *n);
    f.codes.lock().unwrap().insert(code.clone(), (q["code_challenge"].clone(), q["provider"].clone()));
    Redirect::to(&format!("{}?code={code}", q["redirect_to"])).into_response()
}

async fn fake_token(State(f): State<Arc<Fake>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>, Json(b): Json<Value>) -> Response {
    if headers.get("apikey").and_then(|v| v.to_str().ok()) != Some(KEY) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "msg": "Invalid API key" }))).into_response();
    }
    if q.get("grant_type").map(String::as_str) != Some("pkce") {
        return (StatusCode::BAD_REQUEST, Json(json!({ "msg": "unsupported_grant_type" }))).into_response();
    }
    let code = b["auth_code"].as_str().unwrap_or_default();
    let verifier = b["code_verifier"].as_str().unwrap_or_default();
    // Each code works one time.
    let Some((challenge, provider)) = f.codes.lock().unwrap().remove(code) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "msg": "invalid flow state, no valid flow state found" }))).into_response();
    };
    if B64.encode(Sha256::digest(verifier.as_bytes())) != challenge {
        return (StatusCode::FORBIDDEN, Json(json!({ "msg": "code challenge does not match previously saved code verifier" }))).into_response();
    }
    let (id, email, verified) = fake_user(&provider);
    Json(json!({
        "access_token": "supabase-access-token", "token_type": "bearer", "refresh_token": "r",
        "user": { "id": id, "email": email, "email_confirmed_at": if verified { json!("2026-12-01T00:00:00Z") } else { Value::Null }, "app_metadata": { "provider": provider } }
    }))
    .into_response()
}

async fn start_fake() -> String {
    let f = Arc::new(Fake::default());
    let app = Router::new().route("/auth/v1/authorize", get(fake_authorize)).route("/auth/v1/token", post(fake_token)).with_state(f);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

// ------------------------------------------------------------------ chapter-view

struct Server {
    child: Child,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start the server with Supabase sign-in. `env`: more variables. See tests/auth.rs for why each start has an id.
#[allow(clippy::zombie_processes)] // killed and waited for in Drop, or here
fn start(data: &std::path::Path, supabase: &str, env: &[(&str, &str)]) -> Server {
    static STARTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _attempt in 0..5 {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{port}");
        let id = format!("sb-test-{}-{}", std::process::id(), STARTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
        let mut cmd = Command::new(BIN);
        cmd.args(["--http", "--port", &port.to_string(), "--data"])
            .arg(data)
            .env("CHAPTER_VIEW_AUTH_SECRET", "test-secret-test-secret-test-secret-0123")
            .env("CHAPTER_VIEW_PUBLIC_URL", &url)
            .env("CHAPTER_VIEW_SUPABASE_URL", supabase)
            .env("CHAPTER_VIEW_SUPABASE_KEY", KEY)
            .env("CHAPTER_VIEW_PROVIDERS", "google,github,gitlab,discord")
            .env("CHAPTER_VIEW_OWNER_EMAIL", OWNER_EMAIL)
            .env("CHAPTER_VIEW_COMMIT", &id)
            .env_remove("CHAPTER_VIEW_USERS")
            .env_remove("CHAPTER_VIEW_MAX_ACCOUNTS")
            .env_remove("CHAPTER_VIEW_MAX_DATA_MB")
            .env_remove("RAILWAY_GIT_COMMIT_SHA")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().unwrap();
        for _ in 0..200 {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if health_id(port).as_deref() == Some(id.as_str()) {
                return Server { child, url };
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    panic!("server did not start");
}

fn health_id(port: u16) -> Option<String> {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(b"GET /health HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    serde_json::from_str::<Value>(out.split_once("\r\n\r\n")?.1).ok()?["commit"].as_str().map(String::from)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

fn query_param(url: &str, key: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    serde_urlencoded::from_str::<Vec<(String, String)>>(q).ok()?.into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn location(r: &reqwest::Response) -> String {
    r.headers()["location"].to_str().unwrap().to_string()
}

const VERIFIER: &str = "a-verifier-that-is-long-enough-for-pkce-0123456789";

/// The client's authorize request, as form fields.
fn request(client_id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("response_type", "code".into()),
        ("client_id", client_id.into()),
        ("redirect_uri", CALLBACK.into()),
        ("code_challenge", B64.encode(Sha256::digest(VERIFIER.as_bytes()))),
        ("code_challenge_method", "S256".into()),
        ("state", "xyz".into()),
    ]
}

async fn register(http: &reqwest::Client, url: &str) -> String {
    let reg: Value = http
        .post(format!("{url}/oauth/register"))
        .json(&json!({ "client_name": "Claude", "redirect_uris": [CALLBACK] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    reg["client_id"].as_str().unwrap().to_string()
}

/// Press a provider button and follow the browser to the Supabase callback.
/// Returns the callback URL and the flow cookie (not used yet).
async fn to_callback(http: &reqwest::Client, url: &str, client_id: &str, provider: &str) -> (String, String) {
    let mut form = request(client_id);
    form.push(("provider", provider.into()));
    // The button is a link (GET), not a form post: see provider_links_are_not_forms.
    let r = http.get(format!("{url}/oauth/provider")).query(&form).send().await.unwrap();
    assert_eq!(r.status(), 303, "the button goes to Supabase");
    let cookie = r.headers()["set-cookie"].to_str().unwrap().to_string();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax") && cookie.contains("Path=/oauth;"), "{cookie}");
    let cookie = cookie.split(';').next().unwrap().to_string();
    let to_supabase = location(&r);
    assert_eq!(query_param(&to_supabase, "provider").as_deref(), Some(provider));
    let redirect_to = query_param(&to_supabase, "redirect_to").unwrap();
    assert!(redirect_to.starts_with(&format!("{url}/oauth/callback/")), "{redirect_to}");
    assert_eq!(query_param(&to_supabase, "code_challenge_method").as_deref(), Some("s256"));
    let r = http.get(&to_supabase).send().await.unwrap();
    assert_eq!(r.status(), 303, "Supabase sends the browser back");
    (location(&r), cookie)
}

/// The whole sign-in with a provider. Returns the access token.
async fn provider_sign_in(http: &reqwest::Client, url: &str, provider: &str) -> String {
    provider_tokens(http, url, provider).await.1["access_token"].as_str().unwrap().to_string()
}

/// The whole sign-in with a provider. Returns (client_id, token response).
async fn provider_tokens(http: &reqwest::Client, url: &str, provider: &str) -> (String, Value) {
    let cid = register(http, url).await;
    let (callback, cookie) = to_callback(http, url, &cid, provider).await;
    let r = http.get(&callback).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(r.status(), 303, "{provider}: {}", r.text().await.unwrap());
    let back = location(&r);
    assert!(back.starts_with(CALLBACK), "{back}");
    assert_eq!(query_param(&back, "state").as_deref(), Some("xyz"));
    let code = query_param(&back, "code").unwrap();
    let tok: Value = http
        .post(format!("{url}/oauth/token"))
        .form(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", CALLBACK), ("client_id", &cid), ("code_verifier", VERIFIER)])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(tok["access_token"].is_string(), "{tok}");
    (cid, tok)
}

async fn tool(http: &reqwest::Client, url: &str, token: &str, name: &str, args: Value) -> Value {
    let call = |id: u64, method: &str, params: Value| {
        http.post(format!("{url}/mcp"))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-06-18")
            .header("authorization", format!("Bearer {token}"))
            .body(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string())
            .send()
    };
    let init = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } });
    assert!(call(1, "initialize", init).await.unwrap().status().is_success());
    let r = call(2, "tools/call", json!({ "name": name, "arguments": args })).await.unwrap();
    assert!(r.status().is_success(), "{name}: {}", r.status());
    r.json::<Value>().await.unwrap()
}

fn text(v: &Value) -> String {
    v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
}

fn plan(title: &str, key: &str) -> Value {
    json!({ "title": title, "key": key, "chapters": [{ "title": "One" }] })
}

// ------------------------------------------------------------------ tests

#[tokio::test(flavor = "multi_thread")]
async fn sign_up_with_a_provider_and_separate_data() {
    let fake = start_fake().await;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data.json");
    // The owner's existing data, from before login.
    std::fs::write(&data, b"{}").unwrap();
    let s = start(&data, &fake, &[]);
    let http = client();
    let url = s.url.clone();

    // The sign-in page has a button for each provider and no password form.
    let cid = register(&http, &url).await;
    let page = http.get(format!("{url}/oauth/authorize")).query(&request(&cid)).send().await.unwrap();
    assert_eq!(page.status(), 200);
    let csp = page.headers()["content-security-policy"].to_str().unwrap().to_string();
    assert!(csp.contains("form-action 'self' https://claude.ai;"), "{csp}");
    let html = page.text().await.unwrap();
    // Chrome checks form-action on each redirect after a form post, and Supabase
    // redirects on to the provider. So the buttons must be links, not a form.
    assert!(html.contains("<a class=\"prov\" href=\"/oauth/provider?response_type=code&amp;client_id="), "{html}");
    assert!(!html.contains("action=\"/oauth/provider\""), "{html}");
    for label in ["Continue with Google", "Continue with GitHub", "Continue with GitLab", "Continue with Discord"] {
        assert!(html.contains(label), "{label}");
    }
    assert!(!html.contains("type=\"password\""), "no password users, so no password form");
    assert!(!html.contains("help pay for the server"), "no support link when none is set");

    // The owner signs in with Google (verified email) and gets the main data file.
    let owner = provider_sign_in(&http, &url, "google").await;
    tool(&http, &url, &owner, "save_plan", plan("Owner Plan", "OWN")).await;
    assert!(std::fs::read_to_string(&data).unwrap().contains("Owner Plan"));

    // A new person signs up with GitHub: their own, empty data.
    let alice = provider_sign_in(&http, &url, "github").await;
    let list = text(&tool(&http, &url, &alice, "find", json!({})).await);
    assert!(!list.contains("OWN"), "alice must not see the owner's plans: {list}");
    tool(&http, &url, &alice, "save_plan", plan("Alice Plan", "ALI")).await;
    let alice_file = dir.path().join("users/sb-11111111-1111-4111-8111-111111111111.json");
    assert!(std::fs::read_to_string(&alice_file).unwrap().contains("Alice Plan"));
    assert!(!text(&tool(&http, &url, &owner, "find", json!({})).await).contains("ALI"));

    // She signs in again later: the same account, the same data.
    let again = provider_sign_in(&http, &url, "github").await;
    assert!(text(&tool(&http, &url, &again, "find", json!({})).await).contains("ALI"));

    // The owner's email, but not verified: a new account, not the owner's data.
    let fake_owner = provider_sign_in(&http, &url, "discord").await;
    assert!(!text(&tool(&http, &url, &fake_owner, "find", json!({})).await).contains("OWN"));

    // auth.json lists the accounts (not the owner) and keeps no Supabase token.
    let auth = std::fs::read_to_string(dir.path().join("auth.json")).unwrap();
    let saved: Value = serde_json::from_str(&auth).unwrap();
    let accounts = saved["accounts"].as_object().unwrap();
    assert_eq!(accounts.len(), 2, "{auth}");
    assert_eq!(accounts["sb-11111111-1111-4111-8111-111111111111"]["provider"], "github");
    assert!(!auth.contains("supabase-access-token"));

    // Accounts survive a restart; access tokens are for this server's address.
    drop(s);
    let s = start(&data, &fake, &[]);
    let alice = provider_sign_in(&http, &s.url, "github").await;
    assert!(text(&tool(&http, &s.url, &alice, "find", json!({})).await).contains("ALI"));
}

/// The callback works only in the browser that started the sign-in, one time,
/// and only for a turned-on provider.
#[tokio::test(flavor = "multi_thread")]
async fn callback_needs_the_same_browser() {
    let fake = start_fake().await;
    let dir = tempfile::tempdir().unwrap();
    let s = start(&dir.path().join("data.json"), &fake, &[]);
    let http = client();
    let url = s.url.clone();
    let cid = register(&http, &url).await;

    let (callback, cookie) = to_callback(&http, &url, &cid, "github").await;
    // No cookie, or another browser's cookie: refused.
    let r = http.get(&callback).send().await.unwrap();
    assert_eq!(r.status(), 400);
    let r = http.get(&callback).header("cookie", "cv_browser=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").send().await.unwrap();
    assert_eq!(r.status(), 400);
    // The right browser: it still works (the wrong tries did not use it up).
    let r = http.get(&callback).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(r.status(), 303);
    // A second time: refused (the flow and the Supabase code are used).
    let r = http.get(&callback).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(r.status(), 400);

    // A provider error comes back as a page, not a crash.
    let (callback, cookie) = to_callback(&http, &url, &cid, "github").await;
    let callback = callback.split('?').next().unwrap().to_string();
    let r = http.get(format!("{callback}?error=access_denied&error_description=User+said+no")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert!(r.text().await.unwrap().contains("User said no"));

    // A provider that is not turned on.
    let mut form = request(&cid);
    form.push(("provider", "facebook".into()));
    let r = http.get(format!("{url}/oauth/provider")).query(&form).send().await.unwrap();
    assert_eq!(r.status(), 400);
    // A client that is not registered.
    let mut form = request("not-a-client");
    form.push(("provider", "github".into()));
    assert_eq!(http.get(format!("{url}/oauth/provider")).query(&form).send().await.unwrap().status(), 400);
    // A very long state is refused, so a sign-in in progress keeps only a small request.
    let mut form = request(&cid);
    form.retain(|(k, _)| *k != "state");
    form.push(("state", "s".repeat(5000)));
    form.push(("provider", "github".into()));
    let r = http.get(format!("{url}/oauth/provider")).query(&form).send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert!(r.headers().get("set-cookie").is_none(), "no flow was started");
}

/// Sign-ins in two tabs of one browser do not replace each other.
#[tokio::test(flavor = "multi_thread")]
async fn two_tabs_in_one_browser() {
    let fake = start_fake().await;
    let dir = tempfile::tempdir().unwrap();
    let s = start(&dir.path().join("data.json"), &fake, &[]);
    let http = client();
    let url = s.url.clone();
    let cid = register(&http, &url).await;
    // Tab 1 starts, then tab 2 starts with the browser cookie from tab 1.
    let (first, cookie) = to_callback(&http, &url, &cid, "github").await;
    let mut form = request(&cid);
    form.push(("provider", "gitlab".into()));
    let r = http.get(format!("{url}/oauth/provider")).query(&form).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(r.status(), 303);
    assert!(r.headers()["set-cookie"].to_str().unwrap().starts_with(&format!("{cookie};")), "the same browser keeps its id");
    let second = location(&http.get(location(&r)).send().await.unwrap());
    // Both finish, in any order.
    for cb in [&first, &second] {
        let r = http.get(cb).header("cookie", &cookie).send().await.unwrap();
        assert_eq!(r.status(), 303, "{}", r.text().await.unwrap());
        assert!(location(&r).starts_with(CALLBACK));
    }
}

/// A provider account can refresh its token, and the server still answers
/// after (the refresh once held the state lock and asked for it again).
#[tokio::test(flavor = "multi_thread")]
async fn provider_account_refresh() {
    let fake = start_fake().await;
    let dir = tempfile::tempdir().unwrap();
    let s = start(&dir.path().join("data.json"), &fake, &[]);
    let http = client();
    let url = s.url.clone();
    let (cid, tok) = provider_tokens(&http, &url, "github").await;
    let refresh = |rt: String| {
        let (http, url, cid) = (http.clone(), url.clone(), cid.clone());
        async move {
            let req =
                http.post(format!("{url}/oauth/token")).form(&[("grant_type", "refresh_token"), ("refresh_token", rt.as_str()), ("client_id", cid.as_str())]);
            tokio::time::timeout(Duration::from_secs(10), req.send()).await.expect("the server must answer").unwrap()
        }
    };
    let r = refresh(tok["refresh_token"].as_str().unwrap().to_string()).await;
    assert_eq!(r.status(), 200);
    let new: Value = r.json().await.unwrap();
    let found = tool(&http, &url, new["access_token"].as_str().unwrap(), "find", json!({})).await;
    assert!(found.get("error").is_none() && found["result"]["isError"] != true, "the new access token works: {found}");
    // The server still answers other sign-ins after the refresh.
    let again = tokio::time::timeout(Duration::from_secs(10), provider_sign_in(&http, &url, "gitlab")).await.expect("no deadlock");
    assert!(!again.is_empty());
    assert_eq!(refresh(new["refresh_token"].as_str().unwrap().to_string()).await.status(), 200);
}

/// The number of accounts has a limit; people who have an account can still sign in.
#[tokio::test(flavor = "multi_thread")]
async fn account_limit() {
    let fake = start_fake().await;
    let dir = tempfile::tempdir().unwrap();
    let s =
        start(&dir.path().join("data.json"), &fake, &[("CHAPTER_VIEW_MAX_ACCOUNTS", "1"), ("CHAPTER_VIEW_SUPPORT_URL", "https://github.com/sponsors/example")]);
    let http = client();
    let url = s.url.clone();
    provider_sign_in(&http, &url, "github").await;

    let cid = register(&http, &url).await;
    let (callback, cookie) = to_callback(&http, &url, &cid, "gitlab").await;
    let r = http.get(&callback).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(r.status(), 403, "no space for a second account");
    let html = r.text().await.unwrap();
    assert!(html.contains("No space for new accounts"));
    assert!(html.contains("href=\"https://github.com/sponsors/example\""), "the support link shows: {html}");

    // The first person and the owner can still sign in.
    provider_sign_in(&http, &url, "github").await;
    provider_sign_in(&http, &url, "google").await;
}

/// An account made by sign-up cannot grow its data file past the limit.
#[tokio::test(flavor = "multi_thread")]
async fn data_size_limit() {
    let fake = start_fake().await;
    let dir = tempfile::tempdir().unwrap();
    let s = start(&dir.path().join("data.json"), &fake, &[("CHAPTER_VIEW_MAX_DATA_MB", "1")]);
    let http = client();
    let url = s.url.clone();
    let alice = provider_sign_in(&http, &url, "github").await;
    let big = "x".repeat(600_000);
    let first = tool(&http, &url, &alice, "save_micro_app", json!({ "title": "One", "kind": "markdown", "content": big })).await;
    assert_ne!(first["result"]["isError"], true, "{first}");
    let second = tool(&http, &url, &alice, "save_micro_app", json!({ "title": "Two", "kind": "markdown", "content": big })).await;
    let msg = second.to_string();
    assert!(msg.contains("size limit"), "the second app passes 1 MB: {msg}");
    // The refused change saved nothing, and small changes under the limit still work.
    let list = text(&tool(&http, &url, &alice, "find", json!({})).await);
    assert!(!list.contains("\"Two\"") && !list.contains("Two"), "{list}");
    let small = tool(&http, &url, &alice, "save_plan", plan("Small", "SML")).await;
    assert!(!small.to_string().contains("size limit"), "{small}");
}

#[test]
fn bad_supabase_settings_stop_the_server() {
    let dir = tempfile::tempdir().unwrap();
    for (k, v, needle) in [
        ("CHAPTER_VIEW_SUPABASE_URL", "http://abcd.supabase.co", "https://"),
        ("CHAPTER_VIEW_SUPABASE_URL", "https://abcd.supabase.co/rest/v1", "project URL only"),
        ("CHAPTER_VIEW_SUPABASE_KEY", "sb_secret_abc", "publishable"),
        ("CHAPTER_VIEW_PROVIDERS", "google,<script>", "provider name"),
        ("CHAPTER_VIEW_MAX_ACCOUNTS", "lots", "whole number"),
        ("CHAPTER_VIEW_SUPPORT_URL", "javascript:alert(1)", "https://"),
    ] {
        let mut cmd = Command::new(BIN);
        cmd.args(["--http", "--port", "0", "--data"])
            .arg(dir.path().join("data.json"))
            .env("CHAPTER_VIEW_AUTH_SECRET", "test-secret-test-secret-test-secret-0123")
            .env("CHAPTER_VIEW_PUBLIC_URL", "https://cv.example.com")
            .env("CHAPTER_VIEW_SUPABASE_URL", "https://abcd.supabase.co")
            .env("CHAPTER_VIEW_SUPABASE_KEY", KEY)
            .env_remove("CHAPTER_VIEW_USERS")
            .env(k, v);
        let out = cmd.output().unwrap();
        assert!(!out.status.success(), "{k}={v} must stop the server");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{k}={v}: {err}");
    }
}

/// Providers and password users together: the password form is still there
/// (for the operator and the smoke test), behind a details element.
#[tokio::test(flavor = "multi_thread")]
async fn passwords_still_work_next_to_providers() {
    let fake = start_fake().await;
    let dir = tempfile::tempdir().unwrap();
    let s = start(&dir.path().join("data.json"), &fake, &[("CHAPTER_VIEW_USERS", "han:correct-horse-battery,smoke:another-long-password")]);
    let http = client();
    let url = s.url.clone();
    let cid = register(&http, &url).await;
    let html = http.get(format!("{url}/oauth/authorize")).query(&request(&cid)).send().await.unwrap().text().await.unwrap();
    assert!(html.contains("Continue with GitHub") && html.contains("Sign in with a user name and password"), "{html}");

    let mut form = request(&cid);
    form.push(("username", "smoke".into()));
    form.push(("password", "another-long-password".into()));
    let r = http.post(format!("{url}/oauth/authorize")).form(&form).send().await.unwrap();
    assert_eq!(r.status(), 303);
    let code = query_param(&location(&r), "code").unwrap();
    let tok: Value = http
        .post(format!("{url}/oauth/token"))
        .form(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", CALLBACK), ("client_id", &cid), ("code_verifier", VERIFIER)])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let smoke = tok["access_token"].as_str().unwrap();
    tool(&http, &url, smoke, "save_plan", plan("Smoke", "SMK")).await;

    // han is the owner (first password user); Google with the owner email reaches the same data.
    let owner = provider_sign_in(&http, &url, "google").await;
    let list = text(&tool(&http, &url, &owner, "find", json!({})).await);
    assert!(!list.contains("SMK"), "{list}");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(dir.path().join("auth.json")).unwrap()).unwrap();
    assert_eq!(saved["owner"], "han");
}
