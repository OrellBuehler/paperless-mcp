mod common;

use paperless_mcp::error::Error;
use paperless_mcp::paperless::format::{build_qs, ok, summarize_docs};
use paperless_mcp::registry::Item;
use serde_json::{json, Map, Value};

fn qs(value: Value) -> String {
    match value {
        Value::Object(map) => build_qs(&map),
        _ => unreachable!(),
    }
}

#[test]
fn build_qs_returns_empty_string_for_no_params() {
    assert_eq!(build_qs(&Map::new()), "");
}

#[test]
fn build_qs_builds_one_param() {
    assert_eq!(qs(json!({"query": "test"})), "?query=test");
}

#[test]
fn build_qs_encodes_special_characters() {
    assert_eq!(qs(json!({"query": "a & b"})), "?query=a+%26+b");
}

#[test]
fn build_qs_comma_joins_multi_value_array_filters() {
    assert_eq!(qs(json!({"tags__id__all": [9, 6]})), "?tags__id__all=9%2C6");
}

#[test]
fn build_qs_comma_joins_tags_id_in() {
    assert_eq!(
        qs(json!({"tags__id__in": [1, 2, 3]})),
        "?tags__id__in=1%2C2%2C3"
    );
}

#[test]
fn build_qs_comma_joins_id_in() {
    assert_eq!(qs(json!({"id__in": [1, 2, 3]})), "?id__in=1%2C2%2C3");
}

#[test]
fn build_qs_skips_null() {
    assert_eq!(qs(json!({"query": "x", "a": null, "b": null})), "?query=x");
}

#[test]
fn build_qs_stringifies_numbers_and_booleans() {
    assert_eq!(
        qs(json!({"page": 1, "db_only": true})),
        "?page=1&db_only=true"
    );
}

#[test]
fn build_qs_treats_empty_array_as_absent() {
    assert_eq!(qs(json!({"tags": []})), "");
}

#[test]
fn summarize_docs_strips_content_from_paginated_results() {
    assert_eq!(
        summarize_docs(&json!({"count": 1, "results": [{"id": 1, "title": "D", "content": "x"}]})),
        json!({"count": 1, "results": [{"id": 1, "title": "D"}]})
    );
}

#[test]
fn summarize_docs_strips_content_from_a_bare_array() {
    assert_eq!(
        summarize_docs(&json!([{"id": 1, "content": "x"}])),
        json!([{"id": 1}])
    );
}

#[test]
fn summarize_docs_strips_content_from_a_single_object() {
    assert_eq!(
        summarize_docs(&json!({"id": 1, "content": "x", "title": "t"})),
        json!({"id": 1, "title": "t"})
    );
}

#[test]
fn summarize_docs_passes_through_non_objects() {
    assert_eq!(summarize_docs(&json!("hi")), json!("hi"));
}

#[test]
fn ok_wraps_json_text() {
    assert_eq!(
        ok(json!({"a": 1})).into_items(),
        vec![Item::Text("{\"a\":1}".to_string())]
    );
}

#[tokio::test]
async fn err_marks_is_error() {
    assert_eq!(Error::new("boom").to_string(), "Error: boom");
    let env = common::Env::new().await;
    env.mock_text("GET", "/api/tags/", 500, "boom").await;
    let out = env.call("list_tags", json!({})).await;
    assert!(out.is_error);
    assert_eq!(out.text, "Error: 500 Internal Server Error: boom");
    assert_eq!(out.items, vec![Item::Text(out.text.clone())]);
}
