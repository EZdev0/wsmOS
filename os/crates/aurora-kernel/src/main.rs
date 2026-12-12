//! Aurora kernel: a bootable x86-64 kernel written in Rust.
//!
//! Boots via Multiboot, switches to long mode (see `boot.rs`), sets up the
//! heap, IDT, PIC and PIT, starts preemptively scheduled kernel threads, and
//! draws a Rust-only desktop and document view into a linear framebuffer.
#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod arch;
mod boot;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use arch::{Display, Frame};
use aurora::apps;
use aurora::browser::Page;
use aurora::desktop::{DesktopApp, DesktopRenderer, DesktopStatus, Session, WindowView};
use aurora::input::{Decoder, Key};
use aurora::raster::Framebuffer;
use aurora::sched::Scheduler;
use aurora::shell::{Os, CLEAR, TICK_HZ};
use aurora::terminal::Terminal;
use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use linked_list_allocator::LockedHeap;
use spin::Mutex;

// ------------------------------------------------------------------- heap

const HEAP_SIZE: usize = 24 * 1024 * 1024;
static mut HEAP: [u8; HEAP_SIZE] = [0; HEAP_SIZE];

/// Allocator wrapper that disables interrupts while the heap lock is held.
/// The timer path stays allocation-free, and an interrupt cannot preempt a
/// caller halfway through a heap critical section.
struct IrqSafeHeap(LockedHeap);

unsafe impl GlobalAlloc for IrqSafeHeap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let was = arch::interrupts_enabled();
        arch::cli();
        let p = self.0.alloc(l);
        if was {
            arch::sti();
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let was = arch::interrupts_enabled();
        arch::cli();
        self.0.dealloc(p, l);
        if was {
            arch::sti();
        }
    }
}

#[global_allocator]
static ALLOCATOR: IrqSafeHeap = IrqSafeHeap(LockedHeap::empty());

// ------------------------------------------------------- shared kernel state

struct Thread {
    pid: u32,
    rsp: u64,
    _stack: Option<Box<[u8]>>,
}

struct Kernel {
    os: Os,
    threads: Vec<Thread>,
    cur: u32,
}

static KERNEL: Mutex<Option<Kernel>> = Mutex::new(None);
static TICKS: AtomicU64 = AtomicU64::new(0);
static WORKER: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static KEYS: AtomicU64 = AtomicU64::new(0);
static UI_COMMANDS: AtomicU64 = AtomicU64::new(0);
static UI_SWITCHES: AtomicU64 = AtomicU64::new(0);
/// Last clamped document scroll offset and follow flag, sampled for diagnostics.
static UI_SCROLL: AtomicU64 = AtomicU64::new(0);
static UI_FOLLOW: AtomicU8 = AtomicU8::new(1);
static UI_WINDOWS: AtomicU64 = AtomicU64::new(0);
static UI_MINIMIZED: AtomicU64 = AtomicU64::new(0);
static UI_FOCUS: AtomicU8 = AtomicU8::new(1);
static UI_LAUNCHER: AtomicU8 = AtomicU8::new(0);
static UI_THEME: AtomicU8 = AtomicU8::new(0);
static KEYQ: [AtomicU8; 64] = [const { AtomicU8::new(0) }; 64];
static KEYQ_HEAD: AtomicUsize = AtomicUsize::new(0);
static KEYQ_TAIL: AtomicUsize = AtomicUsize::new(0);

impl Kernel {
    /// Called from the timer interrupt: account the tick, pick the next thread and
    /// return the frame to resume.
    fn schedule(&mut self, f: *mut Frame) -> *mut Frame {
        if let Some(t) = self.threads.iter_mut().find(|t| t.pid == self.cur) {
            t.rsp = f as u64;
        }
        self.os.tick(1);
        let scheduler = &self.os.sched;
        let current = self.cur;
        self.threads
            .retain(|thread| thread.pid == current || scheduler.get(thread.pid).is_some());
        if let Some(next) = self.os.sched.current {
            if next != self.cur {
                if let Some(t) = self.threads.iter().find(|t| t.pid == next) {
                    self.cur = next;
                    return t.rsp as *mut Frame;
                }
            }
        }
        f
    }

    fn spawn_thread(&mut self, name: &str, prio: u8, entry: extern "C" fn() -> !) -> u32 {
        let pid = self.os.sched.spawn(name, prio, None, Vec::new());
        let mut stack = alloc::vec![0u8; 64 * 1024].into_boxed_slice();
        let top = (stack.as_mut_ptr() as u64 + stack.len() as u64) & !0xF;
        let fp = (top - 64 - core::mem::size_of::<Frame>() as u64) & !0xF;
        let frame = Frame {
            rip: entry as usize as u64,
            cs: 0x08,
            rflags: 0x202,
            rsp: top - 8,
            ss: 0x10,
            ..Default::default()
        };
        unsafe { core::ptr::write(fp as *mut Frame, frame) };
        self.threads.push(Thread {
            pid,
            rsp: fp,
            _stack: Some(stack),
        });
        pid
    }
}

extern "C" fn worker_a() -> ! {
    loop {
        WORKER[0].fetch_add(1, Ordering::Relaxed);
        core::hint::spin_loop();
    }
}

extern "C" fn worker_b() -> ! {
    loop {
        WORKER[1].fetch_add(1, Ordering::Relaxed);
        core::hint::spin_loop();
    }
}

// ------------------------------------------------------------- interrupts

#[no_mangle]
extern "C" fn interrupt_handler(f: *mut Frame) -> *mut Frame {
    let vector = unsafe { (*f).vector };
    match vector {
        0..=31 => exception(unsafe { &*f }),
        32 => {
            TICKS.fetch_add(1, Ordering::Relaxed);
            let mut next = f;
            if let Some(mut guard) = KERNEL.try_lock() {
                if let Some(k) = guard.as_mut() {
                    next = k.schedule(f);
                }
            }
            arch::eoi(0);
            next
        }
        33 => {
            let sc = arch::inb(0x60);
            KEYS.fetch_add(1, Ordering::Relaxed);
            let head = KEYQ_HEAD.load(Ordering::Relaxed);
            let tail = KEYQ_TAIL.load(Ordering::Relaxed);
            if head.wrapping_sub(tail) < KEYQ.len() {
                KEYQ[head % KEYQ.len()].store(sc, Ordering::Relaxed);
                KEYQ_HEAD.store(head.wrapping_add(1), Ordering::Release);
            }
            arch::eoi(1);
            f
        }
        v => {
            if v >= 40 {
                arch::eoi(8);
            } else {
                arch::eoi(0);
            }
            f
        }
    }
}

fn exception(f: &Frame) -> ! {
    kprintln!(
        "\n*** CPU EXCEPTION {} err={:#x} rip={:#x} rsp={:#x} ***",
        f.vector,
        f.error,
        f.rip,
        f.rsp
    );
    if f.vector == 14 {
        let cr2: u64;
        unsafe { core::arch::asm!("mov {}, cr2", out(reg) cr2) };
        kprintln!("page fault address: {:#x}", cr2);
    }
    halt_forever()
}

fn halt_forever() -> ! {
    arch::cli();
    loop {
        arch::hlt();
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    kprintln!("\n*** KERNEL PANIC: {} ***", info);
    halt_forever()
}

fn poweroff() -> ! {
    kprintln!("AURORA OS: powering off");
    arch::outw(0x604, 0x2000); // QEMU ACPI shutdown
    arch::outw(0xB004, 0x2000); // Bochs / older QEMU
    arch::outb(0xF4, 0x00); // isa-debug-exit
    halt_forever()
}

// ------------------------------------------------------------------- main

extern "C" {
    static MB_MAGIC_SAVED: u64;
    static MB_INFO_SAVED: u64;
}

fn html_escape(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn live_html(k: &Kernel, display_ok: bool) -> String {
    let os = &k.os;
    let mut rows = String::new();
    for process in &os.sched.procs {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            process.pid,
            html_escape(&process.name),
            process.priority,
            process.state.as_str(),
            process.cpu_ticks
        ));
    }
    let framebuffer = if display_ok {
        "1024x768x32 Bochs VBE"
    } else {
        "serial only"
    };
    format!(
        "<html><head><title>System monitor</title><style>\
         body{{background:#0b1220;color:#e4ebfa;margin:0;padding:16px 22px}}\
         h1{{color:#59d9e8;margin:0 0 8px 0}} h2{{color:#f4c96b;font-size:20px}}\
         td,th{{padding:5px 10px;border:1px solid #34425d}} th{{background:#192643;color:#59d9e8}}\
         .big{{font-size:24px;color:#71e6b1}} .dim{{color:#9cadc9}} .card{{background:#131d33;padding:8px 12px;margin:8px 0}}\
         </style></head><body>\
         <h1>Live system monitor</h1>\
         <p class=dim>Measurements below are read from this kernel's live state; no browser or host telemetry is used.</p>\
         <div class=card><h2>Kernel threads</h2>\
         <table><tr><th>PID</th><th>Name</th><th>Priority</th><th>State</th><th>CPU ticks</th></tr>{rows}</table></div>\
         <h2>Scheduler activity</h2>\
         <p>worker-a loops: <span class=big>{wa}</span><br>worker-b loops: <span class=big>{wb}</span></p>\
         <p>Timer ticks: {ticks} ({hz} Hz) &nbsp; context switches: {switches} &nbsp; keyboard IRQs: {keys}</p>\
         <p>UI commands: {ui_commands} &nbsp; workspace switches: {ui_switches}</p>\
         <p>Frames: {used} used / {total} total (4 KiB) &nbsp; display: {framebuffer}</p>\
         <p class=dim>Press 1-6 to switch workspaces. Arrow keys and Page Up / Page Down scroll this document. Serial console accepts shell commands.</p>\
         </body></html>",
        rows = rows,
        wa = WORKER[0].load(Ordering::Relaxed),
        wb = WORKER[1].load(Ordering::Relaxed),
        ticks = TICKS.load(Ordering::Relaxed),
        hz = TICK_HZ,
        switches = os.sched.context_switches,
        keys = KEYS.load(Ordering::Relaxed),
        ui_commands = UI_COMMANDS.load(Ordering::Relaxed),
        ui_switches = UI_SWITCHES.load(Ordering::Relaxed),
        used = os.frames.used_frames(),
        total = os.frames.total(),
        framebuffer = framebuffer,
    )
}

fn files_html(k: &Kernel) -> String {
    let cwd = k.os.cwd.clone();
    let entries =
        k.os.vfs
            .list(&cwd)
            .or_else(|_| k.os.vfs.list("/"))
            .unwrap_or_default();
    let mut rows = String::new();
    for entry in entries {
        let kind = if entry.is_dir { "DIRECTORY" } else { "FILE" };
        rows.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
            html_escape(&entry.name),
            kind,
            entry.size
        ));
    }
    format!(
        "<html><head><title>Virtual filesystem</title><style>\
         body{{background:#101627;color:#dfe7ff;padding:18px 24px}} h1{{color:#ff9acb}}\
         td,th{{border:1px solid #3b4964;padding:6px 10px}} th{{background:#1b2942;color:#59d9e8}}\
         .dim{{color:#9cadc9}} code{{color:#f4c96b}}\
         </style></head><body><h1>Virtual filesystem</h1>\
         <p class=dim>Directory <code>{}</code> from the kernel's in-memory VFS.</p>\
         <table border=1><tr><th>Name</th><th>Kind</th><th>Bytes</th></tr>{}</table>\
         <p class=dim>Use <code>cd</code>, <code>ls</code>, <code>cat</code>, <code>tree</code>, and <code>stat</code> in the terminal. The VFS is volatile and resets on reboot.</p></body></html>",
        html_escape(&cwd),
        rows
    )
}

fn browser_html(k: &Kernel) -> String {
    let mut card = String::from("<div class=card><h2>Bookmarks</h2>");
    if k.os.bookmarks.is_empty() {
        card.push_str("<p class=dim>No bookmarks yet. Run <code>bookmark about:home</code> in the terminal.</p>");
    } else {
        for bookmark in &k.os.bookmarks {
            card.push_str(&format!(
                "<p><a href=\"{}\">{}</a> <span class=dim>{}</span></p>",
                html_escape(&bookmark.url),
                html_escape(&bookmark.title),
                html_escape(&bookmark.url)
            ));
        }
    }
    card.push_str("</div>");
    aurora::pages::HOME.replacen(
        "<h2>Workspaces</h2>",
        &format!("{}<h2>Workspaces</h2>", card),
        1,
    )
}

fn terminal_intro() -> Terminal {
    let mut terminal = Terminal::new();
    terminal.push_line("Aurora graphical terminal. The shell runs inside this kernel, in Rust.");
    terminal.push_line("Try `help`, `ps`, `free`, `calc 6*7`, or `ls /`.");
    terminal.push_line(
        "Enter runs a command. Backspace edits. Esc returns to Overview. F1-F6 switch apps.",
    );
    terminal.push_line("");
    terminal
}

fn workspace_html(app: DesktopApp, k: &Kernel, display_ok: bool, terminal: &Terminal) -> String {
    match app {
        DesktopApp::Overview => aurora::pages::HOME.to_string(),
        DesktopApp::Browser => browser_html(k),
        DesktopApp::Terminal => {
            let blink = (TICKS.load(Ordering::Relaxed) / (TICK_HZ / 2).max(1)).is_multiple_of(2);
            terminal.page_html(&k.os.prompt(), blink)
        }
        DesktopApp::Files => files_html(k),
        DesktopApp::Monitor => live_html(k, display_ok),
        DesktopApp::RenderLab => aurora::pages::FEATURES.to_string(),
        DesktopApp::Editor => kernel_app_page(
            "Editor",
            "The browser desktop runs the full editor. In the kernel, use the Terminal to read and write VFS files.",
        ),
        DesktopApp::Settings => kernel_app_page(
            "Settings",
            "T cycles the accent, Y the wallpaper, and M pauses motion. The browser desktop also shows clickable rows.",
        ),
        DesktopApp::Calculator => kernel_app_page(
            "Calculator",
            "The kernel calculator is the shell command: calc (2+3)*4.",
        ),
        DesktopApp::Docs => kernel_app_page(
            "Documents",
            "The browser desktop carries the merged design notes. In the kernel, help lists every shell command.",
        ),
    }
}

fn kernel_app_page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><title>{}</title><style>body {{ background:#0d1626; color:#e8efff; padding:12px 18px; }} h1 {{ color:#ffd479; }} a {{ color:#9ef0c1; }}</style></head><body><h1>{}</h1><p>{}</p><p><a href=\"about:home\">System overview</a></p></body></html>",
        title, title, body
    )
}

struct Ui {
    display: Option<Display>,
    screen: Framebuffer,
    app: DesktopApp,
    scroll: i32,
    follow: bool,
    terminal: Terminal,
    wm: aurora::wm::WindowManager,
    theme: aurora::theme::Theme,
    launcher: bool,
    launcher_query: String,
    last_content: aurora::desktop::Rect,
}

fn app_code(app: DesktopApp) -> u8 {
    apps::shortcut(app)
}

fn theme_code(theme: aurora::theme::Theme) -> u8 {
    match theme.accent {
        aurora::theme::Accent::Lime => 1,
        aurora::theme::Accent::Cyan => 2,
        aurora::theme::Accent::Amber => 3,
        aurora::theme::Accent::Violet => 4,
    }
}

/// Open or focus an app and leave a serial breadcrumb for the boot test.
fn open_app(ui: &mut Ui, app: DesktopApp) {
    let was = ui.wm.focused_app();
    ui.wm.open(app);
    if was != Some(app) {
        UI_SWITCHES.fetch_add(1, Ordering::Relaxed);
    }
    ui.app = app;
    ui.scroll = 0;
    ui.follow = app == DesktopApp::Terminal;
    ui.launcher = false;
    ui.launcher_query.clear();
    kprintln!("[ui] window={}", app.title());
}

/// Keep the routing target, the counters, and the serial geometry in sync with
/// the window manager. Called after every key that can change a window.
fn sync_focus(ui: &mut Ui) {
    let app = ui.wm.focused_app().unwrap_or(DesktopApp::Overview);
    if app != ui.app {
        ui.app = app;
        ui.scroll = 0;
        ui.follow = app == DesktopApp::Terminal;
        kprintln!("[ui] focus={}", app.title());
    }
    UI_WINDOWS.store(ui.wm.count() as u64, Ordering::Relaxed);
    UI_MINIMIZED.store(
        ui.wm.windows().iter().filter(|w| w.minimized).count() as u64,
        Ordering::Relaxed,
    );
    UI_FOCUS.store(app_code(app), Ordering::Relaxed);
    UI_LAUNCHER.store(u8::from(ui.launcher), Ordering::Relaxed);
    UI_THEME.store(theme_code(ui.theme), Ordering::Relaxed);
    let content = ui
        .wm
        .focused()
        .map(|window| window.content_rect())
        .unwrap_or_else(|| DesktopRenderer::viewport(ui.screen.width, ui.screen.height));
    if content != ui.last_content {
        ui.last_content = content;
        kprintln!(
            "[ui] content={}x{}+{}+{}",
            content.width,
            content.height,
            content.x,
            content.y
        );
    }
}

impl Ui {
    fn redraw(&mut self, html: String, status: DesktopStatus) {
        let app = self.wm.focused_app().unwrap_or(DesktopApp::Overview);
        let content = self
            .wm
            .focused()
            .map(|window| window.content_rect())
            .unwrap_or_else(|| DesktopRenderer::viewport(self.screen.width, self.screen.height));
        let mut page = Page::new(app.address(), &html);
        page.relayout(content.width);
        let max_scroll = (page.content_height() - content.height).max(0);
        if app == DesktopApp::Terminal && self.follow {
            self.scroll = max_scroll;
        } else {
            self.scroll = self.scroll.clamp(0, max_scroll);
        }
        UI_SCROLL.store(self.scroll as u64, Ordering::Relaxed);
        UI_FOLLOW.store(u8::from(self.follow), Ordering::Relaxed);

        let focus = self.wm.focused_id();
        let mut ordered: Vec<&aurora::wm::Window> = self.wm.windows().iter().collect();
        ordered.sort_by_key(|window| window.z);
        let mut views: Vec<WindowView> = Vec::with_capacity(ordered.len());
        for window in ordered {
            let is_focused = Some(window.id) == focus;
            views.push(WindowView {
                id: window.id,
                app: window.app,
                rect: window.rect,
                minimized: window.minimized,
                maximized: window.maximized,
                content: if is_focused { Some(&page) } else { None },
                scroll: if is_focused { self.scroll } else { 0 },
                enter: 100,
            });
        }
        let results = apps::launch_filter(&self.launcher_query);
        DesktopRenderer::render(
            &mut self.screen,
            Session {
                windows: &views,
                focused: focus,
                theme: self.theme,
                launcher: if self.launcher { Some(&results) } else { None },
                launcher_query: &self.launcher_query,
                status,
                clock: None,
                shell: aurora::desktop::Shell::desktop(),
            },
        );
        if let Some(display) = &self.display {
            display.blit(
                &self.screen.pixels,
                self.screen.width,
                self.screen.height,
                0,
            );
        }
    }
}

fn read_scancode() -> Option<u8> {
    let tail = KEYQ_TAIL.load(Ordering::Relaxed);
    if tail == KEYQ_HEAD.load(Ordering::Acquire) {
        return None;
    }
    let v = KEYQ[tail % KEYQ.len()].load(Ordering::Relaxed);
    KEYQ_TAIL.store(tail.wrapping_add(1), Ordering::Release);
    Some(v)
}

fn mb_mem_kib() -> usize {
    unsafe {
        let magic = core::ptr::read_volatile(core::ptr::addr_of!(MB_MAGIC_SAVED)) as u32;
        let info = core::ptr::read_volatile(core::ptr::addr_of!(MB_INFO_SAVED)) as u32;
        if magic == 0x2BADB002 && info != 0 {
            let flags = *(info as *const u32);
            if flags & 1 != 0 {
                let upper = *((info + 8) as *const u32) as usize;
                return upper + 1024;
            }
        }
    }
    32 * 1024
}

fn kernel_command(k: &mut Kernel, line: &str) -> String {
    match line.trim() {
        "poweroff" | "shutdown" => poweroff(),
        "kinfo" => format!(
            "ticks={} switches={} worker_a={} worker_b={} keys={} ui_cmds={} ui_opens={} scroll={} follow={} threads={} windows={} minimized={} focusapp={} launcher={} theme={}\n",
            TICKS.load(Ordering::Relaxed),
            k.os.sched.context_switches,
            WORKER[0].load(Ordering::Relaxed),
            WORKER[1].load(Ordering::Relaxed),
            KEYS.load(Ordering::Relaxed),
            UI_COMMANDS.load(Ordering::Relaxed),
            UI_SWITCHES.load(Ordering::Relaxed),
            UI_SCROLL.load(Ordering::Relaxed),
            UI_FOLLOW.load(Ordering::Relaxed),
            k.threads.len(),
            UI_WINDOWS.load(Ordering::Relaxed),
            UI_MINIMIZED.load(Ordering::Relaxed),
            UI_FOCUS.load(Ordering::Relaxed),
            UI_LAUNCHER.load(Ordering::Relaxed),
            UI_THEME.load(Ordering::Relaxed)
        ),
        other => k.os.exec(other),
    }
}

#[no_mangle]
pub extern "C" fn kmain() -> ! {
    arch::serial_init();
    kprintln!("AURORA OS {}: boot", aurora::VERSION);
    unsafe {
        ALLOCATOR
            .0
            .lock()
            .init(core::ptr::addr_of_mut!(HEAP) as *mut u8, HEAP_SIZE);
    }
    let mem_kib = mb_mem_kib();
    kprintln!(
        "AURORA OS: heap ready ({} MiB), RAM {} MiB",
        HEAP_SIZE / 1024 / 1024,
        mem_kib / 1024
    );

    arch::idt_init();
    arch::pic_init();
    arch::pit_init(TICK_HZ as u32);
    kprintln!("AURORA OS: IDT, PIC, PIT ready ({} Hz)", TICK_HZ);

    let mut os = Os::new(mem_kib);
    os.sched = Scheduler::new(2);
    let mut kernel = Kernel {
        os,
        threads: Vec::new(),
        cur: 0,
    };
    // pid 1 is the boot thread itself (shell + UI); its frame is saved on the first switch away.
    let main_pid = kernel.os.sched.spawn("kmain", 4, None, Vec::new());
    kernel.threads.push(Thread {
        pid: main_pid,
        rsp: 0,
        _stack: None,
    });
    kernel.cur = main_pid;
    kernel.spawn_thread("worker-a", 4, worker_a);
    kernel.spawn_thread("worker-b", 4, worker_b);
    *KERNEL.lock() = Some(kernel);

    let display = arch::display_init(1024, 768);
    match &display {
        Some(d) => kprintln!(
            "AURORA OS: framebuffer {}x{} at {:p}",
            d.width,
            d.height,
            d.lfb
        ),
        None => kprintln!("AURORA OS: no Bochs VBE display found (serial only)"),
    }
    let (sw, sh) = display
        .as_ref()
        .map(|d| (d.width, d.height))
        .unwrap_or((1024, 768));
    let viewport = DesktopRenderer::viewport(sw, sh);
    kprintln!(
        "AURORA OS: viewport {}x{}+{}+{}",
        viewport.width,
        viewport.height,
        viewport.x,
        viewport.y
    );
    let bounds = DesktopRenderer::window_bounds(sw, sh);
    let mut ui = Ui {
        display,
        screen: Framebuffer::new(sw, sh),
        app: DesktopApp::Overview,
        scroll: 0,
        follow: true,
        terminal: terminal_intro(),
        wm: aurora::wm::WindowManager::new(bounds),
        theme: aurora::theme::Theme::default(),
        launcher: false,
        launcher_query: String::new(),
        last_content: viewport,
    };
    ui.wm.open(DesktopApp::Overview);
    sync_focus(&mut ui);

    arch::sti();
    kprintln!("AURORA OS: kernel ready");
    kprint!("aurora> ");

    let mut line = String::new();
    let mut last_draw = 0u64;
    let mut dirty = true;
    let mut decoder = Decoder::new();
    loop {
        // serial console
        while let Some(b) = arch::serial_read_byte() {
            match b {
                b'\r' | b'\n' => {
                    kprintln!();
                    let cmd = core::mem::take(&mut line);
                    if !cmd.trim().is_empty() {
                        let out = {
                            let mut g = KERNEL.lock();
                            let k = g.as_mut().unwrap();
                            kernel_command(k, &cmd)
                        };
                        kprint!("{}", out.replace('\u{c}', ""));
                    }
                    kprint!("aurora> ");
                }
                0x7f | 0x08 => {
                    if line.pop().is_some() {
                        kprint!("\u{8} \u{8}");
                    }
                }
                32..=126 => {
                    line.push(b as char);
                    kprint!("{}", b as char);
                }
                _ => {}
            }
        }
        // Keyboard: decode set-1 scan codes, then route the key to the focused app.
        // Ctrl and Alt are read after `feed`, so a modified letter stays a Char.
        while let Some(sc) = read_scancode() {
            let Some(key) = decoder.feed(sc) else {
                continue;
            };
            let ctrl = decoder.ctrl();
            let alt = decoder.alt();
            let shift = decoder.shift();
            let mut changed = true;
            if ui.launcher {
                match key {
                    Key::Escape => {
                        ui.launcher = false;
                        ui.launcher_query.clear();
                    }
                    Key::Enter => {
                        let results = apps::launch_filter(&ui.launcher_query);
                        if let Some(app) = results.first().copied() {
                            open_app(&mut ui, app);
                        }
                    }
                    Key::Backspace => {
                        ui.launcher_query.pop();
                    }
                    Key::Char(c) if !c.is_control() => {
                        if ui.launcher_query.chars().count() < 32 {
                            ui.launcher_query.push(c);
                        }
                    }
                    _ => changed = false,
                }
                if changed {
                    dirty = true;
                }
                sync_focus(&mut ui);
                continue;
            }
            match key {
                Key::Tab if alt => {
                    ui.wm.cycle();
                }
                Key::Char('k') if ctrl => {
                    ui.launcher = true;
                    ui.launcher_query.clear();
                }
                Key::Char('t') if ctrl => {
                    ui.theme.accent = ui.theme.accent.next();
                }
                Key::Char('m') if ctrl => {
                    ui.wm.minimize_focused();
                }
                Key::Char('w') if ctrl => {
                    ui.wm.close_focused();
                }
                Key::Char(' ') if ctrl => {
                    ui.wm.toggle_maximize_focused();
                }
                Key::Char('u') if ctrl && ui.app == DesktopApp::Terminal => {
                    ui.terminal.kill_line();
                }
                Key::Char('l') if ctrl && ui.app == DesktopApp::Terminal => {
                    ui.terminal.finish(CLEAR);
                }
                Key::ArrowUp if alt => {
                    ui.wm.move_focused(0, if shift { -24 } else { -16 });
                }
                Key::ArrowDown if alt => {
                    ui.wm.move_focused(0, if shift { 24 } else { 16 });
                }
                Key::ArrowLeft if alt => {
                    ui.wm.move_focused(if shift { -24 } else { -16 }, 0);
                }
                Key::ArrowRight if alt => {
                    ui.wm.move_focused(if shift { 24 } else { 16 }, 0);
                }
                Key::Function(number) => match DesktopApp::from_function(number) {
                    Some(app) => open_app(&mut ui, app),
                    None => changed = false,
                },
                Key::Escape if ui.app == DesktopApp::Terminal => {
                    open_app(&mut ui, DesktopApp::Overview)
                }
                Key::Escape => changed = false,
                Key::Tab if ui.app == DesktopApp::Terminal => {
                    let input = ui.terminal.input().to_string();
                    let completed = {
                        let guard = KERNEL.lock();
                        guard.as_ref().and_then(|kernel| kernel.os.complete(&input))
                    };
                    if let Some(text) = completed {
                        ui.terminal.set_input(&text);
                    }
                }
                Key::ArrowUp if ui.app == DesktopApp::Terminal => {
                    ui.terminal.recall_up();
                    ui.follow = true;
                }
                Key::ArrowDown if ui.app == DesktopApp::Terminal => {
                    ui.terminal.recall_down();
                    ui.follow = true;
                }
                Key::ArrowUp => {
                    ui.scroll = ui.scroll.saturating_sub(24);
                    ui.follow = false;
                }
                Key::ArrowDown => {
                    ui.scroll = ui.scroll.saturating_add(24);
                    ui.follow = false;
                }
                Key::PageUp => {
                    ui.scroll = ui.scroll.saturating_sub(300);
                    ui.follow = false;
                }
                Key::PageDown => {
                    ui.scroll = ui.scroll.saturating_add(300);
                    ui.follow = false;
                }
                Key::Home => {
                    ui.scroll = 0;
                    ui.follow = false;
                }
                Key::End => {
                    ui.scroll = i32::MAX;
                    ui.follow = true;
                }
                Key::Char(c) if ui.app == DesktopApp::Terminal => {
                    ui.terminal.type_char(c);
                    ui.follow = true;
                }
                Key::Char(c) => match DesktopApp::from_digit(c) {
                    Some(app) => open_app(&mut ui, app),
                    None => changed = false,
                },
                Key::Backspace if ui.app == DesktopApp::Terminal => {
                    ui.terminal.backspace();
                    ui.follow = true;
                }
                Key::Enter if ui.app == DesktopApp::Terminal => {
                    let mut guard = KERNEL.lock();
                    if let Some(kernel) = guard.as_mut() {
                        let prompt = kernel.os.prompt();
                        if let Some(command) = ui.terminal.submit(&prompt) {
                            let output = kernel_command(kernel, &command);
                            let summary = if output == CLEAR {
                                "cleared".to_string()
                            } else {
                                output
                                    .lines()
                                    .find(|candidate| !candidate.trim().is_empty())
                                    .map(|line| line.replace(['\u{c}', '\u{1b}'], ""))
                                    .unwrap_or_default()
                            };
                            UI_COMMANDS.fetch_add(1, Ordering::Relaxed);
                            kprintln!("[ui] {}{} => {}", prompt, command, summary);
                            ui.terminal.finish(&output);
                        }
                    }
                    ui.follow = true;
                }
                _ => changed = false,
            }
            if changed {
                dirty = true;
            }
            sync_focus(&mut ui);
        }

        // The software compositor animates at a bounded four frames per second.
        // Input-triggered redraws still happen immediately.
        let now = TICKS.load(Ordering::Relaxed);
        let frame_interval = (TICK_HZ / 4).max(1);
        if dirty || now.wrapping_sub(last_draw) >= frame_interval {
            let (html, status) = {
                let guard = KERNEL.lock();
                let kernel = guard.as_ref().unwrap();
                let html = workspace_html(ui.app, kernel, ui.display.is_some(), &ui.terminal);
                let status = DesktopStatus {
                    uptime_seconds: kernel.os.uptime_secs(),
                    allocator_used_kib: (kernel.os.frames.used_frames() as u64) * 4,
                    allocator_total_kib: (kernel.os.frames.total() as u64) * 4,
                    animation_frame: if ui.theme.motion {
                        now / frame_interval
                    } else {
                        0
                    },
                    vfs_entries: kernel.os.vfs.count(),
                };
                (html, status)
            };
            ui.redraw(html, status);
            last_draw = now;
            dirty = false;
        }
        arch::hlt();
    }
}
