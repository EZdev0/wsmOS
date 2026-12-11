//! WebAssembly host interface of Aurora OS.
//!
//! A plain C ABI (no wasm-bindgen): strings and byte buffers are exchanged via
//! linear memory. Functions that return data write it into a shared *result
//! buffer* (`result_ptr` / `result_len`) which the host must copy immediately.
//!
//! The module is single threaded; all state lives in one `State` instance.
#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use aurora::browser::Browser;
use aurora::http::{self, Response};
use aurora::raster::Framebuffer;
use aurora::shell::Os;
use aurora::url::Url;
use aurora::{pages, vfs};
use core::cell::UnsafeCell;

#[global_allocator]
static ALLOC: dlmalloc::GlobalDlmalloc = dlmalloc::GlobalDlmalloc;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

struct State {
    os: Os,
    browsers: Vec<Option<Browser>>,
    fb: Framebuffer,
    rgba: Vec<u8>,
    result: Vec<u8>,
    response: Option<Response>,
}

struct Global(UnsafeCell<Option<State>>);
// SAFETY: WebAssembly modules without the threads proposal are single threaded.
unsafe impl Sync for Global {}
static STATE: Global = Global(UnsafeCell::new(None));

fn st() -> &'static mut State {
    // SAFETY: single threaded; no reference escapes a single exported call.
    let slot = unsafe { &mut *STATE.0.get() };
    slot.get_or_insert_with(|| State {
        os: Os::new(64 * 1024),
        browsers: Vec::new(),
        fb: Framebuffer::new(1, 1),
        rgba: Vec::new(),
        result: Vec::new(),
        response: None,
    })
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
    let out = st().os.exec(s(ptr, len));
    ret_str(&out)
}

#[no_mangle]
pub extern "C" fn os_prompt() -> i32 {
    let p = st().os.prompt();
    ret_str(&p)
}

#[no_mangle]
pub extern "C" fn os_tick(n: u32) {
    st().os.tick(n.min(10_000));
}

#[no_mangle]
pub extern "C" fn os_stats_json() -> i32 {
    let os = &st().os;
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
    match st().os.vfs.list(&p) {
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
    let data = st().os.vfs.read(&p).map(|d| d.to_vec());
    match data {
        Ok(d) => ret_bytes(&d),
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_write(pp: *const u8, pl: usize, dp: *const u8, dl: usize) -> i32 {
    let p = abs(s(pp, pl));
    match st().os.vfs.write(&p, bytes(dp, dl)) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_mkdir(ptr: *const u8, len: usize) -> i32 {
    match st().os.vfs.mkdir(&abs(s(ptr, len))) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_remove(ptr: *const u8, len: usize) -> i32 {
    match st().os.vfs.remove(&abs(s(ptr, len)), true) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn fs_snapshot() -> i32 {
    let snap = st().os.vfs.serialize();
    ret_bytes(&snap)
}

#[no_mangle]
pub extern "C" fn fs_restore(ptr: *const u8, len: usize) -> i32 {
    match vfs::Vfs::deserialize(bytes(ptr, len)) {
        Some(v) => {
            st().os.vfs = v;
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
