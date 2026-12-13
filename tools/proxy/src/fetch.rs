//! Upstream fetching, redirect validation, body limits, and content rewriting.

use crate::html::{rewrite_css, rewrite_html};
use crate::security::{validate_parsed, validate_target, Target};
use std::io::Read;
use std::time::Duration;
use ureq::Agent;
use url::Url;

pub const DEFAULT_MAX_BYTES: usize = 3 * 1024 * 1024;
pub const MAX_REDIRECTS: usize = 5;
const USER_AGENT: &str = "wsmOS-Aurora-FetchProxy/0.1 (+local development; no cookies)";

#[derive(Debug, Clone)]
pub struct Config {
    pub allow_private: bool,
    pub max_bytes: usize,
    pub timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            allow_private: false,
            max_bytes: DEFAULT_MAX_BYTES,
            timeout: Duration::from_secs(10),
        }
    }
}

#[derive(Debug)]
pub enum ProxyError {
    BadRequest(String),
    Forbidden(String),
    Unsupported(String),
    Upstream(String),
    TooLarge(String),
    Internal(String),
}

impl ProxyError {
    pub fn status(&self) -> u16 {
        match self {
            Self::BadRequest(_) => 400,
            Self::Forbidden(_) => 403,
            Self::Unsupported(_) => 415,
            Self::Upstream(_) | Self::TooLarge(_) => 502,
            Self::Internal(_) => 500,
        }
    }
}

impl std::fmt::Display for ProxyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let detail = match self {
            Self::BadRequest(detail)
            | Self::Forbidden(detail)
            | Self::Unsupported(detail)
            | Self::Upstream(detail)
            | Self::TooLarge(detail)
            | Self::Internal(detail) => detail,
        };
        f.write_str(detail)
    }
}

impl std::error::Error for ProxyError {}

#[derive(Debug, Clone)]
pub struct Fetched {
    pub body: Vec<u8>,
    pub content_type: String,
    pub final_url: Url,
    pub upstream_status: u16,
}

#[derive(Clone)]
pub struct Proxy {
    config: Config,
    agent: Agent,
}

impl Proxy {
    pub fn new(config: Config) -> Self {
        let agent: Agent = Agent::config_builder()
            .timeout_global(Some(config.timeout))
            .timeout_connect(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Self { config, agent }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Fetch an HTML document and rewrite its references. The final URL after
    /// redirects is the base for relative references.
    pub fn fetch_document(&self, raw: &str) -> Result<Fetched, ProxyError> {
        let fetched = self.fetch(raw)?;
        let mime = fetched
            .content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !mime.is_empty()
            && mime != "text/html"
            && mime != "application/xhtml+xml"
            && mime != "text/plain"
        {
            return Err(ProxyError::Unsupported(format!(
                "the upstream response is {mime}, not an HTML document"
            )));
        }
        let html = String::from_utf8_lossy(&fetched.body);
        let rewritten = rewrite_html(&html, &fetched.final_url);
        Ok(Fetched {
            body: rewritten.into_bytes(),
            content_type: "text/html; charset=utf-8".to_string(),
            ..fetched
        })
    }

    /// Fetch an asset. CSS is rewritten so its `url(...)` references stay
    /// absolute; images and other binary assets are returned byte-for-byte.
    pub fn fetch_asset(&self, raw: &str) -> Result<Fetched, ProxyError> {
        let fetched = self.fetch(raw)?;
        let mime = fetched
            .content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if mime == "text/css" {
            let css = String::from_utf8_lossy(&fetched.body);
            let rewritten = rewrite_css(&css, &fetched.final_url);
            return Ok(Fetched {
                body: rewritten.into_bytes(),
                content_type: "text/css; charset=utf-8".to_string(),
                ..fetched
            });
        }
        Ok(fetched)
    }

    fn fetch(&self, raw: &str) -> Result<Fetched, ProxyError> {
        let first = validate_target(raw, self.config.allow_private).map_err(|reject| {
            if reject.reason.starts_with("invalid URL") {
                ProxyError::BadRequest(reject.reason)
            } else {
                ProxyError::Forbidden(reject.reason)
            }
        })?;
        let mut current = first.url;
        for hop in 0..=MAX_REDIRECTS {
            let response = self
                .agent
                .get(current.as_str())
                .header("User-Agent", USER_AGENT)
                .header(
                    "Accept",
                    "text/html,application/xhtml+xml,text/css,image/*;q=0.8,*/*;q=0.5",
                )
                .header("Accept-Language", "en")
                .call()
                .map_err(|error| {
                    ProxyError::Upstream(format!("upstream request failed: {error}"))
                })?;

            let status = response.status().as_u16();
            let location = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .map(sanitize_content_type)
                .unwrap_or_else(|| "application/octet-stream".to_string());

            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let Some(location) = location else {
                    return Err(ProxyError::Upstream(format!(
                        "upstream returned HTTP {status} without a Location header"
                    )));
                };
                if hop == MAX_REDIRECTS {
                    return Err(ProxyError::Upstream(format!(
                        "too many redirects (limit {MAX_REDIRECTS})"
                    )));
                }
                let next = current.join(&location).map_err(|error| {
                    ProxyError::Upstream(format!("invalid redirect target: {error}"))
                })?;
                // Every hop goes through the same SSRF and scheme checks.
                current = validate_parsed(next, self.config.allow_private)
                    .map_err(|reject| ProxyError::Forbidden(reject.reason))?
                    .url;
                continue;
            }

            if status >= 400 {
                return Err(ProxyError::Upstream(format!(
                    "upstream returned HTTP {status}"
                )));
            }
            if matching_header_too_large(
                response.headers().get("content-length"),
                self.config.max_bytes,
            ) {
                return Err(ProxyError::TooLarge(format!(
                    "upstream response is larger than {} bytes",
                    self.config.max_bytes
                )));
            }

            let mut body = Vec::new();
            let limit = (self.config.max_bytes + 1) as u64;
            response
                .into_body()
                .into_reader()
                .take(limit)
                .read_to_end(&mut body)
                .map_err(|error| {
                    ProxyError::Upstream(format!("could not read upstream body: {error}"))
                })?;
            if body.len() > self.config.max_bytes {
                return Err(ProxyError::TooLarge(format!(
                    "upstream response is larger than {} bytes",
                    self.config.max_bytes
                )));
            }
            return Ok(Fetched {
                body,
                content_type,
                final_url: current,
                upstream_status: status,
            });
        }
        Err(ProxyError::Upstream(format!(
            "too many redirects (limit {MAX_REDIRECTS})"
        )))
    }
}

fn matching_header_too_large(value: Option<&ureq::http::HeaderValue>, limit: usize) -> bool {
    value
        .and_then(|header| header.to_str().ok())
        .and_then(|text| text.parse::<usize>().ok())
        .is_some_and(|length| length > limit)
}

fn sanitize_content_type(value: &str) -> String {
    let value: String = value
        .chars()
        .filter(|character| !character.is_control())
        .take(128)
        .collect();
    if value.trim().is_empty() {
        "application/octet-stream".to_string()
    } else {
        value.trim().to_string()
    }
}

/// Exposed for tests and diagnostics without making the raw URL unvalidated.
pub fn validated(raw: &str, allow_private: bool) -> Result<Target, String> {
    validate_target(raw, allow_private).map_err(|reject| reject.reason)
}
