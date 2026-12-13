use crate::schema::*;

pub fn site_arg() -> S {
    string().optional().describe(
        "Search Console property: URL-prefix property like 'https://example.com/' (trailing slash) or domain property like 'sc-domain:example.com' (defaults to GOOGLE_SEARCH_CONSOLE_SITE_URL)",
    )
}

pub fn start_date_arg() -> S {
    string().optional().describe(
        "Start date YYYY-MM-DD (default: 28-day range ending 3 days ago, due to data lag)",
    )
}

pub fn end_date_arg() -> S {
    string().optional().describe(
        "End date YYYY-MM-DD, inclusive (default: 3 days ago; newer data may be incomplete)",
    )
}

pub fn country_arg() -> S {
    string()
        .optional()
        .describe("Filter to a country as ISO 3166-1 alpha-3 code, e.g. 'usa', 'che', 'deu'")
}

pub fn device_arg() -> S {
    string_enum(&["DESKTOP", "MOBILE", "TABLET"])
        .optional()
        .describe("Filter to a device type")
}

pub fn scope_arg() -> S {
    string_enum(&["OVERALL", "GENERATIVE_AI"]).optional().describe(
        "Performance scope: OVERALL (default) or GENERATIVE_AI for performance in Google's generative AI features only",
    )
}
