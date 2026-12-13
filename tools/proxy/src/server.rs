//! Tiny HTTP server. It speaks only enough HTTP/1.1 for the preview host:
//! one GET per connection, `Connection: close`, and CORS on every response.

use crate::fetch::{Fetched, Proxy, ProxyError};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

const MAX_REQUEST_BYTES: usize = 16 * 1024;
const MAX_CONNECTIONS: usize = 32;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub final_url: Option<String>,
}

impl Response {
    fn text(status: u16, message: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8".to_string(),
            body: message.as_bytes().to_vec(),
            final_url: None,
        }
    }

    fn empty(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8".to_string(),
            body: Vec::new(),
            final_url: None,
        }
    }

    fn html(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "text/html; charset=utf-8".to_string(),
            body: body.as_bytes().to_vec(),
            final_url: None,
        }
    }

    fn from_fetched(fetched: Fetched) -> Self {
        Self {
            status: 200,
            content_type: fetched.content_type,
            body: fetched.body,
            final_url: Some(fetched.final_url.to_string()),
        }
    }
}

/// Run the server until the listener fails. Each connection gets a short-lived
/// thread; the connection count is capped so a local page cannot exhaust the
/// process with idle sockets.
pub fn serve(listener: TcpListener, proxy: Arc<Proxy>) -> std::io::Result<()> {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        if ACTIVE.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            ACTIVE.fetch_sub(1, Ordering::SeqCst);
            let mut stream = stream;
            let _ = write_response(&mut stream, &Response::text(503, "proxy is busy"));
            continue;
        }
        let proxy = Arc::clone(&proxy);
        std::thread::spawn(move || {
            let _guard = ActiveGuard;
            if let Err(error) = handle_connection(stream, &proxy) {
                eprintln!("proxy: connection error: {error}");
            }
        });
    }
    Ok(())
}

struct ActiveGuard;

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

fn handle_connection(mut stream: TcpStream, proxy: &Proxy) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Some(request) = read_request(&mut stream)? else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    let response = route(proxy, &request.method, &request.target);
    write_response(&mut stream, &response)?;
    eprintln!(
        "proxy: {} {} -> {} ({} bytes, {} ms)",
        request.method,
        truncate(&request.target, 180),
        response.status,
        response.body.len(),
        started.elapsed().as_millis()
    );
    Ok(())
}

struct Request {
    method: String,
    target: String,
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 2048];
    loop {
        if data.len() > MAX_REQUEST_BYTES {
            return Ok(None);
        }
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&buffer[..read]);
        if let Some(header_end) = find_bytes(&data, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..header_end]);
            let mut lines = head.lines();
            let Some(line) = lines.next() else {
                return Ok(None);
            };
            let mut parts = line.split_whitespace();
            let Some(method) = parts.next() else {
                return Ok(None);
            };
            let Some(target) = parts.next() else {
                return Ok(None);
            };
            if !target.starts_with('/') {
                return Ok(None);
            }
            return Ok(Some(Request {
                method: method.to_ascii_uppercase(),
                target: target.to_string(),
            }));
        }
        if data.len() > MAX_REQUEST_BYTES {
            return Ok(None);
        }
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Route one request. Public so tests can exercise it without a socket.
pub fn route(proxy: &Proxy, method: &str, target: &str) -> Response {
    if method == "OPTIONS" {
        return Response::empty(204);
    }
    if method != "GET" {
        return Response::text(405, "proxy: only GET and OPTIONS are allowed");
    }
    if target == "/" || target == "/health" {
        return Response::html(
            200,
            "<title>wsmOS fetch proxy</title><h1>wsmOS fetch proxy is running</h1>\
             <p>GET /fetch?url=... returns rewritten HTML. GET /asset?url=... returns CSS or image bytes.</p>\
             <p>Only public http and https addresses are allowed. Scripts, event handlers, cookies, and private addresses are blocked.</p>\
             <p>This is a local development tool. Do not expose it to the internet.</p>",
        );
    }
    if !target.starts_with('/') {
        return Response::text(400, "proxy: use an origin-form path such as /fetch?url=...");
    }

    let parsed = match Url::parse("http://proxy.invalid").and_then(|base| base.join(target)) {
        Ok(parsed) => parsed,
        Err(error) => {
            return Response::text(400, &format!("proxy: invalid request target: {error}"))
        }
    };
    let endpoint = parsed.path();
    if endpoint != "/fetch" && endpoint != "/asset" {
        return Response::text(404, "proxy: use /fetch?url=... or /asset?url=...");
    }
    let mut requested = None;
    for (key, value) in parsed.query_pairs() {
        if key == "url" {
            if requested.is_some() {
                return Response::text(400, "proxy: give exactly one url parameter");
            }
            requested = Some(value.into_owned());
        }
    }
    let Some(url) = requested else {
        return Response::text(400, "proxy: missing url parameter");
    };
    if url.trim().is_empty() {
        return Response::text(400, "proxy: the url parameter is empty");
    }

    let fetched = if endpoint == "/fetch" {
        proxy.fetch_document(&url)
    } else {
        proxy.fetch_asset(&url)
    };
    match fetched {
        Ok(fetched) => Response::from_fetched(fetched),
        Err(error) => Response::text(error.status(), &format!("proxy: {error}")),
    }
}

fn write_response(stream: &mut TcpStream, response: &Response) -> std::io::Result<()> {
    let reason = reason_phrase(response.status);
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type\r\nAccess-Control-Max-Age: 600\r\n\
         Access-Control-Expose-Headers: X-Final-URL\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        response.status,
        reason,
        response.content_type,
        response.body.len()
    );
    if let Some(final_url) = &response.final_url {
        head.push_str("X-Final-URL: ");
        head.push_str(final_url);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&response.body)?;
    stream.flush()
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit).collect::<String>() + "..."
}

/// Turn a `ProxyError` into a response when a caller needs the mapping.
pub fn error_response(error: ProxyError) -> Response {
    Response::text(error.status(), &format!("proxy: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_parser_rejects_absolute_form_and_bad_paths() {
        let proxy = Proxy::new(crate::fetch::Config {
            allow_private: true,
            ..Default::default()
        });
        assert_eq!(route(&proxy, "GET", "http://elsewhere/").status, 400);
        assert_eq!(route(&proxy, "GET", "/nope").status, 404);
        assert_eq!(route(&proxy, "GET", "/fetch").status, 400);
        assert_eq!(
            route(&proxy, "POST", "/fetch?url=http%3A%2F%2Fexample.com%2F").status,
            405
        );
        assert_eq!(route(&proxy, "OPTIONS", "/fetch").status, 204);
    }

    #[test]
    fn private_target_is_blocked_before_any_network_call() {
        let proxy = Proxy::new(crate::fetch::Config::default());
        let response = route(&proxy, "GET", "/fetch?url=http%3A%2F%2F127.0.0.1%3A9%2F");
        assert_eq!(response.status, 403);
        let body = String::from_utf8_lossy(&response.body);
        assert!(body.contains("blocked"), "{body}");
    }

    #[test]
    fn malformed_url_and_duplicate_parameters_are_clear_errors() {
        let proxy = Proxy::new(crate::fetch::Config::default());
        assert_eq!(route(&proxy, "GET", "/fetch?url=not-a-url").status, 400);
        let found = route(
            &proxy,
            "GET",
            "/fetch?url=http%3A%2F%2Fexample.com%2F&url=http%3A%2F%2Fexample.org%2F",
        );
        assert_eq!(found.status, 400);
        assert!(String::from_utf8_lossy(&found.body).contains("exactly one"));
    }
}
