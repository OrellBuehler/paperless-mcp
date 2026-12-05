#[test]
fn parses_long_float_literals_like_javascript() {
    let value: serde_json::Value = serde_json::from_str("98.8636363636363073").unwrap();
    assert_eq!(value.to_string(), "98.8636363636363");
}
