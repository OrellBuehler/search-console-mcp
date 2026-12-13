mod common;

use common::{empty, env, ok, parsed, site, with, Setup};
use serde_json::json;

#[tokio::test]
async fn list_sites_fetches_all_properties() {
    let e = env().await;
    e.script(vec![ok(
        json!({"siteEntry": [{"siteUrl": "sc-domain:example.com", "permissionLevel": "siteOwner"}]}),
    )])
    .await;
    let out = e.call("list_sites", json!({})).await;
    assert_eq!(e.request(0).await.url.path(), "/webmasters/v3/sites");
    assert_eq!(
        out.text,
        r#"{"count":1,"siteEntry":[{"siteUrl":"sc-domain:example.com","permissionLevel":"siteOwner"}]}"#
    );
}

#[tokio::test]
async fn list_sites_without_arguments_and_with_extra_keys() {
    let e = env().await;
    e.script(vec![ok(json!({})), ok(json!({}))]).await;
    assert_eq!(
        e.registry.call("list_sites", None).await.text,
        r#"{"count":0}"#
    );
    assert_eq!(
        e.call("list_sites", json!({"x": 1})).await.text,
        r#"{"count":0}"#
    );
}

#[tokio::test]
async fn get_site_url_encodes_the_default_site() {
    let e = env().await;
    e.script(vec![ok(json!({"siteUrl": "https://example.com/"}))])
        .await;
    let out = e.call("get_site", json!({})).await;
    let r = e.request(0).await;
    assert_eq!(
        r.url.path(),
        "/webmasters/v3/sites/https%3A%2F%2Fexample.com%2F"
    );
    assert_eq!(r.url.query(), None);
    assert_eq!(common::header(&r, "authorization"), Some("Bearer tok"));
    assert_eq!(common::header(&r, "accept"), Some("application/json"));
    assert_eq!(out.text, r#"{"siteUrl":"https://example.com/"}"#);
}

#[tokio::test]
async fn get_site_errors_without_any_site() {
    let e = site(None).await;
    let out = e.call("get_site", json!({})).await;
    assert!(out.is_error);
    assert!(out.text.contains("No site URL given"));
    assert!(e.requests().await.is_empty());
}

#[tokio::test]
async fn add_site_puts_the_explicit_site_and_never_uses_the_default() {
    let e = env().await;
    e.script(vec![empty()]).await;
    let out = e
        .call("add_site", json!({"site_url": "sc-domain:new.com"}))
        .await;
    let r = e.request(0).await;
    assert_eq!(r.url.path(), "/webmasters/v3/sites/sc-domain%3Anew.com");
    assert_eq!(r.method.as_str(), "PUT");
    assert_eq!(out.text, r#"{"siteUrl":"sc-domain:new.com","added":true}"#);
    let missing = e.call("add_site", json!({})).await;
    assert!(missing.is_error);
    assert_eq!(e.requests().await.len(), 1);
}

#[tokio::test]
async fn hides_delete_site_unless_destructive_tools_are_enabled() {
    let e = with(Setup {
        destructive: false,
        web_vitals: false,
        ..Setup::default()
    })
    .await;
    assert_eq!(
        e.registry.names(),
        vec![
            "query_search_analytics",
            "top_queries",
            "top_pages",
            "list_sitemaps",
            "get_sitemap",
            "submit_sitemap",
            "list_sites",
            "get_site",
            "add_site",
            "inspect_url"
        ]
    );
}

#[tokio::test]
async fn delete_site_issues_a_delete_for_the_explicit_site() {
    let e = site(None).await;
    e.script(vec![empty()]).await;
    let out = e
        .call(
            "delete_site",
            json!({"site_url": "https://old.example.com/"}),
        )
        .await;
    let r = e.request(0).await;
    assert_eq!(
        r.url.path(),
        "/webmasters/v3/sites/https%3A%2F%2Fold.example.com%2F"
    );
    assert_eq!(r.method.as_str(), "DELETE");
    assert_eq!(parsed(&out)["deleted"], true);
}
