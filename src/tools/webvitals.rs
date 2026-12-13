use crate::gsc::client::GscClient;
use crate::prelude::*;
use std::future::Future;
use url::Url;

const KEY_AUDITS: [&str; 7] = [
    "first-contentful-paint",
    "largest-contentful-paint",
    "total-blocking-time",
    "cumulative-layout-shift",
    "speed-index",
    "interactive",
    "server-response-time",
];

const NO_DATA: &str = "The Chrome UX Report has no data for this origin or URL (not enough real-user traffic). Try the origin instead of a URL, or another form factor.";

fn origin_of(site: Option<&str>) -> Result<Option<String>> {
    let value = js::trim(site.unwrap_or(""));
    let lower = value.get(..8).unwrap_or(value).to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Ok(None);
    }
    let url = Url::parse(value).map_err(|_| Error::named("TypeError", "Invalid URL"))?;
    Ok(Some(url.origin().ascii_serialization()))
}

async fn lookup(run: impl Future<Output = Result<Value>>) -> Result<Value> {
    match run.await {
        Err(e) if e.to_string().starts_with("Error: 404 ") => {
            Ok(json!({"found": false, "message": NO_DATA}))
        }
        other => other,
    }
}

fn pick(audit: &Value) -> Value {
    let mut out = Map::new();
    for key in [
        "id",
        "title",
        "score",
        "numericValue",
        "numericUnit",
        "displayValue",
    ] {
        put(&mut out, key, js::prop(audit, key));
    }
    Value::Object(out)
}

fn or_empty(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => json!({}),
        Some(v) => v.clone(),
    }
}

fn summarize(res: &Value) -> Result<Value> {
    if res.is_null() {
        return Err(Error::null_read("lighthouseResult"));
    }
    let lh = or_empty(js::prop(res, "lighthouseResult"));
    let audits = or_empty(js::prop(&lh, "audits"));

    let mut categories = Map::new();
    for (key, category) in js::entries(&or_empty(js::prop(&lh, "categories"))) {
        if category.is_null() {
            return Err(Error::null_read("title"));
        }
        let mut entry = Map::new();
        put(&mut entry, "title", js::prop(&category, "title"));
        put(&mut entry, "score", js::prop(&category, "score"));
        categories.insert(key, Value::Object(entry));
    }

    let lab: Vec<Value> = KEY_AUDITS
        .iter()
        .filter_map(|id| js::prop(&audits, id).filter(|a| js::truthy(Some(a))))
        .map(pick)
        .collect();

    let mut failed = Vec::new();
    for (_, audit) in js::entries(&audits) {
        if audit.is_null() {
            return Err(Error::null_read("scoreDisplayMode"));
        }
        let mode = js::prop(&audit, "scoreDisplayMode").and_then(Value::as_str);
        let score = js::prop(&audit, "score").and_then(Value::as_f64);
        let id = js::prop(&audit, "id").and_then(Value::as_str);
        if matches!(mode, Some("binary" | "numeric"))
            && score.is_some_and(|s| s < 0.9)
            && !id.is_some_and(|id| KEY_AUDITS.contains(&id))
        {
            failed.push(pick(&audit));
        }
    }

    let mut out = Map::new();
    put(&mut out, "id", js::prop(res, "id"));
    put(
        &mut out,
        "analysisUTCTimestamp",
        js::prop(res, "analysisUTCTimestamp"),
    );
    for key in [
        "requestedUrl",
        "finalUrl",
        "fetchTime",
        "lighthouseVersion",
        "runWarnings",
        "runtimeError",
    ] {
        put(&mut out, key, js::prop(&lh, key));
    }
    out.insert("categories".into(), Value::Object(categories));
    out.insert("lab".into(), Value::Array(lab));
    out.insert("failedAudits".into(), Value::Array(failed));
    put(
        &mut out,
        "loadingExperience",
        js::prop(res, "loadingExperience"),
    );
    put(
        &mut out,
        "originLoadingExperience",
        js::prop(res, "originLoadingExperience"),
    );
    Ok(Value::Object(out))
}

fn pagespeed_query(a: &Args) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("url", a.req("url"));
    if a.truthy("strategy") {
        query.append_pair("strategy", a.req("strategy"));
    }
    for category in a.strings("categories") {
        query.append_pair("category", &category);
    }
    if a.truthy("locale") {
        query.append_pair("locale", a.req("locale"));
    }
    query.finish()
}

async fn core_web_vitals(ctx: Ctx, crux: GscClient, a: Args) -> Result<Value> {
    if a.truthy("origin") && a.truthy("url") {
        return Err(Error::new("Pass either origin or url, not both."));
    }
    let mut target = Map::new();
    if a.truthy("url") {
        put(&mut target, "url", a.get("url"));
    } else {
        put(&mut target, "origin", a.get("origin"));
    }
    if !js::truthy(target.get("url")) && !js::truthy(target.get("origin")) {
        let Some(fallback) = origin_of(ctx.site_url.as_deref())? else {
            return Err(Error::new(
                "No origin or url given. Pass origin (e.g. 'https://example.com') or url, or set GOOGLE_SEARCH_CONSOLE_SITE_URL to a URL-prefix property.",
            ));
        };
        target.insert("origin".into(), json!(fallback));
    }
    let mut body = target.clone();
    put(&mut body, "formFactor", a.get("form_factor"));
    put(&mut body, "metrics", a.get("metrics"));
    let current =
        lookup(crux.post("/records:queryRecord", Some(&Value::Object(body.clone())))).await?;
    let mut out = target;
    out.insert("current".into(), current);
    if !a.truthy("include_history") {
        return Ok(Value::Object(out));
    }
    put(&mut body, "collectionPeriodCount", a.get("history_periods"));
    let history =
        lookup(crux.post("/records:queryHistoryRecord", Some(&Value::Object(body)))).await?;
    out.insert("history".into(), history);
    Ok(Value::Object(out))
}

pub fn register(r: &mut Registry) {
    let Some(web_vitals) = r.ctx.web_vitals.clone() else {
        return;
    };
    let crux = web_vitals.crux;
    let pagespeed = web_vitals.pagespeed;

    r.tool(
        "get_core_web_vitals",
        "Real-user Core Web Vitals for an origin or a single URL from the Chrome UX Report (CrUX) API: field data from Chrome users over a rolling 28-day window, the same data as the Search Console Core Web Vitals report. Returns record.metrics keyed by metric name (largest_contentful_paint, interaction_to_next_paint, cumulative_layout_shift, first_contentful_paint, experimental_time_to_first_byte, ...), each with a histogram of good / needs-improvement / poor densities and percentiles.p75 (the value Google assesses), plus record.collectionPeriod and urlNormalizationDetails. Good / poor thresholds at p75: LCP 2500 / 4000 ms, INP 200 / 500 ms, CLS 0.1 / 0.25, FCP 1800 / 3000 ms, TTFB 800 / 1800 ms. Pass exactly one of origin or url (URL-level data needs enough traffic; otherwise found is false - fall back to the origin); with neither, the origin of GOOGLE_SEARCH_CONSOLE_SITE_URL is used when it is a URL-prefix property. Omit form_factor for all devices combined. Set include_history to also get the timeseries (weekly collection periods) in history.record: collectionPeriods[] plus per-metric percentilesTimeseries.p75s[] and histogramTimeseries[].densities[], index-aligned with collectionPeriods. Needs GOOGLE_API_KEY. For lab-based diagnostics of one URL use run_pagespeed.",
        object(vec![
            ("origin", string().optional().describe("Origin to look up, e.g. 'https://example.com' (all pages aggregated)")),
            ("url", string().optional().describe("Single page URL to look up, e.g. 'https://example.com/pricing'")),
            (
                "form_factor",
                string_enum(&["PHONE", "DESKTOP", "TABLET", "ALL_FORM_FACTORS"])
                    .optional()
                    .describe("Device class (default: all device classes combined)"),
            ),
            (
                "metrics",
                array(string()).optional().describe("Restrict the response to these metrics, e.g. ['largest_contentful_paint','interaction_to_next_paint','cumulative_layout_shift']. Also: first_contentful_paint, first_input_delay, experimental_time_to_first_byte (default: every metric with data)"),
            ),
            ("include_history", boolean().optional().describe("Also fetch the timeseries of past collection periods (default: false)")),
            (
                "history_periods",
                int().min(1).max(40).optional().describe("Number of weekly collection periods in the history (default: 25, max 40)"),
            ),
        ]),
        move |ctx, a| core_web_vitals(ctx, crux.clone(), a),
    );

    r.tool(
        "run_pagespeed",
        "Run a PageSpeed Insights (Lighthouse) analysis of one public URL. Takes 10-60 seconds. Returns categories (0-1 scores, performance by default), lab (Lighthouse metric audits: first-contentful-paint, largest-contentful-paint, total-blocking-time, cumulative-layout-shift, speed-index, interactive, server-response-time, each with numericValue, numericUnit and displayValue), failedAudits (audits scoring below 0.9 with the fix title and displayValue), and loadingExperience / originLoadingExperience (the CrUX field data for the page and its origin). Lab data is a single simulated load and varies between runs; for real-user data over time use get_core_web_vitals. Needs GOOGLE_API_KEY.",
        object(vec![
            ("url", string().describe("Public URL to analyze, e.g. 'https://example.com/pricing'")),
            (
                "strategy",
                string_enum(&["MOBILE", "DESKTOP"])
                    .optional()
                    .describe("Device to emulate (default: DESKTOP, the API default)"),
            ),
            (
                "categories",
                array(string_enum(&["PERFORMANCE", "ACCESSIBILITY", "BEST_PRACTICES", "SEO", "AGENTIC_BROWSING"]))
                    .optional()
                    .describe("Lighthouse categories to run (default: PERFORMANCE only)"),
            ),
            ("locale", string().optional().describe("Locale for the audit titles and display values, e.g. 'de' (default: en)")),
        ]),
        move |_, a| {
            let pagespeed = pagespeed.clone();
            async move {
                let path = format!("/runPagespeed?{}", pagespeed_query(&a));
                let res = pagespeed.get(&path, &[]).await?;
                summarize(&res)
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_of_follows_the_url_parser() {
        assert_eq!(
            origin_of(Some(" HTTPS://Example.COM:443/section/ ")).unwrap(),
            Some("https://example.com".into())
        );
        assert_eq!(
            origin_of(Some("http://example.com:8080/")).unwrap(),
            Some("http://example.com:8080".into())
        );
        assert_eq!(origin_of(Some("sc-domain:example.com")).unwrap(), None);
        assert_eq!(origin_of(None).unwrap(), None);
        assert_eq!(
            origin_of(Some("https://")).unwrap_err().to_string(),
            "TypeError: Invalid URL"
        );
    }

    #[test]
    fn summarize_matches_the_property_access_of_the_original() {
        assert_eq!(
            summarize(&json!(null)).unwrap_err().to_string(),
            "TypeError: Cannot read properties of null (reading 'lighthouseResult')"
        );
        assert_eq!(
            js::stringify(&summarize(&json!({"id": null, "lighthouseResult": null})).unwrap()),
            r#"{"id":null,"categories":{},"lab":[],"failedAudits":[]}"#
        );
        let res = json!({"lighthouseResult": {"audits": {"a": null}}});
        assert_eq!(
            summarize(&res).unwrap_err().to_string(),
            "TypeError: Cannot read properties of null (reading 'scoreDisplayMode')"
        );
    }
}
