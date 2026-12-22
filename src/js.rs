use serde::Deserialize;
use serde_json::{Map, Value};

const MAX_DEPTH: usize = 512;

pub fn number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let sci = format!("{:e}", n.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n10 = exp + 1;
    let body = if k <= n10 && n10 <= 21 {
        format!("{digits}{}", "0".repeat((n10 - k) as usize))
    } else if 0 < n10 && n10 <= 21 {
        format!("{}.{}", &digits[..n10 as usize], &digits[n10 as usize..])
    } else if -6 < n10 && n10 <= 0 {
        format!("0.{}{digits}", "0".repeat((-n10) as usize))
    } else {
        let e = n10 - 1;
        let sign_e = if e < 0 { "-" } else { "+" };
        if k == 1 {
            format!("{digits}e{sign_e}{}", e.abs())
        } else {
            format!("{}.{}e{sign_e}{}", &digits[..1], &digits[1..], e.abs())
        }
    };
    format!("{sign}{body}")
}

pub fn value_number_string(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        if i.unsigned_abs() <= 9_007_199_254_740_992 {
            return i.to_string();
        }
    }
    if let Some(u) = n.as_u64() {
        if u <= 9_007_199_254_740_992 {
            return u.to_string();
        }
    }
    number_to_string(n.as_f64().unwrap_or(f64::NAN))
}

pub fn stringify(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            let text = value_number_string(n);
            if text == "NaN" || text.contains("Infinity") {
                out.push_str("null");
            } else {
                out.push_str(&text);
            }
        }
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_default()),
        Value::Array(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(v, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                write_value(v, out);
            }
            out.push('}');
        }
    }
}

fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || key.len() > 10 || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    if !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse::<u32>().ok().filter(|n| *n != u32::MAX)
}

pub fn order_keys(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(order_keys).collect()),
        Value::Object(map) => {
            let mut indexed: Vec<(u32, String, Value)> = Vec::new();
            let mut named: Vec<(String, Value)> = Vec::new();
            for (k, v) in map {
                let v = order_keys(v);
                match array_index(&k) {
                    Some(i) => indexed.push((i, k, v)),
                    None => named.push((k, v)),
                }
            }
            indexed.sort_by_key(|(i, _, _)| *i);
            let mut out = Map::new();
            for (_, k, v) in indexed {
                out.insert(k, v);
            }
            for (k, v) in named {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        other => other,
    }
}

fn nested_deeper_than(text: &str, limit: usize) -> bool {
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for b in text.bytes() {
        if quoted {
            quoted = escaped || b != b'"';
            escaped = !escaped && b == b'\\';
            continue;
        }
        match b {
            b'"' => quoted = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > limit {
            return true;
        }
    }
    false
}

pub fn parse(text: &str) -> Result<Value, String> {
    if nested_deeper_than(text, MAX_DEPTH) {
        return Err(format!("JSON is nested more than {MAX_DEPTH} levels deep"));
    }
    let mut de = serde_json::Deserializer::from_str(text);
    de.disable_recursion_limit();
    match Value::deserialize(&mut de).and_then(|v| de.end().map(|()| v)) {
        Ok(v) => Ok(order_keys(v)),
        Err(e) => Err(crate::v8json::message(text, &e)),
    }
}

pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(true),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

pub fn trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

pub fn prop<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        _ => None,
    }
}

pub fn length(value: &Value) -> Option<Value> {
    match value {
        Value::Array(items) => Some(items.len().into()),
        Value::String(s) => Some(utf16_len(s).into()),
        Value::Object(map) => map.get("length").cloned(),
        _ => None,
    }
}

pub fn entries(value: &Value) -> Vec<(String, Value)> {
    match value {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect(),
        Value::String(s) => s
            .encode_utf16()
            .enumerate()
            .map(|(i, u)| (i.to_string(), Value::String(String::from_utf16_lossy(&[u]))))
            .collect(),
        _ => Vec::new(),
    }
}

pub fn spread(target: &mut Map<String, Value>, value: &Value) {
    for (k, v) in entries(value) {
        target.insert(k, v);
    }
}

pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formats_numbers_like_javascript() {
        assert_eq!(number_to_string(1.0), "1");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(1.5), "1.5");
        assert_eq!(number_to_string(0.000001), "0.000001");
        assert_eq!(number_to_string(0.0000001), "1e-7");
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1e20), "100000000000000000000");
        assert_eq!(number_to_string(1.2345e-10), "1.2345e-10");
        assert_eq!(number_to_string(-42.25), "-42.25");
    }

    #[test]
    fn stringifies_like_json_stringify() {
        let v =
            parse(r#"{"b":1.0,"a":[1e2,"x\n"],"10":1,"2":2,"big":12345678901234567890}"#).unwrap();
        assert_eq!(
            stringify(&v),
            r#"{"2":2,"10":1,"b":1,"a":[100,"x\n"],"big":12345678901234567000}"#
        );
        assert_eq!(stringify(&json!("q\"\u{1}")), r#""q\"\u0001""#);
    }

    #[test]
    fn limits_nesting_outside_strings_only() {
        assert!(!nested_deeper_than(r#"[["[[[\"[[[", "\\"], {}]"#, 2));
        assert!(nested_deeper_than(r#"["\\", [[]]]"#, 2));
        assert_eq!(
            parse("[1e400]").unwrap_err(),
            "number out of range at line 1 column 6"
        );
    }

    #[test]
    fn trims_like_javascript() {
        assert_eq!(trim("\u{feff} a \u{a0}\n"), "a");
        assert_eq!(trim("\u{85}a"), "\u{85}a");
    }

    #[test]
    fn reads_length_and_entries_like_javascript() {
        assert_eq!(length(&json!([1, 2])), Some(json!(2)));
        assert_eq!(length(&json!("a😀")), Some(json!(3)));
        assert_eq!(length(&json!({"length": "x"})), Some(json!("x")));
        assert_eq!(length(&json!({})), None);
        assert_eq!(length(&json!(5)), None);
        let mut m = Map::new();
        spread(&mut m, &json!("ab"));
        spread(&mut m, &json!(["c"]));
        spread(&mut m, &json!(null));
        assert_eq!(Value::Object(m), json!({"0": "c", "1": "b"}));
    }

    #[test]
    fn encodes_like_encode_uri_component() {
        assert_eq!(encode_uri_component("a b/c:d"), "a%20b%2Fc%3Ad");
        assert_eq!(encode_uri_component("it's(ok)*~!"), "it's(ok)*~!");
        assert_eq!(encode_uri_component("ä"), "%C3%A4");
    }
}
