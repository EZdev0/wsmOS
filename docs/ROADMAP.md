# Roadmap

A checked box means code and a repeatable test path exist. It does not imply
production hardening.

## Current bring-up

- [x] Rust `no_std + alloc` core shared by x86_64 and WebAssembly.
- [x] Multiboot 1 entry and x86_64 long mode for QEMU and GRUB.
- [x] Serial console, IDT, legacy PIC/PIT, PS/2 keyboard IRQ, and QEMU/Bochs
  VBE framebuffer.
- [x] Timer-driven ring-0 kernel-thread switching, checked by QEMU.
- [x] Rust compositor, window manager, launcher, themes, and desktop session.
- [x] HTML and CSS renderer with block, inline, list, table, link, and image
  layout.
- [x] Browser app with address bar, history, reload, loading state, error page,
  and retry.
- [x] Host fetch bridge for `http://` and `https://` pages.
- [x] Optional Rust fetch proxy for pages without CORS headers: script and
  cookie removal, URL rewriting, size and address limits.
- [x] Honest blocked page for YouTube and JavaScript-only pages, with an
  open-in-real-browser bridge and retry. No faked video.
- [x] Script stripping. Page scripts never run.
- [x] Three-page local site with a shared stylesheet, BMP/PNG/JPEG fixtures, a
  table, and working links.
- [x] Time-based motion: boot fade, window open, close, minimise, maximise,
  focus raise, launcher open and close, dock hover, toast, and caret blink.
- [x] Reduced motion turns every animation off.
- [x] In-memory VFS, shell, URL and HTTP parsers, and raw C-ABI WebAssembly
  build.
- [x] Self-contained WebAssembly preview. CI re-tests the committed module.
- [x] Host unit and integration tests, Wasmtime ABI tests, Chromium host test,
  repository checks, ISO checks, and QEMU boot checks.
- [x] English documentation for the browser, animations, testing, status, and
  the desktop Documents app.

## Next: renderer coverage

- [x] Add PNG and JPEG decoding. Keep BMP support. Pure Rust, no C, WASM safe.
- [x] Fetch images from CSS `url()` rules and cache them per page.
- [ ] Add more CSS: `position`, `display: flex` basics, `max-width` on tables,
  and simple responsive rules.
- [ ] Add a second font weight or a real bold face. The current atlas has one
  weight.
- [ ] Add a link list or focus ring for keyboard-only page navigation.

JavaScript, forms, media playback, and full browser compatibility stay out of
scope. A page script must never run in the shared core. YouTube remains an
open-in-browser handoff, not an embedded player.

## Next: proxy hardening

- [ ] Pin the validated DNS address into the connection and re-check it for
  every redirect, closing the documented DNS-rebinding TOCTOU gap.
- [ ] Convert legacy charsets before UTF-8 rewriting.
- [ ] Rewrite CSS `@import` and add a per-page asset cache.

## Next: kernel input and storage

- [ ] Add a PS/2 or VirtIO mouse driver for pointer focus, click-to-raise, drag,
  and resize in the kernel.
- [ ] Add dirty-region redraw. The compositor currently repaints the full frame.
- [ ] Add a block-device abstraction and a persistent, crash-aware filesystem
  with power-loss tests.
- [ ] Audit the context-switch ABI, interrupt stack alignment, exception
  frames, and scheduler locks with dedicated tests.

## Next: kernel network

- [ ] Add a VirtIO network driver for QEMU and a documented hardware support
  matrix.
- [ ] Add DNS, IP, transport, TLS, and resource limits. Test each layer alone.
- [ ] Connect the kernel Browser to the same fetch model as the preview. Keep
  the built-in `aurora://` pages as an offline fallback.

## Later: isolation and platform

- [ ] Design a syscall ABI, ring-3 transition, per-process page tables, and an
  untrusted process loader before claiming process isolation.
- [ ] Write a threat model for untrusted WebAssembly modules. Raw C ABI
  pointers are not a security boundary.
- [ ] Add UEFI boot, SMP bring-up, ACPI power management, and broader device
  discovery.
- [ ] Evaluate WebAssembly Component Model or WASI for portable user components
  when the runtime target is concrete.

## Current limits

- Single-privilege ring-0 kernel. No process isolation.
- No persistent kernel disk. The VFS is in memory.
- No kernel NIC or TLS. Kernel pages are built-in only.
- No JavaScript. Pages that need it are blocked or look partial.
- No video playback, including YouTube. The supported path opens the real
  browser.
- The fetch proxy is a local development tool with a documented DNS-rebinding
  risk and no login state.
- One font weight.
- QEMU only. No physical hardware proof.

## Exit criteria for a milestone

Each milestone needs a written invariant or threat boundary, implementation
docs, automated unit coverage, a QEMU or image-level test where it applies, and
a CI run with an attached log or artifact. Do not mark an entry complete
because a screen or a simulation exists.
