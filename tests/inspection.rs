mod common;

use common::{body, ok, parsed, site};
use serde_json::json;

#[tokio::test]
async fn inspect_url_posts_to_the_searchconsole_v1_endpoint() {
    let e = site(Some("sc-domain:example.com")).await;
    e.script(vec![ok(json!({
        "inspectionResult": {"indexStatusResult": {"verdict": "PASS", "coverageState": "Submitted and indexed"}}
    }))])
    .await;
    let out = e
        .call("inspect_url", json!({"url": "https://example.com/pricing"}))
        .await;
    let r = e.request(0).await;
    assert_eq!(r.url.path(), "/v1/urlInspection/index:inspect");
    assert_eq!(r.method.as_str(), "POST");
    assert_eq!(common::header(&r, "content-type"), Some("application/json"));
    assert_eq!(
        String::from_utf8(r.body.clone()).unwrap(),
        r#"{"inspectionUrl":"https://example.com/pricing","siteUrl":"sc-domain:example.com"}"#
    );
    assert_eq!(
        out.text,
        r#"{"url":"https://example.com/pricing","siteUrl":"sc-domain:example.com","inspectionResult":{"indexStatusResult":{"verdict":"PASS","coverageState":"Submitted and indexed"}}}"#
    );
    assert_eq!(
        parsed(&out)["inspectionResult"]["indexStatusResult"]["verdict"],
        "PASS"
    );
}

#[tokio::test]
async fn passes_the_language_code_through_when_given() {
    let e = site(Some("sc-domain:example.com")).await;
    e.script(vec![ok(json!({}))]).await;
    e.call(
        "inspect_url",
        json!({"url": "https://example.com/", "site_url": "https://example.com/", "language_code": "de-CH"}),
    )
    .await;
    assert_eq!(
        body(&e.request(0).await),
        json!({"inspectionUrl": "https://example.com/", "siteUrl": "https://example.com/", "languageCode": "de-CH"})
    );
}

#[tokio::test]
async fn errors_without_a_resolvable_site() {
    let e = site(None).await;
    let out = e
        .call("inspect_url", json!({"url": "https://example.com/"}))
        .await;
    assert!(out.is_error);
    assert!(out.text.contains("No site URL given"));
    assert!(e.requests().await.is_empty());
}
