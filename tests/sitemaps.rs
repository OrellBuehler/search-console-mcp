mod common;

use common::{body, empty, env, ok, parsed, site, with, Setup};
use serde_json::json;

const SITEMAP: &str = "https://example.com/sitemap.xml";

#[tokio::test]
async fn list_sitemaps_lists_sitemaps_of_the_default_site() {
    let e = env().await;
    e.script(vec![ok(
        json!({"sitemap": [{"path": SITEMAP, "errors": "0"}]}),
    )])
    .await;
    let out = e.call("list_sitemaps", json!({})).await;
    let r = e.request(0).await;
    assert_eq!(r.method.as_str(), "GET");
    assert_eq!(
        r.url.path(),
        "/webmasters/v3/sites/https%3A%2F%2Fexample.com%2F/sitemaps"
    );
    assert_eq!(r.url.query(), None);
    assert_eq!(
        out.text,
        r#"{"siteUrl":"https://example.com/","count":1,"sitemap":[{"path":"https://example.com/sitemap.xml","errors":"0"}]}"#
    );
}

#[tokio::test]
async fn list_sitemaps_passes_a_sitemap_index() {
    let e = env().await;
    e.script(vec![ok(json!({"sitemap": []}))]).await;
    e.call(
        "list_sitemaps",
        json!({"sitemap_index": "https://example.com/index.xml"}),
    )
    .await;
    assert_eq!(
        e.request(0).await.url.query(),
        Some("sitemapIndex=https%3A%2F%2Fexample.com%2Findex.xml")
    );
}

#[tokio::test]
async fn get_sitemap_url_encodes_the_feedpath() {
    let e = env().await;
    e.script(vec![ok(json!({"path": SITEMAP, "isPending": false}))])
        .await;
    let out = e.call("get_sitemap", json!({"feedpath": SITEMAP})).await;
    assert_eq!(
        e.request(0).await.url.path(),
        "/webmasters/v3/sites/https%3A%2F%2Fexample.com%2F/sitemaps/https%3A%2F%2Fexample.com%2Fsitemap.xml"
    );
    assert_eq!(parsed(&out)["isPending"], false);
}

#[tokio::test]
async fn submit_sitemap_puts_without_a_body() {
    let e = env().await;
    e.script(vec![empty()]).await;
    let out = e.call("submit_sitemap", json!({"feedpath": SITEMAP})).await;
    let r = e.request(0).await;
    assert_eq!(r.method.as_str(), "PUT");
    assert!(r.body.is_empty());
    assert_eq!(common::header(&r, "content-type"), None);
    assert_eq!(
        out.text,
        r#"{"siteUrl":"https://example.com/","feedpath":"https://example.com/sitemap.xml","submitted":true}"#
    );
}

#[tokio::test]
async fn errors_without_a_resolvable_site() {
    let e = site(None).await;
    let out = e.call("submit_sitemap", json!({"feedpath": SITEMAP})).await;
    assert!(out.is_error);
    assert!(e.requests().await.is_empty());
}

#[tokio::test]
async fn hides_delete_sitemap_unless_destructive_tools_are_enabled() {
    let e = with(Setup {
        destructive: false,
        web_vitals: false,
        ..Setup::default()
    })
    .await;
    let names = e.registry.names();
    assert!(!names.contains(&"delete_sitemap"));
    assert_eq!(
        names
            .iter()
            .filter(|n| n.contains("sitemap"))
            .collect::<Vec<_>>(),
        vec![&"list_sitemaps", &"get_sitemap", &"submit_sitemap"]
    );
    assert!(env().await.registry.names().contains(&"delete_sitemap"));
}

#[tokio::test]
async fn delete_sitemap_issues_a_delete() {
    let e = env().await;
    e.script(vec![empty()]).await;
    let out = e.call("delete_sitemap", json!({"feedpath": SITEMAP})).await;
    let r = e.request(0).await;
    assert_eq!(r.method.as_str(), "DELETE");
    assert_eq!(body(&r), json!(null));
    assert_eq!(parsed(&out)["deleted"], true);
}

#[tokio::test]
async fn refuses_dot_segments_that_would_move_the_request_to_the_property() {
    let e = env().await;
    for args in [
        json!({"feedpath": ".."}),
        json!({"feedpath": "."}),
        json!({"feedpath": SITEMAP, "site_url": ".."}),
    ] {
        let out = e.call("delete_sitemap", args).await;
        assert!(out.is_error);
        assert_eq!(
            out.text,
            "Error: '.' and '..' are not valid site or sitemap URLs"
        );
    }
    assert!(e.requests().await.is_empty());
}
