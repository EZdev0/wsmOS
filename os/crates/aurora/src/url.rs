//! URL parsing and relative reference resolution (http / https only).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    /// Path including the query string. Always starts with `/`.
    pub path: String,
    pub fragment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    UnsupportedScheme,
    MissingHost,
    BadPort,
}

impl Url {
    pub fn parse(input: &str) -> Result<Url, UrlError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(UrlError::Empty);
        }
        let (scheme, rest) = match input.find("://") {
            Some(p) => (input[..p].to_ascii_lowercase(), &input[p + 3..]),
            None => return Err(UrlError::UnsupportedScheme),
        };
        if scheme != "http" && scheme != "https" {
            return Err(UrlError::UnsupportedScheme);
        }
        let (rest, fragment) = match rest.find('#') {
            Some(p) => (&rest[..p], Some(rest[p + 1..].to_string())),
            None => (rest, None),
        };
        let auth_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let mut authority = &rest[..auth_end];
        let tail = &rest[auth_end..];
        if let Some(at) = authority.rfind('@') {
            authority = &authority[at + 1..];
        }
        let default_port = if scheme == "https" { 443 } else { 80 };
        let (host, port) = if authority.starts_with('[') {
            let close = authority.find(']').ok_or(UrlError::MissingHost)?;
            let host = &authority[..=close];
            let after = &authority[close + 1..];
            let port = match after.strip_prefix(':') {
                Some(p) if !p.is_empty() => p.parse::<u16>().map_err(|_| UrlError::BadPort)?,
                _ => default_port,
            };
            (host.to_string(), port)
        } else {
            match authority.rfind(':') {
                Some(p) => {
                    let ps = &authority[p + 1..];
                    let port = if ps.is_empty() {
                        default_port
                    } else {
                        ps.parse::<u16>().map_err(|_| UrlError::BadPort)?
                    };
                    (authority[..p].to_string(), port)
                }
                None => (authority.to_string(), default_port),
            }
        };
        if host.is_empty() {
            return Err(UrlError::MissingHost);
        }
        let mut path = if tail.is_empty() {
            "/".to_string()
        } else if tail.starts_with('?') {
            format!("/{}", tail)
        } else {
            tail.to_string()
        };
        path = normalize_path(&path);
        Ok(Url {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
            path,
            fragment,
        })
    }

    pub fn is_tls(&self) -> bool {
        self.scheme == "https"
    }

    /// Value for the HTTP `Host` header.
    pub fn host_header(&self) -> String {
        let default = if self.is_tls() { 443 } else { 80 };
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Path without the query string.
    pub fn path_only(&self) -> &str {
        match self.path.find('?') {
            Some(p) => &self.path[..p],
            None => &self.path,
        }
    }

    /// Resolve a (possibly relative) reference against this URL.
    pub fn resolve(&self, reference: &str) -> Result<Url, UrlError> {
        let r = reference.trim();
        if r.is_empty() {
            return Ok(Url {
                fragment: None,
                ..self.clone()
            });
        }
        if has_scheme(r) {
            return Url::parse(r);
        }
        if let Some(rest) = r.strip_prefix("//") {
            return Url::parse(&format!("{}://{}", self.scheme, rest));
        }
        let mut out = self.clone();
        out.fragment = None;
        if let Some(frag) = r.strip_prefix('#') {
            out.fragment = Some(frag.to_string());
            return Ok(out);
        }
        let (r, frag) = match r.find('#') {
            Some(p) => (&r[..p], Some(r[p + 1..].to_string())),
            None => (r, None),
        };
        out.fragment = frag;
        if r.starts_with('?') {
            out.path = format!("{}{}", self.path_only(), r);
        } else if r.starts_with('/') {
            out.path = normalize_path(r);
        } else {
            let base = self.path_only();
            let dir = match base.rfind('/') {
                Some(p) => &base[..=p],
                None => "/",
            };
            out.path = normalize_path(&format!("{}{}", dir, r));
        }
        Ok(out)
    }
}

impl core::fmt::Display for Url {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}://{}{}", self.scheme, self.host_header(), self.path)?;
        if let Some(fr) = &self.fragment {
            write!(f, "#{}", fr)?;
        }
        Ok(())
    }
}

fn has_scheme(s: &str) -> bool {
    let mut chars = s.char_indices();
    match chars.next() {
        Some((_, c)) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for (_, c) in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return false;
        }
    }
    false
}

/// Remove `.` and `..` segments from the path part (query is preserved).
fn normalize_path(p: &str) -> String {
    let (path, query) = match p.find('?') {
        Some(i) => (&p[..i], &p[i..]),
        None => (p, ""),
    };
    let mut out: Vec<&str> = Vec::new();
    let trailing = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    let mut res = String::from("/");
    res.push_str(&out.join("/"));
    if trailing && !res.ends_with('/') {
        res.push('/');
    }
    res.push_str(query);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic() {
        let u = Url::parse("HTTP://Example.COM/a/b?x=1#top").unwrap();
        assert_eq!(u.scheme, "http");
        assert_eq!(u.host, "example.com");
        assert_eq!(u.port, 80);
        assert_eq!(u.path, "/a/b?x=1");
        assert_eq!(u.fragment.as_deref(), Some("top"));
    }

    #[test]
    fn parses_port_and_defaults() {
        let u = Url::parse("https://host:8443").unwrap();
        assert_eq!(u.port, 8443);
        assert_eq!(u.path, "/");
        assert!(u.is_tls());
        assert_eq!(u.host_header(), "host:8443");
        assert_eq!(Url::parse("https://h").unwrap().host_header(), "h");
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(Url::parse(""), Err(UrlError::Empty));
        assert_eq!(Url::parse("ftp://x"), Err(UrlError::UnsupportedScheme));
        assert_eq!(Url::parse("http://"), Err(UrlError::MissingHost));
        assert_eq!(Url::parse("http://a:99999/"), Err(UrlError::BadPort));
    }

    #[test]
    fn resolves_relative() {
        let b = Url::parse("http://a.com/x/y/z.html?q=1").unwrap();
        assert_eq!(
            b.resolve("../k.html").unwrap().to_string(),
            "http://a.com/x/k.html"
        );
        assert_eq!(b.resolve("/root").unwrap().to_string(), "http://a.com/root");
        assert_eq!(
            b.resolve("n.html").unwrap().to_string(),
            "http://a.com/x/y/n.html"
        );
        assert_eq!(
            b.resolve("//b.org/p").unwrap().to_string(),
            "http://b.org/p"
        );
        assert_eq!(
            b.resolve("?z=2").unwrap().to_string(),
            "http://a.com/x/y/z.html?z=2"
        );
        assert_eq!(
            b.resolve("#f").unwrap().to_string(),
            "http://a.com/x/y/z.html?q=1#f"
        );
        assert_eq!(
            b.resolve("https://c.io").unwrap().to_string(),
            "https://c.io/"
        );
        assert!(b.resolve("mailto:a@b.c").is_err());
    }

    #[test]
    fn normalizes_dots() {
        let u = Url::parse("http://a/b/./c/../d").unwrap();
        assert_eq!(u.path, "/b/d");
    }
}
