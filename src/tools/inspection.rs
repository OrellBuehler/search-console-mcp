use super::shared::site_arg;
use crate::prelude::*;

pub fn register(r: &mut Registry) {
    r.tool(
        "inspect_url",
        "Inspect a URL's status in the Google index. Returns inspectionResult with indexStatusResult (verdict PASS/NEUTRAL/FAIL, coverageState e.g. 'Submitted and indexed', indexingState, lastCrawlTime, pageFetchState, robotsTxtState, googleCanonical vs userCanonical, sitemap[] and referringUrls[], crawledAs), plus ampResult and richResultsResult where applicable, and an inspectionResultLink into the Search Console UI. The URL must belong to the property (for a domain property use site_url 'sc-domain:example.com'). Quota: ~2000 calls/day per property, 600/minute — inspect selectively, not in bulk.",
        object(vec![
            ("url", string().describe("Fully-qualified URL to inspect, e.g. 'https://example.com/pricing'")),
            ("site_url", site_arg()),
            (
                "language_code",
                string().optional().describe("BCP-47 language for translated result messages, e.g. 'en-US' (default)"),
            ),
        ]),
        |ctx, a| async move {
            let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
            let url = a.req("url");
            let mut body = Map::new();
            body.insert("inspectionUrl".into(), json!(url));
            body.insert("siteUrl".into(), json!(site));
            if a.truthy("language_code") {
                put(&mut body, "languageCode", a.get("language_code"));
            }
            let res = ctx
                .inspection
                .post("/urlInspection/index:inspect", Some(&Value::Object(body)))
                .await?;
            let mut out = Map::new();
            out.insert("url".into(), json!(url));
            out.insert("siteUrl".into(), json!(site));
            js::spread(&mut out, &res);
            Ok(Value::Object(out))
        },
    );
}
