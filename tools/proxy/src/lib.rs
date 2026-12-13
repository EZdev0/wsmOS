//! wsmOS Aurora fetch proxy.
//!
//! The proxy exists so the browser preview can show real public pages without
//! requiring every server to send CORS headers. It is not a general-purpose
//! anonymity proxy and it is not a sandbox: read `SECURITY.md`.

pub mod fetch;
pub mod html;
pub mod security;
pub mod server;

pub use fetch::{Config, Fetched, Proxy, ProxyError, DEFAULT_MAX_BYTES};
pub use server::{route, serve, Response};
