use crate::cbor::{self, Value};
use crate::error::{Error, ErrorKind, Result};
use crate::host_ffi;
use serde::Deserialize;

fn build_request(op: &str, arguments: Option<Value>, awaitable: bool) -> Vec<u8> {
    let mut entries = vec![("op".to_string(), Value::from(op))];
    if awaitable {
        entries.push(("async".to_string(), Value::Bool(true)));
    }
    if let Some(arguments) = arguments {
        entries.push(("a".to_string(), arguments));
    }
    Value::Map(entries).encode()
}

pub(crate) fn parse_response(response: &Value) -> Result<Value> {
    match response.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(response.get("v").cloned().unwrap_or(Value::Null)),
        Some(false) => Err(Error::from_response(
            response
                .get("e")
                .and_then(Value::as_str)
                .unwrap_or("failed"),
            response.get("m").and_then(Value::as_str).unwrap_or(""),
        )),
        None => Err(Error::new(ErrorKind::Transport, "the answer has no status")),
    }
}

fn send(bytes: &[u8]) -> Result<Value> {
    let raw = host_ffi::host_call(bytes).map_err(|status| {
        Error::new(
            ErrorKind::Transport,
            format!("the host refused the call ({status})"),
        )
    })?;
    let response =
        Value::decode(&raw).map_err(|err| Error::new(ErrorKind::Transport, err.to_string()))?;
    parse_response(&response)
}

/// Performs a synchronous host operation and returns its raw CBOR result.
pub fn call(op: &str, arguments: Option<Value>) -> Result<Value> {
    send(&build_request(op, arguments, false))
}

/// Starts an asynchronous host operation and returns the ticket identifier.
pub fn call_async(op: &str, arguments: Option<Value>) -> Result<i64> {
    let answer = send(&build_request(op, arguments, true))?;
    answer
        .get("ticket")
        .and_then(Value::as_i64)
        .ok_or_else(|| Error::new(ErrorKind::Failed, "the answer has no ticket"))
}

pub(crate) fn call_empty(op: &str, arguments: Option<Value>) -> Result<()> {
    call(op, arguments).map(|_| ())
}

pub(crate) fn call_typed<T: for<'de> Deserialize<'de>>(
    op: &str,
    arguments: Option<Value>,
) -> Result<T> {
    let val = call(op, arguments)?;
    cbor::from_value(&val)
}
