# Online access and the transport chain

The preview at <https://ezdev0.github.io/wsmOS/preview/> is a static page.
Browsers block cross-origin reads of most sites, so the host tries several
transports for every `http://` and `https://` request: pages, style sheets,
images, and CSS `url(...)` resources.

## Order

Every remote request runs the same ordered chain in `docs/preview/host.js`:

1. The local proxy, only when it is configured (`?proxy=` or the
   `wsmo.proxy.v1` localStorage key). An explicit local proxy stays first.
2. Direct `fetch` with no credentials. This keeps CORS-enabled sites and
   same-origin preview files fast.
3. `https://proxy.cors.dev/<absolute URL>`
4. `https://cors.page/<absolute URL>`
5. `https://api.allorigins.win/get?url=<encoded URL>`; the JSON `contents`
   field becomes the body, and `status.http_code` is honored.

Local preview files (`http://127.0.0.1` or the Pages origin) use direct fetch
first. A configured local proxy still goes first for every request, matching
its `/fetch?url=` and `/asset?url=` contract.

## Limits

- Each request is `GET` only. Cookies, credentials, referer, and
  `Authorization` headers are never sent to a relay.
- Per-transport timeout: 10 s for direct, 20 s for relays and the local proxy.
  A total navigation budget is 30 s. Each attempt uses an `AbortController`.
- Body limit: 6 MiB. A larger `Content-Length` or stream cancels the body and
  counts as a failed transport.
- `fetch` decodes gzip and br itself. The host never decodes a body a second
  time.
- A relay answer with HTTP 4xx/5xx is a failed transport, not the page's
  answer. The chain continues. A direct answer with HTTP 4xx/5xx is the
  page's real answer and stops the chain.
- Redirects follow the browser limit and the chain runs again on the final
  URL because that is the URL the host asked for.
- Only public `http` and `https` URLs are requested.

## Settings and test overrides

- `?relays=off` or localStorage `wsmo.relays.v1 = "off"` disables the public
  relays for this browser. The Settings app has an "Online relays" toggle that
  does the same for the running session.
- `?proxy=http://127.0.0.1:8788` (or the `wsmo.proxy.v1` localStorage key)
  configures the local proxy. `?proxy=off` clears it.
- Optional query limits for tests: `?directTimeout=`, `?relayTimeout=`,
  `?budget=`, `?maxBytes=`. Values are clamped and do not change the defaults
  above.
- `window.__wsmo.lastFetch()` returns the last transport result (name, HTTP
  status, timing, byte count, or reason) for automation only.

## Failure pages and logging

When every transport fails, the document area shows a real failure page with
the address, the reason, a **Retry** link, and **Open in your browser** as a
host action when the address is `http` or `https`. The reason line starts with
one of:

- `Address invalid: ...`
- `Network error: ...`
- `All relays failed: ...`
- `HTTP error: ...`
- `Timeout: ...`
- `Too large: ...`

Each transport attempt writes its name, HTTP status, timing, and byte count to
the Monitor app's browser log. Nothing about relays or proxies is shown as a
page hint. No notice about JavaScript or video playback exists in the OS.

## Privacy cost

- **proxy.cors.dev** is a free third-party relay. It sees the requested URL,
  your IP address, and the response content. Its free tier is documented for
  GET/HEAD, 6 MiB, 30 s upstream, and about 600 requests per minute per IP.
- **cors.page** sees the same data and states that it logs every URL and
  response permanently. Use `?relays=off` when that is not acceptable.
- **AllOrigins** is a third-party relay with variable latency. It is the last
  fallback.
- A local proxy sees every request but runs on your own machine. Never expose
  it to the internet; it can fetch public URLs for anyone who can reach it.
- No relay receives cookies, login state, or `Authorization` headers.

## Security model

Relay content is untrusted HTML. The Rust core parses it with the depth, node,
string, script-time, and script-size caps described in `docs/ENGINE.md`. No
network path reaches `unsafe` Rust; the WASM ABI validates pointer and length
pairs. The page cannot call the host bridge beyond the existing transport,
logging, and open-browser actions. External scripts stay off; inline scripts
run in the sandbox. A relay answer is treated as the document body, never as
code from the relay itself.
