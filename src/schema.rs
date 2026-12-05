use serde_json::{json, Map, Value};

const MAX_SAFE: i64 = 9_007_199_254_740_991;

type Pattern = (&'static str, fn(&str) -> bool);

#[derive(Clone, Debug)]
enum Kind {
    Str {
        min: Option<usize>,
        max: Option<usize>,
        exact: Option<usize>,
        pattern: Option<Pattern>,
    },
    Num {
        int: bool,
        min: Option<f64>,
        max: Option<f64>,
        gt: Option<f64>,
        lt: Option<f64>,
    },
    Bool,
    Enum(Vec<&'static str>),
    Array {
        item: Box<S>,
        min: Option<usize>,
        max: Option<usize>,
    },
    Object(Vec<(&'static str, S)>),
    Record,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct S {
    kind: Kind,
    optional: bool,
    nullable: bool,
    default: Option<Value>,
    description: Option<String>,
}

fn make(kind: Kind) -> S {
    S {
        kind,
        optional: false,
        nullable: false,
        default: None,
        description: None,
    }
}

pub fn string() -> S {
    make(Kind::Str {
        min: None,
        max: None,
        exact: None,
        pattern: None,
    })
}

pub fn number() -> S {
    make(Kind::Num {
        int: false,
        min: None,
        max: None,
        gt: None,
        lt: None,
    })
}

pub fn int() -> S {
    make(Kind::Num {
        int: true,
        min: None,
        max: None,
        gt: None,
        lt: None,
    })
}

pub fn boolean() -> S {
    make(Kind::Bool)
}

pub fn string_enum(values: &[&'static str]) -> S {
    make(Kind::Enum(values.to_vec()))
}

pub fn array(item: S) -> S {
    make(Kind::Array {
        item: Box::new(item),
        min: None,
        max: None,
    })
}

pub fn object(fields: Vec<(&'static str, S)>) -> S {
    make(Kind::Object(fields))
}

pub fn record() -> S {
    make(Kind::Record)
}

pub fn unknown() -> S {
    make(Kind::Unknown)
}

impl S {
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    pub fn nullable(mut self) -> Self {
        self.nullable = true;
        self
    }

    pub fn partial(mut self) -> Self {
        if let Kind::Object(fields) = &mut self.kind {
            for (_, field) in fields.iter_mut() {
                field.optional = true;
            }
        }
        self
    }

    pub fn regex(mut self, source: &'static str, matcher: fn(&str) -> bool) -> Self {
        if let Kind::Str { pattern, .. } = &mut self.kind {
            *pattern = Some((source, matcher));
        }
        self
    }

    pub fn describe(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn default(mut self, value: Value) -> Self {
        self.default = Some(value);
        self
    }

    pub fn min(mut self, n: impl Into<f64>) -> Self {
        let n = n.into();
        match &mut self.kind {
            Kind::Str { min, .. } | Kind::Array { min, .. } => *min = Some(n as usize),
            Kind::Num { min, .. } => *min = Some(n),
            _ => {}
        }
        self
    }

    pub fn max(mut self, n: impl Into<f64>) -> Self {
        let n = n.into();
        match &mut self.kind {
            Kind::Str { max, .. } | Kind::Array { max, .. } => *max = Some(n as usize),
            Kind::Num { max, .. } => *max = Some(n),
            _ => {}
        }
        self
    }

    pub fn gt(mut self, n: f64) -> Self {
        if let Kind::Num { gt, .. } = &mut self.kind {
            *gt = Some(n);
        }
        self
    }

    pub fn lt(mut self, n: f64) -> Self {
        if let Kind::Num { lt, .. } = &mut self.kind {
            *lt = Some(n);
        }
        self
    }

    pub fn length(mut self, n: usize) -> Self {
        if let Kind::Str { exact, .. } = &mut self.kind {
            *exact = Some(n);
        }
        self
    }

    pub fn fields(&self) -> &[(&'static str, S)] {
        match &self.kind {
            Kind::Object(fields) => fields,
            _ => &[],
        }
    }

    pub fn description_text(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn is_required(&self) -> bool {
        self.required()
    }

    fn required(&self) -> bool {
        !self.optional && self.default.is_none() && !matches!(self.kind, Kind::Unknown)
    }

    fn body(&self) -> Map<String, Value> {
        let mut m = Map::new();
        match &self.kind {
            Kind::Str {
                min,
                max,
                exact,
                pattern,
            } => {
                m.insert("type".into(), json!("string"));
                if let Some(n) = exact.or(*min) {
                    m.insert("minLength".into(), json!(n));
                }
                if let Some(n) = exact.or(*max) {
                    m.insert("maxLength".into(), json!(n));
                }
                if let Some((source, _)) = pattern {
                    m.insert("pattern".into(), json!(source));
                }
            }
            Kind::Num {
                int,
                min,
                max,
                gt,
                lt,
            } => {
                m.insert(
                    "type".into(),
                    json!(if *int { "integer" } else { "number" }),
                );
                if let Some(n) = min {
                    m.insert("minimum".into(), num(*n));
                } else if *int && gt.is_none() {
                    m.insert("minimum".into(), json!(-MAX_SAFE));
                }
                if let Some(n) = gt {
                    m.insert("exclusiveMinimum".into(), num(*n));
                }
                if let Some(n) = max {
                    m.insert("maximum".into(), num(*n));
                } else if *int && lt.is_none() {
                    m.insert("maximum".into(), json!(MAX_SAFE));
                }
                if let Some(n) = lt {
                    m.insert("exclusiveMaximum".into(), num(*n));
                }
            }
            Kind::Bool => {
                m.insert("type".into(), json!("boolean"));
            }
            Kind::Enum(values) => {
                m.insert("type".into(), json!("string"));
                m.insert("enum".into(), json!(values));
            }
            Kind::Array { item, min, max } => {
                if let Some(n) = min {
                    m.insert("minItems".into(), json!(n));
                }
                if let Some(n) = max {
                    m.insert("maxItems".into(), json!(n));
                }
                m.insert("type".into(), json!("array"));
                m.insert("items".into(), item.json());
            }
            Kind::Object(fields) => {
                m.insert("type".into(), json!("object"));
                let mut props = Map::new();
                let mut required = Vec::new();
                for (name, field) in fields {
                    props.insert((*name).into(), field.json());
                    if field.required() {
                        required.push(json!(name));
                    }
                }
                m.insert("properties".into(), Value::Object(props));
                if !required.is_empty() {
                    m.insert("required".into(), Value::Array(required));
                }
            }
            Kind::Record => {
                m.insert("type".into(), json!("object"));
                m.insert("propertyNames".into(), json!({"type": "string"}));
                m.insert("additionalProperties".into(), json!({}));
            }
            Kind::Unknown => {}
        }
        m
    }

    fn nullable_body(&self) -> Map<String, Value> {
        let mut body = self.body();
        if !self.nullable {
            return body;
        }
        let simple = matches!(
            self.kind,
            Kind::Str { pattern: None, .. } | Kind::Num { .. } | Kind::Bool
        ) && body.len() == 1;
        if simple {
            let t = body["type"].clone();
            body.insert("type".into(), json!([t, "null"]));
            return body;
        }
        let mut out = Map::new();
        out.insert(
            "anyOf".into(),
            json!([Value::Object(body), {"type": "null"}]),
        );
        out
    }

    pub fn json(&self) -> Value {
        let mut out = Map::new();
        let leading = self.optional || self.default.is_some();
        if leading {
            if let Some(d) = &self.default {
                out.insert("default".into(), d.clone());
            }
            if let Some(d) = &self.description {
                out.insert("description".into(), json!(d));
            }
        }
        for (k, v) in self.nullable_body() {
            out.insert(k, v);
        }
        if !leading {
            if let Some(d) = &self.description {
                out.insert("description".into(), json!(d));
            }
        }
        Value::Object(out)
    }

    pub fn input_schema(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert(
            "$schema".into(),
            json!("http://json-schema.org/draft-07/schema#"),
        );
        for (k, v) in self.body() {
            out.insert(k, v);
        }
        out
    }

    pub fn parse(&self, value: Option<&Value>) -> Result<Value, String> {
        let mut issues = Vec::new();
        let out = self.check(value, &mut Vec::new(), &mut issues);
        if issues.is_empty() {
            Ok(out.unwrap_or(Value::Null))
        } else {
            Err(issues.join("\n"))
        }
    }

    fn check(
        &self,
        value: Option<&Value>,
        path: &mut Vec<String>,
        issues: &mut Vec<String>,
    ) -> Option<Value> {
        let value = match value {
            None => {
                if let Some(d) = &self.default {
                    return Some(d.clone());
                }
                if self.optional || matches!(self.kind, Kind::Unknown) {
                    return None;
                }
                return self.fail(path, issues, self.type_error(None));
            }
            Some(v) => v,
        };
        if self.nullable && value.is_null() {
            return Some(Value::Null);
        }
        match &self.kind {
            Kind::Unknown => Some(normalize(value)),
            Kind::Bool => match value {
                Value::Bool(_) => Some(value.clone()),
                _ => self.fail(path, issues, self.type_error(Some(value))),
            },
            Kind::Str {
                min,
                max,
                exact,
                pattern,
            } => {
                let Value::String(s) = value else {
                    return self.fail(path, issues, self.type_error(Some(value)));
                };
                let len = s.encode_utf16().count();
                let mut ok = true;
                if let Some(n) = exact {
                    if len < *n {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too small: expected string to have exactly {n} characters"),
                        );
                    } else if len > *n {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too big: expected string to have exactly {n} characters"),
                        );
                    }
                }
                if let Some(n) = min {
                    if len < *n {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too small: expected string to have >={n} characters"),
                        );
                    }
                }
                if let Some(n) = max {
                    if len > *n {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too big: expected string to have <={n} characters"),
                        );
                    }
                }
                if let Some((source, matcher)) = pattern {
                    if !matcher(s) {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Invalid string: must match pattern /{source}/"),
                        );
                    }
                }
                ok.then(|| value.clone())
            }
            Kind::Num {
                int,
                min,
                max,
                gt,
                lt,
            } => {
                let Value::Number(n) = value else {
                    return self.fail(path, issues, self.type_error(Some(value)));
                };
                let f = n.as_f64().unwrap_or(f64::NAN);
                if *int && f.fract() != 0.0 {
                    return self.fail(
                        path,
                        issues,
                        "Invalid input: expected int, received number".into(),
                    );
                }
                let mut ok = true;
                if let Some(m) = min {
                    if f < *m {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too small: expected number to be >={}", fmt(*m)),
                        );
                    }
                }
                if let Some(m) = gt {
                    if f <= *m {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too small: expected number to be >{}", fmt(*m)),
                        );
                    }
                }
                if let Some(m) = max {
                    if f > *m {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too big: expected number to be <={}", fmt(*m)),
                        );
                    }
                }
                if let Some(m) = lt {
                    if f >= *m {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too big: expected number to be <{}", fmt(*m)),
                        );
                    }
                }
                ok.then(|| normalize(value))
            }
            Kind::Enum(values) => match value {
                Value::String(s) if values.contains(&s.as_str()) => Some(value.clone()),
                _ => self.fail(path, issues, enum_error(values)),
            },
            Kind::Array { item, min, max } => {
                let Value::Array(items) = value else {
                    return self.fail(path, issues, self.type_error(Some(value)));
                };
                if let Some(n) = max {
                    if items.len() > *n {
                        add(
                            path,
                            issues,
                            format!("Too big: expected array to have <={n} items"),
                        );
                        return None;
                    }
                }
                let mut ok = true;
                let mut out = Vec::new();
                for (i, v) in items.iter().enumerate() {
                    path.push(format!("[{i}]"));
                    match item.check(Some(v), path, issues) {
                        Some(v) => out.push(v),
                        None => ok = false,
                    }
                    path.pop();
                }
                if let Some(n) = min {
                    if items.len() < *n {
                        ok = false;
                        add(
                            path,
                            issues,
                            format!("Too small: expected array to have >={n} items"),
                        );
                    }
                }
                ok.then(|| Value::Array(out))
            }
            Kind::Object(fields) => {
                let Value::Object(map) = value else {
                    return self.fail(path, issues, self.type_error(Some(value)));
                };
                let before = issues.len();
                let mut out = Map::new();
                for (name, field) in fields {
                    path.push((*name).to_string());
                    if let Some(v) = field.check(map.get(*name), path, issues) {
                        out.insert((*name).to_string(), v);
                    }
                    path.pop();
                }
                (issues.len() == before).then(|| Value::Object(out))
            }
            Kind::Record => match value {
                Value::Object(_) => Some(normalize(value)),
                _ => self.fail(path, issues, self.type_error(Some(value))),
            },
        }
    }

    fn expected(&self) -> &'static str {
        match &self.kind {
            Kind::Str { .. } | Kind::Enum(_) => "string",
            Kind::Num { .. } => "number",
            Kind::Bool => "boolean",
            Kind::Array { .. } => "array",
            Kind::Object(_) => "object",
            Kind::Record => "record",
            Kind::Unknown => "unknown",
        }
    }

    fn type_error(&self, value: Option<&Value>) -> String {
        if let Kind::Enum(values) = &self.kind {
            return enum_error(values);
        }
        format!(
            "Invalid input: expected {}, received {}",
            self.expected(),
            received(value)
        )
    }

    fn fail(&self, path: &[String], issues: &mut Vec<String>, msg: String) -> Option<Value> {
        add(path, issues, msg);
        None
    }
}

fn enum_error(values: &[&str]) -> String {
    let list = values
        .iter()
        .map(|v| format!("\"{v}\""))
        .collect::<Vec<_>>()
        .join("|");
    if values.len() == 1 {
        format!("Invalid input: expected {list}")
    } else {
        format!("Invalid option: expected one of {list}")
    }
}

fn received(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn add(path: &[String], issues: &mut Vec<String>, msg: String) {
    if path.is_empty() {
        issues.push(msg);
    } else {
        issues.push(format!("{msg} at {}", join_path(path)));
    }
}

fn join_path(path: &[String]) -> String {
    let mut out = String::new();
    for (i, seg) in path.iter().enumerate() {
        if i > 0 && !seg.starts_with('[') {
            out.push('.');
        }
        out.push_str(seg);
    }
    out
}

fn fmt(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

pub fn normalize(value: &Value) -> Value {
    match value {
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 => {
                json!(f as i64)
            }
            _ => value.clone(),
        },
        Value::Array(items) => Value::Array(items.iter().map(normalize).collect()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), normalize(v))).collect())
        }
        _ => value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> S {
        object(vec![
            ("a", string().min(2).max(4).optional()),
            ("b", string().length(3)),
            ("d", int().optional()),
            ("e", int().min(1).max(5).optional()),
            ("f", number().gt(0.0).lt(1.0).optional()),
            ("h", string_enum(&["A", "B"]).optional()),
            ("i", array(string()).min(1).optional()),
            ("j", boolean().optional().default(json!(false))),
            ("k", record()),
            ("m", array(object(vec![("x", string())])).optional()),
        ])
    }

    fn err_of(v: Value) -> String {
        shape().parse(Some(&v)).unwrap_err()
    }

    #[test]
    fn emits_zod_style_json_schema() {
        let schema = Value::Object(shape().input_schema());
        assert_eq!(schema["$schema"], "http://json-schema.org/draft-07/schema#");
        assert_eq!(
            schema["properties"]["b"],
            json!({"type": "string", "minLength": 3, "maxLength": 3})
        );
        assert_eq!(
            schema["properties"]["d"],
            json!({"type": "integer", "minimum": -9007199254740991i64, "maximum": 9007199254740991i64})
        );
        assert_eq!(
            schema["properties"]["f"],
            json!({"type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1})
        );
        assert_eq!(
            schema["properties"]["j"],
            json!({"default": false, "type": "boolean"})
        );
        assert_eq!(
            schema["properties"]["k"],
            json!({"type": "object", "propertyNames": {"type": "string"}, "additionalProperties": {}})
        );
        assert_eq!(schema["required"], json!(["b", "k"]));
    }

    #[test]
    fn reports_the_same_messages_as_zod() {
        assert_eq!(
            err_of(json!({"b": "abcd", "k": {}})),
            "Too big: expected string to have exactly 3 characters at b"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "a": "x"})),
            "Too small: expected string to have >=2 characters at a"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "d": 1.5})),
            "Invalid input: expected int, received number at d"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "e": 0})),
            "Too small: expected number to be >=1 at e"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "f": 0})),
            "Too small: expected number to be >0 at f"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "f": 1})),
            "Too big: expected number to be <1 at f"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "h": "C"})),
            "Invalid option: expected one of \"A\"|\"B\" at h"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "i": []})),
            "Too small: expected array to have >=1 items at i"
        );
        assert_eq!(
            err_of(json!({})),
            "Invalid input: expected string, received undefined at b\nInvalid input: expected record, received undefined at k"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": {}, "m": [{"x": 1}, {}]})),
            "Invalid input: expected string, received number at m[0].x\nInvalid input: expected string, received undefined at m[1].x"
        );
        assert_eq!(
            err_of(json!({"b": "abc", "k": [], "a": null})),
            "Invalid input: expected string, received null at a\nInvalid input: expected record, received array at k"
        );
        assert_eq!(
            shape().parse(Some(&json!("x"))).unwrap_err(),
            "Invalid input: expected object, received string"
        );
    }

    #[test]
    fn strips_unknown_keys_and_applies_defaults() {
        let out = shape()
            .parse(Some(
                &json!({"b": "abc", "k": {"z": 1.0}, "extra": 1, "m": [{"x": "y", "q": 1}]}),
            ))
            .unwrap();
        assert_eq!(
            out,
            json!({"b": "abc", "k": {"z": 1}, "j": false, "m": [{"x": "y"}]})
        );
    }

    fn emitted(s: S) -> String {
        object(vec![("a", s)]).json()["properties"]["a"].to_string()
    }

    #[test]
    fn orders_json_schema_keys_like_zod() {
        assert_eq!(
            emitted(array(number()).min(1)),
            r#"{"minItems":1,"type":"array","items":{"type":"number"}}"#
        );
        assert_eq!(
            emitted(array(number()).min(1).max(3)),
            r#"{"minItems":1,"maxItems":3,"type":"array","items":{"type":"number"}}"#
        );
        assert_eq!(
            emitted(array(number()).max(2)),
            r#"{"maxItems":2,"type":"array","items":{"type":"number"}}"#
        );
        assert_eq!(
            emitted(array(number()).min(2).optional().describe("x")),
            r#"{"description":"x","minItems":2,"type":"array","items":{"type":"number"}}"#
        );
        assert_eq!(
            emitted(array(number()).min(2).nullable()),
            r#"{"anyOf":[{"minItems":2,"type":"array","items":{"type":"number"}},{"type":"null"}]}"#
        );
        assert_eq!(
            emitted(array(number()).min(2).default(json!([1, 2])).describe("x")),
            r#"{"default":[1,2],"description":"x","minItems":2,"type":"array","items":{"type":"number"}}"#
        );
        assert_eq!(
            emitted(array(object(vec![("a", number().optional())])).min(1)),
            r#"{"minItems":1,"type":"array","items":{"type":"object","properties":{"a":{"type":"number"}}}}"#
        );
        assert_eq!(
            emitted(string().min(1).max(5)),
            r#"{"type":"string","minLength":1,"maxLength":5}"#
        );
        assert_eq!(
            emitted(string().length(3)),
            r#"{"type":"string","minLength":3,"maxLength":3}"#
        );
        assert_eq!(
            emitted(string().min(1).regex("^a$", |_| true)),
            r#"{"type":"string","minLength":1,"pattern":"^a$"}"#
        );
        assert_eq!(
            emitted(string().regex("^a$", |_| true).nullable()),
            r#"{"anyOf":[{"type":"string","pattern":"^a$"},{"type":"null"}]}"#
        );
        assert_eq!(
            emitted(string().min(2).nullable()),
            r#"{"anyOf":[{"type":"string","minLength":2},{"type":"null"}]}"#
        );
        assert_eq!(
            emitted(number().min(1).max(5)),
            r#"{"type":"number","minimum":1,"maximum":5}"#
        );
        assert_eq!(
            emitted(number().gt(1.0).lt(5.0)),
            r#"{"type":"number","exclusiveMinimum":1,"exclusiveMaximum":5}"#
        );
        assert_eq!(
            emitted(int().gt(1.0)),
            r#"{"type":"integer","exclusiveMinimum":1,"maximum":9007199254740991}"#
        );
        assert_eq!(
            emitted(int().lt(1.0)),
            r#"{"type":"integer","minimum":-9007199254740991,"exclusiveMaximum":1}"#
        );
        assert_eq!(
            emitted(int().min(1).lt(9.0)),
            r#"{"type":"integer","minimum":1,"exclusiveMaximum":9}"#
        );
        assert_eq!(
            emitted(int().nullable()),
            r#"{"anyOf":[{"type":"integer","minimum":-9007199254740991,"maximum":9007199254740991},{"type":"null"}]}"#
        );
        assert_eq!(
            emitted(number().min(1).nullable()),
            r#"{"anyOf":[{"type":"number","minimum":1},{"type":"null"}]}"#
        );
        assert_eq!(
            emitted(number().nullable()),
            r#"{"type":["number","null"]}"#
        );
        assert_eq!(
            emitted(string_enum(&["a", "b"]).nullable()),
            r#"{"anyOf":[{"type":"string","enum":["a","b"]},{"type":"null"}]}"#
        );
        assert_eq!(
            emitted(string_enum(&["a", "b"]).default(json!("a"))),
            r#"{"default":"a","type":"string","enum":["a","b"]}"#
        );
        assert_eq!(
            emitted(string().nullable().optional().describe("d")),
            r#"{"description":"d","type":["string","null"]}"#
        );
        assert_eq!(
            emitted(record().nullable().optional().describe("d")),
            r#"{"description":"d","anyOf":[{"type":"object","propertyNames":{"type":"string"},"additionalProperties":{}},{"type":"null"}]}"#
        );
        assert_eq!(emitted(unknown().describe("d")), r#"{"description":"d"}"#);
    }

    #[test]
    fn orders_array_issues_like_zod() {
        let docs = || object(vec![("docs", array(number()).min(2)), ("n", string())]);
        let err = |s: S, v: Value| s.parse(Some(&v)).unwrap_err();
        assert_eq!(
            err(docs(), json!({"docs": ["x"], "n": 1})),
            "Invalid input: expected number, received string at docs[0]\nToo small: expected array to have >=2 items at docs\nInvalid input: expected string, received number at n"
        );
        assert_eq!(
            err(docs(), json!({"docs": [{}, 1, "y"]})),
            "Invalid input: expected number, received object at docs[0]\nInvalid input: expected number, received string at docs[2]\nInvalid input: expected string, received undefined at n"
        );
        let capped = || array(number()).min(1).max(1);
        assert_eq!(
            err(capped(), json!(["x", "y", 3])),
            "Too big: expected array to have <=1 items"
        );
        assert_eq!(
            err(capped(), json!([])),
            "Too small: expected array to have >=1 items"
        );
        assert_eq!(
            err(array(object(vec![("a", string()), ("b", number())])).min(2), json!([{}])),
            "Invalid input: expected string, received undefined at [0].a\nInvalid input: expected number, received undefined at [0].b\nToo small: expected array to have >=2 items"
        );
    }
}
