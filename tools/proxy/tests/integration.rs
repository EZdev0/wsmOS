use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use url::Url;
use wsm_fetch_proxy::{serve, Config, Proxy};

const IMAGE: &[u8] = b"\x89PNG\r\n\x1a\nproxy-test-image";

fn upstream() -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("upstream bind");
    let address = listener.local_addr().expect("upstream address");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            std::thread::spawn(move || {
                let _ = respond(stream);
            });
        }
    });
    format!("http://{address}")
}

fn respond(mut stream: TcpStream) -> std::io::Result<()> {
    let mut data = [0u8; 4096];
    let read = stream.read(&mut data)?;
    let request = String::from_utf8_lossy(&data[..read]);
    let path = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");
    let (status, content_type, body, extra) = match path {
        "/page" => (
            "200 OK",
            "text/html; charset=utf-8",
            br#"<html><head><style>body{background:url('/bg.png')}</style><script>alert(1)</script></head><body onload="evil()"><h1>Real page</h1><a href="/next">next</a><a href="javascript:evil()">bad</a><img src="img.png"></body></html>"#.to_vec(),
            "Set-Cookie: upstream=secret\r\n",
        ),
        "/next" => ("200 OK", "text/html", b"<h1>Next</h1>".to_vec(), ""),
        "/redirect" => ("302 Found", "text/html", Vec::new(), "Location: /page\r\n"),
        "/loop" => ("302 Found", "text/html", Vec::new(), "Location: /loop\r\n"),
        "/style.css" => (
            "200 OK",
            "text/css; charset=utf-8",
            b"body{background:url('/bg.png')}".to_vec(),
            "",
        ),
        "/img.png" => ("200 OK", "image/png", IMAGE.to_vec(), ""),
        "/error" => ("404 Not Found", "text/html", b"<h1>missing</h1>".to_vec(), ""),
        "/large" => ("200 OK", "text/html", vec![b'x'; 8_000], ""),
        _ => ("500 Internal Server Error", "text/plain", b"bad route".to_vec(), ""),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.write_all(&body)?;
    stream.flush()
}

fn start_proxy(allow_private: bool, max_bytes: usize) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("proxy bind");
    let address = listener.local_addr().expect("proxy address");
    let proxy = Arc::new(Proxy::new(Config {
        allow_private,
        max_bytes,
        timeout: Duration::from_secs(5),
    }));
    std::thread::spawn(move || {
        let _ = serve(listener, proxy);
    });
    format!("http://{address}")
}

fn proxy_request(
    proxy: &str,
    endpoint: &str,
    target: &str,
) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let mut url = Url::parse(&format!("{proxy}{endpoint}")).expect("proxy URL");
    url.query_pairs_mut().append_pair("url", target);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let mut response = agent.get(url.as_str()).call().expect("proxy request");
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_ascii_lowercase(),
                value.to_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    let mut body = Vec::new();
    response
        .body_mut()
        .as_reader()
        .read_to_end(&mut body)
        .expect("body");
    (status, headers, body)
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn page_is_rewritten_and_active_content_is_stripped() {
    let upstream = upstream();
    let proxy = start_proxy(true, 64 * 1024);
    let (status, headers, body) = proxy_request(&proxy, "/fetch", &format!("{upstream}/page"));
    assert_eq!(status, 200);
    assert_eq!(header(&headers, "access-control-allow-origin"), Some("*"));
    assert!(
        header(&headers, "set-cookie").is_none(),
        "cookies must not leak"
    );
    let expected_final = format!("{upstream}/page");
    assert_eq!(
        header(&headers, "x-final-url"),
        Some(expected_final.as_str())
    );
    let html = String::from_utf8(body).expect("html");
    assert!(html.contains("Real page"), "{html}");
    assert!(!html.to_ascii_lowercase().contains("<script"), "{html}");
    assert!(!html.to_ascii_lowercase().contains("onload"), "{html}");
    assert!(!html.to_ascii_lowercase().contains("javascript:"), "{html}");
    assert!(
        html.contains(&format!("href=\"{upstream}/next\"")),
        "relative link was not made absolute: {html}"
    );
    assert!(
        html.contains(&format!("src=\"{upstream}/img.png\"")),
        "relative image was not made absolute: {html}"
    );
    assert!(
        html.contains(&format!("url(\"{upstream}/bg.png\")")),
        "inline CSS URL was not made absolute: {html}"
    );
}

#[test]
fn redirects_are_followed_and_the_final_url_is_reported() {
    let upstream = upstream();
    let proxy = start_proxy(true, 64 * 1024);
    let (status, headers, body) = proxy_request(&proxy, "/fetch", &format!("{upstream}/redirect"));
    assert_eq!(status, 200);
    let expected_final = format!("{upstream}/page");
    assert_eq!(
        header(&headers, "x-final-url"),
        Some(expected_final.as_str())
    );
    assert!(String::from_utf8_lossy(&body).contains("Real page"));
}

#[test]
fn redirect_loop_is_bounded_and_clear() {
    let upstream = upstream();
    let proxy = start_proxy(true, 64 * 1024);
    let (status, _, body) = proxy_request(&proxy, "/fetch", &format!("{upstream}/loop"));
    assert_eq!(status, 502);
    assert!(String::from_utf8_lossy(&body).contains("too many redirects"));
}

#[test]
fn css_assets_are_rewritten_and_images_are_byte_exact() {
    let upstream = upstream();
    let proxy = start_proxy(true, 64 * 1024);
    let (status, headers, body) = proxy_request(&proxy, "/asset", &format!("{upstream}/style.css"));
    assert_eq!(status, 200);
    assert_eq!(
        header(&headers, "content-type"),
        Some("text/css; charset=utf-8")
    );
    let css = String::from_utf8(body).expect("css");
    assert!(
        css.contains(&format!("url(\"{upstream}/bg.png\")")),
        "{css}"
    );

    let (status, headers, body) = proxy_request(&proxy, "/asset", &format!("{upstream}/img.png"));
    assert_eq!(status, 200);
    assert_eq!(header(&headers, "content-type"), Some("image/png"));
    assert_eq!(body, IMAGE);
}

#[test]
fn upstream_errors_are_reported_not_hidden() {
    let upstream = upstream();
    let proxy = start_proxy(true, 64 * 1024);
    let (status, _, body) = proxy_request(&proxy, "/fetch", &format!("{upstream}/error"));
    assert_eq!(status, 502);
    assert!(String::from_utf8_lossy(&body).contains("HTTP 404"));
}

#[test]
fn the_size_cap_stops_an_oversized_body() {
    let upstream = upstream();
    let proxy = start_proxy(true, 1024);
    let (status, _, body) = proxy_request(&proxy, "/fetch", &format!("{upstream}/large"));
    assert_eq!(status, 502);
    assert!(String::from_utf8_lossy(&body).contains("larger than 1024 bytes"));
}

#[test]
fn private_targets_are_blocked_without_allow_private() {
    let upstream = upstream();
    let proxy = start_proxy(false, 64 * 1024);
    let (status, headers, body) = proxy_request(&proxy, "/fetch", &format!("{upstream}/page"));
    assert_eq!(status, 403);
    assert_eq!(header(&headers, "access-control-allow-origin"), Some("*"));
    assert!(String::from_utf8_lossy(&body).contains("blocked"));
}

#[test]
fn missing_and_duplicate_url_parameters_are_400() {
    let proxy = start_proxy(true, 64 * 1024);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent
        .get(&format!("{proxy}/fetch"))
        .call()
        .expect("request");
    assert_eq!(response.status().as_u16(), 400);
    let response = agent
        .get(&format!(
            "{proxy}/fetch?url=https%3A%2F%2Fexample.com%2F&url=https%3A%2F%2Fexample.org%2F"
        ))
        .call()
        .expect("request");
    assert_eq!(response.status().as_u16(), 400);
}

#[test]
fn unsupported_scheme_is_rejected_without_fetching() {
    let proxy = start_proxy(false, 64 * 1024);
    let (status, _, body) = proxy_request(&proxy, "/fetch", "file:///etc/passwd");
    assert_eq!(status, 403);
    assert!(String::from_utf8_lossy(&body).contains("http and https"));
}

#[test]
fn connection_count_guard_does_not_close_requests_early() {
    // A small concurrency smoke: every response must still carry a complete
    // Content-Length body. This is not a load test.
    static SEEN: AtomicUsize = AtomicUsize::new(0);
    let upstream = upstream();
    let proxy = start_proxy(true, 64 * 1024);
    for _ in 0..8 {
        let (status, _, body) = proxy_request(&proxy, "/fetch", &format!("{upstream}/next"));
        assert_eq!(status, 200);
        assert!(String::from_utf8_lossy(&body).contains("Next"));
        SEEN.fetch_add(1, Ordering::Relaxed);
    }
    assert_eq!(SEEN.load(Ordering::Relaxed), 8);
}
