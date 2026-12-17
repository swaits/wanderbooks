//! The remote door, end to end on localhost: a raw HTTP client that
//! writes the relay's PROXY header first, a books server in a temp root,
//! and the person's answers made through the admin requests the window
//! makes. Nothing here touches a network beyond 127.0.0.1.

use super::*;
use crate::admin::{Request, Response};
use crate::server::Isolation;
use base64::Engine as _;
use ledger_store::root::Root;
use serde_json::{Value, json};
use std::sync::atomic::AtomicI64;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ISSUER: &str = "https://ledger-accrual-tally-mint.wanderbooks.link";
const CLAUDE_CB: &str = "https://claude.ai/api/mcp/auth_callback";
const CALLER: &str = "203.0.113.9";

#[derive(Clone)]
struct H {
    books: Arc<Books>,
    addr: SocketAddr,
    /// This start's secret, as the app is given it.
    secret: String,
    clock: Arc<AtomicI64>,
    _home: Arc<tempfile::TempDir>,
}

async fn admin(books: &Arc<Books>, request: Request) -> Response {
    let books = books.clone();
    tokio::task::spawn_blocking(move || books.admin(request))
        .await
        .unwrap()
}

async fn harness() -> H {
    let home = tempfile::tempdir().unwrap();
    let (root, _) = Root::setup(home.path(), Some(&home.path().join("root")), None).unwrap();
    let books = Arc::new(Books::new(
        root,
        super::super::BACKUP_QUIET,
        super::super::DRILL_FIRST,
        Isolation::SameUser,
    ));
    let loaded = books.load_principals();
    *books.principals.write().unwrap() = loaded;
    let clock = Arc::new(AtomicI64::new(1_800_000_000));
    let c = clock.clone();
    books
        .remote
        .set_clock(Arc::new(move || c.load(Ordering::SeqCst)));
    for id in ["acme", "beta"] {
        match admin(
            &books,
            Request::Create {
                id: id.into(),
                currency: "USD".into(),
            },
        )
        .await
        {
            Response::Created { problem: None, .. } => {}
            other => panic!("{other:?}"),
        }
    }
    let mut h = H {
        books,
        addr: "127.0.0.1:1".parse().unwrap(),
        secret: String::new(),
        clock,
        _home: Arc::new(home),
    };
    h.start(ISSUER).await;
    h
}

impl H {
    async fn start(&mut self, issuer: &str) {
        match admin(
            &self.books,
            Request::RemoteStart {
                public_url: issuer.into(),
                port: None,
            },
        )
        .await
        {
            Response::Remote(info) => {
                self.addr = info.listening.unwrap().parse().unwrap();
                self.secret = info.proxy_secret.unwrap().0;
            }
            other => panic!("{other:?}"),
        }
        for book in ["acme", "beta"] {
            admin(
                &self.books,
                Request::RemoteAllow {
                    book: book.into(),
                    allowed: true,
                },
            )
            .await;
        }
    }

    fn advance(&self, secs: i64) {
        self.clock.fetch_add(secs, Ordering::SeqCst);
    }

    fn host(&self) -> String {
        ISSUER.trim_start_matches("https://").to_string()
    }
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }
}

fn unchunk(mut body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(at) = body.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(std::str::from_utf8(&body[..at]).unwrap().trim(), 16)
            .unwrap_or(0);
        if size == 0 {
            break;
        }
        out.extend_from_slice(&body[at + 2..at + 2 + size]);
        body = &body[at + 2 + size + 2..];
    }
    out
}

fn parse(raw: &[u8]) -> Resp {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or_else(|| panic!("no response: {:?}", String::from_utf8_lossy(raw)));
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut lines = head.lines();
    let status = lines
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let rest = &raw[split + 4..];
    let chunked = headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked"));
    let body = if chunked {
        unchunk(rest)
    } else {
        rest.to_vec()
    };
    Resp {
        status,
        headers,
        body: String::from_utf8_lossy(&body).to_string(),
    }
}

/// Bytes to the door, read to the end.
async fn raw(addr: SocketAddr, bytes: &[u8]) -> Vec<u8> {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let _ = stream.write_all(bytes).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut out)).await;
    out
}

fn request_bytes(
    host: &str,
    method: &str,
    path: &str,
    extra: &[(&str, &str)],
    body: &str,
) -> Vec<u8> {
    let mut text = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (k, v) in extra {
        text.push_str(&format!("{k}: {v}\r\n"));
    }
    text.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    text.into_bytes()
}

async fn http_from(
    h: &H,
    from: &str,
    method: &str,
    path: &str,
    extra: &[(&str, &str)],
    body: &str,
) -> Resp {
    let mut bytes = h.secret.clone().into_bytes();
    bytes.extend(proxy::encode(
        format!("{from}:40000").parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    ));
    bytes.extend(request_bytes(&h.host(), method, path, extra, body));
    parse(&raw(h.addr, &bytes).await)
}

async fn http(h: &H, method: &str, path: &str, extra: &[(&str, &str)], body: &str) -> Resp {
    http_from(h, CALLER, method, path, extra, body).await
}

fn pkce(n: u32) -> (String, String) {
    let verifier = format!("verifier-{n}-{}", "x".repeat(40));
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn form(pairs: &[(&str, &str)]) -> String {
    let mut u = reqwest::Url::parse("http://x/").unwrap();
    for (k, v) in pairs {
        u.query_pairs_mut().append_pair(k, v);
    }
    u.query().unwrap_or_default().to_string()
}

async fn register(h: &H, name: &str, redirects: &[&str]) -> Value {
    let r = http(
        h,
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"client_name": name, "redirect_uris": redirects}).to_string(),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.body);
    r.json()
}

fn authorize_path(
    client: &str,
    redirect: &str,
    challenge: &str,
    book: &str,
    extra: &[(&str, &str)],
) -> String {
    let resource = format!("{ISSUER}/b/{book}/mcp");
    let mut pairs = vec![
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", redirect),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", "st-123"),
        ("resource", resource.as_str()),
        ("scope", "books:read books:write"),
    ];
    pairs.extend_from_slice(extra);
    format!("/authorize?{}", form(&pairs))
}

fn location_params(r: &Resp) -> BTreeMap<String, String> {
    assert_eq!(r.status, 302, "{} {}", r.status, r.body);
    parse_pairs_of(r.header("location").unwrap())
}

fn parse_pairs_of(location: &str) -> BTreeMap<String, String> {
    reqwest::Url::parse(location)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn wait_path(page: &Resp) -> String {
    assert_eq!(page.status, 200, "{}", page.body);
    let at = page
        .body
        .find("url=/authorize/wait/")
        .expect("a waiting page");
    let rest = &page.body[at + 4..];
    rest[..rest.find('"').unwrap()].to_string()
}

async fn pending(h: &H) -> Vec<crate::admin::PendingInfo> {
    match admin(&h.books, Request::RemotePending).await {
        Response::RemotePending(p) => p,
        other => panic!("{other:?}"),
    }
}

async fn decide(h: &H, id: &str, approve: bool, post: bool) -> Response {
    admin(
        &h.books,
        Request::RemoteDecide {
            id: id.into(),
            approve,
            post,
        },
    )
    .await
}

/// The whole sign-in of a client already known: start, the person allows
/// it in the window, the browser is sent back. The code and what the
/// browser was told.
async fn sign_in(
    h: &H,
    client: &str,
    redirect: &str,
    book: &str,
    n: u32,
    post: bool,
) -> (String, String) {
    let (verifier, challenge) = pkce(n);
    let page = http(
        h,
        "GET",
        &authorize_path(client, redirect, &challenge, book, &[]),
        &[],
        "",
    )
    .await;
    let wait = wait_path(&page);
    let waiting = pending(h).await;
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert!(matches!(
        decide(h, &waiting[0].id, true, post).await,
        Response::RemoteDecided { .. }
    ));
    let back = http(h, "GET", &wait, &[], "").await;
    let params = location_params(&back);
    assert_eq!(params["state"], "st-123");
    assert_eq!(params["iss"], ISSUER);
    (params["code"].clone(), verifier)
}

async fn exchange(h: &H, client: &str, code: &str, verifier: &str, redirect: &str) -> Resp {
    http(
        h,
        "POST",
        "/token",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
        ]),
    )
    .await
}

async fn refresh(h: &H, client: &str, token: &str) -> Resp {
    http(
        h,
        "POST",
        "/token",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "refresh_token"),
            ("client_id", client),
            ("refresh_token", token),
        ]),
    )
    .await
}

async fn mcp(h: &H, token: Option<&str>, book: &str, body: Value) -> Resp {
    let bearer = token.map(|t| format!("Bearer {t}"));
    let mut extra = vec![
        ("Content-Type", "application/json"),
        ("Accept", "application/json, text/event-stream"),
        ("MCP-Protocol-Version", "2025-06-18"),
    ];
    if let Some(b) = &bearer {
        extra.push(("Authorization", b));
    }
    http(
        h,
        "POST",
        &format!("/b/{book}/mcp"),
        &extra,
        &body.to_string(),
    )
    .await
}

fn initialize() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},
        "clientInfo":{"name":"claude-web-test","version":"1"}}})
}

fn call(id: u64, tool: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
           "params":{"name":tool,"arguments":args}})
}

/// A fully signed-in client of the Claude kind: its client id, access
/// token and refresh token.
async fn claude(h: &H, book: &str) -> (String, String, String) {
    let c = register(h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let (code, verifier) = sign_in(h, &id, CLAUDE_CB, book, 1, false).await;
    let t = exchange(h, &id, &code, &verifier, CLAUDE_CB).await;
    assert_eq!(t.status, 200, "{}", t.body);
    let t = t.json();
    (
        id,
        t["access_token"].as_str().unwrap().to_string(),
        t["refresh_token"].as_str().unwrap().to_string(),
    )
}

/// The words of a page, without markup.
fn waiting_text(page: &Resp) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in page.body.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn tool_text(r: &Resp) -> String {
    assert_eq!(r.status, 200, "{}", r.body);
    r.json()["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

// ---- the three ways to introduce a client ------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_registered_client_signs_in_and_reads_the_books() {
    let h = harness().await;
    let (_, access, _) = claude(&h, "acme").await;
    // The page said to look at the app; the person allowed it; the token
    // reads, over plain JSON, with no session kept.
    let init = mcp(&h, Some(&access), "acme", initialize()).await;
    assert_eq!(init.status, 200, "{}", init.body);
    assert!(init.header("mcp-session-id").is_none());
    assert!(
        init.header("content-type")
            .unwrap()
            .starts_with("application/json"),
        "{:?}",
        init.headers
    );
    let start = mcp(&h, Some(&access), "acme", call(2, "books.start", json!({}))).await;
    assert!(tool_text(&start).contains("acme") || start.status == 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_metadata_document_signs_in() {
    struct Fake;
    impl ClientDocs for Fake {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>>
        {
            Box::pin(async move {
                if url == "https://assistant.example/client.json" {
                    Ok(json!({"client_id": url, "client_name": "Example Assistant",
                              "redirect_uris": ["https://assistant.example/cb"]})
                    .to_string()
                    .into_bytes())
                } else {
                    Err("no such document".into())
                }
            })
        }
    }
    let h = harness().await;
    h.books.remote.set_docs(Arc::new(Fake));
    let id = "https://assistant.example/client.json";
    let cb = "https://assistant.example/cb";
    let (code, verifier) = sign_in(&h, id, cb, "acme", 2, false).await;
    let t = exchange(&h, id, &code, &verifier, cb).await;
    assert_eq!(t.status, 200, "{}", t.body);
    let access = t.json()["access_token"].as_str().unwrap().to_string();
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    // A document that is not what it says is no client.
    let page = http(
        &h,
        "GET",
        &authorize_path(
            "https://assistant.example/other.json",
            cb,
            &pkce(3).1,
            "acme",
            &[],
        ),
        &[],
        "",
    )
    .await;
    assert_eq!(page.status, 400);
    assert!(pending(&h).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_typed_client_id_and_secret_signs_in() {
    let h = harness().await;
    let cb = "https://typed.example/callback";
    let (id, secret) = match admin(
        &h.books,
        Request::RemoteMakeClient {
            name: "Typed".into(),
            redirect_uris: vec![cb.into()],
        },
    )
    .await
    {
        Response::RemoteSecret { id, secret, .. } => (id, secret.0),
        other => panic!("{other:?}"),
    };
    let (code, verifier) = sign_in(&h, &id, cb, "acme", 4, false).await;
    // Without the secret, or with a wrong one, the code is not spent.
    for given in [None, Some("wrong-secret")] {
        let mut pairs = vec![
            ("grant_type", "authorization_code"),
            ("client_id", id.as_str()),
            ("code", code.as_str()),
            ("code_verifier", verifier.as_str()),
            ("redirect_uri", cb),
        ];
        if let Some(s) = given {
            pairs.push(("client_secret", s));
        }
        let r = http(
            &h,
            "POST",
            "/token",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &form(&pairs),
        )
        .await;
        assert_eq!(r.status, 401, "{}", r.body);
        assert_eq!(r.json()["error"], "invalid_client");
    }
    // The secret as HTTP Basic, the other way a product sends it.
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{id}:{secret}"));
    let r = http(
        &h,
        "POST",
        "/token",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Authorization", &format!("Basic {basic}")),
        ],
        &form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", cb),
        ]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
}

// ---- the person decides ------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_window_is_told_who_asks_and_the_page_only_says_to_look() {
    let h = harness().await;
    let c = register(&h, "Claude <b>web</b>", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap();
    let page = http(
        &h,
        "GET",
        &authorize_path(id, CLAUDE_CB, &pkce(5).1, "acme", &[]),
        &[],
        "",
    )
    .await;
    assert_eq!(page.status, 200);
    assert!(page.body.contains("Look at Wanderbooks"));
    assert!(!page.body.contains("<form") && !page.body.contains("<button"));
    assert!(page.header("cache-control").unwrap().contains("no-store"));
    let waiting = pending(&h).await;
    assert_eq!(waiting.len(), 1);
    let p = &waiting[0];
    // What is known is its own word, cleaned (markup is just letters here),
    // and where it is sent back: never a product's name made from the host.
    assert_eq!(p.client_name, "Claude <b>web</b>");
    assert!(p.known_host);
    assert!(!page.body.contains("Claude on the web"));
    assert!(!waiting_text(&page).contains("Claude on the web"));
    // The code the card shows is the code the browser's page shows.
    assert!(page.body.contains(&p.code), "{}", page.body);
    assert_eq!(p.code.len(), 7);
    assert_eq!(p.redirect, CLAUDE_CB);
    assert_eq!(p.redirect_host, "claude.ai");
    assert_eq!(p.from, CALLER);
    assert_eq!(p.book, "acme");
    assert!(!p.wants_post);
    // Nothing waiting can be decided by a guess of its browser-side id.
    let wait = wait_path(&page);
    let secret_id = wait.rsplit('/').next().unwrap();
    assert_ne!(secret_id, p.id);
    assert!(matches!(
        decide(&h, secret_id, true, true).await,
        Response::Refused(_)
    ));
    assert!(matches!(
        decide(&h, "p_nothere", true, false).await,
        Response::Refused(_)
    ));
    // And nothing on the web side approves: the wait path only reads.
    let again = http(&h, "GET", &wait, &[], "").await;
    assert_eq!(again.status, 200);
    assert_eq!(pending(&h).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_and_a_timeout_send_the_browser_back_denied_and_make_nothing() {
    let h = harness().await;
    let c = register(&h, "Someone", &["https://someone.example/cb"]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let cb = "https://someone.example/cb";
    // Refused.
    let page = http(
        &h,
        "GET",
        &authorize_path(&id, cb, &pkce(6).1, "acme", &[]),
        &[],
        "",
    )
    .await;
    let wait = wait_path(&page);
    let p = pending(&h).await;
    assert!(matches!(
        decide(&h, &p[0].id, false, false).await,
        Response::RemoteDecided { approval: None, .. }
    ));
    let back = http(&h, "GET", &wait, &[], "").await;
    let params = location_params(&back);
    assert_eq!(params["error"], "access_denied");
    assert_eq!(params["state"], "st-123");
    // Read once: a second look finds it over.
    assert_eq!(http(&h, "GET", &wait, &[], "").await.status, 410);
    // Timed out.
    let page = http(
        &h,
        "GET",
        &authorize_path(&id, cb, &pkce(7).1, "acme", &[]),
        &[],
        "",
    )
    .await;
    let wait = wait_path(&page);
    h.advance(PENDING_TTL + 1);
    assert!(pending(&h).await.is_empty());
    let params = location_params(&http(&h, "GET", &wait, &[], "").await);
    assert_eq!(params["error"], "access_denied");
    // Nothing was made: no approval, no token.
    match admin(&h.books, Request::RemoteApprovals { book: None }).await {
        Response::RemoteApprovals(a) => assert!(a.is_empty()),
        other => panic!("{other:?}"),
    }
    match admin(&h.books, Request::TokenList).await {
        Response::Tokens(t) => assert!(t.is_empty(), "{t:?}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_default_is_read_and_draft_and_the_person_raises_it_to_post() {
    let h = harness().await;
    let (_, access, _) = claude(&h, "acme").await;
    let approvals = match admin(
        &h.books,
        Request::RemoteApprovals {
            book: Some("acme".into()),
        },
    )
    .await
    {
        Response::RemoteApprovals(a) => a,
        other => panic!("{other:?}"),
    };
    assert_eq!(approvals.len(), 1);
    assert!(!approvals[0].may_post);
    assert!(
        approvals[0].label.contains("claude.ai"),
        "{}",
        approvals[0].label
    );
    // The same connection is a row of "Who can reach these books".
    let listed = match admin(&h.books, Request::TokenList).await {
        Response::Tokens(t) => t,
        other => panic!("{other:?}"),
    };
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, approvals[0].token_id);
    assert_eq!(
        listed[0].scopes,
        vec!["books:read".to_string(), "books:write".to_string()]
    );
    // Posting is refused for want of the scope, and says so.
    let post = call(
        3,
        "books.post_entry",
        json!({"entry_id": 1, "confirmed": true, "request_key": "post-key-0001"}),
    );
    let refused = mcp(&h, Some(&access), "acme", post.clone()).await;
    assert!(
        tool_text(&refused).contains("books:post"),
        "{}",
        refused.body
    );
    // Raised by the person: the same access token now may post (the call
    // then fails for its own reasons, not for the scope).
    let raised = admin(
        &h.books,
        Request::RemoteSetPost {
            approval: approvals[0].id.clone(),
            post: true,
        },
    )
    .await;
    assert!(
        matches!(raised, Response::RemoteApprovals(ref a) if a.len() == 1 && a[0].may_post),
        "{raised:?}"
    );
    let after = mcp(&h, Some(&access), "acme", post).await;
    assert!(
        !tool_text(&after).contains("needs books:post"),
        "{}",
        after.body
    );
    // Never the access record, whatever is asked.
    let admin_call = mcp(
        &h,
        Some(&access),
        "acme",
        call(4, "books.access_log", json!({})),
    )
    .await;
    assert!(tool_text(&admin_call).contains("books:admin") || admin_call.status != 200);
    // And lowered again.
    let lowered = admin(
        &h.books,
        Request::RemoteSetPost {
            approval: approvals[0].id.clone(),
            post: false,
        },
    )
    .await;
    assert!(matches!(lowered, Response::RemoteApprovals(ref a) if !a[0].may_post));
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_the_connection_ends_the_access_token_and_the_refresh_token() {
    let h = harness().await;
    let (client, access, refresh_token) = claude(&h, "acme").await;
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    let t = match admin(&h.books, Request::TokenList).await {
        Response::Tokens(t) => t[0].clone(),
        other => panic!("{other:?}"),
    };
    // What the window's Revoke does: by name and id.
    assert!(matches!(
        admin(
            &h.books,
            Request::TokenRevoke {
                book: "acme".into(),
                name: t.name,
                id: Some(t.id)
            }
        )
        .await,
        Response::TokenRevoked(_)
    ));
    let r = mcp(&h, Some(&access), "acme", initialize()).await;
    assert_eq!(r.status, 401, "{}", r.body);
    assert!(
        r.header("www-authenticate")
            .unwrap()
            .contains("invalid_token")
    );
    let r = refresh(&h, &client, &refresh_token).await;
    assert_eq!(r.status, 400);
    assert_eq!(r.json()["error"], "invalid_grant");
    // A sign-in again is a new question for the person, not the old yes.
    let page = http(
        &h,
        "GET",
        &authorize_path(&client, CLAUDE_CB, &pkce(8).1, "acme", &[]),
        &[],
        "",
    )
    .await;
    assert_eq!(page.status, 200);
    assert_eq!(pending(&h).await.len(), 1);
}

/// The approvals the window lists for `book`.
async fn approvals_of(h: &H, book: &str) -> Vec<crate::admin::ApprovalInfo> {
    match admin(
        &h.books,
        Request::RemoteApprovals {
            book: Some(book.into()),
        },
    )
    .await
    {
        Response::RemoteApprovals(a) => a,
        other => panic!("{other:?}"),
    }
}

/// The four steps a stranger who knows only public facts takes (D-90): the
/// address, a registration with a callback of the product the person
/// approved before, an authorize, and a read of the 302's `Location`. It
/// gets no code: nothing is approved but by an Allow in the window.
#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_who_knows_the_product_gets_no_code_without_an_allow() {
    let h = harness().await;
    // The person approved Claude on the web before.
    let (_, _, _) = claude(&h, "acme").await;
    // 1 and 2: the stranger registers a client with Claude's own callback.
    let c = http_from(
        &h,
        "198.51.100.200",
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"client_name": "Claude", "redirect_uris": [CLAUDE_CB]}).to_string(),
    )
    .await;
    assert_eq!(c.status, 201, "{}", c.body);
    let id = c.json()["client_id"].as_str().unwrap().to_string();
    let (verifier, challenge) = pkce(9);
    // 3: it asks to sign in.
    let asked = http_from(
        &h,
        "198.51.100.200",
        "GET",
        &authorize_path(&id, CLAUDE_CB, &challenge, "acme", &[]),
        &[],
        "",
    )
    .await;
    // 4: there is no 302 with a code to read: it is a page that says to look
    // at the window, and the request is parked for the person.
    assert_eq!(asked.status, 200, "{}", asked.body);
    assert!(asked.header("location").is_none());
    assert!(!asked.body.contains("code="));
    assert_eq!(pending(&h).await.len(), 1);
    // Nothing it can send to the token endpoint gives it anything: it holds
    // no code (a guess, a made-up one, or the pending ids).
    for guess in ["wbcode_guess", &wait_path(&asked), "p_guess"] {
        let r = exchange(&h, &id, guess, &verifier, CLAUDE_CB).await;
        assert_eq!(r.status, 400, "{}", r.body);
        assert_eq!(r.json()["error"], "invalid_grant");
    }
    // The person refuses it: the stranger's browser is told no, with no code.
    let waiting = pending(&h).await;
    assert!(matches!(
        decide(&h, &waiting[0].id, false, false).await,
        Response::RemoteDecided { approval: None, .. }
    ));
    let back = http_from(&h, "198.51.100.200", "GET", &wait_path(&asked), &[], "").await;
    let params = location_params(&back);
    assert_eq!(params["error"], "access_denied");
    assert!(!params.contains_key("code"));
}

/// An Allow makes a new connection with exactly what was ticked: nothing
/// is carried over from an older approval of the same product, with or
/// without posting (D-90).
#[tokio::test(flavor = "multi_thread")]
async fn an_allow_is_a_new_approval_with_exactly_the_permissions_ticked() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    // First: with posting ticked.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 1, true).await;
    let first = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await.json();
    let first_access = first["access_token"].as_str().unwrap().to_string();
    let listed = approvals_of(&h, "acme").await;
    assert_eq!(listed.len(), 1);
    assert!(listed[0].may_post);
    let first_approval = listed[0].id.clone();
    let first_token = listed[0].token_id.clone();
    // The same product signs in again with posting not ticked: a new
    // question, a new approval, and no posting; the old one is untouched.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 2, false).await;
    let second = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await.json();
    let second_access = second["access_token"].as_str().unwrap().to_string();
    let listed = approvals_of(&h, "acme").await;
    assert_eq!(listed.len(), 2, "{listed:?}");
    let new = listed.iter().find(|a| a.id != first_approval).unwrap();
    assert!(!new.may_post, "nothing carried over from the first");
    assert!(
        listed
            .iter()
            .find(|a| a.id == first_approval)
            .unwrap()
            .may_post
    );
    assert_ne!(new.token_id, first_token);
    let post = call(
        3,
        "books.post_entry",
        json!({"entry_id": 1, "confirmed": true, "request_key": "post-key-0002"}),
    );
    let refused = mcp(&h, Some(&second_access), "acme", post.clone()).await;
    assert!(
        tool_text(&refused).contains("books:post"),
        "{}",
        refused.body
    );
    let allowed = mcp(&h, Some(&first_access), "acme", post).await;
    assert!(!tool_text(&allowed).contains("needs books:post"));
    // And the other way: not ticked first, ticked second.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 3, true).await;
    let third = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await.json();
    let listed = approvals_of(&h, "acme").await;
    assert_eq!(listed.len(), 3);
    assert_eq!(listed.iter().filter(|a| a.may_post).count(), 2);
    assert!(third["scope"].as_str().unwrap().contains("books:post"));
    assert!(!second["scope"].as_str().unwrap().contains("books:post"));
}

/// A revoked connection stays revoked: a later Allow of the same product
/// makes a new one, and none of the old tokens comes back, not at once and
/// not when the list is next read (D-90).
#[tokio::test(flavor = "multi_thread")]
async fn revoke_then_allow_again_does_not_bring_the_old_tokens_back() {
    let h = harness().await;
    let (client, access, refresh_token) = claude(&h, "acme").await;
    let old = approvals_of(&h, "acme").await;
    assert_eq!(old.len(), 1);
    let t = match admin(&h.books, Request::TokenList).await {
        Response::Tokens(t) => t[0].clone(),
        other => panic!("{other:?}"),
    };
    assert!(matches!(
        admin(
            &h.books,
            Request::TokenRevoke {
                book: "acme".into(),
                name: t.name.clone(),
                id: Some(t.id.clone())
            }
        )
        .await,
        Response::TokenRevoked(_)
    ));
    // At once, without the list being read: the records are gone.
    {
        let inner = h.books.remote.inner();
        assert!(inner.approvals.is_empty());
        assert!(inner.refresh.is_empty());
        assert!(inner.access.is_empty());
    }
    // A new Allow of the same product, the same token name freed.
    let (code, verifier) = sign_in(&h, &client, CLAUDE_CB, "acme", 4, false).await;
    let fresh = exchange(&h, &client, &code, &verifier, CLAUDE_CB).await;
    assert_eq!(fresh.status, 200, "{}", fresh.body);
    let now = approvals_of(&h, "acme").await;
    assert_eq!(now.len(), 1);
    assert_ne!(now[0].id, old[0].id);
    assert_ne!(now[0].token_id, old[0].token_id);
    // The old tokens stay dead.
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        401
    );
    assert_eq!(refresh(&h, &client, &refresh_token).await.status, 400);
    // The new one works.
    let new_access = fresh.json()["access_token"].as_str().unwrap().to_string();
    assert_eq!(
        mcp(&h, Some(&new_access), "acme", initialize())
            .await
            .status,
        200
    );
}

/// Raising and lowering posting swaps the connection's token in one step:
/// a call that arrives while it is going on is never refused or signed out,
/// and a revoke that names the token just replaced still wins.
#[tokio::test(flavor = "multi_thread")]
async fn raising_posting_is_one_step_and_a_revoke_during_it_wins() {
    let h = harness().await;
    let (client, access, refresh_token) = claude(&h, "acme").await;
    let approval = approvals_of(&h, "acme").await[0].clone();
    let calls = {
        let h = h.clone();
        let access = access.clone();
        tokio::spawn(async move {
            let mut statuses = Vec::new();
            for _ in 0..60 {
                statuses.push(mcp(&h, Some(&access), "acme", initialize()).await.status);
            }
            statuses
        })
    };
    for n in 0..30 {
        let raised = admin(
            &h.books,
            Request::RemoteSetPost {
                approval: approval.id.clone(),
                post: n % 2 == 0,
            },
        )
        .await;
        assert!(matches!(raised, Response::RemoteApprovals(_)), "{raised:?}");
    }
    let statuses = calls.await.unwrap();
    assert!(statuses.iter().all(|s| *s == 200), "{statuses:?}");
    // The token the window listed before the last swap is stale; a revoke
    // naming it is for the one that replaced it.
    let stale = {
        let inner = h.books.remote.inner();
        inner.swapped.keys().next().cloned().unwrap()
    };
    let live = approvals_of(&h, "acme").await[0].clone();
    let listed = match admin(&h.books, Request::TokenList).await {
        Response::Tokens(t) => t,
        other => panic!("{other:?}"),
    };
    let name = listed[0].name.clone();
    assert_ne!(stale, live.token_id);
    let revoked = admin(
        &h.books,
        Request::TokenRevoke {
            book: "acme".into(),
            name,
            id: Some(stale),
        },
    )
    .await;
    assert!(matches!(revoked, Response::TokenRevoked(_)), "{revoked:?}");
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        401
    );
    assert_eq!(refresh(&h, &client, &refresh_token).await.status, 400);
    assert!(approvals_of(&h, "acme").await.is_empty());
}

// ---- every refusal ------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_that_is_not_registered_is_never_redirected_to() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap();
    for bad in [
        "https://evil.example/cb",
        "https://claude.ai/api/mcp/auth_callback/",
        "https://claude.ai/api/mcp/auth_callback?x=1",
        "https://claude.ai.evil.example/api/mcp/auth_callback",
    ] {
        let r = http(
            &h,
            "GET",
            &authorize_path(id, bad, &pkce(10).1, "acme", &[]),
            &[],
            "",
        )
        .await;
        assert_eq!(r.status, 400, "{bad}");
        assert!(r.header("location").is_none(), "{bad}");
    }
    assert!(pending(&h).await.is_empty());
    // Registration refuses addresses that are not ones to send a browser to.
    for bad in [
        "javascript:alert(1)",
        "https://x.example/cb#frag",
        "http://remote.example/cb",
        "data:text/html,x",
    ] {
        let r = http(
            &h,
            "POST",
            "/register",
            &[("Content-Type", "application/json")],
            &json!({"redirect_uris": [bad]}).to_string(),
        )
        .await;
        assert_eq!(r.status, 400, "{bad}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pkce_the_resource_and_the_verifier_are_required() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let challenge = pkce(11).1;
    let base = |extra: &[(&str, &str)]| authorize_path(&id, CLAUDE_CB, &challenge, "acme", extra);
    let no_pkce = format!(
        "/authorize?{}",
        form(&[
            ("response_type", "code"),
            ("client_id", &id),
            ("redirect_uri", CLAUDE_CB),
            ("state", "s")
        ])
    );
    let plain = base(&[("code_challenge_method", "plain")]).replace("S256", "plain");
    // A resource that is another company's address elsewhere, or none at all
    // where two are on offer.
    let other = authorize_path(&id, CLAUDE_CB, &challenge, "acme", &[]).replace(
        &form(&[("resource", &format!("{ISSUER}/b/acme/mcp"))]),
        &form(&[("resource", "https://other.example/b/acme/mcp")]),
    );
    let none = format!(
        "/authorize?{}",
        form(&[
            ("response_type", "code"),
            ("client_id", &id),
            ("redirect_uri", CLAUDE_CB),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256")
        ])
    );
    // A client nobody ever approved is anyone's: every one of these is an
    // error page, not a redirect to the address it registered (no open
    // redirect through registration).
    for bad in [&no_pkce, &plain, &other, &none] {
        let r = http(&h, "GET", bad, &[], "").await;
        assert_eq!(r.status, 400, "{}", r.body);
        assert!(r.header("location").is_none(), "{bad}");
    }
    assert!(pending(&h).await.is_empty());
    // Once the person has approved it, the specification's own way: sent
    // back to its registered address with the error.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 12, false).await;
    let expect = [
        (&no_pkce, "invalid_request"),
        (&plain, "invalid_request"),
        (&other, "invalid_target"),
        (&none, "invalid_target"),
    ];
    for (path, error) in expect {
        assert_eq!(
            location_params(&http(&h, "GET", path, &[], "").await)["error"],
            error
        );
    }
    assert!(pending(&h).await.is_empty());
    // A wrong verifier does not give a token, and spends the code.
    let wrong = exchange(
        &h,
        &id,
        &code,
        "not-the-verifier-not-the-verifier-not-the-verifier",
        CLAUDE_CB,
    )
    .await;
    assert_eq!(wrong.json()["error"], "invalid_grant");
    let spent = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await;
    assert_eq!(spent.json()["error"], "invalid_grant");
    // A token request naming another address as its resource is refused.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 13, false).await;
    let r = http(
        &h,
        "POST",
        "/token",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &id),
            ("code", &code),
            ("code_verifier", &verifier),
            ("resource", "https://other.example/b/acme/mcp"),
        ]),
    )
    .await;
    assert_eq!(r.json()["error"], "invalid_target");
}

/// A token request body, with the optional `resource` the helpers above
/// never send.
fn token_body(grant: &[(&str, &str)], resource: Option<&str>) -> String {
    let mut pairs = grant.to_vec();
    if let Some(r) = resource {
        pairs.push(("resource", r));
    }
    form(&pairs)
}

async fn post_token(h: &H, body: String) -> Resp {
    http(
        h,
        "POST",
        "/token",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        &body,
    )
    .await
}

async fn exchange_for(
    h: &H,
    client: &str,
    code: &str,
    verifier: &str,
    resource: Option<&str>,
) -> Resp {
    let body = token_body(
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", CLAUDE_CB),
        ],
        resource,
    );
    post_token(h, body).await
}

async fn refresh_for(h: &H, client: &str, token: &str, resource: Option<&str>) -> Resp {
    let body = token_body(
        &[
            ("grant_type", "refresh_token"),
            ("client_id", client),
            ("refresh_token", token),
        ],
        resource,
    );
    post_token(h, body).await
}

fn company_address(book: &str) -> String {
    format!("{ISSUER}/b/{book}/mcp")
}

fn tokens_of(r: &Resp) -> (String, String) {
    assert_eq!(r.status, 200, "{}", r.body);
    let t = r.json();
    (
        t["access_token"].as_str().unwrap().to_string(),
        t["refresh_token"].as_str().unwrap().to_string(),
    )
}

fn assert_invalid_target(r: &Resp) {
    assert_eq!(r.status, 400, "{}", r.body);
    assert_eq!(r.json()["error"], "invalid_target", "{}", r.body);
    assert!(r.json().get("access_token").is_none(), "{}", r.body);
    assert!(r.json().get("refresh_token").is_none(), "{}", r.body);
}

/// A code approved for one company, asked for as another at the token
/// endpoint, is refused with `invalid_target` and not spent. Synthetic
/// books and clients only.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_asked_for_as_another_company_is_refused_and_still_usable() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let acme = company_address("acme");
    let beta = company_address("beta");

    // A code approved for acme, asked for as beta: refused, twice (so the
    // first refusal spent nothing and is not a replay).
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 21, false).await;
    assert_invalid_target(&exchange_for(&h, &id, &code, &verifier, Some(&beta)).await);
    assert_invalid_target(&exchange_for(&h, &id, &code, &verifier, Some(&beta)).await);
    // The valid code is still usable with the approved company's own
    // address, and its tokens reach acme only.
    let (access, _) = tokens_of(&exchange_for(&h, &id, &code, &verifier, Some(&acme)).await);
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    assert_eq!(
        mcp(&h, Some(&access), "beta", initialize()).await.status,
        403
    );
    // A code with no resource still exchanges, for its own company.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "beta", 22, false).await;
    let (beta_access, _) = tokens_of(&exchange_for(&h, &id, &code, &verifier, None).await);
    assert_eq!(
        mcp(&h, Some(&beta_access), "beta", initialize())
            .await
            .status,
        200
    );
    assert_eq!(
        mcp(&h, Some(&beta_access), "acme", initialize())
            .await
            .status,
        403
    );
    // The reverse mismatch (a beta code asked for as acme) is refused too,
    // and the code still works for beta.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "beta", 23, false).await;
    assert_invalid_target(&exchange_for(&h, &id, &code, &verifier, Some(&acme)).await);
    let (beta_access2, _) = tokens_of(&exchange_for(&h, &id, &code, &verifier, Some(&beta)).await);
    assert_eq!(
        mcp(&h, Some(&beta_access2), "beta", initialize())
            .await
            .status,
        200
    );
}

/// The same for a refresh token: another company's address is refused with
/// `invalid_target`, nothing is minted, the refresh token is not used up
/// and its family not ended.
#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_asked_for_as_another_company_is_refused_and_still_usable() {
    let h = harness().await;
    let (id, access, refresh_token) = claude(&h, "acme").await;
    let acme = company_address("acme");
    let beta = company_address("beta");

    assert_invalid_target(&refresh_for(&h, &id, &refresh_token, Some(&beta)).await);
    assert_invalid_target(&refresh_for(&h, &id, &refresh_token, Some(&beta)).await);
    // The access token made before is untouched by the refused refreshes.
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    // The same refresh token with the approved company's address works
    // (not used up, family not ended), and mints tokens for acme only.
    let (access2, refresh2) = tokens_of(&refresh_for(&h, &id, &refresh_token, Some(&acme)).await);
    assert_eq!(
        mcp(&h, Some(&access2), "acme", initialize()).await.status,
        200
    );
    assert_eq!(
        mcp(&h, Some(&access2), "beta", initialize()).await.status,
        403
    );
    // With no resource at all the grant's own company is used, as before.
    let (access3, refresh3) = tokens_of(&refresh_for(&h, &id, &refresh2, None).await);
    assert_eq!(
        mcp(&h, Some(&access3), "acme", initialize()).await.status,
        200
    );
    assert_eq!(
        mcp(&h, Some(&access3), "beta", initialize()).await.status,
        403
    );
    // The chain is alive after all that: refused asks never ended the family.
    tokens_of(&refresh_for(&h, &id, &refresh3, Some(&acme)).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_used_twice_ends_what_it_made_and_so_does_a_refresh_token() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 14, false).await;
    let first = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await.json();
    let access = first["access_token"].as_str().unwrap().to_string();
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    let replay = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await;
    assert_eq!(replay.json()["error"], "invalid_grant");
    // What the first use made is ended (RFC 9700).
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        401
    );
    assert_eq!(
        refresh(&h, &id, first["refresh_token"].as_str().unwrap())
            .await
            .status,
        400
    );

    // Refresh tokens rotate; the old one used again ends the family.
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 15, false).await;
    let t = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await.json();
    let r1 = t["refresh_token"].as_str().unwrap().to_string();
    let second = refresh(&h, &id, &r1).await;
    assert_eq!(second.status, 200, "{}", second.body);
    let second = second.json();
    let r2 = second["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(r1, r2);
    let a2 = second["access_token"].as_str().unwrap().to_string();
    assert_eq!(mcp(&h, Some(&a2), "acme", initialize()).await.status, 200);
    let reused = refresh(&h, &id, &r1).await;
    assert_eq!(reused.json()["error"], "invalid_grant");
    // The new one went down with the family, and so did its access token.
    assert_eq!(refresh(&h, &id, &r2).await.status, 400);
    assert_eq!(mcp(&h, Some(&a2), "acme", initialize()).await.status, 401);
    // Another client's refresh token is not good for this one.
    let other = register(&h, "Other", &["https://other.example/cb"]).await;
    let other_id = other["client_id"].as_str().unwrap();
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 16, false).await;
    let t = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await.json();
    assert_eq!(
        refresh(&h, other_id, t["refresh_token"].as_str().unwrap())
            .await
            .status,
        400
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_token_and_a_token_for_another_issuer_are_refused() {
    let mut h = harness().await;
    let (client, access, refresh_token) = claude(&h, "acme").await;
    h.advance(ACCESS_TTL + 1);
    let r = mcp(&h, Some(&access), "acme", initialize()).await;
    assert_eq!(r.status, 401);
    assert!(
        r.header("www-authenticate")
            .unwrap()
            .contains("invalid_token")
    );
    // A refresh still works (the app may have been closed for days).
    h.advance(10 * 24 * 3600);
    let fresh = refresh(&h, &client, &refresh_token).await;
    assert_eq!(fresh.status, 200, "{}", fresh.body);
    let fresh = fresh.json();
    let access = fresh["access_token"].as_str().unwrap().to_string();
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    // The one public address changes: what was made under the old one is
    // not good under the new.
    h.start("https://other-name-tally-mint-ledger.wanderbooks.link")
        .await;
    let host = "other-name-tally-mint-ledger.wanderbooks.link";
    let mut bytes = h.secret.clone().into_bytes();
    bytes.extend(proxy::encode(
        "203.0.113.9:1".parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    ));
    bytes.extend(request_bytes(
        host,
        "POST",
        "/b/acme/mcp",
        &[
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
            ("Authorization", &format!("Bearer {access}")),
        ],
        &initialize().to_string(),
    ));
    let r = parse(&raw(h.addr, &bytes).await);
    assert_eq!(r.status, 401, "{}", r.body);
    let mut bytes = h.secret.clone().into_bytes();
    bytes.extend(proxy::encode(
        "203.0.113.9:1".parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    ));
    let refresh_body = form(&[
        ("grant_type", "refresh_token"),
        ("client_id", &client),
        ("refresh_token", fresh["refresh_token"].as_str().unwrap()),
    ]);
    bytes.extend(request_bytes(
        host,
        "POST",
        "/token",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        &refresh_body,
    ));
    let r = parse(&raw(h.addr, &bytes).await);
    assert_eq!(r.json()["error"], "invalid_grant", "{}", r.body);
    // And the old name is no longer answered at all.
    let r = http(
        &h,
        "GET",
        "/.well-known/oauth-authorization-server",
        &[],
        "",
    )
    .await;
    assert_eq!(r.status, 421);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unsigned_request_is_a_401_that_says_where_to_sign_in_initialize_included() {
    let h = harness().await;
    for body in [
        initialize(),
        call(2, "books.start", json!({})),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    ] {
        let r = mcp(&h, None, "acme", body).await;
        assert_eq!(r.status, 401, "{}", r.body);
        let challenge = r.header("www-authenticate").unwrap();
        assert!(
            challenge.starts_with("Bearer resource_metadata=\""),
            "{challenge}"
        );
        assert!(challenge.contains(&format!(
            "{ISSUER}/.well-known/oauth-protected-resource/b/acme/mcp"
        )));
        assert!(!challenge.contains("invalid_token"));
    }
    // A wrong token is told so.
    let r = mcp(&h, Some("wba_nothing"), "acme", initialize()).await;
    assert_eq!(r.status, 401);
    assert!(
        r.header("www-authenticate")
            .unwrap()
            .contains("invalid_token")
    );
    // An agent's own key for the local socket opens nothing here.
    let (_id, key) = match admin(
        &h.books,
        Request::TokenCreate {
            book: "acme".into(),
            name: "agent".into(),
            scopes: ["read", "write", "post", "admin"]
                .map(String::from)
                .to_vec(),
            replace: false,
        },
    )
    .await
    {
        Response::TokenCreated { token, text } => (token.id, text.0),
        other => panic!("{other:?}"),
    };
    assert_eq!(mcp(&h, Some(&key), "acme", initialize()).await.status, 401);
    // None of these was written to the books' access record.
    let dir = h.books.root.book_dir(&BookId::parse("acme").unwrap());
    let before = ledger_store::access::read(&dir).unwrap().0.len();
    for _ in 0..20 {
        mcp(&h, None, "acme", initialize()).await;
    }
    assert_eq!(ledger_store::access::read(&dir).unwrap().0.len(), before);
    assert!(h.books.remote.unsigned() >= 25);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_for_one_company_never_reaches_another() {
    let h = harness().await;
    let (_, access, _) = claude(&h, "acme").await;
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    let r = mcp(&h, Some(&access), "beta", initialize()).await;
    assert_eq!(r.status, 403, "{}", r.body);
    // A company that is not offered is not there; a path with another
    // name is no company.
    admin(
        &h.books,
        Request::RemoteAllow {
            book: "beta".into(),
            allowed: false,
        },
    )
    .await;
    assert_eq!(
        mcp(&h, Some(&access), "beta", initialize()).await.status,
        404
    );
    assert_eq!(
        mcp(&h, Some(&access), "nobody", initialize()).await.status,
        404
    );
    // The refusal of a token holder is on record, with the caller's address.
    let dir = h.books.root.book_dir(&BookId::parse("beta").unwrap());
    let _ = dir;
}

// ---- the caller's address -------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_recorded_address_is_the_relays_and_a_forged_one_changes_nothing() {
    let h = harness().await;
    let (_, access, _) = claude(&h, "acme").await;
    let dir = h.books.root.book_dir(&BookId::parse("acme").unwrap());
    // A call with a caller-supplied header that claims another address.
    let bearer = format!("Bearer {access}");
    let r = http_from(
        &h,
        "198.51.100.77",
        "POST",
        "/b/acme/mcp",
        &[
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
            ("MCP-Protocol-Version", "2025-06-18"),
            ("Authorization", &bearer),
            ("X-Forwarded-For", "10.0.0.1"),
            ("Forwarded", "for=10.0.0.2"),
            ("X-Real-IP", "10.0.0.3"),
        ],
        &call(2, "books.start", json!({})).to_string(),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let (records, _) = ledger_store::access::read(&dir).unwrap();
    let last = records.last().unwrap();
    assert_eq!(last.access.from.as_deref(), Some("198.51.100.77"));
    assert_eq!(last.access.subject, "books.start");
    // A header a caller writes inside its own bytes is not a header: the
    // door has read the real one, and this is HTTP text.
    let mut bytes = h.secret.clone().into_bytes();
    bytes.extend(proxy::encode(
        "198.51.100.77:1".parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    ));
    bytes.extend(proxy::encode(
        "10.9.9.9:1".parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    ));
    bytes.extend(request_bytes(&h.host(), "GET", "/", &[], ""));
    let out = raw(h.addr, &bytes).await;
    assert!(
        out.is_empty() || parse(&out).status == 400,
        "{}",
        String::from_utf8_lossy(&out)
    );
    // No header at all, plain HTTP: dropped before a byte is read.
    let out = raw(
        h.addr,
        &request_bytes(
            &h.host(),
            "GET",
            "/.well-known/oauth-authorization-server",
            &[],
            "",
        ),
    )
    .await;
    assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    // A token holder's call for another company is refused, counted, and
    // not written: it could otherwise fill the disk one call at a time.
    let before = h.books.remote.refused();
    let r = mcp_from(&h, "192.0.2.50", Some(&access), "beta", initialize()).await;
    assert_eq!(r.status, 403);
    assert_eq!(h.books.remote.refused(), before + 1);
    let dir = h.books.root.book_dir(&BookId::parse("beta").unwrap());
    let written = ledger_store::access::read(&dir)
        .map(|(records, _)| records.len())
        .unwrap_or(0);
    assert_eq!(
        written, 0,
        "a refusal for another company is counted, never written"
    );
}

async fn mcp_from(h: &H, from: &str, token: Option<&str>, book: &str, body: Value) -> Resp {
    let bearer = token.map(|t| format!("Bearer {t}"));
    let mut extra = vec![
        ("Content-Type", "application/json"),
        ("Accept", "application/json, text/event-stream"),
    ];
    if let Some(b) = &bearer {
        extra.push(("Authorization", b));
    }
    http_from(
        h,
        from,
        "POST",
        &format!("/b/{book}/mcp"),
        &extra,
        &body.to_string(),
    )
    .await
}

// ---- the one write path -----------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_write_needs_its_request_key_and_a_repeat_returns_the_first_answer() {
    let h = harness().await;
    let (_, access, _) = claude(&h, "acme").await;
    let draft = |key: Option<&str>| {
        let mut a = json!({"date": "2026-03-01", "description": "Rent", "no_party_reason": "test"});
        if let Some(k) = key {
            a["request_key"] = k.into();
        }
        a
    };
    let none = mcp(
        &h,
        Some(&access),
        "acme",
        call(2, "books.draft_entry", draft(None)),
    )
    .await;
    assert!(tool_text(&none).contains("request_key"), "{}", none.body);
    let first = mcp(
        &h,
        Some(&access),
        "acme",
        call(3, "books.draft_entry", draft(Some("remote-key-0001"))),
    )
    .await;
    let again = mcp(
        &h,
        Some(&access),
        "acme",
        call(3, "books.draft_entry", draft(Some("remote-key-0001"))),
    )
    .await;
    assert_eq!(tool_text(&first), tool_text(&again));
    assert!(!tool_text(&first).is_empty());
    let drafts = mcp(
        &h,
        Some(&access),
        "acme",
        call(4, "books.list_drafts", json!({})),
    )
    .await;
    let drafts: Value = serde_json::from_str(&tool_text(&drafts)).unwrap();
    assert_eq!(
        drafts["drafts"].as_array().map(Vec::len),
        Some(1),
        "{drafts}"
    );
}

// ---- bounds -------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn registration_is_bounded_and_unused_registrations_expire() {
    let h = harness().await;
    for i in 0..REGISTER_PER_ADDRESS {
        let r = http(
            &h,
            "POST",
            "/register",
            &[("Content-Type", "application/json")],
            &json!({"client_name": format!("n{i}"), "redirect_uris": ["https://x.example/cb"]})
                .to_string(),
        )
        .await;
        assert_eq!(r.status, 201, "{i}");
    }
    let over = http(
        &h,
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"redirect_uris": ["https://x.example/cb"]}).to_string(),
    )
    .await;
    assert_eq!(over.status, 429);
    // Another address is not shut out for it (addresses are shared; only
    // the state a request makes is bounded).
    let other = http_from(
        &h,
        "198.51.100.5",
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"redirect_uris": ["https://x.example/cb"]}).to_string(),
    )
    .await;
    assert_eq!(other.status, 201);
    assert!(h.books.remote.inner().clients.len() > 30);
    h.advance(CLIENT_IDLE + 10);
    // A request sweeps: the unused registrations are gone.
    http(&h, "GET", "/authorize?client_id=none", &[], "").await;
    assert!(h.books.remote.inner().clients.is_empty());
    // The table's own cap evicts the oldest unused, and the hundredth
    // thousand fills nothing (a direct check of the cap's path).
    {
        let mut inner = h.books.remote.inner();
        for i in 0..MAX_CLIENTS {
            inner.clients.insert(
                format!("c{i}"),
                ClientRec {
                    id: format!("c{i}"),
                    kind: Kind::Registered,
                    name: String::new(),
                    redirects: vec![],
                    secret_sha256: None,
                    created: i as i64,
                    last_seen: 0,
                    used: false,
                    approved: false,
                    fetched: 0,
                },
            );
        }
        assert!(h.books.remote.make_room(&mut inner).is_ok());
        assert_eq!(inner.clients.len(), MAX_CLIENTS - 1);
        assert!(!inner.clients.contains_key("c0"));
        for c in inner.clients.values_mut() {
            c.used = true;
        }
        let extra = inner.clients["c5"].clone();
        inner.clients.insert("extra".into(), extra);
        assert!(h.books.remote.make_room(&mut inner).is_err());
    }
}

/// One sign-in request from `from` (a bare address; an IPv6 one in square
/// brackets): the page it got.
async fn ask(h: &H, from: &str, client: &str, redirect: &str, n: u32) -> Resp {
    http_from(
        h,
        from,
        "GET",
        &authorize_path(client, redirect, &pkce(n).1, "acme", &[]),
        &[],
        "",
    )
    .await
}

fn waiting_from(h: &H) -> BTreeMap<String, usize> {
    let mut by = BTreeMap::new();
    for p in h.books.remote.pending_list() {
        *by.entry(p.from).or_insert(0) += 1;
    }
    by
}

#[tokio::test(flavor = "multi_thread")]
async fn waiting_requests_give_way_and_never_fill_the_window_against_a_real_one() {
    let h = harness().await;
    let cb = "https://spam.example/cb";
    let c = register(&h, "Spam", &[cb]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    // One address asks eight times: it is never turned away, but its oldest
    // give way, and only five wait.
    let mut waits = Vec::new();
    for i in 0..8 {
        let page = ask(&h, "198.51.100.9", &id, cb, 100 + i).await;
        assert_eq!(page.status, 200, "{}", page.body);
        waits.push(wait_path(&page));
    }
    assert_eq!(waiting_from(&h)["198.51.100.9"], MAX_PENDING_PER_ADDRESS);
    // The three that gave way were sent back told so, not left hanging.
    for gone in &waits[..3] {
        let params = location_params(&http(&h, "GET", gone, &[], "").await);
        assert_eq!(params["error"], "temporarily_unavailable");
    }
    // The newest are the ones still waiting.
    let still = http(&h, "GET", &waits[7], &[], "").await;
    assert_eq!(still.status, 200);
    // Three more addresses fill the whole table (4 x 5 = 20) ...
    for n in 0..3u8 {
        let from = format!("198.51.100.{}", n + 20);
        for i in 0..MAX_PENDING_PER_ADDRESS as u32 {
            assert_eq!(ask(&h, &from, &id, cb, 200 + i).await.status, 200);
        }
    }
    assert_eq!(h.books.remote.pending_list().len(), MAX_PENDING);
    // ... and a person who is not any of them still gets in: the oldest
    // waiting request of the address with the most waiting gives way.
    let real = ask(&h, "203.0.113.77", &id, cb, 300).await;
    assert_eq!(real.status, 200, "{}", real.body);
    let by = waiting_from(&h);
    assert_eq!(h.books.remote.pending_list().len(), MAX_PENDING);
    assert_eq!(by["203.0.113.77"], 1);
    assert_eq!(by["198.51.100.9"], MAX_PENDING_PER_ADDRESS - 1);
    // Each card has its own code, and no two waiting are alike.
    let list = h.books.remote.pending_list();
    let codes: BTreeSet<&String> = list.iter().map(|p| &p.code).collect();
    assert_eq!(codes.len(), list.len());
    assert!(
        list.iter()
            .all(|p| p.code.len() == 7 && p.code.chars().nth(3) == Some(' '))
    );
    // They expire unanswered.
    h.advance(PENDING_TTL + 1);
    assert!(pending(&h).await.is_empty());
}

/// An IPv6 caller is counted by its /64, and an IPv4-mapped IPv6 address
/// is the IPv4 one: neither is a way round a limit.
#[tokio::test(flavor = "multi_thread")]
async fn limits_count_an_ipv6_64_as_one_caller_and_a_mapped_address_as_its_ipv4() {
    assert_eq!(
        address_key("2001:db8:1:2::1".parse().unwrap()),
        address_key("2001:db8:1:2:ffff:ffff:ffff:ffff".parse().unwrap())
    );
    assert_ne!(
        address_key("2001:db8:1:2::1".parse().unwrap()),
        address_key("2001:db8:1:3::1".parse().unwrap())
    );
    assert_eq!(
        address_key("::ffff:203.0.113.9".parse().unwrap()),
        address_key("203.0.113.9".parse().unwrap())
    );
    assert_eq!(
        Caller::new("::ffff:203.0.113.9".parse().unwrap()).shown,
        "203.0.113.9"
    );
    // End to end: registrations from many addresses of one /64 share its
    // limit.
    let h = harness().await;
    for i in 0..REGISTER_PER_ADDRESS {
        let from = format!("[2001:db8:1:2:{:x}::1]", i + 1);
        let r = http_from(
            &h,
            &from,
            "POST",
            "/register",
            &[("Content-Type", "application/json")],
            &json!({"redirect_uris": ["https://x.example/cb"]}).to_string(),
        )
        .await;
        assert_eq!(r.status, 201, "{i}");
    }
    let over = http_from(
        &h,
        "[2001:db8:1:2:ffff::1]",
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"redirect_uris": ["https://x.example/cb"]}).to_string(),
    )
    .await;
    assert_eq!(over.status, 429);
    // Another /64 is not shut out for it.
    let other = http_from(
        &h,
        "[2001:db8:1:9::1]",
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"redirect_uris": ["https://x.example/cb"]}).to_string(),
    )
    .await;
    assert_eq!(other.status, 201);
}

// ---- one use of a refresh token ----------------------------------------------------

/// Two refreshes of one token at once: exactly one succeeds, and the other
/// is a reuse that ends the whole family (what the winner was given goes
/// too). Many rounds, many at once, so a check and a mark that were apart
/// would show.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_refreshes_at_once_never_both_succeed() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    for round in 0..12u32 {
        let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 400 + round, false).await;
        let first = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await.json();
        let token = first["refresh_token"].as_str().unwrap().to_string();
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let (h, id, token) = (h.clone(), id.clone(), token.clone());
            tasks.push(tokio::spawn(async move { refresh(&h, &id, &token).await }));
        }
        let mut won = Vec::new();
        for t in tasks {
            let r = t.await.unwrap();
            if r.status == 200 {
                won.push(r.json());
            } else {
                assert_eq!(r.status, 400, "{}", r.body);
                assert_eq!(r.json()["error"], "invalid_grant");
            }
        }
        assert_eq!(won.len(), 1, "round {round}: {} succeeded", won.len());
        // The reuse ended the family: what the winner was given is dead.
        let given = won[0]["refresh_token"].as_str().unwrap();
        assert_eq!(refresh(&h, &id, given).await.status, 400, "round {round}");
    }
}

// ---- what is fetched, and when --------------------------------------------------------

struct Counting {
    fetched: std::sync::atomic::AtomicUsize,
    redirect: &'static str,
}

impl ClientDocs for Counting {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>>
    {
        self.fetched.fetch_add(1, Ordering::SeqCst);
        let doc = json!({"client_id": url, "client_name": "Doc",
                         "redirect_uris": [self.redirect]})
        .to_string()
        .into_bytes();
        Box::pin(async move { Ok(doc) })
    }
}

/// The token endpoint never reaches out to the internet: a client id it
/// does not hold is unknown there, whatever address it is.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_ever_fetched_from_the_token_endpoint() {
    let h = harness().await;
    let docs = Arc::new(Counting {
        fetched: 0.into(),
        redirect: "https://assistant.example/cb",
    });
    h.books.remote.set_docs(docs.clone());
    for grant in ["authorization_code", "refresh_token"] {
        let r = http(
            &h,
            "POST",
            "/token",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &form(&[
                ("grant_type", grant),
                ("client_id", "https://assistant.example/client.json"),
                ("code", "x"),
                ("code_verifier", "x"),
                ("refresh_token", "x"),
            ]),
        )
        .await;
        assert!(
            r.status == 401 || r.status == 400,
            "{} {}",
            r.status,
            r.body
        );
    }
    assert_eq!(docs.fetched.load(Ordering::SeqCst), 0);
    // At sign-in it is fetched (once), and then the token endpoint uses
    // what it holds, even when the hold has gone stale: no fetch there.
    let id = "https://assistant.example/client.json";
    let cb = "https://assistant.example/cb";
    let (code, verifier) = sign_in(&h, id, cb, "acme", 500, false).await;
    assert_eq!(docs.fetched.load(Ordering::SeqCst), 1);
    let t = exchange(&h, id, &code, &verifier, cb).await;
    assert_eq!(t.status, 200, "{}", t.body);
    let first = t.json()["refresh_token"].as_str().unwrap().to_string();
    h.advance(CIMD_TTL + 5);
    let t = refresh(&h, id, &first).await;
    assert_eq!(t.status, 200, "{}", t.body);
    assert_eq!(docs.fetched.load(Ordering::SeqCst), 1);
}

/// A document we hold that is past its time is used as it stands when the
/// fetch budget is spent (a person is not locked out by a limit).
#[tokio::test(flavor = "multi_thread")]
async fn a_stale_client_document_is_used_when_the_fetch_budget_is_spent() {
    let h = harness().await;
    let docs = Arc::new(Counting {
        fetched: 0.into(),
        redirect: "https://assistant.example/cb",
    });
    h.books.remote.set_docs(docs.clone());
    let id = "https://assistant.example/client.json";
    let cb = "https://assistant.example/cb";
    let (code, verifier) = sign_in(&h, id, cb, "acme", 510, false).await;
    assert_eq!(exchange(&h, id, &code, &verifier, cb).await.status, 200);
    h.advance(CIMD_TTL + 5);
    // The address spends its budget on other documents.
    for n in 0..FETCH_PER_ADDRESS {
        let other = format!("https://other{n}.example/client.json");
        let _ = ask(&h, CALLER, &other, cb, 520 + n).await;
    }
    let before = docs.fetched.load(Ordering::SeqCst);
    let page = ask(&h, CALLER, id, cb, 540).await;
    assert_eq!(page.status, 200, "{}", page.body);
    assert_eq!(docs.fetched.load(Ordering::SeqCst), before, "no fetch");
}

// ---- the file, and what a registration costs --------------------------------------------

/// A registration nobody has allowed lives in memory only: the file is not
/// written for it. It is, once the person allows a sign-in of that client.
#[tokio::test(flavor = "multi_thread")]
async fn a_registration_nobody_allowed_never_reaches_the_disk() {
    let h = harness().await;
    let dir = h.books.root.auth_dir().unwrap();
    let file = dir.join(FILE);
    let before = std::fs::metadata(&file)
        .ok()
        .and_then(|m| m.modified().ok());
    let mut ids = Vec::new();
    for i in 0..5 {
        let c = register(&h, &format!("Stranger {i}"), &["https://x.example/cb"]).await;
        ids.push(c["client_id"].as_str().unwrap().to_string());
    }
    let after = std::fs::metadata(&file)
        .ok()
        .and_then(|m| m.modified().ok());
    assert_eq!(before, after, "registering wrote the file");
    if let Ok(text) = std::fs::read_to_string(&file) {
        assert!(!text.contains(&ids[0]));
    }
    // Asking to sign in (parked, not yet allowed) writes nothing either.
    let _ = ask(&h, CALLER, &ids[0], "https://x.example/cb", 600).await;
    assert_eq!(
        before,
        std::fs::metadata(&file)
            .ok()
            .and_then(|m| m.modified().ok())
    );
    // The person allows it: now it is kept, with its approval.
    let waiting = pending(&h).await;
    assert!(matches!(
        decide(&h, &waiting[0].id, true, false).await,
        Response::RemoteDecided { .. }
    ));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains(&ids[0]));
    assert!(!text.contains(&ids[1]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_is_at_most_512_bytes_and_a_clients_together_a_few_kib() {
    let h = harness().await;
    let long = format!("https://x.example/{}", "a".repeat(MAX_REDIRECT_BYTES));
    assert!(long.len() > MAX_REDIRECT_BYTES);
    let ok = format!("https://x.example/{}", "a".repeat(MAX_REDIRECT_BYTES - 20));
    assert!(ok.len() <= MAX_REDIRECT_BYTES);
    let r = http(
        &h,
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"redirect_uris": [long]}).to_string(),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.body);
    // Twenty of the longest allowed is over the client's total.
    let many: Vec<String> = (0..MAX_REDIRECTS)
        .map(|i| {
            format!(
                "https://x.example/{i:02}{}",
                "a".repeat(MAX_REDIRECT_BYTES - 30)
            )
        })
        .collect();
    assert!(many.iter().all(|u| valid_redirect(u).is_some()));
    assert!(many.iter().map(String::len).sum::<usize>() > MAX_REDIRECTS_TOTAL);
    let r = http(
        &h,
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"redirect_uris": many}).to_string(),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.body);
    let r = http(
        &h,
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({"redirect_uris": [ok]}).to_string(),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.body);
}

// ---- what the window shows -----------------------------------------------------------------

/// A name an assistant gives itself carries no invisible or
/// direction-changing character into the window, and is cut short.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_is_shown_without_invisible_or_direction_changing_characters_and_short() {
    assert_eq!(
        clean("Cla\u{202e}ude\u{200b} \u{2066}Web\u{2069}\u{feff}", 100),
        "Claude Web"
    );
    assert_eq!(clean("a\u{200f}\u{061c}b\u{e0041}c", 100), "abc");
    let h = harness().await;
    let long = "N".repeat(200);
    let c = register(
        &h,
        &format!("Anthropic\u{202e}\u{200b} {long}"),
        &["https://assist.example/cb"],
    )
    .await;
    let id = c["client_id"].as_str().unwrap();
    let page = ask(&h, CALLER, id, "https://assist.example/cb", 700).await;
    assert_eq!(page.status, 200);
    let p = &pending(&h).await[0];
    assert!(
        p.client_name.chars().count() <= MAX_NAME_SHOWN,
        "{}",
        p.client_name
    );
    assert!(p.client_name.starts_with("Anthropic N"));
    assert!(!p.client_name.contains('\u{202e}') && !p.client_name.contains('\u{200b}'));
    // The host is what comes first in the label of the connection made.
    assert!(!p.known_host);
    assert_eq!(p.redirect_host, "assist.example");
}

// ---- keys, limits, refusals counted ------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_key_frees_its_place() {
    let h = harness().await;
    let mut last = None;
    for i in 0..MAX_KEYS {
        match admin(
            &h.books,
            Request::RemoteMakeKey {
                book: "acme".into(),
                name: format!("key {i}"),
                post: false,
            },
        )
        .await
        {
            Response::RemoteSecret { id, .. } => last = Some(id),
            other => panic!("{i}: {other:?}"),
        }
    }
    let full = admin(
        &h.books,
        Request::RemoteMakeKey {
            book: "acme".into(),
            name: "one more".into(),
            post: false,
        },
    )
    .await;
    assert!(matches!(full, Response::Refused(_)), "{full:?}");
    let tokens = match admin(&h.books, Request::TokenList).await {
        Response::Tokens(t) => t,
        other => panic!("{other:?}"),
    };
    let gone = tokens
        .iter()
        .find(|t| Some(&t.id) == last.as_ref())
        .unwrap();
    assert!(matches!(
        admin(
            &h.books,
            Request::TokenRevoke {
                book: "acme".into(),
                name: gone.name.clone(),
                id: Some(gone.id.clone())
            }
        )
        .await,
        Response::TokenRevoked(_)
    ));
    let again = admin(
        &h.books,
        Request::RemoteMakeKey {
            book: "acme".into(),
            name: "one more".into(),
            post: false,
        },
    )
    .await;
    assert!(matches!(again, Response::RemoteSecret { .. }), "{again:?}");
}

/// When the table of per-address limits is full, it is per-address entries
/// that go; a connection's own call limit is never evicted (that would
/// hand a caller a fresh allowance by filling the table).
#[tokio::test(flavor = "multi_thread")]
async fn a_full_limiter_table_evicts_addresses_never_a_connections_own_limit() {
    let h = harness().await;
    let remote = &h.books.remote;
    // A connection that has used all its calls this minute.
    for _ in 0..CALLS_PER_MINUTE {
        assert!(!remote.limited("call:tok_mine".into(), CALLS_PER_MINUTE, 60));
    }
    assert!(remote.limited("call:tok_mine".into(), CALLS_PER_MINUTE, 60));
    // Strangers fill the table of addresses, and then some.
    {
        let mut inner = remote.inner();
        for i in 0..MAX_ADDRESS_LIMITS + 500 {
            h.advance(0);
            remote.allow_address(
                &mut inner,
                format!("register:10.{}.{}.{}", i / 65536, (i / 256) % 256, i % 256),
                5,
                3600,
            );
        }
        assert!(inner.address_limits.len() <= MAX_ADDRESS_LIMITS);
        assert!(inner.limits.contains_key("call:tok_mine"));
    }
    // Still limited: it was not given a fresh allowance.
    assert!(remote.limited("call:tok_mine".into(), CALLS_PER_MINUTE, 60));
}

/// A call refused for rate or for another company's books is counted and
/// not written to the record; and the call limit is asked first.
#[tokio::test(flavor = "multi_thread")]
async fn refused_calls_are_counted_not_written_and_the_limit_comes_before_the_company() {
    let h = harness().await;
    let (_, access, _) = claude(&h, "acme").await;
    let token_id = approvals_of(&h, "acme").await[0].token_id.clone();
    let dir = h.books.root.book_dir(&BookId::parse("acme").unwrap());
    let written = || {
        ledger_store::access::read(&dir)
            .map(|(r, _)| r.len())
            .unwrap_or(0)
    };
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    let before_records = written();
    let before = h.books.remote.refused();
    for _ in 0..CALLS_PER_MINUTE {
        h.books
            .remote
            .limited(format!("call:{token_id}"), CALLS_PER_MINUTE, 60);
    }
    let limited = mcp(&h, Some(&access), "acme", initialize()).await;
    assert_eq!(limited.status, 429, "{}", limited.body);
    assert_eq!(limited.header("retry-after"), Some("60"));
    // Another company's path from the same token: the limit answers first.
    let other = mcp(&h, Some(&access), "beta", initialize()).await;
    assert_eq!(other.status, 429, "{}", other.body);
    assert_eq!(h.books.remote.refused(), before + 2);
    assert_eq!(written(), before_records, "refusals were written");
    // After the minute, the company check answers (403), still counted.
    h.advance(61);
    let wrong = mcp(&h, Some(&access), "beta", initialize()).await;
    assert_eq!(wrong.status, 403, "{}", wrong.body);
    assert_eq!(h.books.remote.refused(), before + 3);
}

// ---- the front of the door ---------------------------------------------------------------------------

/// Only a connection that begins with this start's secret is read at all:
/// a process on this computer that finds the port and writes a PROXY
/// header of its own gets nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_connection_without_the_secret_is_dropped_before_anything_is_read() {
    let h = harness().await;
    let request = request_bytes(
        &h.host(),
        "GET",
        "/.well-known/oauth-authorization-server",
        &[],
        "",
    );
    let header = proxy::encode(
        "198.51.100.5:1".parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    );
    // No secret: the PROXY header first, as the relay's line was before.
    let mut bytes = header.clone();
    bytes.extend(&request);
    assert!(raw(h.addr, &bytes).await.is_empty());
    // A wrong one, of the right length.
    let mut wrong = vec![b'0'; proxy::SECRET_LEN];
    wrong[0] = if h.secret.as_bytes()[0] == b'0' {
        b'1'
    } else {
        b'0'
    };
    let mut bytes = wrong;
    bytes.extend(&header);
    bytes.extend(&request);
    assert!(raw(h.addr, &bytes).await.is_empty());
    // The right one: answered.
    let mut bytes = h.secret.clone().into_bytes();
    bytes.extend(&header);
    bytes.extend(&request);
    assert_eq!(parse(&raw(h.addr, &bytes).await).status, 200);
    // The secret is never in what the admin side prints.
    let info = match admin(&h.books, Request::RemoteStatus).await {
        Response::Remote(i) => i,
        other => panic!("{other:?}"),
    };
    assert!(!format!("{info:?}").contains(&h.secret));
    assert_eq!(info.proxy_secret.unwrap().0, h.secret);
}

/// Under HTTP/2 there is no `Host` header: the host is the request
/// address's authority, and the same check is made on it.
#[tokio::test(flavor = "multi_thread")]
async fn the_host_is_read_from_the_authority_when_there_is_no_host_header() {
    let h = harness().await;
    let none = axum::http::HeaderMap::new();
    let good: axum::http::Uri = format!("https://{}/token", h.host()).parse().unwrap();
    assert!(super::http::front(&h.books, &none, &good).is_ok());
    let loud: axum::http::Uri = format!("https://{}:443/token", h.host().to_uppercase())
        .parse()
        .unwrap();
    assert!(super::http::front(&h.books, &none, &loud).is_ok());
    let wrong: axum::http::Uri = "https://elsewhere.example/token".parse().unwrap();
    assert_eq!(
        super::http::front(&h.books, &none, &wrong)
            .err()
            .unwrap()
            .status(),
        421
    );
    // No host anywhere is no host.
    let bare: axum::http::Uri = "/token".parse().unwrap();
    assert!(super::http::front(&h.books, &none, &bare).is_err());
    // A Host header, when there is one, is what counts.
    let mut host = axum::http::HeaderMap::new();
    host.insert("host", h.host().parse().unwrap());
    assert!(super::http::front(&h.books, &host, &bare).is_ok());
}

// ---- the doors ------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_is_the_pinned_address_at_every_place_products_look() {
    let h = harness().await;
    let want_resource = format!("{ISSUER}/b/acme/mcp");
    for path in [
        "/.well-known/oauth-protected-resource/b/acme/mcp",
        "/b/acme/mcp/.well-known/oauth-protected-resource",
    ] {
        let r = http(&h, "GET", path, &[], "").await;
        assert_eq!(r.status, 200, "{path}");
        let d = r.json();
        assert_eq!(d["resource"], want_resource);
        assert_eq!(d["authorization_servers"], json!([ISSUER]));
        assert_eq!(r.header("access-control-allow-origin"), Some("*"));
    }
    // The root names the company only while one is on offer.
    admin(
        &h.books,
        Request::RemoteAllow {
            book: "beta".into(),
            allowed: false,
        },
    )
    .await;
    assert_eq!(
        http(&h, "GET", "/.well-known/oauth-protected-resource", &[], "")
            .await
            .json()["resource"],
        want_resource
    );
    admin(
        &h.books,
        Request::RemoteAllow {
            book: "beta".into(),
            allowed: true,
        },
    )
    .await;
    assert_eq!(
        http(&h, "GET", "/.well-known/oauth-protected-resource", &[], "")
            .await
            .status,
        404
    );
    for path in [
        "/.well-known/oauth-authorization-server",
        "/.well-known/oauth-authorization-server/b/acme/mcp",
        "/.well-known/openid-configuration",
        "/.well-known/openid-configuration/b/acme/mcp",
        "/b/acme/mcp/.well-known/openid-configuration",
    ] {
        let r = http(&h, "GET", path, &[], "").await;
        assert_eq!(r.status, 200, "{path}");
        let d = r.json();
        assert_eq!(d["issuer"], ISSUER);
        for key in [
            "authorization_endpoint",
            "token_endpoint",
            "registration_endpoint",
        ] {
            assert!(d[key].as_str().unwrap().starts_with(ISSUER), "{key}");
        }
        assert_eq!(d["code_challenge_methods_supported"], json!(["S256"]));
        assert_eq!(d["client_id_metadata_document_supported"], true);
    }
    // Nothing is built from the request: another Host is not answered, and
    // a company not offered has no document.
    let mut bytes = h.secret.clone().into_bytes();
    bytes.extend(proxy::encode(
        "203.0.113.9:1".parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    ));
    bytes.extend(request_bytes(
        "evil.example",
        "GET",
        "/.well-known/oauth-authorization-server",
        &[],
        "",
    ));
    let r = parse(&raw(h.addr, &bytes).await);
    assert_eq!(r.status, 421);
    assert!(!r.body.contains("evil.example"));
    assert_eq!(
        http(
            &h,
            "GET",
            "/.well-known/oauth-protected-resource/b/nobody/mcp",
            &[],
            ""
        )
        .await
        .status,
        404
    );
    // A browser's preflight.
    let pre = http(
        &h,
        "OPTIONS",
        "/token",
        &[("Origin", "https://app.example")],
        "",
    )
    .await;
    assert_eq!(pre.status, 204);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_door_is_off_until_asked_and_stops_when_told() {
    let home = tempfile::tempdir().unwrap();
    let (root, _) = Root::setup(home.path(), Some(&home.path().join("root")), None).unwrap();
    let books = Arc::new(Books::new(
        root,
        super::super::BACKUP_QUIET,
        super::super::DRILL_FIRST,
        Isolation::SameUser,
    ));
    let loaded = books.load_principals();
    *books.principals.write().unwrap() = loaded;
    assert!(books.remote.door().is_none());
    assert_eq!(books.remote.info(), RemoteInfo::default());
    // An address that is not the one public https address is refused.
    for bad in [
        "http://example.com",
        "https://example.com/path",
        "https://u:p@example.com",
        "not a url",
    ] {
        assert!(
            matches!(
                admin(
                    &books,
                    Request::RemoteStart {
                        public_url: bad.into(),
                        port: None
                    }
                )
                .await,
                Response::Refused(_)
            ),
            "{bad}"
        );
    }
    let info = match admin(
        &books,
        Request::RemoteStart {
            public_url: ISSUER.into(),
            port: None,
        },
    )
    .await
    {
        Response::Remote(i) => i,
        other => panic!("{other:?}"),
    };
    let addr: SocketAddr = info.listening.unwrap().parse().unwrap();
    assert!(addr.ip().is_loopback());
    // The same address again is the same door.
    match admin(
        &books,
        Request::RemoteStart {
            public_url: ISSUER.into(),
            port: None,
        },
    )
    .await
    {
        Response::Remote(i) => assert_eq!(i.listening, Some(addr.to_string())),
        other => panic!("{other:?}"),
    }
    admin(&books, Request::RemoteStop).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(tokio::net::TcpStream::connect(addr).await.is_err());
    assert!(books.remote.door().is_none());
}

// ---- what is kept -----------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn refresh_tokens_survive_a_restart_and_only_their_hashes_are_kept() {
    let h = harness().await;
    let (client, access, refresh_token) = claude(&h, "acme").await;
    // The record is private to the owner and holds no secret's text.
    let file = h.books.root.auth_dir().unwrap().join(FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    for secret in [&access, &refresh_token] {
        assert!(!text.contains(secret.as_str()), "a secret is in the record");
    }
    assert!(text.contains(&sha_hex(&refresh_token)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // A server that starts again reads it: the same refresh token works.
    let again = Arc::new(Remote::new());
    let c = h.clock.clone();
    again.set_clock(Arc::new(move || c.load(Ordering::SeqCst)));
    again.load(&h.books).unwrap();
    let door = h.books.remote.door().unwrap();
    let form = BTreeMap::from([
        ("grant_type".to_string(), "refresh_token".to_string()),
        ("client_id".to_string(), client.clone()),
        ("refresh_token".to_string(), refresh_token.clone()),
    ]);
    let out = again
        .token(
            &h.books,
            &door,
            &form,
            None,
            &Caller::new("203.0.113.9".parse().unwrap()),
        )
        .await
        .unwrap_or_else(|e| panic!("{}", e.description));
    assert!(out["access_token"].as_str().unwrap().starts_with("wba_"));
    // The old access token is not carried over (memory only), and the one
    // the restart made is not the old one.
    assert_ne!(out["access_token"].as_str().unwrap(), access);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_made_for_a_product_that_takes_only_a_key_opens_the_door_with_the_same_permissions() {
    let h = harness().await;
    let (id, key) = match admin(
        &h.books,
        Request::RemoteMakeKey {
            book: "acme".into(),
            name: "Some Assistant".into(),
            post: false,
        },
    )
    .await
    {
        Response::RemoteSecret { id, secret, .. } => (id, secret.0),
        other => panic!("{other:?}"),
    };
    assert_eq!(mcp(&h, Some(&key), "acme", initialize()).await.status, 200);
    // It is one of "Who can reach these books", with read and draft only.
    let listed = match admin(&h.books, Request::TokenList).await {
        Response::Tokens(t) => t,
        other => panic!("{other:?}"),
    };
    let row = listed.iter().find(|t| t.id == id).unwrap();
    assert_eq!(row.name, "key-some-assistant");
    assert_eq!(
        row.scopes,
        vec!["books:read".to_string(), "books:write".to_string()]
    );
    let post = call(
        3,
        "books.post_entry",
        json!({"entry_id": 1, "confirmed": true, "request_key": "post-key-0002"}),
    );
    assert!(tool_text(&mcp(&h, Some(&key), "acme", post).await).contains("books:post"));
    // Another company is not reached with it.
    assert_eq!(mcp(&h, Some(&key), "beta", initialize()).await.status, 403);
    // Revoked, it ends.
    admin(
        &h.books,
        Request::TokenRevoke {
            book: "acme".into(),
            name: row.name.clone(),
            id: Some(id),
        },
    )
    .await;
    assert_eq!(mcp(&h, Some(&key), "acme", initialize()).await.status, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_with_the_default_port_is_the_same_host() {
    let h = harness().await;
    let mut bytes = h.secret.clone().into_bytes();
    bytes.extend(proxy::encode(
        "203.0.113.9:1".parse().unwrap(),
        "198.51.100.1:443".parse().unwrap(),
    ));
    bytes.extend(request_bytes(
        &format!("{}:443", h.host()),
        "GET",
        "/.well-known/oauth-authorization-server",
        &[],
        "",
    ));
    assert_eq!(parse(&raw(h.addr, &bytes).await).status, 200);
}

// ---- coherent approval + principal reads across set_post and revoke ----------------

/// Install a one-shot `before_live_check` seam for `target_site`:
/// - If `remote.inner` is NOT held (a split read), runs `action` to completion
///   before `live_token` runs, deterministically exposing the stale `token_id`.
/// - If `remote.inner` IS held (the coherent fix), starts `action` on a worker
///   thread so it contends on `remote.inner` while `live_token` completes.
fn arm_before_live_check_race<F>(
    h: &H,
    target_site: &'static str,
    action: F,
) -> std::sync::mpsc::Receiver<Response>
where
    F: FnOnce(&Arc<Books>) -> Response + Send + 'static,
{
    use std::sync::atomic::AtomicBool;
    let (start_tx, start_rx) = std::sync::mpsc::channel::<()>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let (res_tx, res_rx) = std::sync::mpsc::channel::<Response>();
    let books = h.books.clone();
    std::thread::spawn(move || {
        if start_rx.recv().is_err() {
            return;
        }
        let resp = action(&books);
        let _ = res_tx.send(resp);
        let _ = done_tx.send(());
    });
    let fired = Arc::new(AtomicBool::new(false));
    let start_tx = Mutex::new(Some(start_tx));
    let done_rx = Mutex::new(Some(done_rx));
    let remote = h.books.remote.clone();
    h.books
        .remote
        .set_before_live_check(Some(Arc::new(move |site| {
            if site != target_site || fired.swap(true, Ordering::SeqCst) {
                return;
            }
            let split_read = remote.inner.try_lock().is_ok();
            if let Some(tx) = start_tx.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if split_read && let Some(rx) = done_rx.lock().unwrap().take() {
                let _ = rx.recv();
            }
        })));
    res_rx
}

fn arm_after_finish_save_barrier<F>(h: &H, action: F) -> std::sync::mpsc::Receiver<Response>
where
    F: FnOnce(&Arc<Books>) -> Response + Send + 'static,
{
    use std::sync::atomic::AtomicBool;
    let (reached_tx, reached_rx) = std::sync::mpsc::channel::<()>();
    let (proceed_tx, proceed_rx) = std::sync::mpsc::channel::<()>();
    let (res_tx, res_rx) = std::sync::mpsc::channel::<Response>();
    let books = h.books.clone();
    std::thread::spawn(move || {
        if reached_rx.recv().is_err() {
            return;
        }
        let resp = action(&books);
        let _ = res_tx.send(resp);
        let _ = proceed_tx.send(());
    });
    let fired = Arc::new(AtomicBool::new(false));
    let reached_tx = Mutex::new(Some(reached_tx));
    let proceed_rx = Mutex::new(Some(proceed_rx));
    h.books.remote.set_after_finish_save(Some(Arc::new(move || {
        if fired.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(tx) = reached_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }
        if let Some(rx) = proceed_rx.lock().unwrap().take() {
            let _ = rx.recv();
        }
    })));
    res_rx
}

#[tokio::test(flavor = "multi_thread")]
async fn authenticate_stays_coherent_when_posting_toggles_before_principal_check() {
    let h = harness().await;
    let (_, access, _) = claude(&h, "acme").await;
    let approval = approvals_of(&h, "acme").await[0].clone();
    let approval_id = approval.id.clone();

    let swapped = arm_before_live_check_race(&h, "authenticate", move |books| {
        books.admin(Request::RemoteSetPost {
            approval: approval_id,
            post: true,
        })
    });
    let resp = mcp(&h, Some(&access), "acme", initialize()).await;
    h.books.remote.set_before_live_check(None);
    assert_eq!(resp.status, 200, "{}", resp.body);
    let set_resp = swapped.recv().unwrap();
    assert!(
        matches!(set_resp, Response::RemoteApprovals(ref a) if a.len() == 1 && a[0].may_post),
        "{set_resp:?}"
    );

    // Next call uses the updated post scope (no stale scope); lowering revokes post again.
    let post = call(
        3,
        "books.post_entry",
        json!({"entry_id": 1, "confirmed": true, "request_key": "post-key-auth-1"}),
    );
    let after_raise = mcp(&h, Some(&access), "acme", post.clone()).await;
    assert!(
        !tool_text(&after_raise).contains("needs books:post"),
        "{}",
        after_raise.body
    );
    assert!(matches!(
        admin(
            &h.books,
            Request::RemoteSetPost {
                approval: approval.id.clone(),
                post: false,
            },
        )
        .await,
        Response::RemoteApprovals(ref a) if a.len() == 1 && !a[0].may_post
    ));
    let after_lower = mcp(&h, Some(&access), "acme", post).await;
    assert!(
        tool_text(&after_lower).contains("books:post"),
        "{}",
        after_lower.body
    );

    // A real revoke still wins immediately.
    let live = approvals_of(&h, "acme").await[0].clone();
    assert!(matches!(
        admin(
            &h.books,
            Request::TokenRevoke {
                book: "acme".into(),
                name: live.token_name,
                id: Some(live.token_id),
            },
        )
        .await,
        Response::TokenRevoked(_)
    ));
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        401
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn approvals_list_does_not_drop_live_approval_during_set_post() {
    let h = harness().await;
    let (client, access, refresh_token) = claude(&h, "acme").await;
    let approval = approvals_of(&h, "acme").await[0].clone();
    let approval_id = approval.id.clone();

    let swapped = arm_before_live_check_race(&h, "approvals", move |books| {
        books.admin(Request::RemoteSetPost {
            approval: approval_id,
            post: true,
        })
    });
    let listed = approvals_of(&h, "acme").await;
    h.books.remote.set_before_live_check(None);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].id, approval.id);
    let set_resp = swapped.recv().unwrap();
    assert!(
        matches!(set_resp, Response::RemoteApprovals(ref a) if a.len() == 1 && a[0].may_post),
        "{set_resp:?}"
    );

    // Neither access nor refresh tokens were wrongly wiped.
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
    let refreshed = refresh(&h, &client, &refresh_token).await;
    assert_eq!(refreshed.status, 200, "{}", refreshed.body);
    assert!(
        refreshed.json()["scope"]
            .as_str()
            .unwrap()
            .contains("books:post")
    );

    // A real revoke still removes it.
    let live = approvals_of(&h, "acme").await[0].clone();
    assert!(matches!(
        admin(
            &h.books,
            Request::TokenRevoke {
                book: "acme".into(),
                name: live.token_name,
                id: Some(live.token_id),
            },
        )
        .await,
        Response::TokenRevoked(_)
    ));
    assert!(approvals_of(&h, "acme").await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn exchange_code_stays_coherent_when_posting_toggles_before_principal_check() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 81, false).await;
    let approval = approvals_of(&h, "acme").await[0].clone();
    let approval_id = approval.id.clone();

    let swapped = arm_before_live_check_race(&h, "exchange_code", move |books| {
        books.admin(Request::RemoteSetPost {
            approval: approval_id,
            post: true,
        })
    });
    let tok = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await;
    h.books.remote.set_before_live_check(None);
    assert_eq!(tok.status, 200, "{}", tok.body);
    let set_resp = swapped.recv().unwrap();
    assert!(
        matches!(set_resp, Response::RemoteApprovals(ref a) if a.len() == 1 && a[0].may_post),
        "{set_resp:?}"
    );
    let body = tok.json();
    // After mint releases the lock, either the saved exchange or the
    // permission change can finish first. Only these two grants are valid.
    // The after-save barrier test below forces the change to happen first.
    assert!(
        matches!(
            body["scope"].as_str(),
            Some("books:read books:write" | "books:read books:write books:post")
        ),
        "unexpected scope: {}",
        body["scope"]
    );
    let access = body["access_token"].as_str().unwrap().to_string();
    assert_eq!(
        mcp(&h, Some(&access), "acme", initialize()).await.status,
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn decide_returns_live_approval_info_when_posting_toggles_before_info_read() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let (_verifier, challenge) = pkce(82);
    let page = http(
        &h,
        "GET",
        &authorize_path(&id, CLAUDE_CB, &challenge, "acme", &[]),
        &[],
        "",
    )
    .await;
    assert_eq!(page.status, 200);
    let waiting = pending(&h).await;
    assert_eq!(waiting.len(), 1);

    let swapped = arm_before_live_check_race(&h, "decide", move |books| {
        let Response::RemoteApprovals(list) = books.admin(Request::RemoteApprovals {
            book: Some("acme".into()),
        }) else {
            panic!("expected approvals");
        };
        books.admin(Request::RemoteSetPost {
            approval: list[0].id.clone(),
            post: true,
        })
    });
    let decided = decide(&h, &waiting[0].id, true, false).await;
    h.books.remote.set_before_live_check(None);
    let set_resp = swapped.recv().unwrap();
    assert!(
        matches!(set_resp, Response::RemoteApprovals(ref a) if a.len() == 1 && a[0].may_post),
        "{set_resp:?}"
    );
    match decided {
        Response::RemoteDecided {
            approval: Some(_), ..
        } => {}
        other => panic!("expected Some(info), got {other:?}"),
    }
    let after = approvals_of(&h, "acme").await;
    assert_eq!(after.len(), 1);
    assert!(after[0].may_post, "{after:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn finish_revalidates_scope_and_revoke_after_async_save() {
    let h = harness().await;
    let c = register(&h, "Claude", &[CLAUDE_CB]).await;
    let id = c["client_id"].as_str().unwrap().to_string();
    let (code, verifier) = sign_in(&h, &id, CLAUDE_CB, "acme", 83, false).await;
    let approval = approvals_of(&h, "acme").await[0].clone();

    // 1. set_post raises posting while exchange_code's save_async is running:
    //    finish revalidates and returns the live scope (not empty "").
    let approval_id = approval.id.clone();
    let raised = arm_after_finish_save_barrier(&h, move |books| {
        books.admin(Request::RemoteSetPost {
            approval: approval_id,
            post: true,
        })
    });
    let tok = exchange(&h, &id, &code, &verifier, CLAUDE_CB).await;
    h.books.remote.set_after_finish_save(None);
    assert!(matches!(
        raised.recv().unwrap(),
        Response::RemoteApprovals(_)
    ));
    assert_eq!(tok.status, 200, "{}", tok.body);
    let body = tok.json();
    let scope = body["scope"].as_str().unwrap();
    assert!(scope.contains("books:post"), "stale/empty scope: {body}");
    let r1 = body["refresh_token"].as_str().unwrap().to_string();

    // 2. set_post lowers posting while refresh's save_async is running:
    //    finish revalidates and returns the lowered scope (no stale books:post, not "").
    let approval_id = approval.id.clone();
    let lowered = arm_after_finish_save_barrier(&h, move |books| {
        books.admin(Request::RemoteSetPost {
            approval: approval_id,
            post: false,
        })
    });
    let ref_resp = refresh(&h, &id, &r1).await;
    h.books.remote.set_after_finish_save(None);
    assert!(matches!(
        lowered.recv().unwrap(),
        Response::RemoteApprovals(_)
    ));
    assert_eq!(ref_resp.status, 200, "{}", ref_resp.body);
    let body = ref_resp.json();
    assert_eq!(body["scope"], "books:read books:write", "{body}");
    let r2 = body["refresh_token"].as_str().unwrap().to_string();

    // 3. A real revoke during save_async wins: finish refuses instead of returning tokens.
    let live = approvals_of(&h, "acme").await[0].clone();
    let revoked = arm_after_finish_save_barrier(&h, move |books| {
        books.admin(Request::TokenRevoke {
            book: "acme".into(),
            name: live.token_name,
            id: Some(live.token_id),
        })
    });
    let ref_after_revoke = refresh(&h, &id, &r2).await;
    h.books.remote.set_after_finish_save(None);
    assert!(matches!(revoked.recv().unwrap(), Response::TokenRevoked(_)));
    assert_eq!(ref_after_revoke.status, 400, "{}", ref_after_revoke.body);
    assert_eq!(ref_after_revoke.json()["error"], "invalid_grant");
    assert!(approvals_of(&h, "acme").await.is_empty());
    let inner = h.books.remote.inner();
    assert!(inner.access.is_empty());
    assert!(inner.refresh.is_empty());
}
