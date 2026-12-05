use crate::error::{Error, Result as CallResult};
use futures_util::future::{join_all, BoxFuture};
use serde_json::{Map, Value};
use std::time::Instant;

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

pub fn to_js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => value_number_string(n),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|v| match v {
                Value::Null => String::new(),
                other => to_js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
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

pub fn parse(text: &str) -> Result<Value, String> {
    match serde_json::from_str::<Value>(text) {
        Ok(v) => Ok(order_keys(v)),
        Err(e) => Err(crate::v8json::message(text, &e)),
    }
}

pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

pub fn utf16_slice(s: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let end = end.min(units.len());
    let start = start.min(end);
    String::from_utf16_lossy(&units[start..end])
}

pub fn slice_to(s: &str, end: f64) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let len = units.len() as f64;
    let end = if end.is_nan() { 0.0 } else { end.trunc() };
    let end = if end < 0.0 {
        (len + end).max(0.0)
    } else {
        end.min(len)
    };
    String::from_utf16_lossy(&units[..end as usize])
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

pub fn display(value: Option<&Value>) -> String {
    match value {
        None => "undefined".into(),
        Some(v) => to_js_string(v),
    }
}

pub fn pad_start(s: &str, width: usize, fill: char) -> String {
    let len = utf16_len(s);
    if len >= width {
        s.to_string()
    } else {
        format!("{}{s}", fill.to_string().repeat(width - len))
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

pub async fn promise_all<T>(futures: Vec<BoxFuture<'_, CallResult<T>>>) -> CallResult<Vec<T>> {
    let settled = join_all(futures.into_iter().map(|f| async move {
        let result = f.await;
        (Instant::now(), result)
    }))
    .await;
    let mut first: Option<(Instant, Error)> = None;
    let mut values = Vec::new();
    for (at, result) in settled {
        match result {
            Ok(v) => values.push(v),
            Err(e) => {
                if first.as_ref().is_none_or(|(t, _)| at < *t) {
                    first = Some((at, e));
                }
            }
        }
    }
    match first {
        Some((_, e)) => Err(e),
        None => Ok(values),
    }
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
        assert_eq!(
            number_to_string(123456789012345680000.0),
            "123456789012345680000"
        );
        assert_eq!(number_to_string(1.2345e-10), "1.2345e-10");
        assert_eq!(number_to_string(-42.25), "-42.25");
    }

    #[test]
    fn stringifies_like_json_stringify() {
        let v = js_parse_ok(r#"{"b":1.0,"a":[1e2,"x\n"],"10":1,"2":2,"big":12345678901234567890}"#);
        assert_eq!(
            stringify(&v),
            r#"{"2":2,"10":1,"b":1,"a":[100,"x\n"],"big":12345678901234567000}"#
        );
        assert_eq!(stringify(&json!("q\"\u{1}")), r#""q\"\u0001""#);
    }

    fn js_parse_ok(text: &str) -> Value {
        parse(text).unwrap()
    }

    #[test]
    fn joins_arrays_like_javascript() {
        assert_eq!(to_js_string(&json!([1, null, "a", [2, 3]])), "1,,a,2,3");
        assert_eq!(to_js_string(&json!({"a": 1})), "[object Object]");
        assert_eq!(to_js_string(&json!(1.0)), "1");
    }

    #[test]
    fn slices_by_utf16_units() {
        assert_eq!(utf16_len("a😀"), 3);
        assert_eq!(utf16_slice("a😀b", 0, 1), "a");
        assert_eq!(utf16_slice("abc", 1, 99), "bc");
    }

    #[test]
    fn encodes_like_encode_uri_component() {
        assert_eq!(encode_uri_component("a b/c:d"), "a%20b%2Fc%3Ad");
        assert_eq!(encode_uri_component("it's(ok)*~!"), "it's(ok)*~!");
        assert_eq!(encode_uri_component("ä"), "%C3%A4");
    }

    #[tokio::test]
    async fn promise_all_runs_everything_and_reports_the_earliest_failure() {
        use futures_util::FutureExt;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::Duration;
        let ran = Arc::new(AtomicUsize::new(0));
        let step = |ms: u64, fail: Option<&'static str>, ran: Arc<AtomicUsize>| {
            async move {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                ran.fetch_add(1, Ordering::SeqCst);
                match fail {
                    Some(m) => Err(Error::new(m)),
                    None => Ok(ms),
                }
            }
            .boxed()
        };
        let err = promise_all(vec![
            step(60, Some("late"), ran.clone()),
            step(10, Some("early"), ran.clone()),
            step(30, None, ran.clone()),
        ])
        .await
        .unwrap_err();
        assert_eq!(err.message, "early");
        assert_eq!(ran.load(Ordering::SeqCst), 3);
        let ok = promise_all(vec![step(20, None, ran.clone()), step(5, None, ran)])
            .await
            .unwrap();
        assert_eq!(ok, vec![20, 5]);
    }
}
