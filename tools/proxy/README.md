# wsmOS Aurora fetch proxy

A small local HTTP server that fetches public pages and assets for the preview
browser. It adds `Access-Control-Allow-Origin: *`, removes scripts and active
attributes, and rewrites relative URLs to absolute URLs.

The proxy is a development tool. It is not an anonymity service and it is not
safe to expose to the internet. Read [SECURITY.md](SECURITY.md).

## Run

```sh
cargo run --manifest-path tools/proxy/Cargo.toml --release
```

Defaults: `127.0.0.1:8788`, 3 MiB body cap, 10 second timeout, public HTTP(S)
only, ports 80 and 443 only.

```text
GET /fetch?url=<percent-encoded URL>   HTML for the browser
GET /asset?url=<percent-encoded URL>   CSS, images, and other assets
OPTIONS /fetch                          CORS preflight
```

Example:

```sh
curl --get --data-urlencode 'url=https://example.com/' \
  http://127.0.0.1:8788/fetch
```

Flags:

- `--bind ADDRESS` and `--port PORT` change the listener.
- `--allow-private` permits loopback, private, and nonstandard-port targets.
  Use it only for local tests. It is not safe on a shared machine.
- `--max-bytes BYTES` and `--timeout SECONDS` change the limits.

## Checks

```sh
cd tools/proxy
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The tests start a local upstream server and a local proxy. They cover HTML and
CSS rewriting, script/event removal, redirect loops, size caps, cookies,
private-address blocking, missing parameters, and upstream errors.

## Limits

- No JavaScript execution, forms, cookies, or login sessions.
- HTML is handled as UTF-8; legacy charsets can show replacement characters.
- CSS `@import` URLs are not rewritten.
- DNS rebinding remains a residual risk because the validated DNS answer is
  not pinned into the later connection. See SECURITY.md.
- The rewriter is conservative string scanning, not a full HTML parser.
