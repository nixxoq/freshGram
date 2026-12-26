use crate::cbor::Value;
use crate::error::{Error, ErrorKind, Result};
use crate::executor::HostFuture;
use crate::host;
use serde::Deserialize;

/// HTTP request options for [`NetApi::fetch`] and [`NetApi::fetch_async`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct FetchOptions {
    /// HTTP method (defaults to `"GET"`).
    pub method: Option<String>,
    /// Additional request headers.
    pub headers: Vec<(String, String)>,
    /// Optional raw request body.
    pub body: Option<Vec<u8>>,
    /// Timeout in milliseconds.
    pub timeout_ms: Option<i64>,
}

/// HTTP response returned by `net.fetch`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct Response {
    /// HTTP status code.
    #[serde(default)]
    pub status: i64,
    /// Ordered response header `(name, value)` pairs.
    #[serde(default, alias = "header_list")]
    pub headers: Vec<(String, String)>,
    /// Raw response body bytes.
    #[serde(default)]
    pub body: Vec<u8>,
}

impl Response {
    /// Returns `true` for 2xx HTTP status codes.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Decodes the response body as lossy UTF-8 text.
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Received WebSocket frame from [`WebSocket::recv`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct WsMessage {
    /// Frame kind: `"text"`, `"binary"`, `"close"`, or `"none"`.
    #[serde(default)]
    pub kind: String,
    /// UTF-8 text payload (for `"text"` frames).
    #[serde(default)]
    pub text: Option<String>,
    /// Raw bytes payload (for `"binary"` frames).
    #[serde(default)]
    pub data: Vec<u8>,
    /// Close status code (for `"close"` frames).
    #[serde(default)]
    pub code: Option<i64>,
    /// Close reason text (for `"close"` frames).
    #[serde(default)]
    pub reason: Option<String>,
    /// True if the remote side closed the socket.
    #[serde(default)]
    pub closed: bool,
}

/// Connected TCP or UDP socket handle (`net.tcp` / `net.udp`).
#[derive(Debug)]
pub struct Socket {
    id: i64,
}

impl Socket {
    /// Returns the host socket handle identifier.
    #[must_use]
    pub fn id(&self) -> i64 {
        self.id
    }

    /// Sends bytes synchronously and returns the number of bytes written.
    pub fn send(&self, data: Vec<u8>, timeout_ms: i64) -> Result<i64> {
        let answer = host::call(
            "net.socket.send",
            Some(Value::Map(vec![
                ("id".to_string(), Value::Int(self.id)),
                ("data".to_string(), Value::Bytes(data)),
                ("timeout".to_string(), Value::Int(timeout_ms)),
            ])),
        )?;
        Ok(answer.get("sent").and_then(Value::as_i64).unwrap_or(0))
    }

    /// Receives up to `max_bytes`, returning `(bytes, closed)`.
    pub fn recv(&self, max_bytes: i64, timeout_ms: i64) -> Result<(Vec<u8>, bool)> {
        let answer = host::call(
            "net.socket.recv",
            Some(Value::Map(vec![
                ("id".to_string(), Value::Int(self.id)),
                ("max".to_string(), Value::Int(max_bytes)),
                ("timeout".to_string(), Value::Int(timeout_ms)),
            ])),
        )?;
        let data = answer
            .get("data")
            .and_then(Value::as_bytes)
            .unwrap_or(&[])
            .to_vec();
        let closed = answer
            .get("closed")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok((data, closed))
    }

    /// Closes the socket explicitly.
    pub fn close(self) -> Result<()> {
        let id = self.id;
        std::mem::forget(self);
        host::call_empty(
            "net.socket.close",
            Some(Value::Map(vec![("id".to_string(), Value::Int(id))])),
        )
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = host::call_empty(
            "net.socket.close",
            Some(Value::Map(vec![("id".to_string(), Value::Int(self.id))])),
        );
    }
}

/// Connected secure WebSocket handle (`net.ws`).
#[derive(Debug)]
pub struct WebSocket {
    id: i64,
    protocol: String,
}

impl WebSocket {
    /// Returns the host socket identifier.
    #[must_use]
    pub fn id(&self) -> i64 {
        self.id
    }

    /// Returns the negotiated subprotocol, if any.
    #[must_use]
    pub fn protocol(&self) -> &str {
        &self.protocol
    }

    /// Sends a UTF-8 text WebSocket frame.
    pub fn send_text(&self, text: &str, timeout_ms: i64) -> Result<()> {
        host::call_empty(
            "net.ws.send",
            Some(Value::Map(vec![
                ("id".to_string(), Value::Int(self.id)),
                ("data".to_string(), Value::from(text)),
                ("timeout".to_string(), Value::Int(timeout_ms)),
            ])),
        )
    }

    /// Sends a binary WebSocket frame.
    pub fn send_bytes(&self, data: Vec<u8>, timeout_ms: i64) -> Result<()> {
        host::call_empty(
            "net.ws.send",
            Some(Value::Map(vec![
                ("id".to_string(), Value::Int(self.id)),
                ("data".to_string(), Value::Bytes(data)),
                ("timeout".to_string(), Value::Int(timeout_ms)),
            ])),
        )
    }

    /// Receives the next WebSocket frame.
    pub fn recv(&self, timeout_ms: i64) -> Result<WsMessage> {
        host::call_typed(
            "net.ws.recv",
            Some(Value::Map(vec![
                ("id".to_string(), Value::Int(self.id)),
                ("timeout".to_string(), Value::Int(timeout_ms)),
            ])),
        )
    }

    /// Sends a WebSocket close frame and closes the connection.
    pub fn close(self, code: i64, reason: &str) -> Result<()> {
        let id = self.id;
        std::mem::forget(self);
        host::call_empty(
            "net.ws.close",
            Some(Value::Map(vec![
                ("id".to_string(), Value::Int(id)),
                ("code".to_string(), Value::Int(code)),
                ("reason".to_string(), Value::from(reason)),
            ])),
        )
    }
}

impl Drop for WebSocket {
    fn drop(&mut self) {
        let _ = host::call_empty(
            "net.ws.close",
            Some(Value::Map(vec![
                ("id".to_string(), Value::Int(self.id)),
                ("code".to_string(), Value::Int(1000)),
                ("reason".to_string(), Value::from("")),
            ])),
        );
    }
}

/// Networking namespace (`net.fetch`, `net.tcp`, `net.udp`, `net.ws`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct NetApi;

impl NetApi {
    /// Performs a synchronous HTTP request.
    pub fn fetch(&self, url: &str, options: &FetchOptions) -> Result<Response> {
        host::call_typed("net.fetch", Some(build_fetch_args(url, options)))
    }

    /// Performs an asynchronous HTTP request.
    pub fn fetch_async(&self, url: &str, options: &FetchOptions) -> HostFuture<Response> {
        HostFuture::start("net.fetch", Some(build_fetch_args(url, options)))
    }

    /// Performs an asynchronous HTTP `GET` request.
    pub fn get_async(&self, url: &str) -> HostFuture<Response> {
        self.fetch_async(url, &FetchOptions::default())
    }

    /// Performs an asynchronous HTTP `POST` request.
    pub fn post_async(&self, url: &str, body: Vec<u8>) -> HostFuture<Response> {
        self.fetch_async(
            url,
            &FetchOptions {
                method: Some("POST".to_string()),
                body: Some(body),
                ..FetchOptions::default()
            },
        )
    }

    /// Opens a TCP connection (`net.tcp`), optionally wrapped in TLS.
    pub fn tcp(&self, host_name: &str, port: i64, tls: bool, timeout_ms: i64) -> Result<Socket> {
        let answer = host::call(
            "net.tcp.connect",
            Some(Value::Map(vec![
                ("host".to_string(), Value::from(host_name)),
                ("port".to_string(), Value::Int(port)),
                ("tls".to_string(), Value::Bool(tls)),
                ("timeout".to_string(), Value::Int(timeout_ms)),
            ])),
        )?;
        let id = answer
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::new(ErrorKind::Failed, "socket answer has no id"))?;
        Ok(Socket { id })
    }

    /// Opens a connected UDP socket (`net.udp`).
    pub fn udp(&self, host_name: &str, port: i64, timeout_ms: i64) -> Result<Socket> {
        let answer = host::call(
            "net.udp.connect",
            Some(Value::Map(vec![
                ("host".to_string(), Value::from(host_name)),
                ("port".to_string(), Value::Int(port)),
                ("timeout".to_string(), Value::Int(timeout_ms)),
            ])),
        )?;
        let id = answer
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::new(ErrorKind::Failed, "socket answer has no id"))?;
        Ok(Socket { id })
    }

    /// Opens a secure WebSocket (`wss://`, `net.ws`).
    pub fn ws(
        &self,
        url: &str,
        protocols: &[&str],
        headers: &[(String, String)],
        timeout_ms: i64,
    ) -> Result<WebSocket> {
        let mut entries = vec![
            ("url".to_string(), Value::from(url)),
            ("timeout".to_string(), Value::Int(timeout_ms)),
        ];
        if !protocols.is_empty() {
            entries.push((
                "protocols".to_string(),
                Value::Array(protocols.iter().map(|p| Value::from(*p)).collect()),
            ));
        }
        if !headers.is_empty() {
            entries.push((
                "headers".to_string(),
                Value::Map(
                    headers
                        .iter()
                        .map(|(k, v)| (k.clone(), Value::from(v.as_str())))
                        .collect(),
                ),
            ));
        }
        let answer = host::call("net.ws.connect", Some(Value::Map(entries)))?;
        let id = answer
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::new(ErrorKind::Failed, "ws answer has no id"))?;
        let protocol = answer
            .get("protocol")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Ok(WebSocket { id, protocol })
    }
}

fn build_fetch_args(url: &str, options: &FetchOptions) -> Value {
    let mut entries = vec![("url".to_string(), Value::from(url))];
    if let Some(ref method) = options.method {
        entries.push(("method".to_string(), Value::from(method.as_str())));
    }
    if !options.headers.is_empty() {
        entries.push((
            "headers".to_string(),
            Value::Map(
                options
                    .headers
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::from(v.as_str())))
                    .collect(),
            ),
        ));
    }
    if let Some(ref body) = options.body {
        entries.push(("body".to_string(), Value::Bytes(body.clone())));
    }
    if let Some(timeout) = options.timeout_ms {
        entries.push(("timeout".to_string(), Value::Int(timeout)));
    }
    Value::Map(entries)
}
