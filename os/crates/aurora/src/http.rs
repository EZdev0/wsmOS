//! HTTP/1.1 client protocol: request serialisation and response parsing.
//!
//! The transport (TCP/TLS) is provided by the host – the bare-metal kernel
//! would use its NIC driver, the WebOS uses a socket bridge. Everything about
//! the protocol itself lives here.

use crate::url::Url;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    Incomplete,
    BadStatusLine,
    BadChunk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub reason: String,
    /// Header names are lower-cased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub const USER_AGENT: &str =
    "Mozilla/5.0 (compatible; AuroraOS/0.1; +https://aurora.os) AuroraBrowser/0.1";

/// Serialise a `GET` request for the given URL.
pub fn build_request(url: &Url) -> Vec<u8> {
    format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: text/html,text/css,text/plain;q=0.9,*/*;q=0.5\r\nAccept-Encoding: identity\r\nAccept-Language: en\r\nConnection: close\r\n\r\n",
        url.path,
        url.host_header(),
        USER_AGENT
    )
    .into_bytes()
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() || from > hay.len() - needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}

/// Parse a complete raw HTTP response (as read until the connection closed).
pub fn parse_response(raw: &[u8]) -> Result<Response, HttpError> {
    let head_end = find(raw, b"\r\n\r\n", 0).ok_or(HttpError::Incomplete)?;
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or(HttpError::BadStatusLine)?;
    let mut parts = status_line.splitn(3, ' ');
    let proto = parts.next().unwrap_or("");
    if !proto.starts_with("HTTP/") {
        return Err(HttpError::BadStatusLine);
    }
    let status: u16 = parts
        .next()
        .and_then(|s| s.trim().parse().ok())
        .ok_or(HttpError::BadStatusLine)?;
    let reason = parts.next().unwrap_or("").trim().to_string();
    let mut headers = Vec::new();
    for l in lines {
        if let Some(c) = l.find(':') {
            headers.push((
                l[..c].trim().to_ascii_lowercase(),
                l[c + 1..].trim().to_string(),
            ));
        }
    }
    let raw_body = &raw[head_end + 4..];
    let mut resp = Response {
        status,
        reason,
        headers,
        body: Vec::new(),
    };
    let chunked = resp
        .header("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);
    resp.body = if chunked {
        decode_chunked(raw_body)?
    } else if let Some(len) = resp
        .header("content-length")
        .and_then(|v| v.parse::<usize>().ok())
    {
        raw_body[..len.min(raw_body.len())].to_vec()
    } else {
        raw_body.to_vec()
    };
    Ok(resp)
}

/// Decode a `Transfer-Encoding: chunked` body. A truncated final chunk is
/// tolerated (the bytes received so far are returned).
pub fn decode_chunked(data: &[u8]) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(line_end) = find(data, b"\r\n", i) {
        let line = core::str::from_utf8(&data[i..line_end]).map_err(|_| HttpError::BadChunk)?;
        let size_str = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_str, 16).map_err(|_| HttpError::BadChunk)?;
        i = line_end + 2;
        if size == 0 {
            break;
        }
        let end = (i + size).min(data.len());
        out.extend_from_slice(&data[i..end]);
        if end < i + size {
            break;
        }
        i = end + 2;
        if i >= data.len() {
            break;
        }
    }
    Ok(out)
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn is_redirect(&self) -> bool {
        matches!(self.status, 301 | 302 | 303 | 307 | 308) && self.header("location").is_some()
    }

    pub fn content_type(&self) -> &str {
        self.header("content-type").unwrap_or("")
    }

    /// Decode the body to text. UTF-8 by default, Latin-1 when the charset says so.
    pub fn body_text(&self) -> String {
        let ct = self.content_type().to_ascii_lowercase();
        if ct.contains("iso-8859-1") || ct.contains("windows-1252") || ct.contains("latin1") {
            self.body.iter().map(|&b| b as char).collect()
        } else {
            String::from_utf8_lossy(&self.body).into_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_request() {
        let u = Url::parse("http://example.com:8080/a?b=1").unwrap();
        let r = String::from_utf8(build_request(&u)).unwrap();
        assert!(r.starts_with("GET /a?b=1 HTTP/1.1\r\nHost: example.com:8080\r\n"));
        assert!(r.ends_with("\r\n\r\n"));
        assert!(r.contains("Connection: close"));
    }

    #[test]
    fn parses_content_length() {
        let raw =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5\r\n\r\nhelloEXTRA";
        let r = parse_response(raw).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.reason, "OK");
        assert_eq!(r.body, b"hello");
        assert_eq!(r.content_type(), "text/html");
    }

    #[test]
    fn parses_chunked() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\n\r\n";
        let r = parse_response(raw).unwrap();
        assert_eq!(r.body_text(), "hello world");
    }

    #[test]
    fn tolerates_truncated_chunk() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n a\r\nabc";
        assert_eq!(parse_response(raw).unwrap().body, b"abc");
    }

    #[test]
    fn redirect_detection() {
        let raw = b"HTTP/1.1 301 Moved\r\nLocation: /new\r\n\r\n";
        let r = parse_response(raw).unwrap();
        assert!(r.is_redirect());
        assert_eq!(r.header("location"), Some("/new"));
    }

    #[test]
    fn errors() {
        assert_eq!(
            parse_response(b"HTTP/1.1 200 OK\r\n"),
            Err(HttpError::Incomplete)
        );
        assert_eq!(
            parse_response(b"garbage\r\n\r\n"),
            Err(HttpError::BadStatusLine)
        );
        assert_eq!(decode_chunked(b"zz\r\n"), Err(HttpError::BadChunk));
    }

    #[test]
    fn latin1_body() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=ISO-8859-1\r\n\r\n\xe9";
        assert_eq!(parse_response(raw).unwrap().body_text(), "é");
    }
}
