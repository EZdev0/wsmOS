use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use wsm_fetch_proxy::{serve, Config, Proxy};

fn usage() -> &'static str {
    "wsmOS Aurora fetch proxy

Usage:
  wsm-fetch-proxy [--bind ADDRESS] [--port PORT] [--allow-private]
                  [--max-bytes BYTES] [--timeout SECONDS]

Defaults: --bind 127.0.0.1 --port 8788 --max-bytes 3145728 --timeout 10

Endpoints:
  GET /fetch?url=<encoded>   HTML with scripts and active attributes removed
  GET /asset?url=<encoded>   images, CSS (rewritten), or other assets
  OPTIONS /fetch             CORS preflight

The server sends Access-Control-Allow-Origin: * so the preview can read it.
--allow-private is for local tests only. Never expose this server to the
internet: it can fetch public URLs on behalf of anyone who can reach it."
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut bind: IpAddr = IpAddr::from([127, 0, 0, 1]);
    let mut port = 8788u16;
    let mut config = Config::default();
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--bind" => {
                bind = args
                    .next()
                    .ok_or("--bind needs an IP address")?
                    .parse()
                    .map_err(|_| "--bind must be an IPv4 or IPv6 address")?;
            }
            "--port" => {
                port = args
                    .next()
                    .ok_or("--port needs a number")?
                    .parse()
                    .map_err(|_| "--port must be a number from 0 to 65535")?;
            }
            "--allow-private" => config.allow_private = true,
            "--max-bytes" => {
                let value: usize = args
                    .next()
                    .ok_or("--max-bytes needs a number")?
                    .parse()
                    .map_err(|_| "--max-bytes must be a positive number")?;
                if value == 0 {
                    return Err("--max-bytes must be greater than zero".into());
                }
                config.max_bytes = value;
            }
            "--timeout" => {
                let value: u64 = args
                    .next()
                    .ok_or("--timeout needs seconds")?
                    .parse()
                    .map_err(|_| "--timeout must be a positive number of seconds")?;
                if value == 0 {
                    return Err("--timeout must be greater than zero".into());
                }
                config.timeout = Duration::from_secs(value);
            }
            "--help" | "-h" => {
                println!("{}", usage());
                return Ok(());
            }
            other => return Err(format!("unknown argument {other}\n\n{}", usage()).into()),
        }
    }

    let address = SocketAddr::new(bind, port);
    let listener = std::net::TcpListener::bind(address)?;
    let actual = listener.local_addr()?;
    let proxy = Arc::new(Proxy::new(config.clone()));
    eprintln!(
        "wsmOS fetch proxy listening on http://{actual} (allow_private={}, max={} bytes, timeout={}s)",
        config.allow_private,
        config.max_bytes,
        config.timeout.as_secs()
    );
    if !actual.ip().is_loopback() {
        eprintln!("WARNING: bound to a non-loopback address. Use a firewall and do not expose this proxy.");
    }
    if config.allow_private {
        eprintln!(
            "WARNING: --allow-private bypasses loopback/private SSRF checks; local tests only."
        );
    }
    serve(listener, proxy)?;
    Ok(())
}
