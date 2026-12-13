# Fetch proxy security notes

This proxy is a development tool. It binds to `127.0.0.1` by default. It does
not provide anonymity, authentication, or isolation from the host network.

## What it blocks

- Non-HTTP(S) schemes, URL credentials, and nonstandard ports.
- Loopback, private, link-local, carrier-grade NAT, multicast, documentation,
  and reserved IPv4 and IPv6 addresses.
- Single-label hosts, `*.localhost`, `*.local`, `*.internal`, `.home.arpa`, and
  `metadata.google.internal`.
- Hostnames whose DNS answers include a non-public address.
- Every redirect hop is validated again; redirects are capped at five.
- Response bodies are capped at 3 MiB by default. Connect and total time are
  bounded.

## Residual risks

1. **DNS rebinding.** The guard resolves a name and checks its addresses, then
   `ureq` resolves it again for the connection. A hostile DNS server can
   return a public address to the check and a private address to the connect.
   This is a residual TOCTOU risk. A production proxy must connect to the exact
   validated IP, pin the address into TLS SNI/verification, and re-check every
   redirect.
2. **Local trust.** Any process or user that can reach the port can fetch
   public URLs through this host. Keep the default loopback bind; do not expose
   it to a network or the internet. There is no authentication.
3. **Content sanitising is conservative, not a browser sandbox.** Scripts,
   `on*` attributes, and `javascript:` URLs are removed. CSS and HTML are
   rewritten by string scanning, not by a standards-compliant parser. A weird
   document may render differently; do not treat the output as trusted HTML
   for a privileged browser context.
4. **No charset conversion.** HTML is decoded as UTF-8 with replacement
   characters. Pages in legacy encodings can show broken text. The proxy does
   not execute page scripts, so this is a display limitation, not script
   execution.
5. **No cookie store.** Cookies are neither stored nor forwarded; upstream
   `Set-Cookie` headers are dropped. Pages that require a login will not work.
6. **TLS roots are bundled** in the `ureq` dependency. Updating the root store
   requires bumping `ureq`, not using the OS store.
7. **CSS `@import` URLs are not rewritten.** The browser engine does not
   implement `@import`; this is documented rather than silently claimed.

`--allow-private` disables address and port checks for local tests. It is not
safe on a shared machine or a public interface.
