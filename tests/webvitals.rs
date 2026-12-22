mod common;

use common::{body, env, ok, parsed, raw, site};
use serde_json::{json, Value};

fn record() -> Value {
    json!({
        "record": {
            "key": {"origin": "https://example.com"},
            "metrics": {
                "largest_contentful_paint": {
                    "histogram": [{"start": 0, "end": 2500, "density": 0.8}],
                    "percentiles": {"p75": 2100}
                }
            },
            "collectionPeriod": {"firstDate": {"year": 2026, "month": 7, "day": 1}}
        }
    })
}

fn pagespeed() -> Value {
    json!({
        "id": "https://example.com/",
        "analysisUTCTimestamp": "2026-08-23T12:00:00.000Z",
        "loadingExperience": {"overall_category": "FAST"},
        "originLoadingExperience": {"overall_category": "AVERAGE"},
        "lighthouseResult": {
            "requestedUrl": "https://example.com/",
            "finalUrl": "https://example.com/",
            "lighthouseVersion": "12.0.0",
            "categories": {"performance": {"id": "performance", "title": "Performance", "score": 0.87}},
            "audits": {
                "largest-contentful-paint": {
                    "id": "largest-contentful-paint",
                    "title": "Largest Contentful Paint",
                    "score": 0.7,
                    "scoreDisplayMode": "numeric",
                    "numericValue": 3100,
                    "numericUnit": "millisecond",
                    "displayValue": "3.1 s"
                },
                "render-blocking-resources": {
                    "id": "render-blocking-resources",
                    "title": "Eliminate render-blocking resources",
                    "score": 0.5,
                    "scoreDisplayMode": "metricSavings",
                    "displayValue": "Potential savings of 300 ms"
                },
                "unused-css-rules": {
                    "id": "unused-css-rules",
                    "title": "Reduce unused CSS",
                    "score": 0.4,
                    "scoreDisplayMode": "numeric",
                    "displayValue": "Potential savings of 40 KiB"
                },
                "is-on-https": {"id": "is-on-https", "title": "Uses HTTPS", "score": 1, "scoreDisplayMode": "binary"}
            }
        }
    })
}

#[tokio::test]
async fn get_core_web_vitals_queries_an_origin_with_the_api_key_header() {
    let e = site(Some("https://example.com/section/")).await;
    e.script(vec![ok(record())]).await;
    let out = e
        .call(
            "get_core_web_vitals",
            json!({"origin": "https://example.com", "form_factor": "PHONE", "metrics": ["largest_contentful_paint"]}),
        )
        .await;
    let r = e.request(0).await;
    assert_eq!(r.url.path(), "/v1/records:queryRecord");
    assert_eq!(r.url.query(), None);
    assert_eq!(r.method.as_str(), "POST");
    assert_eq!(common::header(&r, "x-goog-api-key"), Some("key"));
    assert_eq!(common::header(&r, "authorization"), None);
    assert_eq!(
        String::from_utf8(r.body.clone()).unwrap(),
        r#"{"origin":"https://example.com","formFactor":"PHONE","metrics":["largest_contentful_paint"]}"#
    );
    let payload = parsed(&out);
    assert_eq!(payload["origin"], "https://example.com");
    assert_eq!(
        payload["current"]["record"]["metrics"]["largest_contentful_paint"]["percentiles"]["p75"],
        2100
    );
    assert_eq!(payload.get("history"), None);
}

#[tokio::test]
async fn get_core_web_vitals_queries_a_url() {
    let e = env().await;
    e.script(vec![ok(record())]).await;
    e.call(
        "get_core_web_vitals",
        json!({"url": "https://example.com/pricing"}),
    )
    .await;
    assert_eq!(
        body(&e.request(0).await),
        json!({"url": "https://example.com/pricing"})
    );
}

#[tokio::test]
async fn get_core_web_vitals_defaults_to_the_origin_of_the_default_site() {
    let e = site(Some("https://example.com/section/")).await;
    e.script(vec![ok(record()), ok(record())]).await;
    e.call("get_core_web_vitals", json!({})).await;
    e.call("get_core_web_vitals", json!({"origin": "", "url": ""}))
        .await;
    for r in e.requests().await {
        assert_eq!(body(&r), json!({"origin": "https://example.com"}));
    }
}

#[tokio::test]
async fn get_core_web_vitals_fetches_the_history_when_asked() {
    let e = env().await;
    e.script(vec![
        ok(record()),
        ok(json!({"record": {"collectionPeriods": [{}], "metrics": {}}})),
    ])
    .await;
    let out = e
        .call(
            "get_core_web_vitals",
            json!({"origin": "https://example.com", "include_history": true, "history_periods": 10}),
        )
        .await;
    let r = e.request(1).await;
    assert_eq!(r.url.path(), "/v1/records:queryHistoryRecord");
    assert_eq!(
        String::from_utf8(r.body.clone()).unwrap(),
        r#"{"origin":"https://example.com","collectionPeriodCount":10}"#
    );
    assert_eq!(
        parsed(&out)["history"]["record"]["collectionPeriods"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn get_core_web_vitals_reports_missing_data_instead_of_failing() {
    let e = env().await;
    e.script(vec![raw(
        404,
        r#"{"error":{"message":"chrome ux report data not found"}}"#,
    )])
    .await;
    let out = e
        .call(
            "get_core_web_vitals",
            json!({"url": "https://example.com/rare"}),
        )
        .await;
    assert!(!out.is_error);
    assert_eq!(
        out.text,
        r#"{"url":"https://example.com/rare","current":{"found":false,"message":"The Chrome UX Report has no data for this origin or URL (not enough real-user traffic). Try the origin instead of a URL, or another form factor."}}"#
    );
}

#[tokio::test]
async fn get_core_web_vitals_rejects_origin_with_url_and_a_missing_target() {
    let e = env().await;
    let both = e
        .call(
            "get_core_web_vitals",
            json!({"origin": "https://example.com", "url": "https://example.com/a"}),
        )
        .await;
    assert!(both.is_error);
    assert_eq!(both.text, "Error: Pass either origin or url, not both.");
    let none = site(Some("sc-domain:example.com"))
        .await
        .call("get_core_web_vitals", json!({}))
        .await;
    assert!(none.is_error);
    assert!(none.text.contains("No origin or url given"));
    assert!(e.requests().await.is_empty());
}

#[tokio::test]
async fn get_core_web_vitals_surfaces_other_api_errors() {
    let e = env().await;
    e.script(vec![raw(403, "API key not valid")]).await;
    let out = e
        .call(
            "get_core_web_vitals",
            json!({"origin": "https://example.com"}),
        )
        .await;
    assert!(out.is_error);
    assert_eq!(out.text, "Error: 403 Forbidden: API key not valid");
}

#[tokio::test]
async fn get_core_web_vitals_limits_history_periods() {
    let e = env().await;
    let out = e
        .call("get_core_web_vitals", json!({"history_periods": 41}))
        .await;
    assert!(out
        .text
        .contains("Too big: expected number to be <=40 at history_periods"));
    e.script(vec![ok(record())]).await;
    let out = e
        .call("get_core_web_vitals", json!({"history_periods": 40}))
        .await;
    assert!(!out.is_error);
}

#[tokio::test]
async fn run_pagespeed_sends_repeated_category_params_and_summarizes() {
    let e = env().await;
    e.script(vec![ok(pagespeed())]).await;
    let out = e
        .call(
            "run_pagespeed",
            json!({"url": "https://example.com/", "strategy": "MOBILE", "categories": ["PERFORMANCE", "SEO"], "locale": "de"}),
        )
        .await;
    let r = e.request(0).await;
    assert_eq!(r.url.path(), "/pagespeedonline/v5/runPagespeed");
    assert_eq!(r.method.as_str(), "GET");
    assert_eq!(common::header(&r, "x-goog-api-key"), Some("key"));
    assert_eq!(
        r.url.query(),
        Some("url=https%3A%2F%2Fexample.com%2F&strategy=MOBILE&category=PERFORMANCE&category=SEO&locale=de")
    );
    assert_eq!(
        out.text,
        r#"{"id":"https://example.com/","analysisUTCTimestamp":"2026-08-23T12:00:00.000Z","requestedUrl":"https://example.com/","finalUrl":"https://example.com/","lighthouseVersion":"12.0.0","categories":{"performance":{"title":"Performance","score":0.87}},"lab":[{"id":"largest-contentful-paint","title":"Largest Contentful Paint","score":0.7,"numericValue":3100,"numericUnit":"millisecond","displayValue":"3.1 s"}],"failedAudits":[{"id":"unused-css-rules","title":"Reduce unused CSS","score":0.4,"displayValue":"Potential savings of 40 KiB"}],"loadingExperience":{"overall_category":"FAST"},"originLoadingExperience":{"overall_category":"AVERAGE"}}"#
    );
}

#[tokio::test]
async fn run_pagespeed_sends_only_the_url_by_default_and_reports_errors() {
    let e = env().await;
    e.script(vec![ok(json!({})), raw(429, "quota")]).await;
    let out = e
        .call("run_pagespeed", json!({"url": "https://example.com/"}))
        .await;
    assert_eq!(out.text, r#"{"categories":{},"lab":[],"failedAudits":[]}"#);
    assert_eq!(
        e.request(0).await.url.query(),
        Some("url=https%3A%2F%2Fexample.com%2F")
    );
    let out = e
        .call("run_pagespeed", json!({"url": "https://example.com/"}))
        .await;
    assert!(out.is_error);
    assert_eq!(out.text, "Error: 429 Too Many Requests: quota");
}
