mod common;

use common::{empty, ok, raw};
use search_console_mcp::gsc::client::{
    Auth, GscClient, SEARCHCONSOLE_BASE_URL, WEBMASTERS_BASE_URL,
};
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn setup(replies: Vec<common::Reply>) -> (MockServer, GscClient) {
    let e = common::env().await;
    e.script(replies).await;
    let client = GscClient::new(
        &format!("{}/webmasters/v3", e.server.uri()),
        Auth::Bearer("tok".into()),
    );
    (e.server, client)
}

async fn first(server: &MockServer) -> wiremock::Request {
    server.received_requests().await.unwrap().swap_remove(0)
}

#[test]
fn exports_the_expected_base_urls() {
    assert_eq!(
        WEBMASTERS_BASE_URL,
        "https://www.googleapis.com/webmasters/v3"
    );
    assert_eq!(
        SEARCHCONSOLE_BASE_URL,
        "https://searchconsole.googleapis.com/v1"
    );
}

#[test]
fn builds_urls_like_the_url_api() {
    let c = GscClient::new(WEBMASTERS_BASE_URL, Auth::Bearer("t".into()));
    assert_eq!(
        c.url(
            "/sites",
            &[("x", Some("1 2")), ("y", None), ("z", Some("a,b"))]
        )
        .unwrap(),
        "https://www.googleapis.com/webmasters/v3/sites?x=1+2&z=a%2Cb"
    );
    assert_eq!(
        c.url("/sites", &[("y", None)]).unwrap(),
        "https://www.googleapis.com/webmasters/v3/sites"
    );
    assert_eq!(
        c.url("https://other.example/p", &[]).unwrap(),
        "https://other.example/p"
    );
}

#[tokio::test]
async fn gets_with_bearer_token_and_query_params() {
    let (server, client) = setup(vec![ok(json!({"a": 1}))]).await;
    let out = client
        .get("/sites", &[("x", Some("1")), ("y", None)])
        .await
        .unwrap();
    assert_eq!(out, json!({"a": 1}));
    let r = first(&server).await;
    assert_eq!(r.url.path(), "/webmasters/v3/sites");
    assert_eq!(r.url.query(), Some("x=1"));
    assert_eq!(common::header(&r, "authorization"), Some("Bearer tok"));
}

#[tokio::test]
async fn sends_an_api_key_header_instead_of_a_bearer_token() {
    let (server, _) = setup(vec![ok(json!({}))]).await;
    let client = GscClient::new(&server.uri(), Auth::ApiKey("key".into()));
    client.get("/sites", &[]).await.unwrap();
    let r = first(&server).await;
    assert_eq!(common::header(&r, "x-goog-api-key"), Some("key"));
    assert_eq!(common::header(&r, "authorization"), None);
    assert_eq!(r.url.query(), None);
}

#[tokio::test]
async fn posts_json_bodies_with_content_type() {
    let (server, client) = setup(vec![ok(json!({}))]).await;
    client
        .post(
            "/sites/x/searchAnalytics/query",
            Some(&json!({"startDate": "2026-01-01"})),
        )
        .await
        .unwrap();
    let r = first(&server).await;
    assert_eq!(r.method.as_str(), "POST");
    assert_eq!(common::header(&r, "content-type"), Some("application/json"));
    assert_eq!(r.body, br#"{"startDate":"2026-01-01"}"#);
}

#[tokio::test]
async fn puts_without_a_body_and_tolerates_empty_responses() {
    let (server, client) = setup(vec![empty()]).await;
    assert_eq!(
        client.put("/sites/x/sitemaps/y", None).await.unwrap(),
        json!({})
    );
    let r = first(&server).await;
    assert_eq!(r.method.as_str(), "PUT");
    assert!(r.body.is_empty());
    assert_eq!(common::header(&r, "content-type"), None);
}

#[tokio::test]
async fn sends_delete_requests() {
    let (server, client) = setup(vec![raw(204, "")]).await;
    client.del("/sites/x/sitemaps/y").await.unwrap();
    assert_eq!(first(&server).await.method.as_str(), "DELETE");
}

#[tokio::test]
async fn throws_readable_errors_on_non_2xx_responses() {
    let (_server, client) = setup(vec![raw(403, "nope")]).await;
    assert_eq!(
        client.get("/sites", &[]).await.unwrap_err().to_string(),
        "Error: 403 Forbidden: nope"
    );
}

#[tokio::test]
async fn does_not_follow_redirects_so_the_api_key_stays_on_the_host() {
    let elsewhere = MockServer::start().await;
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(307).insert_header("location", elsewhere.uri()))
        .mount(&server)
        .await;
    let client = GscClient::new(&server.uri(), Auth::ApiKey("key".into()));
    assert_eq!(
        client.get("/sites", &[]).await.unwrap_err().to_string(),
        "Error: 307 Temporary Redirect: "
    );
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn reports_json_errors_like_v8() {
    let (_server, client) = setup(vec![
        raw(200, "not json"),
        empty(),
        raw(200, "\u{feff}{\"a\":1}"),
    ])
    .await;
    assert_eq!(
        client.get("/sites", &[]).await.unwrap_err().to_string(),
        "SyntaxError: Unexpected token 'o', \"not json\" is not valid JSON"
    );
    assert_eq!(
        client.get("/sites", &[]).await.unwrap_err().to_string(),
        "SyntaxError: Unexpected end of JSON input"
    );
    assert_eq!(client.get("/sites", &[]).await.unwrap(), json!({"a": 1}));
}

#[tokio::test]
async fn parses_responses_nested_deeper_than_128_levels() {
    let nested = |n: usize| format!("{}1{}", r#"{"a":"#.repeat(n), "}".repeat(n));
    let (_server, client) = setup(vec![raw(200, &nested(512)), raw(200, &nested(513))]).await;
    assert!(client.get("/sites", &[]).await.is_ok());
    assert_eq!(
        client.get("/sites", &[]).await.unwrap_err().to_string(),
        "SyntaxError: JSON is nested more than 512 levels deep"
    );
}

#[tokio::test]
async fn converts_timeouts_into_a_readable_error() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(500)))
        .mount(&server)
        .await;
    let client = GscClient::with_timeout(
        &server.uri(),
        Auth::Bearer("t".into()),
        Duration::from_millis(50),
    );
    assert_eq!(
        client.get("/sites", &[]).await.unwrap_err().to_string(),
        "Error: Search Console request timed out after 50ms"
    );
}

#[tokio::test]
async fn reports_network_failures_like_fetch() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client = GscClient::with_timeout(
        &format!("http://127.0.0.1:{port}"),
        Auth::Bearer("t".into()),
        Duration::from_secs(5),
    );
    assert_eq!(
        client.get("/sites", &[]).await.unwrap_err().to_string(),
        "TypeError: fetch failed"
    );
}
