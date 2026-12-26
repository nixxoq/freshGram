use crate::Value;

#[must_use]
pub fn map(entries: Vec<(&str, Value)>) -> Value {
    Value::Map(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

#[must_use]
pub fn text(value: impl Into<String>) -> Value {
    Value::Text(value.into())
}

#[must_use]
pub fn int(value: i64) -> Value {
    Value::Int(value)
}

#[must_use]
pub fn bool_val(value: bool) -> Value {
    Value::Bool(value)
}

#[must_use]
pub fn type_of(message: &Value) -> &str {
    message.find("t").and_then(Value::as_text).unwrap_or("")
}

#[must_use]
pub fn int_field(message: &Value, key: &str, fallback: i64) -> i64 {
    message
        .find(key)
        .and_then(Value::as_int)
        .unwrap_or(fallback)
}

#[must_use]
pub fn text_field<'a>(message: &'a Value, key: &str) -> &'a str {
    message.find(key).and_then(Value::as_text).unwrap_or("")
}

#[must_use]
pub fn ok_response(value: Value) -> Value {
    if value.is_null() {
        map(vec![("ok", Value::Bool(true))])
    } else {
        map(vec![("ok", Value::Bool(true)), ("v", value)])
    }
}

#[must_use]
pub fn fail_response(code: &str, message: &str) -> Value {
    let mut entries = vec![
        ("ok".to_string(), Value::Bool(false)),
        ("e".to_string(), Value::Text(code.to_string())),
    ];
    if !message.is_empty() {
        entries.push(("m".to_string(), Value::Text(message.to_string())));
    }
    Value::Map(entries)
}
