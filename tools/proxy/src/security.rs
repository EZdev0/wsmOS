//! URL and SSRF validation.
//!
//! The proxy is a local development tool, but it still must not become a
//! gateway to the host's loopback services or a cloud metadata endpoint. Every
//! URL, including every redirect hop, passes through `validate_target`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use url::{Host, Url};

/// A validated URL, kept as a parsed value so callers cannot accidentally use
/// the raw, unvalidated string.
#[derive(Debug, Clone)]
pub struct Target {
    pub url: Url,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reject {
    pub reason: String,
}

impl Reject {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for Reject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

/// Validate a user-supplied URL and resolve DNS addresses for the SSRF check.
///
/// `allow_private` exists only for local tests and local development. It
/// bypasses address and port checks, never the scheme or credential checks.
pub fn validate_target(input: &str, allow_private: bool) -> Result<Target, Reject> {
    let url = Url::parse(input).map_err(|error| Reject::new(format!("invalid URL: {error}")))?;
    validate_parsed(url, allow_private)
}

/// Validate an already parsed URL, used on every redirect hop.
pub fn validate_parsed(mut url: Url, allow_private: bool) -> Result<Target, Reject> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Reject::new(format!(
            "only http and https URLs are allowed, got {}",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Reject::new(
            "URLs with user names or passwords are not allowed",
        ));
    }
    if url.host().is_none() {
        return Err(Reject::new("the URL has no host"));
    }
    // Fragments are never sent to the upstream server. Keeping them out of the
    // request also keeps the validated URL and the fetched URL identical.
    url.set_fragment(None);

    let host = url
        .host()
        .ok_or_else(|| Reject::new("the URL has no host"))?
        .to_owned();

    if !allow_private {
        check_port(&url)?;
        check_host(&host, url.port_or_known_default().unwrap_or(80))?;
    }

    Ok(Target { url })
}

fn check_port(url: &Url) -> Result<(), Reject> {
    let port = url
        .port_or_known_default()
        .ok_or_else(|| Reject::new("the URL has no usable port"))?;
    if !matches!(port, 80 | 443) {
        return Err(Reject::new(format!(
            "port {port} is blocked; only 80 and 443 are allowed"
        )));
    }
    Ok(())
}

fn check_host(host: &Host<String>, port: u16) -> Result<(), Reject> {
    match host {
        Host::Ipv4(address) => check_ip(IpAddr::V4(*address)),
        Host::Ipv6(address) => check_ip(IpAddr::V6(*address)),
        Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            if name.is_empty() {
                return Err(Reject::new("the URL has an empty host"));
            }
            if !name.contains('.')
                || name == "localhost"
                || name.ends_with(".localhost")
                || name.ends_with(".local")
                || name.ends_with(".internal")
                || name.ends_with(".home.arpa")
                || name == "metadata.google.internal"
            {
                return Err(Reject::new(format!(
                    "host {name} is local or private and is blocked"
                )));
            }
            // DNS rebinding defence. The connection performs its own lookup, so
            // this is not a complete pin; see SECURITY.md in this crate.
            let resolved: Vec<_> = (name.as_str(), port)
                .to_socket_addrs()
                .map_err(|error| Reject::new(format!("could not resolve {name}: {error}")))?
                .map(|socket| socket.ip())
                .collect();
            if resolved.is_empty() {
                return Err(Reject::new(format!("could not resolve {name}")));
            }
            for address in resolved {
                check_ip(address)?;
            }
            Ok(())
        }
    }
}

fn check_ip(address: IpAddr) -> Result<(), Reject> {
    let public = match address {
        IpAddr::V4(ip) => public_ipv4(ip),
        IpAddr::V6(ip) => public_ipv6(ip),
    };
    if public {
        Ok(())
    } else {
        Err(Reject::new(format!(
            "address {address} is loopback, private, link-local, or reserved and is blocked"
        )))
    }
}

/// Conservative global-unicast test.
pub fn public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    if ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
    {
        return false;
    }
    // Carrier-grade NAT, benchmarking, and the reserved 0/8 and 240/4 ranges.
    if octets[0] == 0
        || octets[0] >= 240
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        || (octets[0] == 198 && matches!(octets[1], 18 | 19))
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
    {
        return false;
    }
    true
}

pub fn public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return public_ipv4(mapped);
    }
    if ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
    {
        return false;
    }
    // IPv6 documentation, 6to4, and well-known NAT64 prefixes can embed IPv4
    // addresses. They are not needed for the preview and are blocked.
    let segments = ip.segments();
    !((segments[0] == 0x2001 && segments[1] == 0x0db8)
        || segments[0] == 0x2002
        || (segments[0] == 0x0064 && segments[1] == 0xff9b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_addresses_pass_and_private_ones_fail() {
        for address in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:2800:220:1:248:1893:25c8:1946",
        ] {
            let ip: IpAddr = address.parse().expect("test IP");
            assert!(
                match ip {
                    IpAddr::V4(ip) => public_ipv4(ip),
                    IpAddr::V6(ip) => public_ipv6(ip),
                },
                "{address} should be public"
            );
        }
        for address in [
            "127.0.0.1",
            "0.0.0.0",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "2001:db8::1",
        ] {
            let ip: IpAddr = address.parse().expect("test IP");
            assert!(
                !match ip {
                    IpAddr::V4(ip) => public_ipv4(ip),
                    IpAddr::V6(ip) => public_ipv6(ip),
                },
                "{address} should be blocked"
            );
        }
    }

    #[test]
    fn schemes_credentials_and_plain_hosts_are_rejected() {
        for url in [
            "file:///etc/passwd",
            "ftp://example.com/a",
            "gopher://example.com/",
            "https://user:password@example.com/",
            "http://localhost/",
            "http://localhost./",
            "http://server.local/",
            "http://metadata.google.internal/",
        ] {
            assert!(
                validate_target(url, false).is_err(),
                "{url} must be rejected"
            );
        }
        assert!(validate_target("https://example.com/", false).is_ok());
        // The test-only escape hatch keeps the scheme rule.
        assert!(validate_target("http://127.0.0.1:9000/", true).is_ok());
        assert!(validate_target("file:///etc/passwd", true).is_err());
    }

    #[test]
    fn nonstandard_ports_are_rejected_by_default() {
        assert!(validate_target("http://example.com:8080/", false).is_err());
        assert!(validate_target("http://127.0.0.1:8080/", true).is_ok());
    }
}
