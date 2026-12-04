//! Wire-level tests against the real binary: JSON-RPC over stdio and Streamable HTTP.
//! These use raw messages, the same way Claude Desktop and ChatGPT talk to the server.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_chapter-view");
const UI_URI: &str = "ui://chapter-view/app.html";

struct StdioClient {
    child: Child,
    stdin: ChildStdin,
    out: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl StdioClient {
    fn start(data: &std::path::Path) -> Self {
        let mut child = Command::new(BIN).arg("--data").arg(data).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Self { child, stdin, out, next: 1 }
    }
    fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert!(self.out.read_line(&mut line).unwrap() > 0, "server closed stdout");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == json!(id) {
                return v;
            }
        }
    }
    fn tool(&mut self, name: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({ "name": name, "arguments": args }));
        assert!(r.get("error").is_none(), "{name}: {r}");
        r["result"].clone()
    }
}

impl Drop for StdioClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn check_listing(tools: &Value) {
    let tools = tools["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let model: Vec<&str> = tools.iter().filter(|t| t["_meta"]["ui"]["visibility"] != json!(["app"])).map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(model, ["open", "save_plan", "update_progress", "update_tickets", "save_micro_app", "export", "find", "delete"], "8 tools for the model");
    for n in ["ui_view", "ui_update_micro_app", "ui_backup"] {
        assert!(names.contains(&n), "missing app-only tool {n}");
    }
    assert!(!names.contains(&"create_plan"), "old names are not listed");
    let open = tools.iter().find(|t| t["name"] == "open").unwrap();
    assert_eq!(open["_meta"]["ui"]["resourceUri"], UI_URI);
    assert_eq!(open["_meta"]["openai/outputTemplate"], UI_URI);
    assert_eq!(open["_meta"]["openai/ui"]["entrypoints"][0]["type"], "global", "open is a global entry point");
    assert_eq!(open["annotations"]["readOnlyHint"], true);
    assert!(open["inputSchema"]["required"].as_array().unwrap().is_empty(), "entry point: all inputs optional");
    assert_eq!(open["inputSchema"]["properties"]["chapter"]["type"], json!(["integer", "string"]));
    let save = tools.iter().find(|t| t["name"] == "save_plan").unwrap();
    assert!(save["_meta"].get("openai/ui").is_none());
    let ui_view = tools.iter().find(|t| t["name"] == "ui_view").unwrap();
    assert_eq!(ui_view["_meta"]["ui"]["visibility"], json!(["app"]));
    let del = tools.iter().find(|t| t["name"] == "delete").unwrap();
    assert_eq!(del["annotations"]["destructiveHint"], true);
    assert!(del.get("_meta").is_none());
}

#[test]
fn stdio_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = StdioClient::start(&dir.path().join("data.json"));

    // Claude Desktop style handshake, with the MCP Apps extension.
    let init = c.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": { "extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } } },
            "clientInfo": { "name": "test-host", "version": "1.0.0" }
        }),
    );
    let res = &init["result"];
    assert_eq!(res["protocolVersion"], "2025-06-18", "{init}");
    assert_eq!(res["serverInfo"]["name"], "chapter-view");
    assert!(res["instructions"].as_str().unwrap().contains("save_micro_app"));
    assert!(res["capabilities"]["tools"].is_object() && res["capabilities"]["resources"].is_object());
    c.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));

    check_listing(&c.request("tools/list", json!({}))["result"]);

    let res = c.request("resources/list", json!({}));
    let r0 = &res["result"]["resources"][0];
    assert_eq!(r0["uri"], UI_URI);
    assert_eq!(r0["mimeType"], "text/html;profile=mcp-app");

    let read = c.request("resources/read", json!({ "uri": UI_URI }));
    let content = &read["result"]["contents"][0];
    assert_eq!(content["mimeType"], "text/html;profile=mcp-app");
    assert_eq!(content["_meta"]["ui"]["preferredDisplayMode"], "fullscreen");
    assert!(content["_meta"]["ui"]["csp"]["resourceDomains"].as_array().unwrap().iter().any(|d| d == "https://esm.sh"));
    let html = content["text"].as_str().unwrap();
    assert!(html.len() > 10_000 && html.contains("<div id=\"root\">"), "UI bundle is embedded");
    assert!(!html.contains("<script type=\"module\" src="), "UI bundle must be a single inlined file");

    let missing = c.request("resources/read", json!({ "uri": "ui://nope" }));
    assert!(missing.get("error").is_some());

    // A tool flow.
    let r =
        c.tool("save_plan", json!({ "source": "## A\n- one\n- two\n## B\n- three", "title": "Stdio Plan", "kind": "project", "createTickets": "sections" }));
    assert_eq!(r["structuredContent"]["view"], "plan");
    assert_eq!(r["structuredContent"]["plan"]["key"], "SP");
    let r = c.tool("update_tickets", json!({ "update": [{ "ticket": "SP-1", "status": "done" }] }));
    assert!(r["content"][0]["text"].as_str().unwrap().contains("is in Done"));
    let r = c.tool("open", json!({ "plan": "SP" }));
    assert_eq!(r["structuredContent"]["chapters"][0]["progress"]["done"], 1);

    // Tool errors come back as isError results, not protocol errors.
    let r = c.tool("open", json!({ "plan": "missing" }));
    assert_eq!(r["isError"], true);
    assert!(r["content"][0]["text"].as_str().unwrap().contains("No plan matches"));
    let r = c.tool("update_tickets", json!({ "update": [{ "ticket": "SP-99", "status": "done" }] }));
    assert_eq!(r["isError"], true);
    // An old tool name still works for a chat that has an old tool list.
    let r = c.tool("show_plan", json!({ "plan": "SP" }));
    assert_eq!(r["structuredContent"]["view"], "plan");

    // Data is on disk.
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(dir.path().join("data.json")).unwrap()).unwrap();
    assert_eq!(saved["plans"][0]["key"], "SP");
}

// ------------------------------------------------------------------ HTTP

struct HttpServer {
    child: Child,
    url: String,
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[allow(clippy::zombie_processes)] // killed in Drop
fn start_http(data: &std::path::Path) -> HttpServer {
    let port = free_port();
    let child =
        Command::new(BIN).args(["--http", "--port", &port.to_string(), "--data"]).arg(data).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let url = format!("http://127.0.0.1:{port}");
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return HttpServer { child, url };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("HTTP server did not start");
}

/// Parse a JSON or SSE response body into the JSON-RPC message with the given id.
fn parse_body(body: &str, id: u64) -> Value {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        return v;
    }
    for line in body.lines() {
        if let Some(data) = line.strip_prefix("data:") {
            if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                if v["id"] == json!(id) {
                    return v;
                }
            }
        }
    }
    panic!("no JSON-RPC response with id {id} in: {body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn http_session() {
    let dir = tempfile::tempdir().unwrap();
    let s = start_http(&dir.path().join("data.json"));
    let http = reqwest::Client::new();

    let health: Value = http.get(format!("{}/health", s.url)).send().await.unwrap().json().await.unwrap();
    assert_eq!(health["ok"], true);

    let post = |body: Value, session: Option<String>, origin: Option<&'static str>| {
        let mut req = http
            .post(format!("{}/mcp", s.url))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-06-18");
        if let Some(sid) = session {
            req = req.header("mcp-session-id", sid);
        }
        if let Some(o) = origin {
            req = req.header("origin", o);
        }
        req.body(body.to_string()).send()
    };

    let resp = post(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "chatgpt-like", "version": "1" } } }),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(resp.status().is_success(), "initialize status {}", resp.status());
    let sid = resp.headers().get("mcp-session-id").map(|h| h.to_str().unwrap().to_string());
    let init = parse_body(&resp.text().await.unwrap(), 1);
    assert_eq!(init["result"]["serverInfo"]["name"], "chapter-view");

    post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), sid.clone(), None).await.unwrap();

    let resp = post(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }), sid.clone(), None).await.unwrap();
    check_listing(&parse_body(&resp.text().await.unwrap(), 2)["result"]);

    let resp = post(
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "save_micro_app", "arguments": { "title": "Flashcards", "content": "## Q\nA" } } }),
        sid.clone(),
        None,
    )
    .await
    .unwrap();
    let r = parse_body(&resp.text().await.unwrap(), 3);
    assert_eq!(r["result"]["structuredContent"]["app"]["format"], "markdown");

    // Stateless: after a redeploy Claude may send an old session id and no new initialize.
    // That must still work.
    let resp = post(
        json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "find", "arguments": {} } }),
        Some("stale-session-from-before-a-redeploy".into()),
        None,
    )
    .await
    .unwrap();
    assert!(resp.status().is_success(), "stale session id must not fail: {}", resp.status());
    let r = parse_body(&resp.text().await.unwrap(), 9);
    assert!(r.get("result").is_some(), "tools/call without initialize: {r}");

    // A web page on another origin must be rejected (DNS-rebinding / CSRF protection).
    let resp = post(json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list", "params": {} }), sid.clone(), Some("https://evil.example")).await.unwrap();
    assert_eq!(resp.status().as_u16(), 403, "foreign Origin must be rejected");

    // A foreign Host header must be rejected too.
    let resp = http
        .post(format!("{}/mcp", s.url))
        .header("host", "attacker.example")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(json!({ "jsonrpc": "2.0", "id": 5, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "x", "version": "1" } } }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403, "foreign Host must be rejected");
}
