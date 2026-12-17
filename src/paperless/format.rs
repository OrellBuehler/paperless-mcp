use crate::js;
use crate::registry::{Item, Reply};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{Map, Value};

pub trait ToParam {
    fn to_param(&self) -> Option<String>;
}

impl ToParam for &str {
    fn to_param(&self) -> Option<String> {
        Some((*self).to_string())
    }
}
impl ToParam for String {
    fn to_param(&self) -> Option<String> {
        Some(self.clone())
    }
}
impl ToParam for bool {
    fn to_param(&self) -> Option<String> {
        Some(self.to_string())
    }
}
impl ToParam for i64 {
    fn to_param(&self) -> Option<String> {
        Some(self.to_string())
    }
}
impl ToParam for usize {
    fn to_param(&self) -> Option<String> {
        Some(self.to_string())
    }
}
impl ToParam for f64 {
    fn to_param(&self) -> Option<String> {
        Some(js::number_to_string(*self))
    }
}
impl ToParam for Value {
    fn to_param(&self) -> Option<String> {
        match self {
            Value::Null => None,
            Value::Array(items) if items.is_empty() => None,
            other => Some(js::to_js_string(other)),
        }
    }
}
impl ToParam for Vec<Value> {
    fn to_param(&self) -> Option<String> {
        if self.is_empty() {
            None
        } else {
            Some(js::to_js_string(&Value::Array(self.clone())))
        }
    }
}
impl ToParam for Vec<String> {
    fn to_param(&self) -> Option<String> {
        (!self.is_empty()).then(|| self.join(","))
    }
}
impl<T: ToParam> ToParam for Option<T> {
    fn to_param(&self) -> Option<String> {
        self.as_ref().and_then(ToParam::to_param)
    }
}
impl<T: ToParam + ?Sized> ToParam for &T {
    fn to_param(&self) -> Option<String> {
        (**self).to_param()
    }
}

#[derive(Clone, Default, Debug)]
pub struct Qs(Vec<(String, String)>);

impl Qs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(mut self, key: &str, value: impl ToParam) -> Self {
        if let Some(v) = value.to_param() {
            if let Some(slot) = self.0.iter_mut().find(|(k, _)| k == key) {
                slot.1 = v;
            } else {
                self.0.push((key.to_string(), v));
            }
        }
        self
    }

    pub fn from_map(map: &Map<String, Value>) -> Self {
        map.iter().fold(Self::new(), |q, (k, v)| q.add(k, v))
    }

    pub fn build(&self) -> String {
        if self.0.is_empty() {
            return String::new();
        }
        let mut s = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in &self.0 {
            s.append_pair(k, v);
        }
        format!("?{}", s.finish())
    }
}

pub fn build_qs(map: &Map<String, Value>) -> String {
    Qs::from_map(map).build()
}

pub fn ok(data: Value) -> Reply {
    Reply::Json(data)
}

pub fn image(data: &[u8], mime: &str) -> Reply {
    Reply::Content(vec![Item::Image {
        data: STANDARD.encode(data),
        mime: mime.to_string(),
    }])
}

pub fn image_with_info(data: &[u8], mime: &str, info: &Value) -> Reply {
    Reply::Content(vec![
        Item::Text(js::stringify(info)),
        Item::Image {
            data: STANDARD.encode(data),
            mime: mime.to_string(),
        },
    ])
}

pub fn file(data: &[u8], mime: &str, uri: &str) -> Reply {
    Reply::Content(vec![
        Item::Text(js::stringify(&serde_json::json!({
            "content_type": mime,
            "size": data.len(),
        }))),
        Item::Resource {
            uri: uri.to_string(),
            mime: mime.to_string(),
            blob: STANDARD.encode(data),
        },
    ])
}

fn omit_content(doc: &Value) -> Value {
    match doc {
        Value::Object(map) if map.contains_key("content") => {
            let mut rest = map.clone();
            rest.shift_remove("content");
            Value::Object(rest)
        }
        other => other.clone(),
    }
}

pub fn pick(value: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    for key in keys {
        if let Some(v) = value.get(*key) {
            out.insert((*key).to_string(), v.clone());
        }
    }
    Value::Object(out)
}

pub fn summarize_docs(data: &Value) -> Value {
    match data {
        Value::Array(items) => Value::Array(items.iter().map(omit_content).collect()),
        Value::Object(map) => {
            if let Some(Value::Array(results)) = map.get("results") {
                let mut out = map.clone();
                out.insert(
                    "results".into(),
                    Value::Array(results.iter().map(omit_content).collect()),
                );
                Value::Object(out)
            } else {
                omit_content(data)
            }
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn qs(pairs: Vec<(&str, Value)>) -> String {
        pairs
            .into_iter()
            .fold(Qs::new(), |q, (k, v)| q.add(k, v))
            .build()
    }

    #[test]
    fn builds_query_strings() {
        assert_eq!(qs(vec![]), "");
        assert_eq!(qs(vec![("query", json!("test"))]), "?query=test");
        assert_eq!(
            qs(vec![("query", json!("a b&c=d/é"))]),
            "?query=a+b%26c%3Dd%2F%C3%A9"
        );
        assert_eq!(
            qs(vec![("tags__id__in", json!([1, 2, 3]))]),
            "?tags__id__in=1%2C2%2C3"
        );
        assert_eq!(qs(vec![("a", json!(null)), ("b", json!("x"))]), "?b=x");
        assert_eq!(
            qs(vec![("n", json!(5)), ("b", json!(true)), ("f", json!(1.5))]),
            "?n=5&b=true&f=1.5"
        );
        assert_eq!(qs(vec![("tags", json!([]))]), "");
        assert_eq!(
            qs(vec![("a", json!("*-._~'()!"))]),
            "?a=*-._%7E%27%28%29%21"
        );
    }

    #[test]
    fn strips_content_from_documents() {
        let paged = json!({"count": 1, "results": [{"id": 1, "content": "x", "title": "t"}]});
        assert_eq!(
            summarize_docs(&paged),
            json!({"count": 1, "results": [{"id": 1, "title": "t"}]})
        );
        assert_eq!(
            summarize_docs(&json!([{"id": 1, "content": "x"}])),
            json!([{"id": 1}])
        );
        assert_eq!(
            summarize_docs(&json!({"id": 1, "content": "x"})),
            json!({"id": 1})
        );
        assert_eq!(summarize_docs(&json!("hi")), json!("hi"));
    }
}
