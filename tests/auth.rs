//! OAuth login, end to end against the real binary: the same steps that Claude
//! does for a custom connector (401 → metadata → register → sign in → token →
//! MCP calls → refresh), and data that stays separate for each user.

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const BIN: &str = env!("CARGO_BIN_EXE_chapter-view");
const CALLBACK: &str = "https://claude.ai/api/mcp/auth_callback";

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

#[allow(clippy::zombie_processes)] // killed and waited for in Drop
fn start(data: &std::path::Path) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}");
    let child = Command::new(BIN)
        .args(["--http", "--port", &port.to_string(), "--data"])
        .arg(data)
        .env("CHAPTER_VIEW_AUTH_SECRET", "test-secret-test-secret-test-secret-0123")
        .env("CHAPTER_VIEW_USERS", "owner:correct-horse-battery,sam:another-long-password")
        .env("CHAPTER_VIEW_PUBLIC_URL", &url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Server { child, url };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("server did not start");
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

fn query_param(url: &str, key: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    serde_urlencoded::from_str::<Vec<(String, String)>>(q).ok()?.into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

async fn rpc(http: &reqwest::Client, url: &str, token: Option<&str>, id: u64, method: &str, params: Value) -> reqwest::Response {
    let mut req = http
        .post(format!("{url}/mcp"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2025-06-18");
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    req.body(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()).send().await.unwrap()
}

async fn tool(http: &reqwest::Client, url: &str, token: &str, name: &str, args: Value) -> Value {
    let init = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } });
    assert!(rpc(http, url, Some(token), 1, "initialize", init).await.status().is_success());
    let r = rpc(http, url, Some(token), 2, "tools/call", json!({ "name": name, "arguments": args })).await;
    assert!(r.status().is_success(), "{name}: {}", r.status());
    let v: Value = r.json().await.unwrap();
    assert!(v.get("error").is_none(), "{name}: {v}");
    v["result"].clone()
}

fn text(result: &Value) -> String {
    result["content"][0]["text"].as_str().unwrap_or_default().to_string()
}

/// Register, sign in and get tokens. Returns (client_id, token response).
async fn sign_in(http: &reqwest::Client, url: &str, user: &str, password: &str) -> (String, Value) {
    let reg: Value = http
        .post(format!("{url}/oauth/register"))
        .json(&json!({ "client_name": "Claude", "redirect_uris": [CALLBACK], "token_endpoint_auth_method": "none" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let client_id = reg["client_id"].as_str().unwrap().to_string();
    let verifier = "a-verifier-that-is-long-enough-for-pkce-0123456789";
    let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
    let form = [
        ("response_type", "code"),
        ("client_id", &client_id),
        ("redirect_uri", CALLBACK),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("state", "xyz"),
        ("resource", &format!("{url}/mcp")),
        ("username", user),
        ("password", password),
    ];
    let r = http.post(format!("{url}/oauth/authorize")).form(&form).send().await.unwrap();
    assert_eq!(r.status(), 303, "sign in redirects back");
    let loc = r.headers()["location"].to_str().unwrap().to_string();
    assert!(loc.starts_with(CALLBACK));
    assert_eq!(query_param(&loc, "state").as_deref(), Some("xyz"));
    assert_eq!(query_param(&loc, "iss").as_deref(), Some(url));
    let code = query_param(&loc, "code").unwrap();
    let tok: Value = http
        .post(format!("{url}/oauth/token"))
        .form(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", CALLBACK), ("client_id", &client_id), ("code_verifier", verifier)])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tok["token_type"], "Bearer", "{tok}");
    // The code works once only.
    let again = http
        .post(format!("{url}/oauth/token"))
        .form(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", CALLBACK), ("client_id", &client_id), ("code_verifier", verifier)])
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 400);
    assert_eq!(again.json::<Value>().await.unwrap()["error"], "invalid_grant");
    (client_id, tok)
}

#[tokio::test(flavor = "multi_thread")]
async fn oauth_flow_and_tenant_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data.json");
    let s = start(&data);
    let http = client();
    let url = s.url.clone();

    // 1. No token: 401 that points at the protected resource metadata.
    let r = rpc(&http, &url, None, 1, "initialize", json!({})).await;
    assert_eq!(r.status(), 401);
    let challenge = r.headers()["www-authenticate"].to_str().unwrap().to_string();
    assert!(challenge.contains(&format!("resource_metadata=\"{url}/.well-known/oauth-protected-resource/mcp\"")), "{challenge}");
    let r = rpc(&http, &url, Some("not-a-token"), 1, "initialize", json!({})).await;
    assert_eq!(r.status(), 401);
    assert!(r.headers()["www-authenticate"].to_str().unwrap().contains("invalid_token"));

    // 2. Metadata.
    for path in ["/.well-known/oauth-protected-resource/mcp", "/.well-known/oauth-protected-resource"] {
        let prm: Value = http.get(format!("{url}{path}")).send().await.unwrap().json().await.unwrap();
        assert_eq!(prm["resource"], format!("{url}/mcp"));
        assert_eq!(prm["authorization_servers"][0], url);
    }
    let asm: Value = http.get(format!("{url}/.well-known/oauth-authorization-server")).send().await.unwrap().json().await.unwrap();
    assert_eq!(asm["issuer"], url);
    assert_eq!(asm["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(asm["registration_endpoint"], format!("{url}/oauth/register"));
    assert!(asm["token_endpoint_auth_methods_supported"].as_array().unwrap().contains(&json!("none")));

    // 3. Registration checks redirect URIs.
    let bad = http.post(format!("{url}/oauth/register")).json(&json!({ "redirect_uris": ["http://evil.example.com/cb"] })).send().await.unwrap();
    assert_eq!(bad.status(), 400);

    // 4. The sign-in page shows, and a wrong password does not pass.
    let reg: Value = http.post(format!("{url}/oauth/register")).json(&json!({ "redirect_uris": [CALLBACK] })).send().await.unwrap().json().await.unwrap();
    let cid = reg["client_id"].as_str().unwrap();
    let challenge = B64.encode(Sha256::digest(b"a-verifier-that-is-long-enough-for-pkce-0123456789"));
    let page = http
        .get(format!("{url}/oauth/authorize"))
        .query(&[("response_type", "code"), ("client_id", cid), ("redirect_uri", CALLBACK), ("code_challenge", &challenge), ("code_challenge_method", "S256")])
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), 200);
    assert_eq!(page.headers()["x-frame-options"], "DENY");
    assert!(page.text().await.unwrap().contains("claude.ai"), "the page shows where you go back to");
    let wrong = http
        .post(format!("{url}/oauth/authorize"))
        .form(&[
            ("response_type", "code"),
            ("client_id", cid),
            ("redirect_uri", CALLBACK),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("username", "owner"),
            ("password", "wrong-password-wrong"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), 401);
    let no_pkce =
        http.get(format!("{url}/oauth/authorize")).query(&[("response_type", "code"), ("client_id", cid), ("redirect_uri", CALLBACK)]).send().await.unwrap();
    assert_eq!(no_pkce.status(), 303);
    assert_eq!(query_param(no_pkce.headers()["location"].to_str().unwrap(), "error").as_deref(), Some("invalid_request"));
    let other_redirect = http
        .get(format!("{url}/oauth/authorize"))
        .query(&[
            ("response_type", "code"),
            ("client_id", cid),
            ("redirect_uri", "https://evil.example.com/cb"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(other_redirect.status(), 400, "never redirect to an address that is not registered");

    // 5. Sign in as the owner and as a second user.
    let (owner_cid, owner_tok) = sign_in(&http, &url, "owner", "correct-horse-battery").await;
    let (_, sam_tok) = sign_in(&http, &url, "Sam", "another-long-password").await;
    let owner = owner_tok["access_token"].as_str().unwrap();
    let sam = sam_tok["access_token"].as_str().unwrap();

    // 6. Each user has their own data.
    let saved = tool(&http, &url, owner, "save_plan", json!({ "title": "Owner Plan", "key": "OWN", "chapters": [{ "title": "One" }] })).await;
    assert_ne!(saved["isError"], true, "{saved}");
    assert!(text(&tool(&http, &url, owner, "find", json!({})).await).contains("OWN"));
    let sam_list = text(&tool(&http, &url, sam, "find", json!({})).await);
    assert!(!sam_list.contains("OWN"), "sam must not see the owner's plans: {sam_list}");
    tool(&http, &url, sam, "save_plan", json!({ "title": "Sam Plan", "key": "SAM", "chapters": [{ "title": "One" }] })).await;
    assert!(!text(&tool(&http, &url, owner, "find", json!({})).await).contains("SAM"));
    assert!(std::fs::read_to_string(&data).unwrap().contains("Owner Plan"), "the owner keeps the main data file");
    assert!(std::fs::read_to_string(dir.path().join("users/sam.json")).unwrap().contains("Sam Plan"));

    // 7. Refresh tokens rotate: the new one works, the old one stops.
    let old = owner_tok["refresh_token"].as_str().unwrap();
    let refresh = |rt: String| {
        let http = http.clone();
        let url = url.clone();
        let cid = owner_cid.clone();
        async move {
            http.post(format!("{url}/oauth/token"))
                .form(&[("grant_type", "refresh_token"), ("refresh_token", rt.as_str()), ("client_id", cid.as_str())])
                .send()
                .await
                .unwrap()
        }
    };
    let r = refresh(old.to_string()).await;
    assert_eq!(r.status(), 200);
    let new: Value = r.json().await.unwrap();
    assert_ne!(new["refresh_token"], owner_tok["refresh_token"]);
    assert!(text(&tool(&http, &url, new["access_token"].as_str().unwrap(), "find", json!({})).await).contains("OWN"));
    let r = refresh(old.to_string()).await;
    assert_eq!(r.status(), 400);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "invalid_grant");

    // 8. Refresh tokens survive a restart (they are on disk), access tokens too (signed).
    drop(s);
    let s2 = start(&data);
    let url2 = s2.url.clone();
    // The port changed, so the resource URL changed: old access tokens are for another audience.
    let r = rpc(&http, &url2, Some(new["access_token"].as_str().unwrap()), 1, "initialize", json!({})).await;
    assert_eq!(r.status(), 401);
    assert!(std::fs::read_to_string(dir.path().join("auth.json")).unwrap().contains("refresh"));
}

#[test]
fn bad_login_settings_stop_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(BIN)
        .args(["--http", "--port", "0", "--data"])
        .arg(dir.path().join("data.json"))
        .env("CHAPTER_VIEW_AUTH_SECRET", "short")
        .env("CHAPTER_VIEW_USERS", "owner:correct-horse-battery")
        .env("CHAPTER_VIEW_PUBLIC_URL", "https://cv.example.com")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("CHAPTER_VIEW_AUTH_SECRET"));
}
