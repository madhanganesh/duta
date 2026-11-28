//! The HTTP runner: sends a [`ResolvedRequest`] and returns a [`Response`].
//!
//! The runner is async but spawns nothing. To cancel a request, drop (or abort)
//! the future returned by [`Runner::send`]; reqwest closes the connection.

use std::error::Error as _;
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};

use crate::error::HttpError;
use crate::model::Method;
use crate::vars::{ResolvedBody, ResolvedRequest};

#[derive(Debug, Clone)]
pub struct RunnerConfig {
    pub default_timeout: Duration,
    pub connect_timeout: Duration,
    /// Bodies are cut off after this many bytes, with `truncated` set.
    pub max_body_bytes: usize,
    pub max_redirects: usize,
    pub user_agent: String,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            default_timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(10),
            max_body_bytes: 10 * 1024 * 1024,
            max_redirects: 10,
            user_agent: format!("duta/{}", crate::VERSION),
        }
    }
}

/// A received response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// The canonical reason phrase (`OK`, `Not Found`), if the code has one.
    pub reason: Option<String>,
    /// `HTTP/1.1`, `HTTP/2`…
    pub version: String,
    /// The final URL, after redirects.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    /// True if the body was cut off at [`RunnerConfig::max_body_bytes`].
    pub truncated: bool,
    /// From sending the request to the end of the body.
    pub elapsed: Duration,
}

impl Response {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The first header with this name (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn content_type(&self) -> Option<&str> {
        self.header("content-type")
    }

    /// The body parsed as JSON, if it is JSON.
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body).ok()
    }

    /// `200 OK`
    pub fn status_line(&self) -> String {
        match &self.reason {
            Some(r) => format!("{} {r}", self.status),
            None => self.status.to_string(),
        }
    }
}

/// Sends requests. Cheap to clone: clones share one connection pool.
#[derive(Debug, Clone)]
pub struct Runner {
    client: reqwest::Client,
    cfg: RunnerConfig,
}

impl Runner {
    pub fn new(cfg: RunnerConfig) -> Result<Self, HttpError> {
        let client = reqwest::Client::builder()
            .connect_timeout(cfg.connect_timeout)
            .redirect(reqwest::redirect::Policy::limited(cfg.max_redirects))
            .user_agent(cfg.user_agent.clone())
            .build()
            .map_err(|e| HttpError::Builder(error_chain(&e)))?;
        Ok(Self { client, cfg })
    }

    pub fn config(&self) -> &RunnerConfig {
        &self.cfg
    }

    pub async fn send(&self, req: ResolvedRequest) -> Result<Response, HttpError> {
        let timeout = req.timeout.unwrap_or(self.cfg.default_timeout);
        let map_err = |e: reqwest::Error| map_error(e, timeout);

        let mut builder = self
            .client
            .request(method(req.method), req.url.clone())
            .timeout(timeout);
        let mut default_type = None;
        builder = match req.body {
            ResolvedBody::None => builder,
            ResolvedBody::Json(value) => {
                default_type = Some("application/json");
                builder.body(serde_json::to_vec(&value).unwrap_or_default())
            }
            ResolvedBody::Text(text) => {
                default_type = Some("text/plain; charset=utf-8");
                builder.body(text)
            }
            ResolvedBody::Form(pairs) => builder.form(&pairs),
        };

        // `headers()` replaces what the body set (`form` sets Content-Type), so the
        // user's headers win.
        let mut headers = HeaderMap::new();
        for (k, v) in &req.headers {
            let name = HeaderName::from_bytes(k.as_bytes())
                .map_err(|e| HttpError::Other(format!("header {k:?}: {e}")))?;
            let value = HeaderValue::from_str(v)
                .map_err(|e| HttpError::Other(format!("header {k:?}: {e}")))?;
            headers.append(name, value);
        }
        if let Some(ct) = default_type
            && !headers.contains_key(CONTENT_TYPE)
        {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(ct));
        }
        builder = builder.headers(headers);

        let start = Instant::now();
        let mut resp = builder.send().await.map_err(map_err)?;
        let status = resp.status();
        let version = format!("{:?}", resp.version());
        let url = resp.url().to_string();
        let headers = resp
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();

        let cap = self.cfg.max_body_bytes;
        let mut body = BytesMut::new();
        let mut truncated = false;
        while let Some(chunk) = resp.chunk().await.map_err(map_err)? {
            let room = cap - body.len();
            if chunk.len() > room {
                body.extend_from_slice(&chunk[..room]);
                truncated = true;
                break;
            }
            body.extend_from_slice(&chunk);
        }

        Ok(Response {
            status: status.as_u16(),
            reason: status.canonical_reason().map(str::to_owned),
            version,
            url,
            headers,
            body: body.freeze(),
            truncated,
            elapsed: start.elapsed(),
        })
    }
}

fn method(m: Method) -> reqwest::Method {
    match m {
        Method::Get => reqwest::Method::GET,
        Method::Post => reqwest::Method::POST,
        Method::Put => reqwest::Method::PUT,
        Method::Patch => reqwest::Method::PATCH,
        Method::Delete => reqwest::Method::DELETE,
        Method::Head => reqwest::Method::HEAD,
        Method::Options => reqwest::Method::OPTIONS,
    }
}

fn map_error(e: reqwest::Error, timeout: Duration) -> HttpError {
    if e.is_timeout() {
        HttpError::Timeout(timeout)
    } else if e.is_connect() {
        HttpError::Connect(cause(&e))
    } else if e.is_redirect() {
        HttpError::Redirect(cause(&e))
    } else if e.is_body() || e.is_decode() {
        HttpError::Body(cause(&e))
    } else {
        HttpError::Other(error_chain(&e))
    }
}

/// The underlying causes, without reqwest's generic "error sending request for
/// url (…)" wrapper. Falls back to the whole chain.
fn cause(e: &reqwest::Error) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut source = e.source();
    while let Some(s) = source {
        let text = s.to_string();
        // hyper nests messages like "client error (Connect)"; keep the specific ones.
        if !text.starts_with("client error") && !parts.iter().any(|p| p.contains(&text)) {
            parts.push(text);
        }
        source = s.source();
    }
    if parts.is_empty() {
        error_chain(e)
    } else {
        parts.join(": ")
    }
}

fn error_chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        let text = s.to_string();
        if !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        source = s.source();
    }
    out
}

/// Formats a byte count: `512 B`, `1.2 KB`, `3.4 MB`.
pub fn format_size(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{:.1} MB", b / (KB * KB))
    }
}

/// Formats a duration: `42 ms`, `1.3 s`.
pub fn format_elapsed(d: Duration) -> String {
    if d.as_millis() < 1000 {
        format!("{} ms", d.as_millis())
    } else {
        format!("{:.1} s", d.as_secs_f64())
    }
}
