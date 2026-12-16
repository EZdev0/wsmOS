//! WebAssembly host interface of Aurora OS.
//!
//! A plain C ABI (no wasm-bindgen): strings and byte buffers are exchanged via
//! linear memory. Functions that return data write it into a shared *result
//! buffer* (`result_ptr` / `result_len`) which the host must copy immediately.
//!
//! The module is single threaded; all state lives in one `State` instance.
// The preview links the JavaScript sandbox from the shared core, so this
// crate uses `std` on wasm32-unknown-unknown. The C ABI below is unchanged.
extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use aurora::browser::Browser;
use aurora::desktop_session::DesktopSession;
use aurora::http::{self, Response};
use aurora::raster::Framebuffer;
use aurora::url::Url;
use aurora::{pages, vfs};
use core::cell::UnsafeCell;

#[global_allocator]
static ALLOC: dlmalloc::GlobalDlmalloc = dlmalloc::GlobalDlmalloc;

/// The sandbox needs `Math.random`; getrandom 0.4 asks the embedder for it.
/// The module is single threaded and has no entropy source, so this is a
/// deterministic xorshift stream, not a cryptographic generator.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    dest: *mut u8,
    len: usize,
) -> Result<(), getrandom::Error> {
    use core::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
    // SAFETY: getrandom passes a writable buffer of `len` bytes.
    let out = unsafe { core::slice::from_raw_parts_mut(dest, len) };
    let mut state = STATE.load(Ordering::Relaxed);
    for byte in out {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *byte = (state >> 24) as u8;
    }
    STATE.store(state, Ordering::Relaxed);
    Ok(())
}

// The host owns the network. The core asks for a URL and the host delivers
// bytes or an error reason through `aurora_fetch_result`; the module itself
// never opens a socket.
extern "C" {
    fn host_fetch(id: u32, ptr: *const u8, len: usize);
    /// Ask the host to open a URL in the real browser. Called synchronously
    /// inside a pointer or key export so the popup keeps its user gesture.
    fn host_open_external(ptr: *const u8, len: usize);
}

fn drain_open_requests() {
    for url in desk().take_open_requests() {
        let bytes = url.as_bytes();
        // SAFETY: the host copies the string during the call. The Vec and its
        // buffer stay alive until the import returns.
        unsafe { host_open_external(bytes.as_ptr(), bytes.len()) };
    }
}

struct State {
    browsers: Vec<Option<Browser>>,
    fb: Framebuffer,
    rgba: Vec<u8>,
    result: Vec<u8>,
    response: Option<Response>,
    desktop: Option<DesktopSession>,
}

struct Global(UnsafeCell<Option<State>>);
// SAFETY: WebAssembly modules without the threads proposal are single threaded.
unsafe impl Sync for Global {}
static STATE: Global = Global(UnsafeCell::new(None));

fn st() -> &'static mut State {
    // SAFETY: single threaded; no reference escapes a single exported call.
    let slot = unsafe { &mut *STATE.0.get() };
    slot.get_or_insert_with(|| State {
        browsers: Vec::new(),
        fb: Framebuffer::new(1, 1),
        rgba: Vec::new(),
        result: Vec::new(),
        response: None,
        desktop: None,
    })
}

fn desk() -> &'static mut DesktopSession {
    let state = st();
    if state.desktop.is_none() {
        state.desktop = Some(DesktopSession::new(1024, 768));
    }
    state.desktop.as_mut().unwrap()
}

/// One `Os` for the shell, the VFS, the desktop windows, and the host.
fn os() -> &'static mut aurora::shell::Os {
    &mut desk().os
}

fn s<'a>(ptr: *const u8, len: usize) -> &'a str {
    // SAFETY: the host passes a valid UTF-8 range inside linear memory.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    core::str::from_utf8(bytes).unwrap_or("")
}

fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    // SAFETY: the host passes a valid range inside linear memory.
    unsafe { core::slice::from_raw_parts(ptr, len) }
}

fn ret_str(text: &str) -> i32 {
    ret_bytes(text.as_bytes())
}

fn ret_bytes(data: &[u8]) -> i32 {
    let r = &mut st().result;
    r.clear();
    r.extend_from_slice(data);
    r.len() as i32
}

fn json_str(out: &mut String, v: &str) {
    out.push('"');
    for c in v.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
}

// ----------------------------------------------------------------- desktop

/// Reserve the browser's peak heap before any measured frame.
///
/// WASM linear memory grows in large chunks. A growth during a page load
/// showed up as a single 35-70 ms frame in the Chromium gate, at a different
/// app each run. The chunk stays with the module after `drop`, so later
/// pages reuse it instead of growing inside a frame. The reserve is 40 MiB;
/// the measured peak before it was about 31 MiB.
fn reserve_heap() {
    const RESERVE: usize = 40 * 1024 * 1024;
    let block = vec![0u8; RESERVE];
    std::hint::black_box(block.len());
    drop(block);
}

/// Create the desktop session at the host's logical canvas size.
#[no_mangle]
pub extern "C" fn desktop_init(width: i32, height: i32) -> i32 {
    let width = width.clamp(280, 4096);
    let height = height.clamp(240, 4096);
    reserve_heap();
    st().desktop = Some(DesktopSession::new(width, height));
    0
}

#[no_mangle]
pub extern "C" fn desktop_resize(width: i32, height: i32) {
    desk().resize(width, height);
}

#[no_mangle]
pub extern "C" fn desktop_width() -> i32 {
    desk().size().0
}

#[no_mangle]
pub extern "C" fn desktop_height() -> i32 {
    desk().size().1
}

/// Paint the shared compositor and return a pointer to RGBA pixels.
/// The length is `desktop_width() * desktop_height() * 4` bytes.
#[no_mangle]
pub extern "C" fn desktop_render() -> *const u8 {
    let state = st();
    let session = state
        .desktop
        .get_or_insert_with(|| DesktopSession::new(1024, 768));
    let (width, height) = session.size();
    state.fb.resize(width, height);
    session.render(&mut state.fb);
    state.fb.write_rgba(&mut state.rgba);
    state.rgba.as_ptr()
}

/// Pointer input: kind 0 = down, 1 = move, 2 = up.
#[no_mangle]
pub extern "C" fn desktop_pointer(kind: u32, x: i32, y: i32) -> i32 {
    let handled = {
        let session = desk();
        match kind {
            0 => session.pointer_down(x, y),
            1 => session.pointer_move(x, y),
            _ => session.pointer_up(),
        }
    };
    drain_open_requests();
    handled as i32
}

#[no_mangle]
pub extern "C" fn desktop_wheel(dy: i32) -> i32 {
    desk().wheel(dy) as i32
}

/// Keyboard input. `ptr`/`len` hold a named key such as `Enter` or `Tab`
/// (empty for a printable character), `ch` is a Unicode code point or 0.
#[no_mangle]
pub extern "C" fn desktop_key(
    ptr: *const u8,
    len: usize,
    ch: u32,
    ctrl: u32,
    alt: u32,
    shift: u32,
) -> i32 {
    let named = s(ptr, len);
    let character = char::from_u32(ch);
    let handled = desk().key(named, character, ctrl != 0, alt != 0, shift != 0);
    drain_open_requests();
    handled as i32
}

/// Append one line to the Monitor browser log. The host reports transport
/// names, HTTP status, and timing here; nothing is painted in the page.
#[no_mangle]
pub extern "C" fn desktop_log(ptr: *const u8, len: usize) -> i32 {
    desk().log_browser(s(ptr, len));
    1
}

/// Non-zero when the Settings app allows the public relay fallback.
#[no_mangle]
pub extern "C" fn desktop_relays() -> i32 {
    if desk().relays_enabled() {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "C" fn desktop_clock(ptr: *const u8, len: usize) {
    desk().set_clock(s(ptr, len));
}

/// Host monotonic clock in milliseconds. Motion durations are measured in
/// time, so a 120 Hz display does not play the shell twice as fast.
#[no_mangle]
pub extern "C" fn desktop_tick(ms: u32) {
    desk().set_time(ms);
    for (id, url) in desk().take_fetch_requests() {
        let bytes = url.as_bytes();
        // SAFETY: the host copies the URL synchronously. The slice stays valid
        // for the call because `url` is not mutated until it returns.
        unsafe { host_fetch(id, bytes.as_ptr(), bytes.len()) };
    }
}

/// Host fetch result. `ok` is 1 for a document and 0 for a failure, in which
/// case `ptr`/`len` hold a human-readable reason.
#[no_mangle]
pub extern "C" fn aurora_fetch_result(id: u32, ok: u32, ptr: *const u8, len: usize) -> i32 {
    desk().browser_fetch_result(id, ok != 0, bytes(ptr, len));
    0
}

/// Load an address without synthesising pointer clicks. Used by the host tests
/// and by the address bar's Go action.
#[no_mangle]
pub extern "C" fn desktop_browser_open(ptr: *const u8, len: usize) -> i32 {
    desk().browser_open(s(ptr, len));
    0
}

/// Non-zero while the shell needs the next animation frame. The host draws
/// immediately while this is set and then falls back to its idle cadence.
#[no_mangle]
pub extern "C" fn desktop_animating() -> i32 {
    desk().animating() as i32
}

#[no_mangle]
pub extern "C" fn desktop_status_json() -> i32 {
    ret_str(&desk().status_json())
}

/// The rendered document as HTML after scripts. This is a test and debugging
/// hook; the preview host reads it only from its read-only automation object.
#[no_mangle]
pub extern "C" fn desktop_browser_html() -> i32 {
    ret_str(&desk().browser_document().1)
}

#[no_mangle]
pub extern "C" fn desktop_theme_state() -> i32 {
    ret_str(&desk().theme_state())
}

#[no_mangle]
pub extern "C" fn desktop_apply_theme(ptr: *const u8, len: usize) -> i32 {
    desk().apply_theme_state(s(ptr, len)) as i32
}

// ------------------------------------------------------------------ memory

#[no_mangle]
pub extern "C" fn aur_alloc(len: usize) -> *mut u8 {
    let mut v: Vec<u8> = Vec::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}

#[no_mangle]
/// # Safety
/// `ptr` and `len` must be exactly the pair returned by `aur_alloc`.
pub unsafe extern "C" fn aur_free(ptr: *mut u8, len: usize) {
    // SAFETY: the caller contract requires the original `aur_alloc` pair.
    drop(Vec::from_raw_parts(ptr, 0, len.max(1)))
}

#[no_mangle]
pub extern "C" fn result_ptr() -> *const u8 {
    st().result.as_ptr()
}

#[no_mangle]
pub extern "C" fn result_len() -> usize {
    st().result.len()
}

#[no_mangle]
pub extern "C" fn aur_version() -> i32 {
    ret_str(aurora::VERSION)
}

// ---------------------------------------------------------------------- OS

#[no_mangle]
pub extern "C" fn os_exec(ptr: *const u8, len: usize) -> i32 {
    let out = os().exec(s(ptr, len));
    ret_str(&out)
}

#[no_mangle]
pub extern "C" fn os_prompt() -> i32 {
    let p = os().prompt();
    ret_str(&p)
}

#[no_mangle]
pub extern "C" fn os_tick(n: u32) {
    os().tick(n.min(10_000));
}

#[no_mangle]
pub extern "C" fn os_stats_json() -> i32 {
    let os = &desk().os;
    let k = (aurora::mem::FRAME_SIZE / 1024) as u64;
    let mut o = String::new();
    o.push_str(&format!(
        "{{\"uptime\":{},\"ticks\":{},\"switches\":{},\"memTotalKib\":{},\"memUsedKib\":{},\"vfsEntries\":{},\"vfsBytes\":{},\"current\":{},\"procs\":[",
        os.uptime_secs(),
        os.sched.ticks,
        os.sched.context_switches,
        os.frames.total() as u64 * k,
        os.frames.used_frames() as u64 * k,
        os.vfs.count(),
        os.vfs.total_bytes(),
        os.sched.current.map(|p| p as i64).unwrap_or(-1)
    ));
    for (i, p) in os.sched.procs.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str(&format!(
            "{{\"pid\":{},\"pri\":{},\"state\":\"{}\",\"ticks\":{},\"kib\":{},\"name\":",
            p.pid,
            p.priority,
            p.state.as_str(),
            p.cpu_ticks,
            p.frames.len() as u64 * k
        ));
        json_str(&mut o, &p.name);
        o.push('}');
    }
    o.push_str("]}");
    ret_str(&o)
}

// -------------------------------------------------------------- filesystem

fn abs(path: &str) -> String {
    vfs::normalize("/", path)
}

#[no_mangle]
pub extern "C" fn fs_list(ptr: *const u8, len: usize) -> i32 {
    let p = abs(s(ptr, len));
    match desk().os.vfs.list(&p) {
        Ok(list) => {
            let mut o = String::from("[");
            for (i, e) in list.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                o.push_str("{\"name\":");
                json_str(&mut o, &e.name);
                o.push_str(&format!(",\"dir\":{},\"size\":{}}}", e.is_dir, e.size));
            }
            o.push(']');
            ret_str(&o)
        }
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_read(ptr: *const u8, len: usize) -> i32 {
    let p = abs(s(ptr, len));
    let data = desk().os.vfs.read(&p).map(|d| d.to_vec());
    match data {
        Ok(d) => ret_bytes(&d),
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_write(pp: *const u8, pl: usize, dp: *const u8, dl: usize) -> i32 {
    let p = abs(s(pp, pl));
    match desk().os.vfs.write(&p, bytes(dp, dl)) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_mkdir(ptr: *const u8, len: usize) -> i32 {
    match desk().os.vfs.mkdir(&abs(s(ptr, len))) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_remove(ptr: *const u8, len: usize) -> i32 {
    match desk().os.vfs.remove(&abs(s(ptr, len)), true) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_snapshot() -> i32 {
    let snap = desk().os.vfs.serialize();
    ret_bytes(&snap)
}

#[no_mangle]
pub extern "C" fn fs_restore(ptr: *const u8, len: usize) -> i32 {
    match vfs::Vfs::deserialize(bytes(ptr, len)) {
        Some(v) => {
            let session = desk();
            session.os.vfs = v;
            // The desktop session was created before the snapshot arrived; keep
            // its editor buffer in step with the restored file.
            session.reload_editor();
            0
        }
        None => -1,
    }
}

// ----------------------------------------------------------------- network

#[no_mangle]
pub extern "C" fn url_resolve(bp: *const u8, bl: usize, rp: *const u8, rl: usize) -> i32 {
    match Url::parse(s(bp, bl)).and_then(|b| b.resolve(s(rp, rl))) {
        Ok(u) => ret_str(&u.to_string()),
        Err(_) => -1,
    }
}

/// Writes `scheme\nhost\nport\ntls` and returns its length, or -1.
#[no_mangle]
pub extern "C" fn url_parse(ptr: *const u8, len: usize) -> i32 {
    match Url::parse(s(ptr, len)) {
        Ok(u) => ret_str(&format!(
            "{}\n{}\n{}\n{}\n{}",
            u.scheme,
            u.host,
            u.port,
            u.is_tls() as u8,
            u
        )),
        Err(_) => -1,
    }
}

/// Serialise the HTTP request for a URL into the result buffer.
#[no_mangle]
pub extern "C" fn http_request(ptr: *const u8, len: usize) -> i32 {
    match Url::parse(s(ptr, len)) {
        Ok(u) => ret_bytes(&http::build_request(&u)),
        Err(_) => -1,
    }
}

/// Parse a raw response; returns the status code or -1.
#[no_mangle]
pub extern "C" fn http_response(ptr: *const u8, len: usize) -> i32 {
    match http::parse_response(bytes(ptr, len)) {
        Ok(r) => {
            let status = r.status as i32;
            st().response = Some(r);
            status
        }
        Err(_) => {
            st().response = None;
            -1
        }
    }
}

#[no_mangle]
pub extern "C" fn http_header(ptr: *const u8, len: usize) -> i32 {
    let name = s(ptr, len).to_ascii_lowercase();
    let v = st()
        .response
        .as_ref()
        .and_then(|r| r.header(&name).map(|v| v.to_string()));
    match v {
        Some(v) => ret_str(&v),
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn http_body_text() -> i32 {
    let t = st().response.as_ref().map(|r| r.body_text());
    match t {
        Some(t) => ret_str(&t),
        None => -1,
    }
}

// ----------------------------------------------------------------- browser

fn br(id: u32) -> Option<&'static mut Browser> {
    st().browsers.get_mut(id as usize).and_then(|b| b.as_mut())
}

#[no_mangle]
pub extern "C" fn br_new() -> u32 {
    let list = &mut st().browsers;
    if let Some(i) = list.iter().position(|b| b.is_none()) {
        list[i] = Some(Browser::new());
        return i as u32;
    }
    list.push(Some(Browser::new()));
    (list.len() - 1) as u32
}

#[no_mangle]
pub extern "C" fn br_free(id: u32) {
    if let Some(slot) = st().browsers.get_mut(id as usize) {
        *slot = None;
    }
}

#[no_mangle]
pub extern "C" fn br_builtin(ptr: *const u8, len: usize) -> i32 {
    match pages::builtin(s(ptr, len)) {
        Some(h) => ret_str(&h),
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn br_load_html(id: u32, up: *const u8, ul: usize, hp: *const u8, hl: usize) -> i32 {
    match br(id) {
        Some(b) => {
            b.load_html(s(up, ul), s(hp, hl));
            0
        }
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn br_title(id: u32) -> i32 {
    let t = br(id).and_then(|b| b.page.as_ref().map(|p| p.title.clone()));
    match t {
        Some(t) => ret_str(&t),
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn br_css_count(id: u32) -> i32 {
    br(id)
        .and_then(|b| b.page.as_ref().map(|p| p.stylesheet_urls.len() as i32))
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn br_css_url(id: u32, i: u32) -> i32 {
    let u = br(id).and_then(|b| {
        b.page
            .as_ref()
            .and_then(|p| p.stylesheet_urls.get(i as usize).cloned())
    });
    match u {
        Some(u) => ret_str(&u),
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn br_add_css(id: u32, ptr: *const u8, len: usize) {
    if let Some(p) = br(id).and_then(|b| b.page.as_mut()) {
        p.add_stylesheet(s(ptr, len));
    }
}

/// Lay out for `width` and return the content height in pixels.
#[no_mangle]
pub extern "C" fn br_layout(id: u32, width: i32) -> i32 {
    match br(id).and_then(|b| b.page.as_mut()) {
        Some(p) => {
            p.relayout(width.clamp(16, 8192));
            p.content_height()
        }
        None => 0,
    }
}

/// Render the viewport and return a pointer to `width*height*4` RGBA bytes.
#[no_mangle]
pub extern "C" fn br_render(id: u32, width: i32, height: i32, scroll: i32) -> *const u8 {
    let state = st();
    let (w, h) = (width.clamp(1, 4096), height.clamp(1, 4096));
    state.fb.resize(w, h);
    match state
        .browsers
        .get_mut(id as usize)
        .and_then(|b| b.as_mut())
        .and_then(|b| b.page.as_mut())
    {
        Some(p) => {
            p.relayout(w);
            p.paint(&mut state.fb, scroll.max(0));
        }
        None => state.fb.clear(0xFFFFFF),
    }
    state.fb.write_rgba(&mut state.rgba);
    state.rgba.as_ptr()
}

#[no_mangle]
pub extern "C" fn br_hit(id: u32, x: i32, y: i32) -> i32 {
    let r = br(id).and_then(|b| b.page.as_ref().and_then(|p| p.hit_test(x, y)));
    match r {
        Some(u) => ret_str(&u),
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn br_visit(id: u32, ptr: *const u8, len: usize) {
    if let Some(b) = br(id) {
        b.visit(s(ptr, len));
    }
}

#[no_mangle]
pub extern "C" fn br_replace(id: u32, ptr: *const u8, len: usize) {
    if let Some(b) = br(id) {
        b.replace(s(ptr, len));
    }
}

#[no_mangle]
pub extern "C" fn br_back(id: u32) -> i32 {
    match br(id).and_then(|b| b.back()) {
        Some(u) => ret_str(&u),
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn br_forward(id: u32) -> i32 {
    match br(id).and_then(|b| b.forward()) {
        Some(u) => ret_str(&u),
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn br_can_back(id: u32) -> i32 {
    br(id).map(|b| b.can_back() as i32).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn br_can_forward(id: u32) -> i32 {
    br(id).map(|b| b.can_forward() as i32).unwrap_or(0)
}
