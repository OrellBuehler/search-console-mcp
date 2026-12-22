mod common;

use search_console_mcp::config::Config;
use search_console_mcp::server::{build_registry, tools};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

const GOLDEN_ENV: [(&str, &str); 3] = [
    ("GOOGLE_SERVICE_ACCOUNT_KEY", "{}"),
    ("GOOGLE_API_KEY", "k"),
    ("GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE", "1"),
];

fn golden_registry() -> search_console_mcp::registry::Registry {
    let env: HashMap<&str, &str> = GOLDEN_ENV.into_iter().collect();
    let config = Config::from_lookup(|k| env.get(k).map(|v| v.to_string())).unwrap();
    build_registry(config.ctx(), config.allow_destructive)
}

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn tools_list_matches_the_typescript_server() {
    let served = serde_json::to_value(tools(&golden_registry())).unwrap();
    let expected = fixture("tools-list.json");
    assert_eq!(served.to_string(), expected.to_string());
}

#[tokio::test]
async fn call_errors_match_the_typescript_server() {
    let registry = golden_registry();
    common::log_tools(&registry.names());
    for case in fixture("errors.json").as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let out = registry
            .call(name, case["arguments"].as_object().cloned())
            .await;
        assert!(out.is_error, "{name}");
        assert_eq!(
            out.text,
            case["text"].as_str().unwrap(),
            "{name} {}",
            case["arguments"]
        );
    }
}

#[tokio::test]
async fn registers_the_delete_tools_only_when_destructive_tools_are_allowed() {
    let safe = common::with(common::Setup {
        destructive: false,
        ..Default::default()
    })
    .await
    .registry
    .names();
    let all = common::env().await.registry.names();
    assert!(!safe.contains(&"delete_site"));
    assert!(!safe.contains(&"delete_sitemap"));
    let mut expected = safe.clone();
    expected.extend(["delete_sitemap", "delete_site"]);
    expected.sort();
    let mut all_sorted = all.clone();
    all_sorted.sort();
    assert_eq!(all_sorted, expected);
}

#[tokio::test]
async fn registers_the_web_vitals_tools_only_with_an_api_key() {
    let without = common::with(common::Setup {
        web_vitals: false,
        ..Default::default()
    })
    .await
    .registry
    .names();
    let with_key = common::env().await.registry.names();
    assert!(!without.contains(&"get_core_web_vitals"));
    let mut expected = without.clone();
    expected.extend(["get_core_web_vitals", "run_pagespeed"]);
    assert_eq!(with_key, expected);
}

#[test]
fn serves_initialize_and_tools_list_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_search-console-mcp"))
        .envs(GOLDEN_ENV)
        .env_remove("GOOGLE_SERVICE_ACCOUNT_KEY_PATH")
        .env_remove("GOOGLE_SEARCH_CONSOLE_SITE_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut send = |v: Value| writeln!(stdin, "{v}").unwrap();
    send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}
        }}),
    );
    let init: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "search-console-mcp");
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        init["result"]["capabilities"]["tools"],
        json!({"listChanged": true})
    );
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let list: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(
        list["result"]["tools"].to_string(),
        fixture("tools-list.json").to_string()
    );
    send(
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "get_site", "arguments": {}}}),
    );
    let call: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(
        call["result"],
        json!({"content": [{"type": "text", "text": "Error: No site URL given. Pass site_url (e.g. 'https://example.com/' or 'sc-domain:example.com') or set GOOGLE_SEARCH_CONSOLE_SITE_URL."}], "isError": true})
    );
    drop(stdin);
    child.wait().unwrap();
}

#[test]
fn exits_with_guidance_without_a_service_account_key() {
    let out = Command::new(env!("CARGO_BIN_EXE_search-console-mcp"))
        .env_remove("GOOGLE_SERVICE_ACCOUNT_KEY")
        .env_remove("GOOGLE_SERVICE_ACCOUNT_KEY_PATH")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with(
        "One of GOOGLE_SERVICE_ACCOUNT_KEY / GOOGLE_SERVICE_ACCOUNT_KEY_PATH is required."
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn reports_missing_ca_certificates_instead_of_aborting() {
    let proxy = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let key = json!({
        "client_email": "bot@example.iam.gserviceaccount.com",
        "private_key": include_str!("fixtures/test-key.pem"),
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_search-console-mcp"))
        .env("GOOGLE_SERVICE_ACCOUNT_KEY", key.to_string())
        .env("HTTPS_PROXY", format!("http://{proxy}"))
        .env("SSL_CERT_FILE", "/dev/null")
        .env("SSL_CERT_DIR", "/dev/null/none")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut send = |v: Value| writeln!(stdin, "{v}").unwrap();
    send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}
        }}),
    );
    lines.next().unwrap().unwrap();
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    send(
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "list_sites", "arguments": {}}}),
    );
    let call: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(call["result"]["isError"], true);
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("Error: Could not create the HTTPS client: "),
        "{text}"
    );
    drop(stdin);
    assert!(child.wait().unwrap().success());
}
