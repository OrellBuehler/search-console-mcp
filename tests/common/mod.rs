#![allow(dead_code)]
use search_console_mcp::gsc::client::{Auth, GscClient};
use search_console_mcp::gsc::Clock;
use search_console_mcp::registry::{Ctx, CtxInner, Outcome, Registry, WebVitals};
use search_console_mcp::server::build_registry;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Mutex};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

pub const NOW: f64 = 1_787_486_400_000.0;

pub type Reply = (u16, String);

pub fn ok(body: Value) -> Reply {
    (200, body.to_string())
}

pub fn raw(status: u16, body: &str) -> Reply {
    (status, body.to_string())
}

pub fn empty() -> Reply {
    (200, String::new())
}

struct Script(Mutex<VecDeque<Reply>>);

impl Respond for Script {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        match self.0.lock().unwrap().pop_front() {
            Some((status, body)) => ResponseTemplate::new(status).set_body_string(body),
            None => ResponseTemplate::new(599).set_body_string("unscripted request"),
        }
    }
}

pub struct Env {
    pub server: MockServer,
    pub registry: Registry,
}

pub struct Setup {
    pub site: Option<&'static str>,
    pub destructive: bool,
    pub web_vitals: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            site: Some("https://example.com/"),
            destructive: true,
            web_vitals: true,
        }
    }
}

pub fn fixed_clock() -> Clock {
    Arc::new(|| NOW)
}

pub async fn env() -> Env {
    with(Setup::default()).await
}

pub async fn site(site: Option<&'static str>) -> Env {
    with(Setup {
        site,
        ..Setup::default()
    })
    .await
}

pub async fn with(setup: Setup) -> Env {
    let server = MockServer::start().await;
    let uri = server.uri();
    let bearer = || Auth::Bearer("tok".into());
    let key = || Auth::ApiKey("key".into());
    let ctx = Ctx::new(CtxInner {
        client: GscClient::new(&format!("{uri}/webmasters/v3"), bearer()),
        inspection: GscClient::new(&format!("{uri}/v1"), bearer()),
        web_vitals: setup.web_vitals.then(|| WebVitals {
            crux: GscClient::new(&format!("{uri}/v1"), key()),
            pagespeed: GscClient::new(&format!("{uri}/pagespeedonline/v5"), key()),
        }),
        site_url: setup.site.map(str::to_string),
        clock: fixed_clock(),
    });
    let registry = build_registry(ctx, setup.destructive);
    log_tools(&registry.names());
    Env { server, registry }
}

fn append(lines: &str) {
    let Some(path) = std::env::var_os("SEARCH_CONSOLE_ENDPOINT_LOG") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(lines.as_bytes()).unwrap();
}

pub fn log_tools(names: &[&str]) {
    let lines: String = names.iter().map(|n| format!("{n}\t\t\t\n")).collect();
    append(&lines);
}

impl Env {
    pub async fn script(&self, replies: Vec<Reply>) {
        self.server.reset().await;
        Mock::given(any())
            .respond_with(Script(Mutex::new(replies.into())))
            .mount(&self.server)
            .await;
    }

    pub async fn call(&self, name: &str, args: Value) -> Outcome {
        let before = self.requests().await.len();
        let outcome = self.registry.call(name, args.as_object().cloned()).await;
        let mut lines = String::new();
        for r in &self.requests().await[before..] {
            lines += &format!(
                "{name}\t{}\t{}\t{}\n",
                r.method,
                r.url.path(),
                r.url.query().unwrap_or("")
            );
        }
        append(&lines);
        outcome
    }

    pub async fn requests(&self) -> Vec<Request> {
        self.server.received_requests().await.unwrap_or_default()
    }

    pub async fn request(&self, i: usize) -> Request {
        self.requests().await.swap_remove(i)
    }
}

pub fn body(r: &Request) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(json!(null))
}

pub fn header<'a>(r: &'a Request, name: &str) -> Option<&'a str> {
    r.headers.get(name).and_then(|v| v.to_str().ok())
}

pub fn parsed(outcome: &Outcome) -> Value {
    serde_json::from_str(&outcome.text).unwrap_or(json!(null))
}
