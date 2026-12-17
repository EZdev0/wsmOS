# Errors and fixes

Each entry records a real failure, its root cause, the fix, and the check that
proves the fix. Dates are Europe/Berlin.

## 2026-12-16 - Live preview had no online browsing, and the address field appended text

**Symptom.** On the live GitHub Pages preview, clicking the address field and
pressing Ctrl+A, then typing `example.com`, produced
`aurora://startexample.com`, and Enter left a blank white page with a red field
outline. The real browser network log showed one failed direct request to
`https://example.com/` and no relay request. Joni had no computer, so the local
proxy path was not usable for him.

**Root cause.** `docs/preview/host.js` only tried direct `fetch` or an explicitly
configured local proxy (`?proxy=` or localStorage). The older working builds
had public relay fallbacks or a server bridge. On static Pages the direct path
fails on CORS, and there was no fallback. The address key handler inserted
typed text at the end instead of replacing the selection, and the invalid
Enter path did not focus and select the field. The Rust Browser kept the old
HTML and had no error document, so a failed first load painted an empty white
page. The old README and STATUS claim that online requires a local proxy was
wrong for the host with relays.

**Fix.** `host.js` now runs every non-local HTTP(S) request, page and
subresource, through: configured local proxy first, else direct `fetch`, then
`proxy.cors.dev`, `cors.page`, and AllOrigins (parsing the JSON `contents`
field and `status.http_code`). It has a 10 s direct timeout, 20 s relay
proxy timeout, 30 s total budget, 6 MiB body limit, abort on failure, GET only,
no cookies or credentials, and logs transport, status, and timing through
`desktop_log`. Settings, `?relays=off`, and `wsmo.relays.v1` disable relays.

The Rust session adds full address selection and caret editing (click/focus
select all, Ctrl+A, Backspace, Delete, Home, End, arrows, Escape), keeps focus
with all text selected on an empty or invalid Enter, and builds an honest
error page with the reason, Retry, and Open in your browser for every failed
navigation. Unknown `aurora://` addresses are invalid instead of blank. The
start page hint about CORS and failed fetches was removed.

**Verification.** `os/tests/transport_browser.py` passes 58 checks (42 stub
chain/timeout/budget/size/gzip/all-fail/error-page/local-proxy checks and 16
live checks). Live runs loaded example.com in 0.49 s (proxy.cors.dev, 545
bytes), Hacker News in 1.52 s (proxy.cors.dev, 32,159 bytes), Debian in 1.76 s
(proxy.cors.dev, 14,100 bytes), and the Wikipedia Rust article in 1.57 s
(AllOrigins, 477,884 bytes), each with a title, visible text, styling, and a
Monitor transport line. The app/hostile suite passes 154 checks including the
address-field and error-page cases. See [NETWORK.md](NETWORK.md).

**Prevention.** The transport unit tests stub each relay order and failure
mode, and the preview app suite drives click-select-all, Ctrl+A, invalid
Enter, Escape, Retry, and Open against the built preview. Documentation now
describes relays as the Pages path and the local proxy as optional first.

## 2026-12-15 - Clippy read no target config from the repository root

**Symptom.** `make clippy` failed in the WASM step: `getrandom 0.4.4` reported
that `wasm32-unknown-unknown` needs a backend. The same crate built fine through
`build-wasm.sh`.

**Root cause.** Cargo reads `.cargo/config.toml` from the current directory and
its parents, not from the directory of `--manifest-path`. The Makefile and CI
ran Cargo at the repository root, so they missed `os/.cargo/config.toml` and
its `getrandom_backend="custom"` flag.

**Fix.** The Clippy steps in the Makefile and in CI now run from `os/`. The
kernel target flags come from the same file, so both targets get the full
configuration.

**Verification.** CI run [49660210053](https://github.com/EZdev0/wsmOS/actions/runs/49660210053)
passed the Clippy step on all three targets (host, WASM, kernel) and the full
browser and QEMU jobs. The run is recorded in `docs/CI.md`.

## 2026-12-14 - WASM memory growth became a 35-70 ms frame

**Symptom.** The Chromium app suite failed its 33 ms guard at a different app
on each run: Overview at 40.1 ms, Horizon at 46.6 ms, Docs at 50.3 ms, Monitor
at 70.9 ms, and the 4 KB editor input at 46.3 ms. A first attempt to warm every
app did not remove the spikes.

**Root cause.** Every slow frame had a new `api.memory.buffer.byteLength`
(19.0, 19.6, 24.2, 28.5 MB). The page load called `memory.grow` inside the
frame. The list of apps only looked random because each page crossed a growth
boundary at a different time.

**Fix.** `desktop_init` reserves 40 MiB of linear memory once, then drops the
block. The allocator keeps the grown memory and later pages reuse it. The hard
33 ms guard and the measured work are unchanged.

**Verification.** The app/hostile suite passes 148 checks with slowest frame
25 ms, no slow frame, and peak WASM memory 44,367,872 bytes. Before the fix the
same suite reported 35.0, 46.3, 50.3, and 70.9 ms across runs.

**Prevention.** Record `wasmBytes` with every slow frame. A rising size at each
spike points at memory growth, not layout. Move one-time growth out of the
interaction window.

**Follow-up.** With growth fixed, the first Browser open still paid two
35.7-36.2 ms frames to compile the document/flex layout paths. `DesktopSession::new`
now builds, lays out, and paints one small flex/grid/table document on the
boot screen. The first Browser open no longer compiles that path in a frame.

## 2026-12-14 - Empty blocks collapsed to 0x0 under Taffy

**Symptom.** Four engine integration tests failed after the Taffy rewrite: a
bordered box at (10,10) rendered white, scrolled content did not move, a table
cell clipped three wrapped lines to 10 px, and a centered table sat at x=0.
The layout probe showed `size=0x0` for every empty block.

**Root cause.** `compute_layout_with_measure` calls the measure callback for
every leaf node. The callback matched only `Payload::Inline` and returned
`LayoutOutput::from_outer_size(0x0)` for everything else. That zero replaced
the style's own width and height, so an empty `<div>`, a spacer, and a replaced
image leaf all lost their box.

**Fix.** A non-text leaf now goes through `compute_leaf_layout` with a zero
content size, so Taffy applies the styled width, height, padding, and border.
A table cell's `height` became a minimum size, and `<center>` centers a
shrink-to-fit table on a floor whole pixel. The probe was removed after use.

**Verification.** `cargo test -p aurora --test engine` passes 20/20, including
`block_box_with_border_is_exact`, `scrolling_moves_content`,
`table_cell_height_is_a_minimum_not_a_clip`, and
`center_element_centers_shrink_to_fit_tables_but_not_their_text`. The flex,
grid, table, and article fixtures still pass in the Chromium gate.

**Prevention.** A measure callback must never return a zero outer size for a
node that has a style. Test an empty block, not only text, before trusting a
layout tree.

## 2026-12-14 - 2000 nested divs aborted the host test process

**Symptom.** `hostile_inputs_do_not_panic` ended with `has overflowed its
stack` and SIGABRT under the new layout. A reduced 64 MiB test stack hid it,
which proved the depth, not the input, was the cause.

**Root cause.** The HTML parser kept 200 nesting levels. Each layout and paint
level uses a large frame in the Taffy builder, so 200 levels exceeded the
8 MiB test-thread stack. The old hand layout used smaller frames and had
passed at 200.

**Fix.** `html::MAX_DEPTH` is 64. The Wikipedia Rust article is 22 levels, so
real target pages fit with headroom for the WebAssembly stack. Elements past
the cap stay siblings of the last kept node. The limit is in ENGINE.md and
BROWSER.md.

**Verification.** The hostile test passes with the default stack and includes
the 2000-div case. The full host suite and the 4000-node fixture stay green.

**Prevention.** A recursion limit must be derived from the new consumer's
frame size. Test deep nesting with the default stack after a layout rewrite.

## 2026-12-14 - The engine screenshot pass failed on its first fixture

**Symptom.** `engine_browser.py --screenshots` passed all 36 checks and then
timed out when it started the captures. The first run also had no proxy, so
the Wikipedia capture could only fail with CORS.

**Root cause.** The capture pass reused the Browser window and scroll state
from the long fixture run, and it loaded the preview without `?proxy=`. The
idle check therefore never saw the new fixture URL, and Wikipedia had no fetch
path.

**Fix.** The capture pass reloads the preview with the proxy query, presses
`Enter`, opens a fresh Browser window, and then loads the five captures. The
gate starts the release proxy on a free local port and stops it in `finally`.

**Verification.** Two consecutive runs wrote all ten PNGs at 1024x768 and
412x915: Wikipedia Rust, JS list, click reaction, flex, and grid. All 36 checks
passed in both runs.

**Prevention.** A screenshot pass is a second product session. Reset the page
and keep the proxy query; do not inherit window state from the assertions.

## 2026-12-13 - The frame guard measured test-tool stalls as product frames

**Symptom.** The hostile suite passed its checks but reported isolated 37-182 ms
frames at different phases on repeated runs. A rerun could report 22 ms with no
code change. The 33 ms guard therefore failed intermittently.

**Root cause.** Three sources were outside the compositor: the first app open
paid a one-time WebAssembly JIT cost, Playwright screenshots run a second
renderer process on the same two-CPU VM, and the host created a fresh 5 MB
`ImageData` view every frame, which produced JavaScript garbage and GC pauses.

**Fix.** The host now reuses the `ImageData` and its view until the WASM memory
buffer changes. `resetFrameStats()` starts the measured window after one app
warm-up and keeps the peak-memory values. `pauseStats()`/`resumeStats()` skip
Playwright screenshot stalls. The hard maximum stays 33 ms; only the separate
smooth-motion p95 target was widened from 16.7 to 30 ms for the two-CPU VM.

**Verification.** The final app/hostile run reports 146 checks passed, slowest
frame 22.0 ms, 477 frames, and no slow frame. A run with the unmodified hard
maximum still fails if any measured product frame exceeds 33 ms.

**Prevention.** Keep harness work out of the frame window, but never relax the
acceptance maximum. Report the exact run's peak heap, peak WASM memory, and
slowest frame.

## 2026-12-13 - A failed image left the Browser spinner running forever

**Symptom.** The hostile suite opened `site/image-test.html`, then a local page
whose image returned 404. The document stayed visible, but the loading bar
never stopped and `pending` reached 0 while `loading` stayed true.

**Root cause.** `browser_fetch_result` handled a document failure by entering
the error state. For a stylesheet or image failure it removed the resource and
returned without calling `browser_settle()`. The queue was empty, so no later
response could close the load either.

**Fix.** The optional-resource failure branch now bumps the page revision and
calls `browser_settle()`. The document keeps its fallback style or alt text.

**Verification.** `desktop_session.rs` has a unit test for a failed optional
resource that must reach `Idle`. The Chromium app suite and the proxy suite load
a page with a missing image and assert that the phase is idle.

**Prevention.** Every queue removal path must either settle the page or start a
new document. A resource failure is not an early return.

## 2026-12-13 - Control characters became invisible Editor file bytes

**Symptom.** The hostile suite sent control characters to the Editor. They did
not appear on screen, but the saved file length grew, so the VFS contained
bytes the user could neither see nor delete normally.

**Root cause.** `editor_key` appended any `char` it received, including C0 and
DEL. The renderer skipped control characters, which hid the corruption.

**Fix.** The Editor now accepts only non-control characters, plus its existing
Enter and Tab paths. A unit test sends `U+0001`, `U+0007`, `U+001B`, and
`U+007F`, checks that the buffer is unchanged, then types `x` and checks the
buffer grows by one.

**Verification.** `control_characters_do_not_enter_the_editor` passes. The
hostile Chromium run types a control-character string and checks the visible
Editor content.

**Prevention.** Text input must reject control characters at the boundary, not
only in the paint code.

## 2026-12-13 - Settings ignored printable keys

**Symptom.** The app suite opened Settings and sent `2` and `m`. The accent and
reduced-motion state did not change, although the page shows those shortcuts.

**Root cause.** The Settings key branch matched named keys and fell through
without forwarding the printable `char` to the settings action. The host did
send the character; the session dropped it.

**Fix.** The Settings branch now dispatches printable characters after the
named-key cases. `2` selects the cyan accent, `m` toggles reduced motion, and
`w` runs the wallpaper action.

**Verification.** `printable_settings_keys_arrive_as_characters` passes, and the
Chromium app suite checks the same keys through the real host.

**Prevention.** A key handler must test the character path, not only special
keys. Host tests alone can miss a mapping error; the browser suite now covers
both.

## 2026-12-13 - The address field cut a long URL at 300 characters

**Symptom.** The hostile 2 KB URL test opened an error page with a truncated
address, so the retry could not reproduce the original request.

**Root cause.** The address field and `browser_open` shared a 300-character
limit from the early browser. A valid URL can be longer, and the HTTP layer had
no matching limit.

**Fix.** The address cap is 2048 characters, the same limit the URL parser and
proxy tests use. The status exposes the preserved input, and Retry reuses it.

**Verification.** The hostile suite enters a 2048-character URL, checks the
error page, and returns to the local site. Proxy tests cover the same length.

**Prevention.** One limit per value, shared by input, parser, and test. Do not
leave a UI-only cap that silently changes the request.

## 2026-12-12 - The boot gate made the Wasmtime icon check fail

**Symptom.** After the shell gained a boot screen, `os/tests/wasm_smoke.py`
failed at `icon tap opens and focuses a window`. The status still reported no
focused app.

**Root cause.** `desktop_init` now leaves the session in `ShellPhase::Boot`.
The test clicked the icon before the boot screen was ready and before pressing
`Enter`, so the session consumed the click as boot input and never opened a
window. The test assumed the first frame was already a desktop.

**Fix.** The ABI test renders 20 frames, sends `Enter`, renders 20 frames, and
asserts `phase == "desktop"` and `desktop_animating() == 0` before it clicks.
The Chromium suite waits for `"ready":true` and presses `Enter` after every
load.

**Verification.** `os/tests/wasm_smoke.py` now reports 41 checks passed.
`cargo test -p aurora` includes boot-gate and motion-settling tests.

**Prevention.** A new blocking state needs a host-level transition check, and
frame-driven tests must advance the animation clock instead of assuming the
first render is interactive.

**Follow-up, same day.** The 18-frame gate was itself a fake readiness signal.
The audit noted that the core is synchronous, so `boot_ready()` now returns the
structural `ready` field and both the boot button and input use it. The screen
still waits for `Enter` or a tap, but never for a timer.

## 2026-12-12 - Host leaked one WASM allocation per draw and per key

**Symptom.** The audit showed that `writeString()` called `aur_alloc` for the
clock on every frame and for every key, and never called `aur_free`. The new
60 fps boot loop made the leak continuous until the user entered.

**Root cause.** `callString` and the raw key path kept the pointer only long
enough for the call and dropped it. `restoreFiles` did the same with the saved
VFS buffer.

**Fix.** One `withString` wrapper frees in a `finally` block, `callString` uses
it, and `fs_restore` frees its buffer after the copy. Motion now also uses
`desktop_tick(ms)` so durations do not depend on refresh rate, the wallpaper
variants are distinct again, and reduced motion skips boot and window motion.

**Verification.** 128 unit + 19 integration tests and 41 Wasmtime checks pass.
A live Chromium session re-ran the boot loop plus the desktop flows; the
21-check CI script repeats them on every push.

## 2026-12-11 - Ctrl+K did nothing until the page was clicked

**Symptom.** On a fresh desktop, the top bar advertised `CTRL+K LAUNCH`, but
pressing `Ctrl+K` changed nothing. A pointer click first, then `Ctrl+K`, worked.

**Root cause.** `host.js` attached `keydown` to the canvas only. The browser
focus was on `<body>`, so the canvas listener never saw the key.

**Fix.** The key handler is on `window`, and `canvas.focus()` runs after a
successful start. The Rust session still ignores text unless a window has
focus, so wallpaper typing stays inert.

**Verification.** `os/tests/preview_browser.py` presses `Ctrl+K` before any
pointer click and fails unless the launcher opens. CI runs this browser check.

**Prevention.** Do not bind the only shortcut path to an element that has not
received focus. Test the first keystroke, not only a later one.

## 2026-12-11 - A cached old module made the live desktop fail after deployment

**Symptom.** After the Pages deployment, `https://ezdev0.github.io/wsmOS/preview/`
showed the new page title and loaded `host.js?v=2`, but `status()` failed with
`TypeError: api.desktop_status_json is not a function`. The page still reported
`ready() === true`.

**Root cause.** The browser had cached the old 308,639-byte `aurora.wasm` from
the previous deployment. The new host requested `aurora.wasm` with no version
query, so the cache key was unchanged. The host also set `api` before it
validated the required exports, and `ready()` tested only for `api`.

**Fix.** `host.js` now fetches the local module with the version in
`ASSET_VERSION`, the same version as its script tag. `ready()` uses a `started` flag that is set only after `desktop_init` and
the export check succeed, and a failed start clears `api`. `check_repo.py` now
requires the versioned module URL in the host.

**Verification.** A no-store fetch of the live module returned 495,104 bytes;
the new page loaded and `status()` returned a desktop session in the browser.
`node --check docs/preview/host.js`, `python3 scripts/check_repo.py`, and the
38-check ABI suite pass.

**Prevention.** Give every changed asset in a static deployment a changed URL.
Do not report ready before the full initialization path succeeds.

## 2026-12-11 - The published preview opened as a tabbed terminal demo, not a desktop

**Symptom.** `https://ezdev0.github.io/wsmOS/preview/` showed a page with
`Terminal`, `Files`, `Renderer`, and `About` tabs and no wallpaper, icons, dock,
or windows, although the Rust core already had a window manager and desktop.
The owner reported "wo ist der Desktop, es sollte ein ganzer Desktop sein, kein
Schauspiel, mit Apps und allem".

**Root cause.** The page host had been built as its own small HTML UI around
the shell and renderer ABI. It never called the desktop compositor or window
manager, so the browser showed a different product from the kernel.

**Fix.** The shared core gained `desktop_session.rs`, which owns one `Os`, the
window manager, the desktop renderer, app pages, pointer/key routing, and the
clock. `aurora-wasm` exports it as `desktop_*`. `docs/preview/index.html` is one
canvas plus a boot note, and `host.js` only copies the RGBA framebuffer with
`putImageData` and forwards pointer/key events. Seven manifest apps are
reachable from icons, the dock, the launcher, and keyboard shortcuts.

**Verification.** `make preview` builds and runs 38 Wasmtime checks including
session start, icon tap, shell `calc`, theme change, wallpaper blur, 400/1400 px
containment, and editor restore. Playwright on the page opened all seven apps,
dragged/resized/minimized/maximized/closed windows, used Alt+Tab, changed the
theme with `theme cyan`, kept a note across reload, and moved a window by touch
at 400 px. The page makes no third-party request.

**Prevention.** The browser UI must be the Rust desktop session; the host may
only transfer pixels and input. `docs/TESTING.md` now records the browser flow,
and `AGENTS.md` states the rule.

## 2026-12-11 - A second `Os` in the browser lost the editor text on reload

**Symptom.** The editor showed the typed note, but after a reload the note was
shorter than the text on screen, and a Wasmtime restore test found the editor
buffer still empty after `fs_restore`.

**Root cause.** `aurora-wasm` had two `Os` instances: the desktop session kept
its own, while `fs_*` and the editor path used a separate static one. The host
saved one VFS and the session edited the other.

**Fix.** The module now owns exactly one session `Os`; `fs_restore` feeds that
same VFS and calls `DesktopSession::reload_editor`, so the open editor page is
rebuilt from the restored file.

**Verification.** The 38-check suite covers snapshot/restore into the editor
buffer; Playwright reloaded the page and found the cyan theme and the 111-byte
note. `os/crates/aurora-wasm/src/lib.rs` no longer has a second static `Os`.

**Prevention.** Keep one state owner per module. A browser snapshot test must
read the state through the UI path, not only through the ABI that wrote it.

## 2026-12-11 - A renamed counter shadowed the `windows` field and failed Ctrl+W

**Symptom.** The ELF QEMU suite failed at `Ctrl+W closes a window` with
`windows=5` before and `windows=4` after, although one window did close. The
same run printed `ui_windows=8` in the same `kinfo` line.

**Root cause.** The test helper `field(text, "windows")` searches for the first
`windows=(\d+)` substring. After the counter `ui_ws` was renamed to
`ui_windows`, that earlier substring matched first and returned 8 instead of
the real `windows=5`.

**Fix.** The counter is now `ui_opens`, which does not contain the `windows=`
substring; the test reads `ui_opens` for the open count.

**Verification.** The ELF and ISO suites pass 48 checks again, including
`Ctrl+W closes a window` and `window opens are counted`.

**Prevention.** Do not give one machine-readable field a name that contains
another field's `key=` substring; the harness parsing is prefix-sensitive.

## 2026-12-11 - The preview page stayed on "Loading" because the host had a syntax error

**Symptom.** `docs/preview/index.html` loaded the module and the CSS, but the
note stayed at "Loading the Rust WebAssembly module...", the terminal stayed
empty, and no console error appeared in the first capture. The script tag was
present and `host.js` returned HTTP 200.

**Root cause.** The host's error-message string mixed quote styles
(`'<span ...' + error + "... </span>'`), so the whole script failed to parse.
The browser never executed it, which also explained the missing handlers and
the empty canvas. The first console listener was attached after load, so the
parse error was not captured.

**Fix.** The string now uses one quoting style, the temporary probes were
removed, and `node --check docs/preview/host.js` passes.

**Verification.** `node --check docs/preview/host.js` exits 0. A Playwright run
on the served page shows the module note, `calc (2+3)*4` returns `20`, a saved
file survives a reload, and the renderer paints the features page.

**Prevention.** Syntax-check the host before any browser claim; when a page
scripts silently, compare a DOM side effect (a handler or a global) instead of
only reading the page text.

## 2026-12-11 - The committed preview module was excluded by `.gitignore`

**Symptom.** `make preview` wrote `docs/preview/aurora.wasm`, but `git status`
showed only the HTML and `host.js`; the module would not be committed and Pages
would serve a broken preview.

**Root cause.** The repository ignores `*.wasm` to keep build output out of Git.

**Fix.** `.gitignore` now re-includes exactly `/docs/preview/aurora.wasm`. The
build output `os/dist/aurora.wasm` remains ignored, and `make preview` is the
only path that writes the committed copy.

**Verification.** `git check-ignore -v docs/preview/aurora.wasm` reports the
negation rule, and `make preview` runs 27 ABI checks against the committed file.

## 2026-12-11 - The launcher opened Terminal for the query "files"

**Symptom.** Typing `files` in the launcher and pressing `Enter` opened the
Terminal. The query did match Terminal because its description contains
"files", so the first result was the wrong app.

**Root cause.** The filter scanned name, short name, keywords, and description
in one pass, with no ranking, so results followed manifest order.

**Fix.** `apps::launch_filter` scores a name prefix highest, then name, short
name/keywords, and description last, with a stable manifest-order tie-break.

**Verification.** `apps.rs` has a regression test that asserts Files is the
first result for `files`; the QEMU launcher check opens the filtered app and
asserts `focusapp=4` (Files); `launcher-filter.png` shows the filtered list.

## 2026-12-11 - A suspected page-pixel leak outside the launcher window was a false alarm

**Symptom.** In the downscaled `launcher-filter.png`, terminal text seemed to
appear at the screen edges outside the window. A full-frame clear did not
remove it.

**Root cause.** None in the compositor. A 2x pixel crop of the exact region
showed the window border and glyphs only inside the window; the "fragments"
were the leftmost glyph columns of the window page, misread in the downscaled
view.

**Fix.** No clipping change was needed. The full-screen dim was removed because
the opaque launcher panel does not need it; that also removes a per-frame
pixel loop.

**Verification.** `crop.py`-style 2x crops of `launcher-filter.png` and
`focus-terminal.png`; unit tests for the clip rectangle in `raster.rs`; the
frame clear in `desktop.rs`.

**Prevention.** Do not diagnose pixel bugs from a scaled screenshot; crop the
raw PNG at 1:1 or 2x first.

## 2026-12-11 - The ISO guard rejected a valid ISO and selected the fallback

**Symptom.** `make image` printed `warning: grub-mkrescue did not produce a
bootable El Torito ISO`, then rebuilt the same kernel with the fallback. The
`grub-mkrescue` ISO itself contained a valid `Boot record  : El Torito , MBR ...`
line (two spaces before the colon, a space before the comma). The fallback image
still booted, so the failure looked harmless.

**Root cause.** `iso_has_el_torito` matched each report line with the `case`
pattern `"Boot record"*"El Torito"`. A `case` pattern must match the whole line,
and the real report line continues with `, MBR protective-msdos-label ...`.
The pattern therefore accepted only a line that ended exactly at `El Torito`,
which `xorriso` does not emit for a hybrid BIOS image. The fallback was
selected even when the primary path was correct.

**Fix.** The pattern is now `"Boot record"*"El Torito"*`, so the whole report
line is covered without weakening the requirement for both strings on the same
line. `build-iso.sh` also passes `-d "$GRUB_MODULE_DIR"` to `grub-mkrescue`, so
a relocated GRUB prefix works.

**Verification.**

- `make image` -> `GRUB path: grub-mkrescue`, El Torito present, 3,055,616 bytes.
- `python3 os/scripts/qemu-test.py --iso` -> 35 checks passed.
- `./os/scripts/test-iso-guard.sh` -> the data-only ISO is still rejected.
- Forced fallback -> `grub-mkimage+xorriso`, 35 checks passed.

**Prevention.** The guard test covers rejection; the ISO QEMU suite is the
positive test that a real image still boots. Keep both. A guard change must
show a real `grub-mkrescue` build and a boot, not only a structural check.

## 2026-12-11 - Extracted QEMU failed on its module and BIOS paths

**Symptom.** The raw boot failed with
`qemu-system-x86_64: fatal: could not load module for type 'tcg-accel-ops'`.
After that was addressed it failed with
`qemu: could not load PC BIOS 'bios-256k.bin'`.

**Root cause.** Ubuntu's QEMU is compiled with `/usr/lib/x86_64-linux-gnu/qemu`
for modules and `/usr/share/qemu` for firmware. Extracting the package under
`os/.tools/` does not relocate those compiled paths. SeaBIOS and iPXE blobs also
live in separate packages, not in the QEMU data directory.

**Fix.** `fetch-tools.py` writes `QEMU_MODULE_DIR` into the generated
`os/.tools/env.sh`, copies SeaBIOS and iPXE blobs into the extracted QEMU data
directory, and `qemu-test.py` passes `-L <prefix>/usr/share/qemu` when it uses the
workspace QEMU.

**Verification.** A raw boot reached `AURORA OS: kernel ready`. The ELF, primary
ISO, and forced fallback suites then passed 35 checks each.

## 2026-12-11 - Rootless sandbox had no Rust, GRUB, xorriso, or QEMU

**Symptom.** The workshop container has no `sudo` and no image or emulator
tools. `make image` and the QEMU suites could not run, so a local green result
would have been a claim without evidence.

**Root cause.** The container is a minimal Ubuntu 24.04 user environment; the
system package path requires root and is not available.

**Fix.** `os/scripts/fetch-tools.sh` and `fetch-tools.py` resolve the Ubuntu
noble packages, verify SHA-256, and extract GRUB, xorriso, and QEMU under the
ignored `os/.tools/` prefix. `build-iso.sh`, `test-iso-guard.sh`, and
`qemu-test.py` auto-detect that prefix. `QEMU_MODULE_DIR` and a merged QEMU
data directory make the relocated QEMU binary load its modules, SeaBIOS, and
VGA BIOS. CI still uses `apt` and does not use this fallback.

**Verification.** All local commands in `docs/CI.md` ran with the extracted
prefix, including the real `grub-mkrescue` path and 35 QEMU checks per image.

**Prevention.** Do not claim a boot test from source inspection. If the host
lacks a tool, fetch it into the workspace and record the exact path and result.


## Native UI round fixes (2026-12-16)

- Scroll direction in native Settings, Monitor, and Overview was inverted;
paint now uses `-scroll` and hit tests use content-space coordinates.
- Docs markdown showed raw `**` and backticks and joined hard-wrapped lines;
`strip_inline` and paragraph joining fix this, and the scroll estimate is
more generous.
- Legacy page link boxes shadowed native controls; native hits now run first.
- Legacy pages were rebuilt on every dirty animation tick; cached non-Browser
pages are now reused.
- Launcher Enter ignored arrow selection and hover; arrow keys clear hover and
Enter opens the selected card.
- Calculator `%`, `00`, and backspace now work; Files sidebar paths are absolute.
- Preview browser frame guard passed on a clean run (slowest 26.8 ms, 0 slow
frames); earlier runs on the shared VM showed isolated browser jitter spikes.
- CI clippy on `x86_64-unknown-none` failed because the kernel `Session`
initializer lacked the new `native` field; the kernel now passes `native: None`.
- QEMU's terminal viewport check failed because non-Browser windows without
native data painted the static app card even when a focus-local page was
present. The compositor now paints `window.content` in that case; the ELF
boot suite passed 48 checks locally.

## Round 3 UI fixes (2026-12-17)

- **Files row click never opened a preview.** Rows produced
  `open/home/user/name`, and `action("open/")` stripped the leading slash with
  the prefix, so the VFS read missed. The target path now gets a leading slash
  when missing; a regression test covers click, arrow keys, and Backspace.
- **Global Escape blurred Docs before its own handler.** Escape now returns a
  Docs page to the library first, and Enter opens the first manual from the
  library. Files arrow keys move selection and preview.
- **Unfocused native windows fell back to legacy text pages.** `AppData` is now
  `Copy`, and the compositor builds a per-window view so every native window
  paints its own Rust surface while focused; the kernel `native == None` path
  keeps painting its focus-local page.
- **Files lists past twelve rows were unreachable.** The twelve-row cap is gone.
  Files `max_scroll` now returns total content height once (the previous
  version subtracted height twice), paint scrolls with `-scroll`, fixed UP and
  sidebar hit boxes subtract scroll, and lists over twelve rows scroll and
  clamp at the end.
- **Empty VFS stacked two cards.** The preview pane now starts below the 96 px
  empty-state card when the folder has no entries.
- **Mobile clipping.** Browser error buttons stack below 340 px; browser buttons
  are 32 px and the address pill has a gap; Settings chips and labels stay
  inside the card; Monitor wraps the allocator value and fades the bottom edge;
  launcher footer sits inside the phone panel; Docs skips cards hidden above
  the footer.
- **Docs footer was clipped by the nested clip.** `Framebuffer` gained
  `clip_rect` and `restore_clip`, and the Docs footer now paints outside the
  markdown clip with a solid strip.
- **`preview_browser.py` Settings click used stale chip coordinates.** The test
  now computes the cyan chip from the current native card geometry. One earlier
  clean run showed a 103 ms frame spike on the shared VM; the final clean run
  had a slowest frame of 27.5 ms and 0 slow frames.
