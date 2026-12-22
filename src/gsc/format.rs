use crate::error::{Error, Result};
use crate::js;
use serde_json::{Map, Value};

pub fn resolve_site(site_url: Option<&str>, default_site_url: Option<&str>) -> Result<String> {
    let explicit = js::trim(site_url.unwrap_or(""));
    let site = if explicit.is_empty() {
        js::trim(default_site_url.unwrap_or(""))
    } else {
        explicit
    };
    if site.is_empty() {
        return Err(Error::new(
            "No site URL given. Pass site_url (e.g. 'https://example.com/' or 'sc-domain:example.com') or set GOOGLE_SEARCH_CONSOLE_SITE_URL.",
        ));
    }
    Ok(site.to_string())
}

const DAY: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

pub fn default_date_range(days: i64, lag_days: i64, now_ms: f64) -> (String, String) {
    let end = now_ms - lag_days as f64 * DAY;
    let start = end - (days - 1) as f64 * DAY;
    (iso_date(start), iso_date(end))
}

fn iso_date(ms: f64) -> String {
    let days = (ms / DAY).floor() as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn counted(res: &Value, key: &str) -> Result<Map<String, Value>> {
    if res.is_null() {
        return Err(Error::null_read(key));
    }
    let count = match js::prop(res, key).filter(|v| !v.is_null()) {
        Some(items) => js::length(items),
        None => Some(0.into()),
    };
    let mut out = Map::new();
    out.insert("count".into(), count.clone().unwrap_or(Value::Null));
    js::spread(&mut out, res);
    if count.is_none() && js::prop(res, "count").is_none() {
        out.shift_remove("count");
    }
    Ok(out)
}

pub fn put(map: &mut Map<String, Value>, key: &str, value: Option<&Value>) {
    if let Some(v) = value {
        map.insert(key.into(), v.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: f64 = 1_787_486_400_000.0;

    #[test]
    fn prefers_the_explicit_site_and_trims() {
        assert_eq!(
            resolve_site(Some("https://a.com/"), Some("https://b.com/")).unwrap(),
            "https://a.com/"
        );
        assert_eq!(
            resolve_site(Some("  "), Some(" sc-domain:example.com ")).unwrap(),
            "sc-domain:example.com"
        );
        let e = resolve_site(None, None).unwrap_err().to_string();
        assert!(e.starts_with("Error: No site URL given"));
        assert!(resolve_site(Some(""), Some(""))
            .unwrap_err()
            .message
            .contains("GOOGLE_SEARCH_CONSOLE_SITE_URL"));
    }

    #[test]
    fn default_range_ends_three_days_ago_and_spans_28_days() {
        assert_eq!(
            default_date_range(28, 3, NOW),
            ("2026-07-24".to_string(), "2026-08-20".to_string())
        );
        assert_eq!(
            default_date_range(7, 0, NOW),
            ("2026-08-17".to_string(), "2026-08-23".to_string())
        );
        assert_eq!(
            default_date_range(28, 3, 1_709_294_400_000.0),
            ("2024-01-31".to_string(), "2024-02-27".to_string())
        );
        assert_eq!(iso_date(-1.0), "1969-12-31");
    }

    #[test]
    fn counts_like_the_spread_in_the_original() {
        let out = counted(&json!({"rows": [1, 2], "x": 1}), "rows").unwrap();
        assert_eq!(
            Value::Object(out),
            json!({"count": 2, "rows": [1, 2], "x": 1})
        );
        let out = counted(&json!({"x": 1, "count": 9}), "rows").unwrap();
        assert_eq!(js::stringify(&Value::Object(out)), r#"{"count":9,"x":1}"#);
        let out = counted(&json!({"rows": 5}), "rows").unwrap();
        assert_eq!(Value::Object(out), json!({"rows": 5}));
        let out = counted(&json!({"rows": 5, "count": 1}), "rows").unwrap();
        assert_eq!(
            js::stringify(&Value::Object(out)),
            r#"{"count":1,"rows":5}"#
        );
        assert_eq!(
            counted(&json!(null), "rows").unwrap_err().to_string(),
            "TypeError: Cannot read properties of null (reading 'rows')"
        );
    }
}
