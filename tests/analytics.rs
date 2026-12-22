mod common;

use common::{body, env, ok, parsed, site};
use serde_json::json;

fn rows() -> serde_json::Value {
    json!({
        "rows": [
            {"keys": ["mcp server"], "clicks": 12, "impressions": 100, "ctr": 0.12, "position": 3.4},
            {"keys": ["search console"], "clicks": 5, "impressions": 80, "ctr": 0.0625, "position": 7.1}
        ],
        "responseAggregationType": "byProperty"
    })
}

#[tokio::test]
async fn query_search_analytics_posts_the_full_body() {
    let e = env().await;
    e.script(vec![ok(rows())]).await;
    let out = e
        .call(
            "query_search_analytics",
            json!({
                "start_date": "2026-07-01",
                "end_date": "2026-07-31",
                "dimensions": ["query", "device"],
                "search_type": "web",
                "filters": [{"dimension": "query", "operator": "contains", "expression": "mcp", "extra": 1}],
                "aggregation_type": "byProperty",
                "row_limit": 500,
                "start_row": 500,
                "data_state": "all"
            }),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let r = e.request(0).await;
    assert_eq!(r.method.as_str(), "POST");
    assert_eq!(
        r.url.path(),
        "/webmasters/v3/sites/https%3A%2F%2Fexample.com%2F/searchAnalytics/query"
    );
    assert_eq!(
        String::from_utf8(r.body.clone()).unwrap(),
        r#"{"startDate":"2026-07-01","endDate":"2026-07-31","dimensions":["query","device"],"type":"web","dimensionFilterGroups":[{"groupType":"and","filters":[{"dimension":"query","operator":"contains","expression":"mcp"}]}],"aggregationType":"byProperty","rowLimit":500,"startRow":500,"dataState":"all"}"#
    );
    assert_eq!(
        out.text,
        r#"{"siteUrl":"https://example.com/","count":2,"rows":[{"keys":["mcp server"],"clicks":12,"impressions":100,"ctr":0.12,"position":3.4},{"keys":["search console"],"clicks":5,"impressions":80,"ctr":0.0625,"position":7.1}],"responseAggregationType":"byProperty"}"#
    );
}

#[tokio::test]
async fn query_search_analytics_defaults_row_limit_and_omits_unset_optionals() {
    let e = env().await;
    e.script(vec![ok(json!({"rows": []}))]).await;
    e.call(
        "query_search_analytics",
        json!({"start_date": "2026-07-01", "end_date": "2026-07-31", "filters": []}),
    )
    .await;
    assert_eq!(
        body(&e.request(0).await),
        json!({"startDate": "2026-07-01", "endDate": "2026-07-31", "rowLimit": 1000})
    );
}

#[tokio::test]
async fn query_search_analytics_passes_scope_branded_classification_and_new_enums() {
    let e = env().await;
    e.script(vec![ok(
        json!({"rows": [], "metadata": {"firstIncompleteDate": "2026-08-21"}}),
    )])
    .await;
    let out = e
        .call(
            "query_search_analytics",
            json!({
                "start_date": "2026-07-01",
                "end_date": "2026-07-31",
                "dimensions": ["date", "BRANDED_CLASSIFICATION"],
                "search_type": "WEB_MULTIMODAL",
                "scope": "GENERATIVE_AI",
                "filters": [{"dimension": "BRANDED_CLASSIFICATION", "operator": "NOT_EQUALS", "expression": "BRANDED"}],
                "aggregation_type": "BY_NEWS_SHOWCASE_PANEL",
                "data_state": "all"
            }),
        )
        .await;
    assert_eq!(
        body(&e.request(0).await),
        json!({
            "startDate": "2026-07-01",
            "endDate": "2026-07-31",
            "dimensions": ["date", "BRANDED_CLASSIFICATION"],
            "type": "WEB_MULTIMODAL",
            "scope": "GENERATIVE_AI",
            "dimensionFilterGroups": [{
                "groupType": "and",
                "filters": [{"dimension": "BRANDED_CLASSIFICATION", "operator": "NOT_EQUALS", "expression": "BRANDED"}]
            }],
            "aggregationType": "BY_NEWS_SHOWCASE_PANEL",
            "rowLimit": 1000,
            "dataState": "all"
        })
    );
    assert_eq!(
        parsed(&out)["metadata"],
        json!({"firstIncompleteDate": "2026-08-21"})
    );
}

#[tokio::test]
async fn query_search_analytics_enforces_its_enums_and_row_cap() {
    let e = env().await;
    let call = |args: serde_json::Value| e.call("query_search_analytics", args);
    let base = |extra: serde_json::Value| {
        let mut v = json!({"start_date": "a", "end_date": "b"});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    for bad in [
        json!({"scope": "SCOPE_UNSPECIFIED"}),
        json!({"row_limit": 25001}),
        json!({"row_limit": 0}),
    ] {
        assert!(call(base(bad))
            .await
            .text
            .contains("Input validation error"));
    }
    e.script(vec![ok(json!({})), ok(json!({}))]).await;
    for good in [
        json!({"scope": "OVERALL", "search_type": "WEB_MULTIMODAL", "aggregation_type": "BY_NEWS_SHOWCASE_PANEL", "dimensions": ["BRANDED_CLASSIFICATION"]}),
        json!({"row_limit": 25000}),
    ] {
        assert!(!call(base(good)).await.is_error);
    }
}

#[tokio::test]
async fn top_queries_defaults_to_28_days_ending_3_days_ago_with_limit_25() {
    let e = env().await;
    e.script(vec![ok(rows())]).await;
    let out = e.call("top_queries", json!({})).await;
    assert_eq!(
        String::from_utf8(e.request(0).await.body).unwrap(),
        r#"{"startDate":"2026-07-24","endDate":"2026-08-20","dimensions":["query"],"rowLimit":25}"#
    );
    assert!(out
        .text
        .starts_with(r#"{"siteUrl":"https://example.com/","startDate":"2026-07-24","endDate":"2026-08-20","count":2,"rows":"#));
}

#[tokio::test]
async fn top_queries_turns_page_country_and_device_into_equals_filters() {
    let e = env().await;
    e.script(vec![ok(json!({"rows": []}))]).await;
    e.call(
        "top_queries",
        json!({"page": "https://example.com/pricing", "country": "che", "device": "MOBILE"}),
    )
    .await;
    assert_eq!(
        body(&e.request(0).await)["dimensionFilterGroups"],
        json!([{
            "groupType": "and",
            "filters": [
                {"dimension": "page", "operator": "equals", "expression": "https://example.com/pricing"},
                {"dimension": "country", "operator": "equals", "expression": "che"},
                {"dimension": "device", "operator": "equals", "expression": "MOBILE"}
            ]
        }])
    );
}

#[tokio::test]
async fn top_queries_skips_empty_filters() {
    let e = env().await;
    e.script(vec![ok(json!({"rows": []}))]).await;
    e.call("top_queries", json!({"page": "", "country": ""}))
        .await;
    assert_eq!(body(&e.request(0).await).get("dimensionFilterGroups"), None);
}

#[tokio::test]
async fn top_queries_and_top_pages_pass_scope_through() {
    let e = env().await;
    e.script(vec![ok(json!({"rows": []})), ok(json!({"rows": []}))])
        .await;
    e.call("top_queries", json!({"scope": "GENERATIVE_AI"}))
        .await;
    e.call("top_pages", json!({"scope": "GENERATIVE_AI"})).await;
    for r in e.requests().await {
        assert_eq!(body(&r)["scope"], "GENERATIVE_AI");
    }
}

#[tokio::test]
async fn top_queries_lets_explicit_dates_win() {
    let e = env().await;
    e.script(vec![ok(json!({"rows": []}))]).await;
    let out = e
        .call(
            "top_queries",
            json!({"start_date": "2026-01-01", "end_date": "2026-01-31"}),
        )
        .await;
    let b = body(&e.request(0).await);
    assert_eq!(b["startDate"], "2026-01-01");
    assert_eq!(b["endDate"], "2026-01-31");
    assert_eq!(parsed(&out)["startDate"], "2026-01-01");
}

#[tokio::test]
async fn top_pages_groups_by_page_and_filters_by_query_substring() {
    let e = env().await;
    e.script(vec![ok(json!({"rows": []}))]).await;
    e.call("top_pages", json!({"query_contains": "mcp", "limit": 10}))
        .await;
    let b = body(&e.request(0).await);
    assert_eq!(b["dimensions"], json!(["page"]));
    assert_eq!(b["rowLimit"], 10);
    assert_eq!(
        b["dimensionFilterGroups"][0]["filters"][0],
        json!({"dimension": "query", "operator": "contains", "expression": "mcp"})
    );
}

#[tokio::test]
async fn errors_without_a_resolvable_site() {
    let e = site(None).await;
    let out = e.call("top_queries", json!({})).await;
    assert!(out.is_error);
    assert_eq!(
        out.text,
        "Error: No site URL given. Pass site_url (e.g. 'https://example.com/' or 'sc-domain:example.com') or set GOOGLE_SEARCH_CONSOLE_SITE_URL."
    );
    assert!(e.requests().await.is_empty());
}

#[tokio::test]
async fn count_reflects_missing_rows() {
    let e = env().await;
    e.script(vec![ok(json!({"responseAggregationType": "auto"}))])
        .await;
    let out = e.call("top_pages", json!({})).await;
    assert!(out
        .text
        .ends_with(r#""count":0,"responseAggregationType":"auto"}"#));
}
