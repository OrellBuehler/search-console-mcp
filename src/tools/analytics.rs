use super::shared::*;
use crate::prelude::*;

fn filter(dimension: &str, operator: &str, expression: &str) -> Value {
    json!({"dimension": dimension, "operator": operator, "expression": expression})
}

fn filter_groups(filters: &[Value]) -> Option<Value> {
    if filters.is_empty() {
        return None;
    }
    Some(json!([{"groupType": "and", "filters": filters}]))
}

async fn run_query(ctx: &Ctx, site: &str, body: Map<String, Value>) -> Result<Map<String, Value>> {
    let res = ctx
        .client
        .post(
            &format!("/sites/{}/searchAnalytics/query", enc(site)),
            Some(&Value::Object(body)),
        )
        .await?;
    counted(&res, "rows")
}

async fn top(ctx: Ctx, a: Args, dimension: &str, filters: Vec<Value>) -> Result<Value> {
    let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
    let (start, end) = default_date_range(28, 3, ctx.now());
    let mut body = Map::new();
    body.insert(
        "startDate".into(),
        a.get("start_date").cloned().unwrap_or(json!(start)),
    );
    body.insert(
        "endDate".into(),
        a.get("end_date").cloned().unwrap_or(json!(end)),
    );
    body.insert("dimensions".into(), json!([dimension]));
    put(&mut body, "scope", a.get("scope"));
    put(
        &mut body,
        "dimensionFilterGroups",
        filter_groups(&filters).as_ref(),
    );
    body.insert(
        "rowLimit".into(),
        a.get("limit").cloned().unwrap_or(json!(25)),
    );
    let mut out = Map::new();
    out.insert("siteUrl".into(), json!(site));
    out.insert("startDate".into(), body["startDate"].clone());
    out.insert("endDate".into(), body["endDate"].clone());
    out.extend(run_query(&ctx, &site, body).await?);
    Ok(Value::Object(out))
}

fn equals_filters(a: &Args) -> Vec<Value> {
    let mut filters = Vec::new();
    if a.truthy("country") {
        filters.push(filter("country", "equals", a.req("country")));
    }
    if a.truthy("device") {
        filters.push(filter("device", "equals", a.req("device")));
    }
    filters
}

pub fn register(r: &mut Registry) {
    r.tool(
        "query_search_analytics",
        "Query Google Search performance data for a property. Returns rows[] where each row has keys[] (one value per requested dimension, in order) plus clicks, impressions, ctr (0-1) and position (average, 1 = top). Rows are sorted by clicks descending (by date when grouping by date). When data_state is 'all' or 'hourly_all' the response may include metadata.firstIncompleteDate (grouping by date) or metadata.firstIncompleteHour (grouping by hour), in America/Los_Angeles time: all values from that date/hour on are still being collected and may change; it is absent when the range holds no incomplete data. Data lags ~2-3 days and is retained for 16 months; totals are privacy-filtered so summed rows can undercount. Max 25000 rows per call; if count equals row_limit, fetch the next page with start_row = previous start_row + row_limit (a response with fewer rows is the last page). The 'hour' dimension requires data_state 'hourly_all' and a date range within the last 10 days. Set scope 'GENERATIVE_AI' for performance in Google's generative AI features (AI Overviews / AI Mode) only. The 'BRANDED_CLASSIFICATION' dimension splits rows into BRANDED and NON_BRANDED queries. For a quick overview use top_queries or top_pages instead.",
        object(vec![
            ("site_url", site_arg()),
            ("start_date", string().describe("Start date YYYY-MM-DD (data is retained for 16 months)")),
            ("end_date", string().describe("End date YYYY-MM-DD, inclusive (data for the last ~2-3 days is incomplete)")),
            (
                "dimensions",
                array(string_enum(&[
                    "date",
                    "query",
                    "page",
                    "country",
                    "device",
                    "searchAppearance",
                    "hour",
                    "BRANDED_CLASSIFICATION",
                ]))
                .optional()
                .describe("Dimensions to group by, e.g. ['query'] or ['date','device']. Omit for aggregate totals over the whole range."),
            ),
            (
                "search_type",
                string_enum(&["web", "image", "video", "news", "discover", "googleNews", "WEB_MULTIMODAL"])
                    .optional()
                    .describe("Search surface to report on (default: web). 'discover' and 'googleNews' don't support the query/page dimensions the same way. 'WEB_MULTIMODAL' is web multimodal search."),
            ),
            ("scope", scope_arg()),
            (
                "filters",
                array(object(vec![
                    (
                        "dimension",
                        string_enum(&["query", "page", "country", "device", "searchAppearance", "BRANDED_CLASSIFICATION"]),
                    ),
                    (
                        "operator",
                        string_enum(&["equals", "NOT_EQUALS", "contains", "notContains", "includingRegex", "excludingRegex"]),
                    ),
                    ("expression", string()),
                ]))
                .optional()
                .describe("Filters ANDed together, e.g. [{dimension:'query',operator:'contains',expression:'mcp'}]. Regex operators use RE2 syntax. NOT_EQUALS excludes exact matches. BRANDED_CLASSIFICATION takes BRANDED or NON_BRANDED, e.g. {dimension:'BRANDED_CLASSIFICATION',operator:'equals',expression:'NON_BRANDED'}."),
            ),
            (
                "aggregation_type",
                string_enum(&["auto", "byPage", "byProperty", "BY_NEWS_SHOWCASE_PANEL"])
                    .optional()
                    .describe("How to aggregate (default: auto). byProperty is not supported with the page dimension. BY_NEWS_SHOWCASE_PANEL aggregates News Showcase panel data."),
            ),
            ("row_limit", int().min(1).max(25000).optional().describe("Max rows to return (default: 1000, max 25000)")),
            ("start_row", int().min(0).optional().describe("Zero-based row offset for pagination (default: 0)")),
            (
                "data_state",
                string_enum(&["final", "all", "hourly_all"])
                    .optional()
                    .describe("'final' (default) for finalized data only, 'all' to include fresh data, 'hourly_all' when grouping by hour"),
            ),
        ]),
        |ctx, a| async move {
            let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
            let mut body = Map::new();
            put(&mut body, "startDate", a.get("start_date"));
            put(&mut body, "endDate", a.get("end_date"));
            put(&mut body, "dimensions", a.get("dimensions"));
            put(&mut body, "type", a.get("search_type"));
            put(&mut body, "scope", a.get("scope"));
            if let Some(Value::Array(filters)) = a.get("filters") {
                put(&mut body, "dimensionFilterGroups", filter_groups(filters).as_ref());
            }
            put(&mut body, "aggregationType", a.get("aggregation_type"));
            body.insert("rowLimit".into(), a.get("row_limit").cloned().unwrap_or(json!(1000)));
            put(&mut body, "startRow", a.get("start_row"));
            put(&mut body, "dataState", a.get("data_state"));
            let mut out = Map::new();
            out.insert("siteUrl".into(), json!(site));
            out.extend(run_query(&ctx, &site, body).await?);
            Ok(Value::Object(out))
        },
    );

    r.tool(
        "top_queries",
        "Top search queries for a property by clicks. Each row has keys[0] = the query plus clicks, impressions, ctr (0-1) and position (average, 1 = top). Defaults to the last 28 days ending 3 days ago (data lag). Optionally narrow to one page, country or device, or to generative AI features with scope. For other dimensions, regex filters, Discover/News data or pagination use query_search_analytics.",
        object(vec![
            ("site_url", site_arg()),
            ("start_date", start_date_arg()),
            ("end_date", end_date_arg()),
            ("limit", int().min(1).max(25000).optional().describe("Max queries to return (default: 25)")),
            ("page", string().optional().describe("Restrict to one page's queries, full URL e.g. 'https://example.com/pricing'")),
            ("country", country_arg()),
            ("device", device_arg()),
            ("scope", scope_arg()),
        ]),
        |ctx, a| async move {
            let mut filters = Vec::new();
            if a.truthy("page") {
                filters.push(filter("page", "equals", a.req("page")));
            }
            filters.extend(equals_filters(&a));
            top(ctx, a, "query", filters).await
        },
    );

    r.tool(
        "top_pages",
        "Top pages for a property by clicks from Google Search. Each row has keys[0] = the page URL plus clicks, impressions, ctr (0-1) and position (average, 1 = top). Defaults to the last 28 days ending 3 days ago (data lag). Optionally narrow to queries containing a string, to a country or device, or to generative AI features with scope. For other dimensions, regex filters, Discover/News data or pagination use query_search_analytics.",
        object(vec![
            ("site_url", site_arg()),
            ("start_date", start_date_arg()),
            ("end_date", end_date_arg()),
            ("limit", int().min(1).max(25000).optional().describe("Max pages to return (default: 25)")),
            ("query_contains", string().optional().describe("Only count impressions/clicks from queries containing this substring")),
            ("country", country_arg()),
            ("device", device_arg()),
            ("scope", scope_arg()),
        ]),
        |ctx, a| async move {
            let mut filters = Vec::new();
            if a.truthy("query_contains") {
                filters.push(filter("query", "contains", a.req("query_contains")));
            }
            filters.extend(equals_filters(&a));
            top(ctx, a, "page", filters).await
        },
    );
}
